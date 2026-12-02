package com.mcserver.node.compose

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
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

/** 从网卡里挑出当前局域网 IPv4（优先 wlan0 / 192.168 段）。 */
object LanAddress {
    fun detect(): String? {
        val interfaces = runCatching { NetworkInterface.getNetworkInterfaces() }.getOrNull() ?: return null
        val candidates = mutableListOf<Pair<String, String>>()
        while (interfaces.hasMoreElements()) {
            val nic = interfaces.nextElement()
            if (!nic.isUp || nic.isLoopback || nic.isVirtual) continue
            val addresses = nic.inetAddresses ?: continue
            while (addresses.hasMoreElements()) {
                val address = addresses.nextElement()
                if (address !is java.net.Inet4Address || address.isLoopbackAddress || address.isLinkLocalAddress) continue
                val ip = address.hostAddress ?: continue
                if (ip.startsWith("169.254.")) continue
                candidates += nic.name to ip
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

    @Suppress("unused")
    fun deviceIp(@Suppress("UNUSED_PARAMETER") context: Context): String? = detect()
}
