package com.mcserver.node.compose

import android.content.Context
import android.os.PowerManager
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.withTimeoutOrNull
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
    /** 1.1.7：默认提示词固定为面板与手机功能同步的简短说明。 */
    const val DEFAULT_PROMPT = "你是MC Node 面板助手。手机功能与面板功能同步"

    /**
     * 1.1.4：把自然语言翻译成 Minecraft 控制台指令的专用提示词。
     * 让模型只输出一行 JSON，字段 command / target / note / warn；
     * command 必须严格贴合目标实例的游戏版本与引擎（Java 各版本差异、基岩 Nukkit 差异）。
     */
    private const val COMMAND_DRAFT_PROMPT = """你是 Minecraft 服务器控制台指令生成器。用户用自然语言描述想做的事，你把它翻译成可在服务器控制台直接执行的一条指令。

严格输出规则：
- 只输出一个 JSON 对象，不要任何解释文字、不要 markdown 代码块。
- 字段：{"command":"<指令>", "target":"<实例名或空字符串>", "note":"<一句话说明这条指令的作用>", "warn":"<风险提示或空字符串>"}
- command 是不带开头斜杠的控制台指令（例如 "gamemode creative Steve"）；只给一条；用户意图模糊或无法对应到一条控制台指令时 command 填空字符串。
- target 填用户提到的实例名；没提就填空字符串。
- 涉及破坏性操作（封禁、清空、删除、op、改变他人模式）时 warn 填简短风险提示，否则空字符串。

版本与引擎适配（最重要，必须严格遵守）：
我会给你服务器清单及其游戏版本与引擎。你生成的 command 必须严格贴合所选服务器的版本语法：
1. Java 版 1.13 之前（如 1.12.2）：物品用数字 ID，gamemode 用数字（0生存/1创造/2冒险/3旁观），enchant、give 等是旧语法。
2. Java 版 1.13–1.20.4：扁平化命令，命名空间 ID（minecraft:diamond），gamemode 可用英文单词，give @p minecraft:diamond 64。
3. Java 版 1.20.5+ 与 26.x（新年份版本制）：give 支持组件式 NBT，如 give @p minecraft:diamond 64；部分旧 NBT 写法已废弃，优先用组件语法。
4. 基岩版（Nukkit / PowerNukkit / BDS）：语法与 Java 不同——give <玩家> <物品ID> [数量]，gamemode <模式> <玩家>，无 @p/@a 选择器（Nukkit 部分支持但不可靠），不支持 Java 版 NBT 组件与 execute 链。指令不带斜杠。
5. 若清单里没有匹配实例或版本不明确，command 填空字符串，note 说明需要用户指定服务器。
6. 绝不生成 stop / restart 等会终止服务器的指令（那属于面板启停，不是控制台指令）；用户要求停服时 command 留空并提示用面板操作。
7. 不确定的维度/坐标/玩家名，保留用户原话，不要编造。

服务器清单：
"""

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

    /** 1.1.5：断网等待信号。断网时 runLoop 挂起在这里，网络恢复由 NetworkGuard 唤醒，实现“自动校准”。 */
    @Volatile
    private var networkWaiter: CompletableDeferred<Unit>? = null

    /**
     * 1.1.5：任何子协程的未捕获异常都被这里兜住，绝不让它冒泡到线程默认处理器杀掉进程。
     * 断网时 OkHttp 回调线程上的 IOException 曾导致整个应用退出，这是最后一道保险。
     */
    private val coroutineErrorHandler = CoroutineExceptionHandler { _, throwable ->
        log("后台异常已拦截（应用继续运行）：${throwable.message}")
        publish("异常", throwable.message ?: "后台异常")
    }

    /** 1.1.5：网络变化回调。断网只改变状态并主动断开旧连接；恢复时立即唤醒 runLoop 重连。 */
    private val networkListener: (Boolean) -> Unit = { isOnline ->
        if (isOnline) {
            if (running.get()) {
                log("网络已恢复，正在自动校准并重连")
                invalidateToken()
                networkWaiter?.let { if (!it.isCompleted) runCatching { it.complete(Unit) } }
            }
        } else {
            if (running.get()) {
                publish("等待网络", "网络已断开，本地面板与服务器继续可用；恢复后自动重连")
                log("网络已断开：暂停网关连接，本地功能不受影响")
                heartbeatJob?.cancel(); heartbeatJob = null
                runCatching { socket?.close(1000, "network-offline") }
                // 唤醒“连接等待”，让 runLoop 进入断网等待分支而不是继续失败重试。
                networkWaiter?.let { if (!it.isCompleted) runCatching { it.complete(Unit) } }
            }
        }
    }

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
                    // 1.1.7：旧默认提示词自动迁移到新版简短提示词，自定义提示词不动。
                    if (stored.isNullOrBlank() ||
                        stored == "你是一个友好的 QQ 群助手，用简洁中文回答问题。" ||
                        stored == "你是 MC Node 面板助手，熟悉服务器实例启停/重启、在线人数、备份、控制台指令与玩家管理。用简洁中文回答。查状态用 /status，查服务器用 /servers，只读接口用 /api <路径>；管理指令 /help 查看。不要编造数据，也不要让用户把 API Key 发在聊天里。"
                    ) DEFAULT_PROMPT else stored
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
        // 1.1.5：接入全局网络守卫，断网/恢复都由它驱动自动重连。
        NetworkGuard.start(context)
        NetworkGuard.addListener(networkListener)
        scope = CoroutineScope(SupervisorJob() + Dispatchers.IO + coroutineErrorHandler)
        scope?.launch { runLoop() }
    }

    fun stop() {
        if (!running.get()) return
        stoppedByUser.set(true)
        running.set(false)
        heartbeatJob?.cancel(); heartbeatJob = null
        socket?.close(1000, "用户停止"); socket = null
        networkWaiter?.let { if (!it.isCompleted) runCatching { it.complete(Unit) } }
        networkWaiter = null
        NetworkGuard.removeListener(networkListener)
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
            // 1.1.5：断网时不空转、不报错、不加退避次数。挂起等待恢复信号，
            // 由 NetworkGuard 在网络回来时立即唤醒 → 零延迟自动校准重连。
            if (!NetworkGuard.online) {
                publish("等待网络", "网络已断开，本地面板与服务器继续可用；恢复后自动重连")
                val waiter = CompletableDeferred<Unit>()
                networkWaiter = waiter
                // 竞态保护：判断断网后、设置 waiter 前网络恰好恢复，直接跳过等待。
                if (NetworkGuard.online) {
                    networkWaiter = null
                    attempt = 0
                    continue
                }
                // 等待网络恢复信号；双重保险：即使回调丢失，也每 10 秒自查一次状态。
                withTimeoutOrNull(10_000) { waiter.await() }
                networkWaiter = null
                attempt = 0 // 恢复后从头快速连接，不继承断网前的退避
                continue
            }
            try {
                publish("连接中", "第 ${attempt + 1} 次连接")
                val token = fetchToken()
                val gateway = fetchGateway(token)
                connectWebSocket(gateway)
                attempt = 0 // 连接成功后重置退避
            } catch (e: Exception) {
                // 断网瞬间的 IO 异常不算机器人故障，交由上面的等待分支处理。
                if (NetworkGuard.online) {
                    errors++
                    log("连接异常：${e.message}")
                    publish("异常", e.message ?: "未知错误")
                } else {
                    log("网络不可用，等待恢复：${e.message}")
                }
            }
            if (!running.get() || stoppedByUser.get()) break
            // 断网导致的断开不需要退避等待，直接回到顶部挂起等网络恢复。
            if (!NetworkGuard.online) continue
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
            // 1.1.5：resume 只能调用一次。此前 onOpen 调 resume(true)，断网时 onFailure
            // 又调 resume(false)，cont.isCancelled 仍为 false → 抛 “Already resumed”，
            // 该异常发生在 OkHttp 回调线程，直接杀掉整个进程——这就是“网络断开退出应用”的首因。
            val resumed = AtomicBoolean(false)
            fun finish(value: Boolean) {
                if (resumed.compareAndSet(false, true) && !cont.isCancelled) {
                    runCatching { cont.resume(value) {} }
                }
            }
            val listener = object : WebSocketListener() {
                override fun onOpen(webSocket: WebSocket, response: Response) {
                    socket = webSocket
                    log("WebSocket 已连接")
                    finish(true)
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
                    finish(false)
                }
                override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                    log("WebSocket 已关闭：$code ${reason.take(40)}")
                    heartbeatJob?.cancel(); heartbeatJob = null
                    if (socket === webSocket) socket = null
                    finish(false)
                }
                override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                    log("WebSocket 失败：${t.message}")
                    heartbeatJob?.cancel(); heartbeatJob = null
                    if (socket === webSocket) socket = null
                    finish(false)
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

    /**
     * 1.1.4：待确认的「指令草稿」。用户 @机器人说自然语言 → 模型生成指令 →
     * 先推送给用户确认 → 用户回复「确认/执行」才真正下发控制台。
     * 按 user OpenID 隔离，5 分钟超时；只有发起者本人能确认，避免被他人接续。
     */
    private data class CommandDraft(
        val instanceId: String,
        val instanceName: String,
        val command: String,
        val note: String,
        val warn: String,
        val admin: Boolean,
        val time: Long
    )
    private val commandDrafts = java.util.concurrent.ConcurrentHashMap<String, CommandDraft>()

    /** 1.1.4：多实例时「先选服务器再确认指令」的中间态。 */
    private data class DraftChoice(
        val command: String,
        val note: String,
        val warn: String,
        val admin: Boolean,
        val choices: List<Pair<String, String>>, // id -> name
        val time: Long
    )
    private val draftChoices = java.util.concurrent.ConcurrentHashMap<String, DraftChoice>()
    private const val DRAFT_TTL_MS = 5 * 60 * 1000L

    /** 1.1.4：会话 ID（OpenID）是否在允许「生成/执行控制台指令」的白名单里。
     *  独立于「访问控制白名单」：这里专门约束危险的管理操作。管理员自动放行。 */
    private fun canOperate(cfg: Config, user: String, admin: Boolean): Boolean {
        if (admin) return true
        if (user.isBlank() || cfg.whitelistIds.isBlank()) return false
        return parseIds(cfg.whitelistIds).contains(user.trim())
    }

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
            // 1.1.4：草稿流程优先——"确认执行/取消"与"选服务器序号"必须在转成新指令前消费。
            consumeDraft(user, text)?.let { return@withContext it }
            consumeDraftChoice(user, text)?.let { return@withContext it }
            // 1.1.2：多实例「选服务器」会话——用户回复序号/名称即执行。
            QqPanelTools.consumeSelection(user, text)?.let { return@withContext it }
            // 1.1.1：本机面板管理与玩家管理指令。App 直连本机节点，
            // 模型不接触 API Key，变更类指令按管理员身份放行。
            val managed = QqPanelTools.command(text, admin, user)
            if (managed != null) return@withContext managed
            // 1.1.4：自然语言 → 指令草稿（仅管理员/白名单）。
            // 预筛：仅在显式 /do 或出现明确"操作意图"时才调模型，避免每条闲聊都多调用一次。
            if (!text.startsWith("/") && canOperate(cfg, user, admin) && looksLikeCommandIntent(text)) {
                tryCommandDraft(cfg, user, text, admin)?.let { return@withContext it }
            }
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

    /** 1.1.4：用指定 system prompt 直调模型，返回纯文本。供指令草稿生成复用协议层。 */
    private suspend fun rawLlm(
        cfg: Config, system: String, history: List<Pair<String, String>>, text: String
    ): String? = withContext(Dispatchers.IO) {
        try {
            val c = cfg.copy(systemPrompt = system)
            val preset = PROVIDERS.firstOrNull { it.name == c.provider }
            val protocol = preset?.protocol ?: detectProtocol(c.apiBase)
            val requestData = when (protocol) {
                "gemini" -> buildGemini(c, history.toMutableList(), text)
                "claude" -> buildClaude(c, history.toMutableList(), text)
                else -> buildOpenAi(c, history.toMutableList(), text)
            }
            val payload = requestData.first.toString().toRequestBody(mediaJson)
            val builder = Request.Builder().url(requestData.second).header("Content-Type", "application/json")
            requestData.third.forEach { (k, v) -> builder.header(k, v) }
            http.newCall(builder.post(payload).build()).execute().use { response: Response ->
                val body = response.body?.string().orEmpty()
                if (!response.isSuccessful) {
                    log("指令草稿 AI HTTP ${response.code}: ${body.take(160)}")
                    return@withContext null
                }
                when (protocol) {
                    "gemini" -> parseGemini(body)
                    "claude" -> parseClaude(body)
                    else -> parseOpenAi(body)
                }.takeIf { it.isNotBlank() }
            }
        } catch (e: Exception) {
            log("指令草稿生成失败：${e.message}")
            null
        }
    }

    /**
     * 1.1.4：自然语言 → 指令草稿。返回 null 表示"这不是一条指令请求"，交回普通聊天。
     * 只有管理员/白名单用户能走到这里（权限在 askLlm 里判断）。
     */
    private suspend fun tryCommandDraft(
        cfg: Config, user: String, text: String, admin: Boolean
    ): String? {
        val t = text.trim()
        if (t.isBlank()) return null
        val explicit = t.startsWith("/do ", true) || t.equals("/do", true) ||
            t.startsWith("/指令 ", true) || t.equals("/指令", true)
        val desc = when {
            explicit -> t.substringAfter(' ').trim()
            else -> t
        }
        if (desc.isBlank()) return "请描述你想让服务器执行的操作，例如：把 Steve 设置成创造模式。"

        val system = COMMAND_DRAFT_PROMPT + "\n" + QqPanelTools.allInstanceInfo()
        val answer = rawLlm(cfg, system, emptyList(), desc) ?: return null
        val obj = runCatching { JSONObject(answer) }.getOrNull() ?: runCatching {
            // 容错：模型偶尔用 ```json 包裹或前后带文字，截取第一个 {…}。
            val s = answer.indexOf('{'); val e = answer.lastIndexOf('}')
            if (s >= 0 && e > s) JSONObject(answer.substring(s, e + 1)) else null
        }.getOrNull() ?: return null

        val command = cleanLine(obj.optString("command", ""))
        if (command.isBlank()) {
            // 模型判断这不是控制台指令请求 → 交回普通聊天（不浪费这条回复）。
            return null
        }
        val targetName = cleanLine(obj.optString("target", ""))
        val note = cleanLine(obj.optString("note", "")).ifBlank { "在选定服务器控制台执行：$command" }
        val warn = cleanLine(obj.optString("warn", ""))

        // 定位实例：模型给的实例名 → 匹配；否则单实例自动选中。
        var target = if (targetName.isNotBlank()) QqPanelTools.resolveInstance(targetName) else null
        if (target == null) {
            val choices = QqPanelTools.instanceChoices()
            if (choices.isEmpty()) return "当前没有可用的服务器实例，无法生成指令。"
            if (choices.size == 1) {
                target = QqPanelTools.resolveInstance(choices[0].second)
            } else {
                // 多实例且模型没指明：暂存已生成的指令，先让用户回复序号选服务器。
                draftChoices[user] = DraftChoice(command, note, warn, admin, choices, System.currentTimeMillis())
                return buildString {
                    append("已理解你的需求：$note\n")
                    append("检测到 ${choices.size} 个服务器，指令要下发到哪一个？回复序号（5 分钟内有效）：\n")
                    choices.forEachIndexed { i, (_, name) -> append("${i + 1}. $name\n") }
                    append("指令：$command\n回复「取消」放弃。")
                }
            }
        }
        if (target == null) return "无法定位目标服务器，请在指令里写明服务器名称。"

        val id = target.optString("id")
        val name = target.optString("name", id)
        commandDrafts[user] = CommandDraft(id, name, command, note, warn, admin, System.currentTimeMillis())
        return buildDraftMessage(name, command, note, warn)
    }

    private fun buildDraftMessage(name: String, command: String, note: String, warn: String): String =
        buildString {
            append("已理解你的需求，生成指令草稿：\n")
            append("目标服务器：$name\n")
            append("指令：$command\n")
            if (note.isNotBlank()) append("作用：$note\n")
            if (warn.isNotBlank()) append("⚠ $warn\n")
            append("\n确认无误请回复「确认执行」，我将下发到控制台；回复「取消」放弃。")
        }

    private fun cleanLine(raw: String) = raw.trim()
        .replace(Regex("[\\r\\n]+"), " ")
        .take(180)

    /** 1.1.4：消费草稿确认。返回 null 表示这条消息不是确认/取消（或没有待确认草稿）。 */
    private suspend fun consumeDraft(user: String, text: String): String? {
        if (user.isBlank()) return null
        val d = commandDrafts[user] ?: return null
        if (System.currentTimeMillis() - d.time > DRAFT_TTL_MS) {
            commandDrafts.remove(user)
            return null
        }
        val t = text.trim()
        if (t.equals("取消", true) || t.equals("放弃", true) || t.equals("不执行", true) ||
            t.equals("cancel", true) || t.equals("no", true) || t.equals("n", true)) {
            commandDrafts.remove(user)
            return "已取消，指令没有下发。"
        }
        val confirm = t.equals("确认执行", true) || t.equals("执行", true) || t.equals("确认", true) ||
            t.equals("发送", true) || t.equals("确定", true) || t.equals("yes", true) || t.equals("y", true)
        if (!confirm) return null
        commandDrafts.remove(user)
        // 二次校验权限：草稿创建后配置可能被改，确认时再判一次。
        val cfg = Store.config
        if (!canOperate(cfg, user, d.admin)) return "权限已变更，指令未下发。请让管理员重新授权。"
        val target = QqPanelTools.resolveInstance(d.instanceName) ?: return "找不到目标服务器「${d.instanceName}」，指令未下发。"
        val result = QqPanelTools.sendConsole(target, d.command)
        return "已下发：$result"
    }

    /** 1.1.4：消费"草稿选服务器"的序号回复；选中后转为待确认草稿。返回 null 表示不在该流程中。 */
    private fun consumeDraftChoice(user: String, text: String): String? {
        if (user.isBlank()) return null
        val c = draftChoices[user] ?: return null
        if (System.currentTimeMillis() - c.time > DRAFT_TTL_MS) {
            draftChoices.remove(user)
            return null
        }
        val t = text.trim()
        if (t.equals("取消", true) || t.equals("cancel", true) || t == "0") {
            draftChoices.remove(user)
            return "已取消，指令没有下发。"
        }
        val idx = t.toIntOrNull()
        val chosen = when {
            idx != null && idx in 1..c.choices.size -> idx - 1
            else -> c.choices.indexOfFirst { it.second.equals(t, true) || it.first.equals(t, true) }
        }
        if (chosen < 0) return null // 不是序号也不是实例名，交回正常流程
        draftChoices.remove(user)
        val (id, name) = c.choices[chosen]
        commandDrafts[user] = CommandDraft(id, name, c.command, c.note, c.warn, c.admin, System.currentTimeMillis())
        return buildDraftMessage(name, c.command, c.note, c.warn)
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
        append("自然语言下指令（管理员/白名单）：直接说「把 Steve 设为创造模式」或 /do <描述>，机器人会按服务器版本生成指令草稿 → 回复「确认执行」才下发 → 「取消」放弃。\n")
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

    /**
     * 1.1.4：轻量预筛——判断自然语言是否像"让我对服务器下达一条指令"的请求。
     * 命中操作动词（设置/给予/踢/封/传送/清理/生成/给予权限等）才交给模型翻译，
     * 避免普通聊天/知识问答每次都多调一次模型。
     */
    private fun looksLikeCommandIntent(text: String): Boolean {
        val t = text.trim()
        if (t.startsWith("/do ", true) || t.equals("/do", true) ||
            t.startsWith("/指令 ", true) || t.equals("/指令", true)) return true
        if (t.length > 60) return false
        val verbs = listOf(
            "设为", "设置成", "设置", "给予", "给", "发给他", "发个", "踢出", "踢掉", "踢",
            "封禁", "封", "解封", "允许", "加入白名单", "移出白名单", "传送", "传到", "传送到",
            "清空", "清除", "重启", "启动", "停止", "关闭", "打开", "生成", "创建", "放置",
            "杀死", "击杀", "治疗", "复活", "天气预报", "设为白天", "设为黑夜", "改时间",
            "设为创造", "设为生存", "给权限", "取消权限", "设为管理员", "撤销", "赋予",
            "执行指令", "执行命令", "控制台", "输入指令", "下指令", "让他", "帮我把", "把",
            "tp ", "give ", "kick ", "ban ", "op ", "gamemode ", "kill ", "say ", "time set"
        )
        return verbs.any { t.contains(it, true) }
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
        // 1.1.5：断网时发消息必然 IO 异常。这里兜底返回 false，绝不让它冒泡杀进程。
        try {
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
        } catch (e: Exception) {
            log("群回复失败（网络）：${e.message}")
            false
        }
    }

    private suspend fun sendPrivate(userOpenid: String, msgId: String, content: String): Boolean = withContext(Dispatchers.IO) {
        try {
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
        }catch (e: Exception) {
            log("私聊回复失败（网络）：${e.message}")
            false
        }
    }
}
