package com.mcserver.node.compose

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.net.Inet4Address
import java.net.NetworkInterface
import java.util.concurrent.TimeUnit

/** 节点 HTTP 客户端：地址可在设置里切换，默认自动使用本机局域网 IP。 */
object NodeApi {
    const val DEFAULT_PORT = 8081
    @Volatile
    var base: String = "http://127.0.0.1:$DEFAULT_PORT"
        private set

    private val client = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .writeTimeout(180, TimeUnit.SECONDS)
        .build()

    private val mediaJson = "application/json; charset=utf-8".toMediaType()

    fun use(url: String) {
        val trimmed = url.trim().trimEnd('/')
        if (trimmed.isNotBlank()) base = trimmed
    }

    suspend fun call(method: String, path: String, body: String? = null): String = withContext(Dispatchers.IO) {
        val request = Request.Builder().url(base + path)
        // 1.0.3：App 是本机面板，带 UI 标识即可免密钥；密钥仅用于外部 AI 脚本。
        request.header("X-MCNode-UI", "1")
        if (ApiKeyStore.value.isNotBlank()) {
            request.header("X-API-Key", ApiKeyStore.value)
        }
        when (method.uppercase()) {
            "GET" -> request.get()
            "DELETE" -> request.delete((body ?: "{}").toRequestBody(mediaJson))
            else -> request.method(method.uppercase(), (body ?: "{}").toRequestBody(mediaJson))
        }
        client.newCall(request.build()).execute().use { response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) {
                val message = runCatching { JSONObject(text).optString("error") }.getOrNull().takeUnless { it.isNullOrBlank() }
                throw Exception(message ?: "HTTP ${response.code}: ${text.take(120)}")
            }
            text
        }
    }

    suspend fun json(method: String, path: String, body: String? = null): JSONObject {
        val text = call(method, path, body)
        return if (text.isBlank()) JSONObject() else JSONObject(text)
    }

    suspend fun get(path: String) = json("GET", path)
    suspend fun post(path: String, body: JSONObject = JSONObject()) = json("POST", path, body.toString())
    suspend fun put(path: String, body: JSONObject) = json("PUT", path, body.toString())
    suspend fun delete(path: String, body: JSONObject = JSONObject()) = json("DELETE", path, body.toString())

    fun encode(value: String): String = java.net.URLEncoder.encode(value, "UTF-8")
}

/** 1.0.1：API Key 本地存储。密钥本体保存在 SharedPreferences，不写进日志。 */
object ApiKeyStore {
    private const val PREFS = "mcnode_api_key_prefs"
    private const val KEY = "api_key"
    private const val LOCKED = "locked"

    @Volatile
    var value: String = ""
        private set

    // 1.0.5：锁定后禁止生成 / 清除 API Key（防误触），状态存本机。
    @Volatile
    var locked: Boolean = false
        private set

    fun load(context: Context) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        value = prefs.getString(KEY, "") ?: ""
        locked = prefs.getBoolean(LOCKED, false)
    }

    fun setLocked(context: Context, value: Boolean) {
        locked = value
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putBoolean(LOCKED, value).apply()
    }

    fun save(context: Context, key: String) {
        value = key
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putString(KEY, key).apply()
    }

    fun clear(context: Context) {
        value = ""
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .remove(KEY).apply()
    }
}

/**
 * 局域网地址：从系统当前默认网络读取 IPv4，换 WiFi / 切流量后由 [watch] 推送新地址。
 * 读不到时回退到遍历网卡（兼容部分 ROM 不提供 LinkProperties 的情况）。
 */
object LanAddress {
    private fun usable(ip: String): Boolean =
        ip.isNotBlank() && !ip.startsWith("127.") && !ip.startsWith("169.254.") && !ip.startsWith("0.")

    /** 优先取系统默认网络（当前正在用的 WiFi/流量）的 IPv4。 */
    fun detect(context: Context? = null): String? {
        if (context != null) {
            val ip = runCatching {
                val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
                    ?: return@runCatching null
                val network: Network = cm.activeNetwork ?: return@runCatching null
                val props: LinkProperties = cm.getLinkProperties(network) ?: return@runCatching null
                props.linkAddresses
                    .mapNotNull { it.address as? Inet4Address }
                    .mapNotNull { it.hostAddress }
                    .firstOrNull(::usable)
            }.getOrNull()
            if (!ip.isNullOrBlank()) return ip
        }
        return detectFromInterfaces()
    }

    private fun detectFromInterfaces(): String? {
        val interfaces = runCatching { NetworkInterface.getNetworkInterfaces() }.getOrNull() ?: return null
        val candidates = mutableListOf<Pair<String, String>>()
        while (interfaces.hasMoreElements()) {
            val nic = interfaces.nextElement()
            if (!nic.isUp || nic.isLoopback || nic.isVirtual) continue
            val addresses = nic.inetAddresses ?: continue
            while (addresses.hasMoreElements()) {
                val address = addresses.nextElement()
                if (address !is Inet4Address || address.isLoopbackAddress || address.isLinkLocalAddress) continue
                val ip = address.hostAddress ?: continue
                if (usable(ip)) candidates += nic.name to ip
            }
        }
        return candidates.firstOrNull { it.first.contains("wlan", true) && it.second.startsWith("192.168.") }?.second
            ?: candidates.firstOrNull { it.second.startsWith("192.168.") }?.second
            ?: candidates.firstOrNull { it.second.startsWith("10.") }?.second
            ?: candidates.firstOrNull { it.second.startsWith("172.") }?.second
            ?: candidates.firstOrNull()?.second
    }

    fun url(ip: String?, port: Int = NodeApi.DEFAULT_PORT): String =
        if (ip.isNullOrBlank()) "http://127.0.0.1:$port" else "http://$ip:$port"

    /**
     * 监听默认网络变化（连接、IP 变更、断开），回调切到主线程。
     * 返回的闭包用于取消注册，避免 Activity 销毁后泄漏。
     */
    fun watch(context: Context, onChange: (String?) -> Unit): () -> Unit {
        val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            ?: return { }
        val handler = Handler(Looper.getMainLooper())
        val callback = object : ConnectivityManager.NetworkCallback() {
            private fun emit() {
                val ip = detect(context)
                handler.post { onChange(ip) }
            }
            override fun onAvailable(network: Network) = emit()
            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) = emit()
            override fun onLost(network: Network) = emit()
        }
        runCatching { cm.registerDefaultNetworkCallback(callback, handler) }
        return { runCatching { cm.unregisterNetworkCallback(callback) } }
    }

    fun deviceIp(context: Context): String? = detect(context)
}
