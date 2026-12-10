package com.mcserver.node.compose

import android.content.Context
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlin.coroutines.coroutineContext
import org.json.JSONArray
import org.json.JSONObject

/**
 * 1.0.7：QQ 机器人「面板桥接」——浏览器面板下发命令，App 内机器人引擎轮询执行。
 *
 * 引擎在 App 进程、面板在节点进程，两边用节点 API 的两个小 JSON 文件中转。
 * 因此局域网 / 公网隧道里的任意浏览器都能直接操作机器人。
 * 密钥不会写回面板状态（只回传是否已配置），命令也只允许白名单动作。
 */
object QqBotBridge {
    /** 1.1.5：兜住所有子协程异常，断网时的 IO 异常不得冒泡杀进程。 */
    private val errorHandler = CoroutineExceptionHandler { _, throwable ->
        runCatching { QqOfficialEngine.log("桥接后台异常已拦截：${throwable.message}") }
    }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO + errorHandler)
    @Volatile
    private var started = false
    private var lastSeq = 0L
    @Volatile
    private var queryResult = ""
    @Volatile
    private var llmTestResult = ""

    // 1.0.9：面板扫码创建机器人。二维码与轮询结果通过状态回传给浏览器。
    @Volatile
    private var bindTask: QqBind.Task? = null
    @Volatile
    private var bindQr = ""
    @Volatile
    private var bindStatus = "未创建"
    @Volatile
    private var bindResult = ""
    private var bindJob: Job? = null

    fun start(context: Context) {
        if (started) return
        started = true
        val app = context.applicationContext
        scope.launch {
            lastSeq = runCatching {
                NodeApi.get("/api/qqbot/command").optLong("seq", 0)
            }.getOrDefault(0)
            while (started) {
                try {
                    val command = NodeApi.get("/api/qqbot/command")
                    val seq = command.optLong("seq", 0)
                    val action = command.optString("action", "")
                    if (seq > lastSeq && action.isNotBlank()) {
                        lastSeq = seq
                        execute(app, action, command.optJSONObject("payload") ?: JSONObject())
                        runCatching {
                            NodeApi.post("/api/qqbot/command/ack", JSONObject().put("seq", seq))
                        }
                    }
                    publishStatus()
                } catch (_: Exception) {
                    // 节点还没起来 / 网络抖动：下一轮重试，不影响机器人本身。
                }
                delay(1500)
            }
        }
    }

    private suspend fun execute(context: Context, action: String, payload: JSONObject) {
        when (action) {
            "start" -> {
                val cfg = QqOfficialEngine.Store.config
                if (cfg.appId.isBlank() || cfg.appSecret.isBlank()) {
                    QqOfficialEngine.log("面板启动失败：未配置 AppID / AppSecret")
                } else {
                    QqOfficialEngine.Store.save(context, cfg)
                    QqOfficialEngine.start(context)
                }
            }
            "stop" -> QqOfficialEngine.stop()
            "clear_logs" -> QqOfficialEngine.clearLogs()
            "save_credentials" -> {
                // 1.0.10：凭证与大模型分开保存，锁定只限制凭证。
                if (QqOfficialEngine.Store.config.locked) {
                    QqOfficialEngine.log("凭证已锁定，请先解锁再修改")
                    return@execute
                }
                val next = mergeCredentials(payload, QqOfficialEngine.Store.config)
                QqOfficialEngine.Store.save(context, next)
                QqOfficialEngine.log("面板已保存机器人凭证")
                if (payload.optBoolean("restart", false)) {
                    QqOfficialEngine.restartIfRunning(context)
                }
            }
            "save_llm" -> {
                val next = mergeLlm(payload, QqOfficialEngine.Store.config)
                QqOfficialEngine.Store.save(context, next)
                QqOfficialEngine.log("面板已保存大模型配置")
            }
            "save_config" -> {
                // 兼容旧面板；新面板已拆成 save_credentials / save_llm。
                if (QqOfficialEngine.Store.config.locked) {
                    QqOfficialEngine.log("凭证已锁定，请先解锁再修改")
                    return@execute
                }
                val next = mergeConfig(payload, QqOfficialEngine.Store.config)
                QqOfficialEngine.Store.save(context, next)
                QqOfficialEngine.log("面板已保存配置")
                if (payload.optBoolean("restart", false)) {
                    QqOfficialEngine.restartIfRunning(context)
                }
            }
            "test_llm" -> {
                // 用面板当前填的内容（含尚未保存的密钥）测试，不改动已保存配置。
                llmTestResult = "测试中…"
                llmTestResult = QqOfficialEngine.testConnection(
                    mergeLlm(payload, QqOfficialEngine.Store.config)
                )
            }
            "bind_create" -> {
                bindJob?.cancel()
                bindQr = ""; bindResult = ""
                bindStatus = "正在创建绑定任务…"
                try {
                    val task = QqBind.createTask()
                    bindTask = task
                    bindQr = QrCode.dataUrl(task.qrUrl, 7)
                    bindStatus = "等待手机 QQ 扫码确认…"
                    val app = context.applicationContext
                    bindJob = scope.launch { pollBind(app) }
                } catch (e: Exception) {
                    bindStatus = "获取二维码失败：${e.message}"
                    bindTask = null
                }
            }
            "bind_cancel" -> {
                bindJob?.cancel(); bindJob = null
                bindTask = null; bindQr = ""; bindStatus = "已取消"
            }
            "unlock_bot" -> {
                val cfg = QqOfficialEngine.Store.config
                QqOfficialEngine.Store.save(context, cfg.copy(locked = false))
                QqOfficialEngine.log("面板已解锁机器人配置")
            }
            "save_acl" -> {
                // 1.1.2：访问控制独立于凭证锁定——扫码后可继续配置管理员/黑白名单。
                val next = mergeAcl(payload, QqOfficialEngine.Store.config)
                QqOfficialEngine.Store.save(context, next)
                QqOfficialEngine.log("面板已保存访问控制")
            }
            "add_admin" -> {
                // 1.1.2：面板「选择用户」把会话 ID 加入管理员。
                val openId = payload.optString("openId", "").trim()
                if (QqOfficialEngine.addAdminOpenId(context, openId)) {
                    QqOfficialEngine.log("面板已添加管理员 ${openId.take(8)}…")
                } else {
                    QqOfficialEngine.log("添加管理员失败：ID 为空或已存在")
                }
            }
            "query" -> {
                val command = payload.optString("command", "").trim()
                // 浏览器面板本身就是本机管理入口，因此面板下发的指令按管理员执行。
                queryResult = QqPanelTools.command(command, true)
                    ?: when {
                        command == "/status" -> QqPanelTools.status()
                        command == "/servers" -> QqPanelTools.servers()
                        command.startsWith("/api ") -> QqPanelTools.get(command.removePrefix("/api ").trim())
                        command == "/help" -> "见 QQ 机器人 /help；面板可直接使用 /start /stop /restart /cmd 等指令。"
                        else -> "未知指令。点「指令帮助」查看可用列表。"
                    }
            }
        }
    }

    /** 扫码期间每 2 秒轮询官方接口；成功后自动保存凭证并锁定配置。 */
    private suspend fun pollBind(context: Context) {
        while (coroutineContext.isActive && bindTask != null) {
            delay(2000)
            val task = bindTask ?: break
            val poll = QqBind.poll(task.taskId, task.bindKey)
            when (poll.status) {
                QqBind.Status.COMPLETED -> {
                    val result = poll.result
                    if (result != null) {
                        val cfg = QqOfficialEngine.Store.config.copy(
                            appId = result.appId,
                            appSecret = result.appSecret,
                            locked = true
                        )
                        QqOfficialEngine.Store.save(context, cfg)
                        bindResult = "✓ 绑定成功：AppID / AppSecret 已自动保存并锁定；若机器人正在运行会自动重连。解锁后可修改。"
                        bindStatus = "已完成"
                        QqOfficialEngine.log("面板扫码绑定成功，凭证已锁定")
                    } else {
                        bindStatus = "绑定成功但凭证为空，请重新获取二维码"
                    }
                    bindTask = null; bindQr = ""
                    break
                }
                QqBind.Status.EXPIRED -> {
                    bindStatus = "二维码已过期，请重新获取"
                    bindTask = null; bindQr = ""
                    break
                }
                QqBind.Status.ERROR -> bindStatus = "轮询失败（自动重试）：${poll.message}"
                QqBind.Status.PENDING -> bindStatus = "等待手机 QQ 扫码确认…"
            }
        }
    }

    /** 1.0.10：只覆盖机器人凭证与启动规则，不碰大模型配置。 */
    private fun mergeCredentials(p: JSONObject, old: QqOfficialEngine.Config): QqOfficialEngine.Config {
        fun pick(key: String, fallback: String) =
            if (p.has(key)) p.optString(key, fallback) else fallback
        return old.copy(
            appId = pick("appId", old.appId),
            appSecret = pick("appSecret", old.appSecret),
            autoStart = if (p.has("autoStart")) p.optBoolean("autoStart", old.autoStart) else old.autoStart,
            groupAtOnly = if (p.has("groupAtOnly")) p.optBoolean("groupAtOnly", old.groupAtOnly) else old.groupAtOnly,
            enablePrivate = if (p.has("enablePrivate")) p.optBoolean("enablePrivate", old.enablePrivate) else old.enablePrivate,
            adminOpenIds = pick("adminOpenIds", old.adminOpenIds)
        )
    }

    /** 1.0.10：只覆盖大模型配置，不碰凭证；锁定态也能保存。 */
    private fun mergeLlm(p: JSONObject, old: QqOfficialEngine.Config): QqOfficialEngine.Config {
        fun pick(key: String, fallback: String) =
            if (p.has(key)) p.optString(key, fallback) else fallback
        return old.copy(
            provider = pick("provider", old.provider),
            apiBase = pick("apiBase", old.apiBase),
            apiKey = pick("apiKey", old.apiKey),
            model = pick("model", old.model),
            systemPrompt = pick("systemPrompt", old.systemPrompt).ifBlank { QqOfficialEngine.DEFAULT_PROMPT },
            memoryRounds = if (p.has("memoryRounds")) p.optInt("memoryRounds", old.memoryRounds) else old.memoryRounds
        )
    }

    /** 1.1.2：访问控制独立保存，不受凭证锁定影响。 */
    private fun mergeAcl(p: JSONObject, old: QqOfficialEngine.Config): QqOfficialEngine.Config {
        fun pick(key: String, fallback: String) =
            if (p.has(key)) p.optString(key, fallback) else fallback
        fun bool(key: String, fallback: Boolean) =
            if (p.has(key)) p.optBoolean(key, fallback) else fallback
        return old.copy(
            adminOpenIds = pick("adminOpenIds", old.adminOpenIds),
            blacklistIds = pick("blacklistIds", old.blacklistIds),
            whitelistIds = pick("whitelistIds", old.whitelistIds),
            whitelistEnabled = bool("whitelistEnabled", old.whitelistEnabled),
            adminsBypassGroupWhitelist = bool("adminsBypassGroupWhitelist", old.adminsBypassGroupWhitelist),
            adminsBypassPrivateWhitelist = bool("adminsBypassPrivateWhitelist", old.adminsBypassPrivateWhitelist)
        )
    }

    /** 只覆盖 payload 里出现过的字段；密钥留空即保持原值。 */
    private fun mergeConfig(p: JSONObject, old: QqOfficialEngine.Config): QqOfficialEngine.Config {
        fun pick(key: String, fallback: String) =
            if (p.has(key)) p.optString(key, fallback) else fallback
        return old.copy(
            appId = pick("appId", old.appId),
            appSecret = pick("appSecret", old.appSecret),
            provider = pick("provider", old.provider),
            apiBase = pick("apiBase", old.apiBase),
            apiKey = pick("apiKey", old.apiKey),
            model = pick("model", old.model),
            systemPrompt = pick("systemPrompt", old.systemPrompt).ifBlank { QqOfficialEngine.DEFAULT_PROMPT },
            memoryRounds = if (p.has("memoryRounds")) p.optInt("memoryRounds", old.memoryRounds) else old.memoryRounds,
            groupAtOnly = if (p.has("groupAtOnly")) p.optBoolean("groupAtOnly", old.groupAtOnly) else old.groupAtOnly,
            enablePrivate = if (p.has("enablePrivate")) p.optBoolean("enablePrivate", old.enablePrivate) else old.enablePrivate,
            autoStart = if (p.has("autoStart")) p.optBoolean("autoStart", old.autoStart) else old.autoStart,
            adminOpenIds = pick("adminOpenIds", old.adminOpenIds),
            blacklistIds = pick("blacklistIds", old.blacklistIds),
            whitelistIds = pick("whitelistIds", old.whitelistIds),
            whitelistEnabled = if (p.has("whitelistEnabled")) p.optBoolean("whitelistEnabled", old.whitelistEnabled) else old.whitelistEnabled,
            adminsBypassGroupWhitelist = if (p.has("adminsBypassGroupWhitelist")) p.optBoolean("adminsBypassGroupWhitelist", old.adminsBypassGroupWhitelist) else old.adminsBypassGroupWhitelist,
            adminsBypassPrivateWhitelist = if (p.has("adminsBypassPrivateWhitelist")) p.optBoolean("adminsBypassPrivateWhitelist", old.adminsBypassPrivateWhitelist) else old.adminsBypassPrivateWhitelist
        )
    }

    private suspend fun publishStatus() {
        val cfg = QqOfficialEngine.Store.config
        val safeConfig = JSONObject()
            .put("appId", cfg.appId)
            .put("hasAppSecret", cfg.appSecret.isNotBlank())
            .put("provider", cfg.provider)
            .put("apiBase", cfg.apiBase)
            .put("hasApiKey", cfg.apiKey.isNotBlank())
            .put("model", cfg.model)
            .put("systemPrompt", cfg.systemPrompt)
            .put("memoryRounds", cfg.memoryRounds)
            .put("groupAtOnly", cfg.groupAtOnly)
            .put("enablePrivate", cfg.enablePrivate)
            .put("autoStart", cfg.autoStart)
            .put("locked", cfg.locked)
            .put("adminOpenIds", cfg.adminOpenIds)
            .put("blacklistIds", cfg.blacklistIds)
            .put("whitelistIds", cfg.whitelistIds)
            .put("whitelistEnabled", cfg.whitelistEnabled)
            .put("adminsBypassGroupWhitelist", cfg.adminsBypassGroupWhitelist)
            .put("adminsBypassPrivateWhitelist", cfg.adminsBypassPrivateWhitelist)
        val logs = JSONArray()
        QqOfficialEngine.logs().takeLast(100).forEach { logs.put(it) }
        val status = JSONObject()
            .put("running", QqOfficialEngine.isRunning())
            .put("state", QqOfficialEngine.state)
            .put("detail", QqOfficialEngine.detail)
            .put("received", QqOfficialEngine.received)
            .put("replied", QqOfficialEngine.replied)
            .put("errors", QqOfficialEngine.errors)
            .put("logs", logs)
            .put("config", safeConfig)
            .put("queryResult", queryResult)
            .put("llmTestResult", llmTestResult)
            .put("bindQr", bindQr)
            .put("bindStatus", bindStatus)
            .put("bindResult", bindResult)
        NodeApi.post("/api/qqbot/status", status)
    }
}
