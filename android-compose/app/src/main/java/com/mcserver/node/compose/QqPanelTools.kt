package com.mcserver.node.compose

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap

/**
 * QQ 机器人可用的「本机面板工具」。
 *
 * 大模型本身没有联网 / curl 能力，也不该拿到 API Key。这里的做法是：
 * 用户在 QQ 里发指令，由 App 直接调用**手机内运行的节点**，
 * 复用 App 本机已有的 UI 免鉴权标识；密钥不进聊天、不进模型上下文。
 *
 * 1.1.1 起在只读白名单之外增加面板管理：启停 / 重启、在线人数、备份、
 * 控制台指令，以及每条独立的玩家管理指令（踢出、封禁、OP、白名单等）。
 * 所有变更类指令都要求管理员身份；指令目标固定为白名单映射，不允许机器人
 * 拼出任意 HTTP 路径或任意 shell 命令。
 */
object QqPanelTools {
    private val SAFE_GET_PATHS = setOf(
        "/api/status",
        "/api/metrics",
        "/api/tunnel/status",
        "/api/setup/network-status"
    )

    /**
     * 1.1.2：聊天里的「选服务器」会话。
     * 用户发 /start（不带实例名）且有多个实例时，先回一张带序号的菜单，
     * 用户再回「1 / 2 / 实例名」即执行对应操作。按 user OpenID 隔离，5 分钟超时。
     */
    private data class Pending(
        val command: String,     // 指令，如 /start
        val prefix: String,      // 实例名之前的参数（玩家指令的玩家名）
        val suffix: String,      // 实例名之后的参数（如 /cmd 的控制台行）
        val admin: Boolean,      // 发起时的管理员身份，避免后续被普通成员接续
        val ids: List<String>,   // 菜单里的实例 id
        val names: List<String>, // 菜单里的实例名
        val time: Long
    )

    private val pending = ConcurrentHashMap<String, Pending>()
    private const val PENDING_TTL_MS = 5 * 60 * 1000L
    private val PLAYER_COMMANDS = setOf(
        "/kick", "/ban", "/unban", "/op", "/deop", "/gamemode", "/tp"
    )

    /** 用户回复是否为进行中的选择：是则消费掉并返回结果，否则返回 null 继续走正常指令/大模型。 */
    suspend fun consumeSelection(user: String, text: String): String? {
        if (user.isBlank()) return null
        val p = pending[user] ?: return null
        if (System.currentTimeMillis() - p.time > PENDING_TTL_MS) {
            pending.remove(user)
            return null
        }
        val t = text.trim()
        if (t.equals("取消", true) || t.equals("cancel", true) || t == "0") {
            pending.remove(user)
            return "已取消选择。"
        }
        val idx = t.toIntOrNull()
        val chosen = when {
            idx != null && idx in 1..p.ids.size -> idx - 1
            else -> p.names.indexOfFirst { it.equals(t, true) }
                .let { if (it >= 0) it else p.ids.indexOfFirst { it.equals(t, true) } }
        }
        if (chosen < 0) return null // 不是序号也不是实例名，交回给正常指令流程
        pending.remove(user)
        // 拼出带实例名的完整指令，复用原有解析与权限校验
        val parts = listOf(p.command, p.prefix, p.names[chosen], p.suffix)
            .filter { it.isNotBlank() }
        return command(parts.joinToString(" "), p.admin)
    }

    // ===== 1.1.4：自然语言指令草稿流程的公开辅助 =====

    /** 从描述文本里解析目标实例；单实例自动选中，多实例未匹配返回 null。 */
    suspend fun resolveInstance(text: String): JSONObject? = pick(text).first

    /** 实例选择列表（id 到显示名），供草稿流程先选服。 */
    suspend fun instanceChoices(): List<Pair<String, String>> {
        val arr = instances()
        val out = mutableListOf<Pair<String, String>>()
        for (i in 0 until kotlin.math.min(arr.length(), 10)) {
            val item = arr.optJSONObject(i) ?: continue
            out += (item.optString("id") to item.optString("name", item.optString("id", "未命名")))
        }
        return out
    }

    /** 下发一条控制台指令到指定实例（草稿确认后调用）。 */
    suspend fun sendConsole(target: JSONObject, line: String): String = console(target, line)

    /** 实例版本/引擎信息，用于让大模型按版本生成贴合的指令。 */
    fun describeInstance(target: JSONObject): String {
        val name = target.optString("name", target.optString("id", "未命名"))
        val game = target.optString("game_version", target.optString("version", "未知"))
        val engine = target.optString("engine", "")
        val core = target.optString("core", "")
        val java = target.optInt("java_version", 0)
        return buildString {
            append("服务器「$name」")
            append("；游戏版本 $game")
            if (engine.isNotBlank()) append("；引擎 $engine")
            if (core.isNotBlank()) append("；核心 $core")
            if (java > 0) append("；Java $java")
        }
    }

    /** 所有实例的版本描述（每行一个），供指令生成提示词注入。 */
    suspend fun allInstanceInfo(): String {
        val arr = instances()
        if (arr.length() == 0) return "（当前没有服务器实例）"
        val sb = StringBuilder()
        for (i in 0 until kotlin.math.min(arr.length(), 10)) {
            val item = arr.optJSONObject(i) ?: continue
            sb.append(if (i == 0) "" else "\n").append("- ").append(describeInstance(item))
        }
        return sb.toString()
    }

    suspend fun status(): String = withContext(Dispatchers.IO) {
        try {
            formatStatus(NodeApi.get("/api/status"))
        } catch (e: Exception) {
            "查询面板状态失败：${e.message}（请确认 App 内节点已启动、地址设置正确）"
        }
    }

    suspend fun servers(): String = withContext(Dispatchers.IO) {
        try {
            formatServers(NodeApi.get("/api/status"))
        } catch (e: Exception) {
            "查询服务器列表失败：${e.message}"
        }
    }

    suspend fun get(rawPath: String): String = withContext(Dispatchers.IO) {
        val path = rawPath.trim()
        if (path !in SAFE_GET_PATHS) {
            return@withContext "该接口不允许机器人查询。可用：${SAFE_GET_PATHS.joinToString(" ")}"
        }
        try {
            NodeApi.call("GET", path).take(1500)
        } catch (e: Exception) {
            "查询失败：${e.message}"
        }
    }

    /** 管理指令总入口。返回 null 表示不是本模块处理的指令，交给大模型。 */
    suspend fun command(text: String, admin: Boolean, user: String = ""): String? = withContext(Dispatchers.IO) {
        val trimmed = text.trim()
        if (!trimmed.startsWith("/")) return@withContext null
        val parts = trimmed.split(Regex("\\s+"), limit = 3)
        val cmd = parts[0].lowercase(Locale.ROOT)
        val rest = listOf(parts.getOrNull(1), parts.getOrNull(2))
            .filter { !it.isNullOrBlank() }.joinToString(" ") { it!!.trim() }

        when (cmd) {
            "/start", "/stop", "/restart" -> {
                val denied = deny(admin)
                if (denied != null) return@withContext denied
                val (target, _) = pick(rest)
                if (target == null) return@withContext chooseServer(user, cmd, "", "", admin)
                val action = cmd.removePrefix("/")
                try {
                    NodeApi.post("${base(target)}/$action")
                    "${target.optString("name", target.optString("id"))}：${actionText(action)}指令已下发"
                } catch (e: Exception) {
                    "${actionText(action)}失败：${safeError(e)}"
                }
            }

            "/online", "/players" -> {
                val (target, _) = pick(rest)
                if (target == null) return@withContext chooseServer(user, cmd, "", "", admin)
                try {
                    val data = NodeApi.get("${base(target)}/players")
                    val names = data.optJSONArray("online")
                    val online = names?.let { (0 until it.length()).map { i -> it.optString(i) } }.orEmpty()
                    val max = data.optInt("max_players", 0)
                    "「${target.optString("name", target.optString("id"))}」在线 ${online.size}${if (max > 0) " / $max" else ""}" +
                        (if (online.isNotEmpty()) "：${online.joinToString("、")}" else "（暂无玩家在线）")
                } catch (e: Exception) {
                    "查询在线人数失败：${safeError(e)}"
                }
            }

            // 1.1.3：备份「列表」与「进度」拆成两条独立指令，输出互不混杂。
            "/backups", "/backuplist" -> {
                val (target, _) = pick(rest)
                if (target == null) return@withContext chooseServer(user, cmd, "", "", admin)
                try {
                    val data = NodeApi.get("${base(target)}/backups")
                    val list = data.optJSONArray("backups")
                    val name = target.optString("name", target.optString("id"))
                    if (list == null || list.length() == 0) {
                        "「$name」暂无备份。可用 /backup [备注] 立即创建一个。"
                    } else {
                        val sb = StringBuilder("「$name」备份列表（共 ${list.length()} 个）：")
                        for (i in 0 until kotlin.math.min(list.length(), 10)) {
                            val item = list.optJSONObject(i) ?: continue
                            sb.append("\n${i + 1}. ${item.optString("name", item.optString("id", "未命名"))}")
                            val created = item.optLong("created_at", 0)
                            if (created > 0) {
                                val ts = java.text.SimpleDateFormat("MM-dd HH:mm", Locale.getDefault())
                                    .format(java.util.Date(created * 1000))
                                sb.append(" · $ts")
                            }
                            val size = item.optLong("size", 0)
                            if (size > 0) sb.append(" · ${humanSize(size)}")
                        }
                        sb.toString()
                    }
                } catch (e: Exception) {
                    "查询备份列表失败：${safeError(e)}"
                }
            }

            "/backupstatus", "/backupprogress" -> {
                val (target, _) = pick(rest)
                if (target == null) return@withContext chooseServer(user, cmd, "", "", admin)
                try {
                    // 1.1.3：进度接口是 /backups/status；字段为 state / progress / step，
                    // 旧版误读 status / percent 导致进度永远显示“进行中 0%”。
                    val data = NodeApi.get("${base(target)}/backups/status")
                    val job = data.optJSONObject("job")
                    val name = target.optString("name", target.optString("id"))
                    if (job == null) {
                        "「$name」当前没有进行中的备份任务。查备份列表用 /backups。"
                    } else {
                        val state = backupStateText(job.optString("state", "running"))
                        val progress = job.optInt("progress", 0)
                        val step = job.optString("step", "")
                        val sb = StringBuilder("「$name」备份进度：$state $progress%")
                        if (step.isNotBlank()) sb.append(" · $step")
                        val err = job.optString("error", "")
                        if (err.isNotBlank()) sb.append("\n错误：${clean(err, 160)}")
                        val result = job.optString("result", "")
                        if (result.isNotBlank()) sb.append("\n结果：${clean(result, 160)}")
                        sb.toString()
                    }
                } catch (e: Exception) {
                    "查询备份进度失败：${safeError(e)}"
                }
            }

            "/backup" -> {
                val denied = deny(admin)
                if (denied != null) return@withContext denied
                val (target, args) = pick(rest)
                if (target == null) return@withContext chooseServer(user, cmd, "", args, admin)
                try {
                    val note = clean(args, 60)
                    val body = JSONObject()
                        .put("mode", "full")
                        .put("name", "qq-" + System.currentTimeMillis() / 1000)
                        .put("note", note)
                        .put("keep_running", true)
                    val result = NodeApi.post("${base(target)}/backups", body)
                    "已提交「${target.optString("name", target.optString("id"))}」全量备份任务${if (note.isNotBlank()) "（备注：$note）" else ""}。" +
                        (result.optString("message", "").takeIf { it.isNotBlank() }?.let { " $it" } ?: "")
                } catch (e: Exception) {
                    "创建备份失败：${safeError(e)}"
                }
            }

            "/cmd", "/console" -> {
                val denied = deny(admin)
                if (denied != null) return@withContext denied
                val (target, line) = pick(rest)
                if (target == null) return@withContext chooseServer(user, cmd, "", line, admin)
                if (line.isBlank()) return@withContext "用法：/cmd <实例名> <控制台指令>"
                console(target, line)
            }

            "/log", "/logs" -> {
                val (target, _) = pick(rest)
                if (target == null) return@withContext chooseServer(user, cmd, "", "", admin)
                try {
                    val data = NodeApi.get("${base(target)}/logs?limit=12")
                    val text = data.optString("text", "").trim()
                    "「${target.optString("name", target.optString("id"))}」最近日志：\n" +
                        (if (text.isBlank()) "（暂无日志）" else text.takeLast(900))
                } catch (e: Exception) {
                    "读取日志失败：${safeError(e)}"
                }
            }

            "/save", "/tps", "/list" -> {
                val denied = deny(admin)
                if (denied != null) return@withContext denied
                val (target, _) = pick(rest)
                if (target == null) return@withContext chooseServer(user, cmd, "", "", admin)
                val line = when (cmd) {
                    "/save" -> "save-all"
                    "/tps" -> "tps"
                    else -> "list"
                }
                console(target, line)
            }

            "/kick", "/ban", "/unban", "/op", "/deop" -> {
                val denied = deny(admin)
                if (denied != null) return@withContext denied
                val (target, player, args) = forPlayer(rest)
                if (target == null) return@withContext chooseServer(user, cmd, player, args, admin)
                val line = when (cmd) {
                    "/kick" -> "kick $player${if (args.isBlank()) "" else " $args"}"
                    "/ban" -> "ban $player${if (args.isBlank()) "" else " $args"}"
                    "/unban" -> "pardon $player"
                    "/op" -> "op $player"
                    else -> "deop $player"
                }
                console(target, line)
            }

            "/gamemode" -> {
                val denied = deny(admin)
                if (denied != null) return@withContext denied
                val (target, player, args) = forPlayer(rest)
                if (target == null) return@withContext chooseServer(user, cmd, player, args, admin)
                val mode = args.substringBefore(' ').trim().lowercase(Locale.ROOT)
                val mapped = when (mode) {
                    "0", "survival" -> "survival"
                    "1", "creative" -> "creative"
                    "2", "adventure" -> "adventure"
                    "3", "spectator" -> "spectator"
                    else -> ""
                }
                if (mapped.isEmpty()) return@withContext "用法：/gamemode <玩家> <survival|creative|adventure|spectator>"
                console(target, "gamemode $mapped $player")
            }

            "/tp" -> {
                val denied = deny(admin)
                if (denied != null) return@withContext denied
                val (target, player, args) = forPlayer(rest)
                if (target == null) return@withContext chooseServer(user, cmd, player, args, admin)
                if (args.isBlank()) return@withContext "用法：/tp <玩家> <目标玩家 或 x y z>"
                console(target, "tp $player $args")
            }

            "/whitelist" -> {
                val denied = deny(admin)
                if (denied != null) return@withContext denied
                val action = parts.getOrNull(1)?.trim().orEmpty().lowercase(Locale.ROOT)
                val tail = parts.getOrNull(2)?.trim().orEmpty()
                if (action !in setOf("add", "remove", "list", "on", "off")) {
                    return@withContext "用法：/whitelist <add|remove|list|on|off> [玩家] [实例]"
                }
                val (target, player) = if (action == "list" || action == "on" || action == "off") {
                    val (t, _) = pick(tail); t to ""
                } else {
                    val name = tail.substringBefore(' ').trim()
                    if (name.isBlank()) return@withContext "用法：/whitelist $action <玩家>"
                    val (t, _) = pick(tail.removePrefix(name).trim())
                    t to name
                }
                if (target == null) return@withContext chooseServer(user, "$cmd $action", player, "", admin)
                val line = when (action) {
                    "add" -> "whitelist add $player"
                    "remove" -> "whitelist remove $player"
                    else -> "whitelist $action"
                }
                console(target, line)
            }

            else -> null
        }
    }

    /** 解析「实例名/ID + 剩余参数」；没写实例且只有一个实例时自动选中它。 */
    private suspend fun pick(argLine: String): Pair<JSONObject?, String> {
        val args = argLine.trim()
        val arr = instances()
        if (arr.length() == 0) return null to args
        val first = args.substringBefore(' ').trim()
        if (first.isNotBlank()) {
            for (i in 0 until arr.length()) {
                val item = arr.optJSONObject(i) ?: continue
                val id = item.optString("id", "")
                val name = item.optString("name", "")
                if (id.equals(first, true) || name.equals(first, true) || name.contains(first, true)) {
                    return item to args.removePrefix(first).trim()
                }
            }
        }
        if (arr.length() == 1) return arr.optJSONObject(0) to args
        return null to args
    }

    /** 玩家指令：第一个 token 是玩家名，后面可跟实例名与参数。 */
    private suspend fun forPlayer(argLine: String): Triple<JSONObject?, String, String> {
        val player = argLine.substringBefore(' ').trim()
        val tail = argLine.removePrefix(player).trim()
        val (target, args) = pick(tail)
        return Triple(target, player, args)
    }

    private suspend fun instances(): JSONArray = try {
        NodeApi.get("/api/status").optJSONArray("instances") ?: JSONArray()
    } catch (_: Exception) {
        JSONArray()
    }

    private suspend fun console(target: JSONObject, rawLine: String): String {
        val line = clean(rawLine, 200)
        if (line.isBlank()) return "指令为空"
        return try {
            val result = NodeApi.post(
                "${base(target)}/console",
                JSONObject().put("line", line)
            )
            "已向「${target.optString("name", target.optString("id"))}」控制台发送：$line" +
                (result.optString("message", "").takeIf { it.isNotBlank() }?.let { " · $it" } ?: "")
        } catch (e: Exception) {
            "指令下发失败：${safeError(e)}"
        }
    }

    private fun base(target: JSONObject) =
        "/api/instances/${NodeApi.encode(target.optString("id"))}"

    private fun deny(admin: Boolean) = if (admin) null
    else "该操作会改变服务器状态，仅群主 / 群管理员，或配置的管理员可在私聊执行。"

    private fun actionText(action: String) = when (action) {
        "start" -> "启动"
        "stop" -> "停止"
        else -> "重启"
    }

    /**
     * 1.1.2：多实例时回一张带序号的菜单，并登记会话；用户回复序号/名称即执行。
     * 只有一个实例时 [pick] 已自动选中，不会走到这里；零实例时给出明确提示。
     */
    private suspend fun chooseServer(
        user: String, cmd: String, prefix: String, suffix: String, admin: Boolean
    ): String {
        val arr = instances()
        if (arr.length() == 0) {
            return "当前没有可用的服务器实例，请先在面板创建一个服务器。"
        }
        val ids = mutableListOf<String>()
        val names = mutableListOf<String>()
        val sb = StringBuilder("检测到 ${arr.length()} 个服务器，请回复序号选择（5 分钟内有效）：")
        for (i in 0 until minOf(arr.length(), 10)) {
            val item = arr.optJSONObject(i) ?: continue
            val id = item.optString("id")
            val name = item.optString("name", id)
            ids += id
            names += name
            sb.append("\n${ids.size}. $name")
        }
        sb.append("\n回复「取消」放弃，也可以直接回复服务器名称。")
        if (user.isNotBlank() && ids.isNotEmpty()) {
            pending[user] = Pending(cmd, prefix, suffix, admin, ids, names, System.currentTimeMillis())
        }
        return sb.toString()
    }

    /** 玩家名 / 备注 / 控制台行统一清洗，避免换行注入与其他字段串改。 */
    private fun clean(raw: String, max: Int) = raw.trim()
        .replace(Regex("[\\r\\n]+"), " ")
        .take(max)

    private fun safeError(e: Exception) = clean(e.message ?: e.toString(), 160)

    /** 1.1.3：字节数转可读大小。 */
    private fun humanSize(bytes: Long): String = when {
        bytes >= 1024L * 1024 * 1024 -> String.format(Locale.getDefault(), "%.2f GB", bytes / (1024.0 * 1024 * 1024))
        bytes >= 1024L * 1024 -> String.format(Locale.getDefault(), "%.1f MB", bytes / (1024.0 * 1024))
        bytes >= 1024L -> String.format(Locale.getDefault(), "%.1f KB", bytes / 1024.0)
        else -> "$bytes B"
    }

    /** 1.1.3：备份任务 state → 中文。 */
    private fun backupStateText(state: String) = when (state.lowercase(Locale.ROOT)) {
        "success", "done", "finished" -> "已完成"
        "failed", "error" -> "失败"
        "cancelled", "canceled" -> "已取消"
        "queued", "pending" -> "排队中"
        else -> "进行中"
    }

    private fun phaseText(phase: String) = when (phase) {
        "running" -> "运行中"
        "stopped" -> "已停止"
        "starting" -> "启动中"
        "missing" -> "实例不存在"
        else -> phase
    }

    private fun formatStatus(root: JSONObject): String {
        val version = root.optString("version", "未知")
        val engine = root.optString("engine", "未知")
        val total = root.optInt("total", 0)
        val running = root.optInt("running", 0)
        val sb = StringBuilder()
        sb.append("MC Node 面板状态\n")
        sb.append("版本 $version · 引擎 $engine\n")
        sb.append("服务器 $total 个（运行中 $running）")
        val arr = root.optJSONArray("instances")
        if (arr != null && arr.length() > 0) {
            sb.append("\n实例：")
            for (i in 0 until kotlin.math.min(arr.length(), 10)) {
                val item = arr.optJSONObject(i) ?: continue
                val name = item.optString("name", item.optString("id", "未命名"))
                sb.append("\n· $name：${phaseText(item.optString("phase", "未知"))}")
                val players = item.optInt("players", item.optInt("online", -1))
                if (players >= 0) sb.append("，在线 $players 人")
            }
        }
        return sb.toString()
    }

    private fun formatServers(root: JSONObject): String {
        val arr = root.optJSONArray("instances")
        if (arr == null || arr.length() == 0) return "当前没有服务器实例。"
        val sb = StringBuilder("服务器列表：")
        for (i in 0 until kotlin.math.min(arr.length(), 15)) {
            val item = arr.optJSONObject(i) ?: continue
            val name = item.optString("name", item.optString("id", "未命名"))
            val port = item.optInt("game_port", 0)
            val version = item.optString("game_version", "")
            sb.append("\n· $name — ${phaseText(item.optString("phase", "未知"))}")
            if (port > 0) sb.append(" · 游戏端口 $port")
            if (version.isNotBlank()) sb.append(" · $version")
        }
        return sb.toString()
    }
}
