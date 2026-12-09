package com.mcserver.node.compose

import android.content.Context
import android.os.PowerManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONObject
import java.util.Locale
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * QQ 官方机器人引擎（1.0.4）。
 *
 * 与 1.0.2 的非官方 NapCat 方案不同，这里走腾讯官方网关，合规不封号：
 *   QQ 群 @机器人 ──► QQ 官方网关 ──WebSocket──► 本引擎 ──► OpenAI 兼容大模型 ──► 官方发消息接口 ──► QQ 群
 *
 * 手机不需要公网地址：由 App 主动建立 WebSocket 长连接到官方网关。
 * 协议参考官方 Python SDK（botpy）：op 0=Dispatch / 1=Heartbeat / 2=Identify /
 * 6=Resume / 7=Reconnect / 9=Invalid Session / 10=Hello / 11=Heartbeat ACK。
 */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
object QqOfficialEngine {
    // 官方 API 域名（botpy Route.DOMAIN）。SDK DEMO 里另有 api.bot.qq.com，两者均可，
    // 这里用 botpy 当前实际使用的域名，最稳。
    private const val API_BASE = "https://api.sgroup.qq.com"
    /** 1.0.8：默认提示词围绕 MC Node 面板操作。 */
    const val DEFAULT_PROMPT = "你是 MC Node 面板助手，熟悉服务器实例启停/重启、在线人数、备份、控制台指令与玩家管理。用简洁中文回答。查状态用 /status，查服务器用 /servers，只读接口用 /api <路径>；管理指令 /help 查看。不要编造数据，也不要让用户把 API Key 发在聊天里。"

    private const val TOKEN_URL = "https://bots.qq.com/app/getAppAccessToken"
    private const val WS_PATH = "/gateway/bot"
    private const val INTENTS = 1 shl 25 // GROUP_AND_C2C_EVENT：群 @ 消息 + 私聊

    private val mediaJson = "application/json; charset=utf-8".toMediaType()
    private val client = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(0, TimeUnit.MILLISECONDS) // WebSocket 长连接不设读超时
        .writeTimeout(30, TimeUnit.SECONDS)
        .pingInterval(30, TimeUnit.SECONDS)
        .build()
    private val http = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .writeTimeout(30, TimeUnit.SECONDS)
        .build()

    private var scope: CoroutineScope? = null
    private var socket: WebSocket? = null
    private var heartbeatJob: Job? = null
    private val running = AtomicBoolean(false)
    private val stoppedByUser = AtomicBoolean(false)
    private val seq = AtomicLong(0)
    private var sessionId = ""
    private var accessToken = ""
    private var tokenExpireAt = 0L
    /** 1.1.3：最近一次收到 op=11 Heartbeat ACK 的时间，用于检测“假在线”连接。 */
    private val lastAckAt = AtomicLong(0L)
    private var wakeLock: PowerManager.WakeLock? = null

    /** 供界面读取的状态。 */
    @Volatile
    var state: String = "未启动"
        private set
    @Volatile
    var detail: String = ""
        private set
    @Volatile
    var received: Int = 0
        private set
    @Volatile
    var replied: Int = 0
        private set
    @Volatile
    var errors: Int = 0
        private set

    private val logs = ArrayDeque<String>()
    private val logLock = Any()

    fun logs(): List<String> = synchronized(logLock) { logs.toList() }

    fun clearLogs() = synchronized(logLock) { logs.clear() }

    /** 1.0.7：供面板桥接写入操作日志。 */
    fun log(message: String) {
        val line = "${java.text.SimpleDateFormat("HH:mm:ss", Locale.getDefault()).format(java.util.Date())} $message"
        synchronized(logLock) {
            logs.addLast(line)
            while (logs.size > 100) logs.removeFirst()
        }
    }

    private fun publish(state: String, detail: String = this.detail) {
        this.state = state
        this.detail = detail
    }

    fun isRunning(): Boolean = running.get()

    /** 大模型厂商预设：选厂商后自动填 API 地址与默认模型。 */
    data class ProviderPreset(val name: String, val apiBase: String, val model: String, val protocol: String)
    val PROVIDERS = listOf(
        ProviderPreset("OpenAI", "https://api.openai.com/v1", "gpt-4o-mini", "openai"),
        ProviderPreset("DeepSeek", "https://api.deepseek.com/v1", "deepseek-chat", "openai"),
        ProviderPreset("Kimi / 月之暗面", "https://api.moonshot.cn/v1", "moonshot-v1-8k", "openai"),
        ProviderPreset("智谱 GLM", "https://open.bigmodel.cn/api/paas/v4", "glm-4-flash", "openai"),
        ProviderPreset("通义千问", "https://dashscope.aliyuncs.com/compatible-mode/v1", "qwen-plus", "openai"),
        ProviderPreset("MiniMax", "https://api.minimax.chat/v1", "MiniMax-Text-01", "openai"),
        ProviderPreset("Groq", "https://api.groq.com/openai/v1", "llama-3.3-70b-versatile", "openai"),
        ProviderPreset("硅基流动", "https://api.siliconflow.cn/v1", "Qwen/Qwen2.5-7B-Instruct", "openai"),
        ProviderPreset("Ollama（本地）", "http://127.0.0.1:11434/v1", "qwen2.5:7b", "openai"),
        ProviderPreset("Google Gemini", "https://generativelanguage.googleapis.com/v1beta", "gemini-2.0-flash", "gemini"),
        ProviderPreset("Anthropic Claude", "https://api.anthropic.com/v1", "claude-3-5-haiku-latest", "claude"),
        ProviderPreset("自定义（OpenAI 兼容）", "", "", "openai")
    )

    /** 完整配置（只存本机）。 */
    data class Config(
        val appId: String = "",
        val appSecret: String = "",
        val provider: String = "DeepSeek",
        val apiBase: String = "https://api.deepseek.com/v1",
        val apiKey: String = "",
        val model: String = "deepseek-chat",
        val systemPrompt: String = DEFAULT_PROMPT,
        val memoryRounds: Int = 6,
        val groupAtOnly: Boolean = true,
        val enablePrivate: Boolean = true,
        val autoStart: Boolean = false,
        /** 1.0.9：扫码创建完成后自动锁定凭证，防止误改；一键解锁。 */
        val locked: Boolean = false,
        /** 1.1.1：允许执行管理指令的 OpenID，逗号分隔；群聊里群主/管理员另行自动放行。 */
        val adminOpenIds: String = "",
        /** 1.1.2：访问控制——黑名单优先；白名单开启后只允许名单内会话或管理员。 */
        val blacklistIds: String = "",
        val whitelistIds: String = "",
        val whitelistEnabled: Boolean = false,
        val adminsBypassGroupWhitelist: Boolean = true,
        val adminsBypassPrivateWhitelist: Boolean = true
    )

    object Store {
        private const val PREFS = "mcnode_qq_official_prefs"
        @Volatile
        var config: Config = Config()
            private set

        fun load(context: Context) {
            val p = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            config = Config(
                appId = p.getString("app_id", "") ?: "",
                appSecret = p.getString("app_secret", "") ?: "",
                provider = p.getString("provider", "DeepSeek") ?: "DeepSeek",
                apiBase = p.getString("api_base", "https://api.deepseek.com/v1") ?: "https://api.deepseek.com/v1",
                apiKey = p.getString("api_key", "") ?: "",
                model = p.getString("model", "deepseek-chat") ?: "deepseek-chat",
                systemPrompt = p.getString("prompt", DEFAULT_PROMPT).let { stored ->
                    // 1.0.8：旧默认提示词自动迁移到 MC Node 面板助手，自定义提示词不动。
                    if (stored.isNullOrBlank() || stored == "你是一个友好的 QQ 群助手，用简洁中文回答问题。") DEFAULT_PROMPT else stored
                },
                memoryRounds = p.getInt("rounds", 6),
                groupAtOnly = p.getBoolean("group_at_only", true),
                enablePrivate = p.getBoolean("private", true),
                autoStart = p.getBoolean("autostart", false),
                locked = p.getBoolean("locked", false),
                adminOpenIds = p.getString("admin_openids", "") ?: "",
                blacklistIds = p.getString("blacklist_ids", "") ?: "",
                whitelistIds = p.getString("whitelist_ids", "") ?: "",
                whitelistEnabled = p.getBoolean("whitelist_enabled", false),
                adminsBypassGroupWhitelist = p.getBoolean("admins_bypass_group_wl", true),
                adminsBypassPrivateWhitelist = p.getBoolean("admins_bypass_private_wl", true)
            )
        }

        fun save(context: Context, value: Config) {
            val old = config
            val credentialsChanged = old.appId != value.appId || old.appSecret != value.appSecret
            config = value
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                .putString("app_id", value.appId)
                .putString("app_secret", value.appSecret)
                .putString("provider", value.provider)
                .putString("api_base", value.apiBase)
                .putString("api_key", value.apiKey)
                .putString("model", value.model)
                .putString("prompt", value.systemPrompt)
                .putInt("rounds", value.memoryRounds)
                .putBoolean("group_at_only", value.groupAtOnly)
                .putBoolean("private", value.enablePrivate)
                .putBoolean("autostart", value.autoStart)
                .putBoolean("locked", value.locked)
                .putString("admin_openids", value.adminOpenIds)
                .putString("blacklist_ids", value.blacklistIds)
                .putString("whitelist_ids", value.whitelistIds)
                .putBoolean("whitelist_enabled", value.whitelistEnabled)
                .putBoolean("admins_bypass_group_wl", value.adminsBypassGroupWhitelist)
                .putBoolean("admins_bypass_private_wl", value.adminsBypassPrivateWhitelist)
                .apply()
            // 1.0.10：凭证变更后必须丢弃旧 token/session，并重连官方网关。
            // 这正是“扫码绑定成功但日志仍报 100016”的根因：引擎还拿着启动时的旧凭证。
            if (credentialsChanged) {
                QqOfficialEngine.invalidateToken()
                QqOfficialEngine.restartIfRunning(context)
            }
        }
    }

    /** 凭证变化时清掉旧 token 与会话，下一次连接会用 Store.config 里的新凭证。 */
    internal fun invalidateToken() {
        accessToken = ""
        tokenExpireAt = 0L
        sessionId = ""
    }

    /** 凭证保存后若引擎正在运行，重新建立连接；仅改大模型配置时不重启。 */
    internal fun restartIfRunning(context: Context) {
        if (!running.get()) return
        val app = context.applicationContext
        stop()
        log("凭证已更新，正在重新连接")
        start(app)
    }

    fun start(context: Context) {
        if (running.get()) return
        val cfg = Store.config
        if (cfg.appId.isBlank() || cfg.appSecret.isBlank()) {
            publish("未启动", "请先填写 AppID 与 AppSecret")
            log("启动失败：缺少 AppID / AppSecret")
            return
        }
        stoppedByUser.set(false)
        running.set(true)
        received = 0; replied = 0; errors = 0
        publish("连接中", "正在获取 access_token")
        acquireWakeLock(context)
        scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        scope?.launch { runLoop() }
    }

    fun stop() {
        if (!running.get()) return
        stoppedByUser.set(true)
        running.set(false)
        heartbeatJob?.cancel(); heartbeatJob = null
        socket?.close(1000, "用户停止"); socket = null
        scope?.cancel(); scope = null
        releaseWakeLock()
        publish("已停止", "用户停止")
        log("机器人已停止")
    }

    private fun acquireWakeLock(context: Context) {
        try {
            val pm = context.getSystemService(Context.POWER_SERVICE) as? PowerManager ?: return
            wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mcnode:qqbot").apply {
                setReferenceCounted(false)
                acquire(24 * 60 * 60 * 1000L)
            }
        } catch (e: Exception) {
            log("唤醒锁获取失败：${e.message}")
        }
    }

    private fun releaseWakeLock() {
        runCatching { wakeLock?.release() }
        wakeLock = null
    }

    private suspend fun runLoop() {
        var attempt = 0
        while (running.get() && !stoppedByUser.get()) {
            try {
                publish("连接中", "第 ${attempt + 1} 次连接")
                val token = fetchToken()
                val gateway = fetchGateway(token)
                connectWebSocket(gateway)
            } catch (e: Exception) {
                errors++
                log("连接异常：${e.message}")
                publish("异常", e.message ?: "未知错误")
            }
            if (!running.get() || stoppedByUser.get()) break
            attempt++
            val wait = (3000L * attempt.coerceAtMost(10)).coerceAtMost(30000L)
            publish("重连中", "${wait / 1000} 秒后重试")
            delay(wait)
        }
    }

    private suspend fun fetchToken(): String = withContext(Dispatchers.IO) {
        if (accessToken.isNotBlank() && System.currentTimeMillis() < tokenExpireAt - 60_000) {
            return@withContext accessToken
        }
        // 1.0.10：永远从 Store 读当前凭证，不再使用 start() 时捕获的旧副本。
        val cfg = Store.config
        val body = JSONObject().put("appId", cfg.appId).put("clientSecret", cfg.appSecret)
            .toString().toRequestBody(mediaJson)
        val request = Request.Builder().url(TOKEN_URL).post(body).build()
        http.newCall(request).execute().use { response: Response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) throw Exception("获取 token 失败 HTTP ${response.code}: ${text.take(160)}")
            val data = JSONObject(text)
            // 官方业务失败时 HTTP 仍是 200，必须按 code 判断，否则只报「token 为空」看不出问题。
            val code = data.optInt("code", 0)
            if (code != 0) {
                val hint = when (code) {
                    100016 -> "AppID 或 ClientSecret 不正确：到 QQ 开放平台 → 机器人 → 开发设置核对 AppID（纯数字，不是 QQ 号/机器人 UIN），必要时重置 AppSecret（只显示一次），并确认机器人状态为已上线"
                    100007 -> "AppID 无效或机器人状态不正常（封禁/已删除），请在开放平台核对"
                    100001 -> "请求过于频繁，请稍后再试"
                    10004 -> "AppID 对应的机器人不存在，请核对 AppID"
                    else -> "官方返回错误码 $code"
                }
                throw Exception("QQ 凭证错误 $code：$hint（${data.optString("message", "")}）")
            }
            accessToken = data.optString("access_token")
            val expires = data.optLong("expires_in", 7200)
            tokenExpireAt = System.currentTimeMillis() + expires * 1000
            if (accessToken.isBlank()) throw Exception("token 为空：$text")
            log("token 已获取，有效期 ${expires}s")
            accessToken
        }
    }

    private suspend fun fetchGateway(token: String): String = withContext(Dispatchers.IO) {
        val request = Request.Builder().url(API_BASE + WS_PATH)
            .header("Authorization", "QQBot $token")
            .header("X-Union-Appid", Store.config.appId)
            .get().build()
        http.newCall(request).execute().use { response: Response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) throw Exception("获取网关失败 HTTP ${response.code}: ${text.take(160)}")
            val url = JSONObject(text).optString("url")
            if (url.isBlank()) throw Exception("网关地址为空：$text")
            log("网关已获取")
            url
        }
    }

    private suspend fun connectWebSocket(url: String) = withContext(Dispatchers.IO) {
        val request = Request.Builder().url(url).build()
        val await = kotlinx.coroutines.suspendCancellableCoroutine<Boolean> { cont ->
            val listener = object : WebSocketListener() {
                override fun onOpen(webSocket: WebSocket, response: Response) {
                    socket = webSocket
                    log("WebSocket 已连接")
                    if (!cont.isCancelled) cont.resume(true) {}
                }
                override fun onMessage(webSocket: WebSocket, text: String) {
                    // 1.1.0：必须调用引擎的分发函数。若直接写 onMessage(...)，
                    // Kotlin 会解析到这个匿名监听器自身，形成无限递归并 StackOverflowError。
                    dispatchMessage(webSocket, text)
                }
                override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                    log("WebSocket 关闭中：$code ${reason.take(40)}")
                    webSocket.close(1000, null)
                    // 1.1.3：必须清空 socket 并停心跳，否则下面的挂起循环会因 socket != null 永远不退出，
                    // 服务端主动断开后机器人就再也不会重连——这是“时不时掉线且不再恢复”的根因之一。
                    heartbeatJob?.cancel(); heartbeatJob = null
                    if (socket === webSocket) socket = null
                }
                override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                    log("WebSocket 已关闭：$code ${reason.take(40)}")
                    heartbeatJob?.cancel(); heartbeatJob = null
                    if (socket === webSocket) socket = null
                }
                override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                    log("WebSocket 失败：${t.message}")
                    heartbeatJob?.cancel(); heartbeatJob = null
                    if (socket === webSocket) socket = null
                    if (!cont.isCancelled) cont.resume(false) {}
                }
            }
            val ws = client.newWebSocket(request, listener)
            socket = ws
            cont.invokeOnCancellation { runCatching { ws.cancel() } }
        }
        if (!await) throw Exception("WebSocket 连接失败")
        // 等待 Hello（op=10）由消息回调触发 Identify；这里挂起直到断开或停止。
        while (running.get() && !stoppedByUser.get() && socket != null) {
            delay(1000)
        }
        heartbeatJob?.cancel(); heartbeatJob = null
        socket = null
    }

    private fun sendFrame(webSocket: WebSocket, op: Int, d: JSONObject) {
        val payload = JSONObject().put("op", op).put("d", d).toString()
        webSocket.send(payload)
    }

    /**
     * 1.1.3：心跳的 d 必须是数字 seq（官方协议 `{"op":1,"d":123}`）。
     * 旧版误用 sendFrame 传了一个 JSONObject，实际发出 `{"op":1,"d":{"op":1,"d":123}}`，
     * 网关判定心跳格式非法、长时间收不到合法心跳就会主动断开——这是“时不时掉线”的首因。
     */
    private fun sendHeartbeat(webSocket: WebSocket) {
        webSocket.send(JSONObject().put("op", 1).put("d", seq.get()).toString())
    }

    private fun onHello(webSocket: WebSocket, msg: JSONObject) {
        val interval = msg.optJSONObject("d")?.optLong("heartbeat_interval", 30_000) ?: 30_000
        lastAckAt.set(System.currentTimeMillis())
        heartbeatJob?.cancel()
        heartbeatJob = scope?.launch {
            // 官方约定：心跳间隔由 Hello 下发；超过 1.5 个周期没收到 op=11 视为假连接，主动断开重连。
            val ackTimeout = (interval * 1.5).toLong().coerceAtLeast(20_000L)
            while (isActive && running.get()) {
                delay(interval)
                if (!isActive || !running.get()) break
                if (System.currentTimeMillis() - lastAckAt.get() > ackTimeout) {
                    log("心跳 ACK 超时（${ackTimeout / 1000}s），主动断开重连")
                    webSocket.close(1000, "heartbeat-ack-timeout")
                    break
                }
                sendHeartbeat(webSocket)
            }
        }
        if (sessionId.isNotBlank()) {
            sendFrame(webSocket, 6, JSONObject()
                .put("token", "QQBot $accessToken")
                .put("session_id", sessionId)
                .put("seq", seq.get()))
            log("正在恢复会话 seq=${seq.get()}")
        } else {
            sendFrame(webSocket, 2, JSONObject()
                .put("shard", org.json.JSONArray().put(0).put(1))
                .put("token", "QQBot $accessToken")
                .put("intents", INTENTS))
            log("已发送 Identify，intents=$INTENTS")
        }
    }

    /** 1.1.0：独立命名，避免与 WebSocketListener.onMessage 同名造成递归。 */
    private fun dispatchMessage(webSocket: WebSocket, text: String) {
        // OkHttp 回调线程里任何未捕获异常都会杀掉整个进程，这里统一兜底。
        try {
            val msg = runCatching { JSONObject(text) }.getOrNull() ?: return
            when (msg.optInt("op")) {
                0 -> {
                    val s = msg.optInt("s", 0)
                    if (s > 0) seq.set(s.toLong())
                    when (msg.optString("t")) {
                        "READY" -> {
                            sessionId = msg.optJSONObject("d")?.optString("session_id", "") ?: ""
                            val name = msg.optJSONObject("d")?.optJSONObject("user")?.optString("username", "机器人")
                            publish("已连接", "$name 已就绪")
                            log("已登录：$name session=${sessionId.take(12)}…")
                        }
                        "RESUMED" -> {
                            publish("已连接", "会话已恢复")
                            log("会话恢复成功")
                        }
                        "GROUP_AT_MESSAGE_CREATE" -> handleGroup(webSocket, msg.optJSONObject("d"))
                        "C2C_MESSAGE_CREATE" -> handlePrivate(webSocket, msg.optJSONObject("d"))
                        else -> { /* 其它事件忽略 */ }
                    }
                }
                7 -> {
                    log("服务端要求重连")
                    webSocket.close(1000, "reconnect")
                }
                9 -> {
                    // 1.1.3：会话失效必须断开重建连接，否则旧 socket 还在但服务端已不认，
                    // 机器人会“假在线”——状态显示已连接却收不到任何消息。
                    sessionId = ""; seq.set(0)
                    log("会话失效，断开并重新 Identify")
                    webSocket.close(1000, "invalid-session")
                }
                10 -> onHello(webSocket, msg)
                11 -> { /* Heartbeat ACK：更新时间戳，证明连接存活 */
                    lastAckAt.set(System.currentTimeMillis())
                }
            }
        } catch (t: Throwable) {
            log("消息处理异常：${t.message}")
        }
    }

    private fun cleanContent(raw: String): String =
        raw.replace(Regex("<@!?\\d+>"), "").trim()

    private fun handleGroup(webSocket: WebSocket, d: JSONObject?) {
        if (d == null) return
        val cfg = Store.config
        if (!cfg.groupAtOnly) return
        received++
        val content = cleanContent(d.optString("content"))
        val groupOpenid = d.optString("group_openid")
        val msgId = d.optString("id")
        val author = d.optJSONObject("author")?.optString("id", "") ?: ""
        val role = d.optJSONObject("member")?.optString("role", "").orEmpty()
        val admin = role.equals("owner", true) || role.equals("admin", true) || isAdminOpenId(cfg, author)
        log("群消息 ${author.take(8)}…: ${content.take(60)}")
        if (content.isBlank() || groupOpenid.isBlank() || msgId.isBlank()) return
        // 1.1.2：访问控制——黑名单优先，白名单开启后仅名单内或管理员。
        if (!accessAllowed(cfg, author, admin, true)) {
            log("群消息被访问控制拦截：${author.take(8)}…")
            return
        }
        scope?.launch {
            val reply = askLlm(cfg, author, content, admin)
            if (reply != null) {
                val ok = sendGroup(groupOpenid, msgId, reply)
                if (ok) replied++ else errors++
            } else errors++
        }
    }

    private fun handlePrivate(webSocket: WebSocket, d: JSONObject?) {
        if (d == null) return
        val cfg = Store.config
        if (!cfg.enablePrivate) return
        received++
        val content = cleanContent(d.optString("content"))
        val userOpenid = d.optString("user_openid", d.optJSONObject("author")?.optString("id", "") ?: "")
        val msgId = d.optString("id")
        log("私聊 ${userOpenid.take(8)}…: ${content.take(60)}")
        if (content.isBlank() || userOpenid.isBlank() || msgId.isBlank()) return
        val admin = isAdminOpenId(cfg, userOpenid)
        // 1.1.2：访问控制——黑名单优先，白名单开启后仅名单内或管理员。
        if (!accessAllowed(cfg, userOpenid, admin, false)) {
            log("私聊被访问控制拦截：${userOpenid.take(8)}…")
            return
        }
        scope?.launch {
            val reply = askLlm(cfg, userOpenid, content, admin)
            if (reply != null) {
                val ok = sendPrivate(userOpenid, msgId, reply)
                if (ok) replied++ else errors++
            } else errors++
        }
    }

    private val histories = java.util.concurrent.ConcurrentHashMap<String, MutableList<Pair<String, String>>>()

    /** 1.1.2：私聊管理员白名单；群聊里群主/管理员自动放行。 */
    private fun isAdminOpenId(cfg: Config, openId: String): Boolean {
        if (openId.isBlank() || cfg.adminOpenIds.isBlank()) return false
        return cfg.adminOpenIds.split(',', '，', ';', '；', '\n', ' ')
            .map { it.trim() }
            .filter { it.isNotBlank() }
            .any { it == openId }
    }

    /** 1.1.2：把新 OpenID 追加进管理员白名单（面板「选择用户」/ 私聊 /sid 自助登记）。 */
    internal fun addAdminOpenId(context: Context, openId: String): Boolean {
        val id = openId.trim()
        if (id.isBlank()) return false
        val cfg = Store.config
        val ids = cfg.adminOpenIds.split(',', '，', ';', '；', '\n', ' ')
            .map { it.trim() }.filter { it.isNotBlank() }.toMutableList()
        if (ids.any { it == id }) return false
        ids += id
        Store.save(context.applicationContext, cfg.copy(adminOpenIds = ids.joinToString(",")))
        publish("已授权", "新管理员 ${id.take(8)}…")
        return true
    }

    /** 1.1.2：解析「管理员 / 黑名单 / 白名单」共用的 ID 串。 */
    private fun parseIds(raw: String): List<String> = raw.split(',', '，', ';', '；', '\n', ' ')
        .map { it.trim() }.filter { it.isNotBlank() }.distinct()

    /** 1.1.2：访问控制。黑名单优先；白名单开启后只允许名单内会话或管理员。 */
    private fun accessAllowed(cfg: Config, openId: String, admin: Boolean, isGroup: Boolean): Boolean {
        val id = openId.trim()
        val blocked = parseIds(cfg.blacklistIds)
        val allowed = parseIds(cfg.whitelistIds)
        if (id.isNotBlank() && id in blocked) return false // 黑名单优先，管理员也不豁免
        if (!cfg.whitelistEnabled) return true
        if (id.isNotBlank() && id in allowed) return true
        return admin && (if (isGroup) cfg.adminsBypassGroupWhitelist else cfg.adminsBypassPrivateWhitelist)
    }

    private suspend fun askLlm(cfg: Config, user: String, text: String, admin: Boolean = false): String? = withContext(Dispatchers.IO) {
        try {
            if (text == "/help") return@withContext helpText()
            // 1.1.2：/sid 返回当前会话 ID（AstrBot 同款），用于填写管理员/黑白名单。
            if (text.equals("/sid", true) || text.equals("/id", true)) {
                return@withContext "你的会话 ID（OpenID）：\n$user\n\n把这段 ID 发给管理员，或在面板「访问控制」里点「选择用户」添加。"
            }
            if (text == "/clear") {
                histories.remove(user)
                return@withContext "已清除本会话记忆。"
            }
            // 1.1.2：多实例「选服务器」会话——用户回复序号/名称即执行。
            QqPanelTools.consumeSelection(user, text)?.let { return@withContext it }
            // 1.1.1：本机面板管理与玩家管理指令。App 直连本机节点，
            // 模型不接触 API Key，变更类指令按管理员身份放行。
            val managed = QqPanelTools.command(text, admin, user)
            if (managed != null) return@withContext managed
            // 1.0.7：只读面板工具。
            if (text == "/status") return@withContext QqPanelTools.status()
            if (text == "/servers") return@withContext QqPanelTools.servers()
            if (text.startsWith("/api ")) return@withContext QqPanelTools.get(text.removePrefix("/api ").trim())
            if (looksLikeStatusQuery(text)) return@withContext QqPanelTools.status()
            val history = histories.getOrPut(user) { mutableListOf() }
            val preset = PROVIDERS.firstOrNull { it.name == cfg.provider }
            val protocol = preset?.protocol ?: detectProtocol(cfg.apiBase)

            val requestData = when (protocol) {
                "gemini" -> buildGemini(cfg, history, text)
                "claude" -> buildClaude(cfg, history, text)
                else -> buildOpenAi(cfg, history, text)
            }
            val payload = requestData.first.toString().toRequestBody(mediaJson)
            val builder = Request.Builder().url(requestData.second).header("Content-Type", "application/json")
            requestData.third.forEach { (k, v) -> builder.header(k, v) }

            http.newCall(builder.post(payload).build()).execute().use { response: Response ->
                val responseText = response.body?.string().orEmpty()
                if (!response.isSuccessful) {
                    log("AI HTTP ${response.code}: ${responseText.take(200)}")
                    return@withContext null
                }
                val answer = when (protocol) {
                    "gemini" -> parseGemini(responseText)
                    "claude" -> parseClaude(responseText)
                    else -> parseOpenAi(responseText)
                }
                if (answer.isBlank()) {
                    log("AI 返回空内容：${responseText.take(200)}")
                    return@withContext null
                }
                history += "user" to text
                history += "assistant" to answer
                while (history.size > cfg.memoryRounds * 2) history.removeAt(0)
                answer.take(2000)
            }
        } catch (e: Exception) {
            log("AI 调用失败：${e.message}")
            null
        }
    }

    /**
     * 1.0.8：测试大模型连通性。用当前（可能是尚未保存的）配置发一条最小请求，
     * 直接返回成功/失败原因，供浏览器面板与 App 的「测试连接」按钮使用。
     */
    suspend fun testConnection(cfg: Config): String = withContext(Dispatchers.IO) {
        try {
            if (cfg.apiBase.isBlank()) return@withContext "测试失败：API 地址为空"
            if (cfg.apiKey.isBlank() && cfg.provider != "Ollama（本地）")
                return@withContext "测试失败：API Key 为空"
            val preset = PROVIDERS.firstOrNull { it.name == cfg.provider }
            val protocol = preset?.protocol ?: detectProtocol(cfg.apiBase)
            val history = mutableListOf<Pair<String, String>>()
            val requestData = when (protocol) {
                "gemini" -> buildGemini(cfg, history, "请只回复 OK 两个字")
                "claude" -> buildClaude(cfg, history, "请只回复 OK 两个字")
                else -> buildOpenAi(cfg, history, "请只回复 OK 两个字")
            }
            val payload = requestData.first.toString().toRequestBody(mediaJson)
            val builder = Request.Builder().url(requestData.second)
                .header("Content-Type", "application/json")
            requestData.third.forEach { (k, v) -> builder.header(k, v) }
            http.newCall(builder.post(payload).build()).execute().use { response ->
                val text = response.body?.string().orEmpty()
                if (!response.isSuccessful) {
                    return@withContext "测试失败：HTTP ${response.code} ${text.take(200)}"
                }
                val answer = when (protocol) {
                    "gemini" -> parseGemini(text)
                    "claude" -> parseClaude(text)
                    else -> parseOpenAi(text)
                }
                if (answer.isBlank()) "测试失败：模型返回空内容（${text.take(160)}）"
                else "连接成功 · ${cfg.model} · 模型回复：${answer.take(120)}"
            }
        } catch (e: Exception) {
            "测试失败：${e.message}"
        }
    }

    /** 1.1.1：把访问与管理指令整理成一条帮助，变更类指令会校验管理员。 */
    private fun helpText(): String = buildString {
        append("查询：/help 帮助 · /status 面板状态 · /servers 服务器列表 · /online [实例] 在线人数 · /backups [实例] 备份列表 · /backupstatus [实例] 备份进度 · /logs [实例] 最近日志 · /api <路径> 只读查询\n")
        append("管理（管理员）：/start /stop /restart [实例] · /backup [实例] [备注] · /cmd [实例] <指令> · /save /tps 快捷指令\n")
        append("玩家（管理员）：/kick /ban /unban /op /deop <玩家> · /gamemode <玩家> <模式> · /tp <玩家> <目标> · /whitelist <add|remove|list|on|off> [玩家]\n")
        append("其它：/sid 查看自己的会话 ID（用于配置管理员/黑白名单）· /clear 清除记忆。\n")
        append("多实例时直接发 /start 会让你回复序号选择；管理员可私聊发 /sid 把 ID 加到面板「访问控制」。")
    }

    /**
     * 1.0.7：自然语言查面板状态的保守识别。仅短句且命中明确关键词时才走本机工具，
     * 避免把普通聊天/知识问题误当成查询指令。更可靠的方式仍是 /status。
     */
    private fun looksLikeStatusQuery(text: String): Boolean {
        val t = text.trim()
        if (t.length > 24 || t.contains("?")) return false
        val keys = listOf("面板状态", "节点状态", "服务器状态", "在线人数", "多少玩家", "几个服务器", "面板版本")
        return keys.any { t.contains(it) }
    }

    /** 未匹配预设时按地址猜测协议。 */
    private fun detectProtocol(base: String): String {
        val b = base.lowercase()
        return when {
            b.contains("generativelanguage.googleapis.com") || b.contains("gemini") -> "gemini"
            b.contains("api.anthropic.com") || b.contains("claude") -> "claude"
            else -> "openai"
        }
    }

    /** OpenAI 兼容：DeepSeek / Kimi / 智谱 / 通义 / MiniMax / Groq / Ollama / 硅基流动。 */
    private fun buildOpenAi(cfg: Config, history: MutableList<Pair<String, String>>, text: String): Triple<JSONObject, String, List<Pair<String, String>>> {
        val base = cfg.apiBase.trim().trimEnd('/')
        val url = if (base.endsWith("/chat/completions")) base else "$base/chat/completions"
        val messages = org.json.JSONArray()
        messages.put(JSONObject().put("role", "system").put("content", cfg.systemPrompt))
        history.takeLast(cfg.memoryRounds * 2).forEach { (role, content) ->
            messages.put(JSONObject().put("role", role).put("content", content))
        }
        messages.put(JSONObject().put("role", "user").put("content", text))
        val body = JSONObject().put("model", cfg.model).put("messages", messages).put("stream", false)
        val headers = mutableListOf<Pair<String, String>>()
        if (cfg.apiKey.isNotBlank()) headers += "Authorization" to "Bearer ${cfg.apiKey}"
        return Triple(body, url, headers)
    }

    private fun parseOpenAi(text: String): String {
        val root = JSONObject(text)
        root.optJSONArray("choices")?.optJSONObject(0)?.let { choice ->
            choice.optJSONObject("message")?.optString("content", "")?.takeIf { it.isNotBlank() }?.let { return it }
            choice.optString("text", "")?.takeIf { it.isNotBlank() }?.let { return it }
        }
        // 部分平台返回 {"response":"..."} 或 {"answer":"..."}
        root.optString("response", "")?.takeIf { it.isNotBlank() }?.let { return it }
        return root.optString("answer", "")
    }

    /** Google Gemini：v1beta/models/{model}:generateContent?key=... */
    private fun buildGemini(cfg: Config, history: MutableList<Pair<String, String>>, text: String): Triple<JSONObject, String, List<Pair<String, String>>> {
        var base = cfg.apiBase.trim().trimEnd('/')
        if (base.contains(":generateContent")) base = base.substringBefore(":generateContent")
        val model = cfg.model.trim().removePrefix("models/")
        val url = if (base.endsWith("/models/$model")) "$base:generateContent" else "$base/models/$model:generateContent"
        val contents = org.json.JSONArray()
        // Gemini 没有 system role，把系统提示作为第一条 user 消息
        val pairs = listOf("user" to cfg.systemPrompt) + history.takeLast(cfg.memoryRounds * 2) + ("user" to text)
        pairs.forEach { (role, content) ->
            contents.put(JSONObject().put("role", if (role == "assistant") "model" else "user")
                .put("parts", org.json.JSONArray().put(JSONObject().put("text", content))))
        }
        val body = JSONObject().put("contents", contents)
        val headers = mutableListOf<Pair<String, String>>()
        if (cfg.apiKey.isNotBlank()) {
            if (url.contains("?")) headers += "x-goog-api-key" to cfg.apiKey
            else headers += "x-goog-api-key" to cfg.apiKey
        }
        return Triple(body, if (url.contains("?")) url else url, headers)
    }

    private fun parseGemini(text: String): String {
        val root = JSONObject(text)
        root.optJSONArray("candidates")?.optJSONObject(0)?.optJSONObject("content")
            ?.optJSONArray("parts")?.let { parts ->
                val sb = StringBuilder()
                for (i in 0 until parts.length()) {
                    val part = parts.optJSONObject(i) ?: continue
                    part.optString("text", "").let { if (it.isNotBlank()) sb.append(it) }
                }
                if (sb.isNotBlank()) return sb.toString()
            }
        return ""
    }

    /** Anthropic Claude：/v1/messages，需要 anthropic-version 头。 */
    private fun buildClaude(cfg: Config, history: MutableList<Pair<String, String>>, text: String): Triple<JSONObject, String, List<Pair<String, String>>> {
        var base = cfg.apiBase.trim().trimEnd('/')
        if (base.endsWith("/messages")) base = base.removeSuffix("/messages")
        val url = if (base.endsWith("/v1")) "$base/messages" else "$base/v1/messages"
        val messages = org.json.JSONArray()
        history.takeLast(cfg.memoryRounds * 2).forEach { (role, content) ->
            messages.put(JSONObject().put("role", role).put("content", content))
        }
        messages.put(JSONObject().put("role", "user").put("content", text))
        val body = JSONObject()
            .put("model", cfg.model)
            .put("messages", messages)
            .put("system", cfg.systemPrompt)
            .put("max_tokens", 2048)
        val headers = mutableListOf<Pair<String, String>>("anthropic-version" to "2023-06-01")
        if (cfg.apiKey.isNotBlank()) headers += "x-api-key" to cfg.apiKey
        return Triple(body, url, headers)
    }

    private fun parseClaude(text: String): String {
        val root = JSONObject(text)
        root.optJSONArray("content")?.let { arr ->
            val sb = StringBuilder()
            for (i in 0 until arr.length()) {
                val block = arr.optJSONObject(i) ?: continue
                if (block.optString("type") == "text") sb.append(block.optString("text", ""))
            }
            if (sb.isNotBlank()) return sb.toString()
        }
        return root.optString("completion", "")
    }

    private suspend fun sendGroup(groupOpenid: String, msgId: String, content: String): Boolean = withContext(Dispatchers.IO) {
        val token = fetchToken()
        val body = JSONObject().put("content", content).put("msg_id", msgId)
            .toString().toRequestBody(mediaJson)
        val request = Request.Builder()
            .url("$API_BASE/v2/groups/$groupOpenid/messages")
            .header("Authorization", "QQBot $token")
            .header("X-Union-Appid", Store.config.appId)
            .header("Content-Type", "application/json")
            .post(body).build()
        http.newCall(request).execute().use { response: Response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) log("群回复失败 HTTP ${response.code}: ${text.take(160)}")
            response.isSuccessful
        }
    }

    private suspend fun sendPrivate(userOpenid: String, msgId: String, content: String): Boolean = withContext(Dispatchers.IO) {
        val token = fetchToken()
        val body = JSONObject().put("content", content).put("msg_id", msgId)
            .toString().toRequestBody(mediaJson)
        val request = Request.Builder()
            .url("$API_BASE/v2/users/$userOpenid/messages")
            .header("Authorization", "QQBot $token")
            .header("X-Union-Appid", Store.config.appId)
            .header("Content-Type", "application/json")
            .post(body).build()
        http.newCall(request).execute().use { response: Response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) log("私聊回复失败 HTTP ${response.code}: ${text.take(160)}")
            response.isSuccessful
        }
    }
}
