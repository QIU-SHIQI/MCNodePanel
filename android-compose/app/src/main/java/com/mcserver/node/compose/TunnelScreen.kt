package com.mcserver.node.compose

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

private data class TunnelRow(val id: String, val name: String, val note: String, val enabled: Boolean, val remote: String = "")

/**
 * 隧道「复制地址」：按端口把 frpc 日志里的公网地址匹配到具体隧道，优先域名形式。
 * remote 是樱花 API 返回的纯端口（如 49659），addresses 形如 frp-net.com:49659 / 43.226.61.35:49659。
 * 匹配端口而非前缀（旧逻辑 startsWith(纯端口) 永远失败）。域名优先于纯 IP。
 */
private fun matchTunnelAddress(remote: String, addresses: List<String>): String {
    val port = remote.trim().substringAfterLast(':', "").ifBlank { remote.trim() }
    if (port.isBlank()) return addresses.firstOrNull().orEmpty()
    fun addrPort(addr: String) = addr.substringAfterLast(':', "")
    val matched = addresses.filter { addrPort(it) == port }
    // 域名优先：host 不是纯 IP（含字母或短横线）的排在前面
    fun isIp(host: String) = host.matches(Regex("""\d{1,3}(\.\d{1,3}){3}"""))
    val best = matched.firstOrNull { !isIp(it.substringBeforeLast(':')) }
        ?: matched.firstOrNull()
    return best ?: remote.trim()
}

/**
 * 节点。allowCreate 为 false 的节点不能建隧道（未实名 / 已下线），
 * 列表里只展示能建的，避免用户白点。
 */
private data class NodeRow(
    val id: String,
    val name: String,
    val vip: Int = 0,
    val band: Int = 0,
    val host: String = "",
    val mainland: Boolean = false,
    val inUse: Boolean = false,
    val publicGame: Boolean = false,
    val allowCreate: Boolean = true,
)

/** 0.9.6：节点只分三档——普通灰 / 青铜铜 / 白银银，更高 VIP 统一并入白银。 */
private fun tierGroup(vip: Int): Int = when {
    vip <= 0 -> 0
    vip == 1 -> 1
    else -> 2
}

private fun tierColor(vip: Int): Color = when (tierGroup(vip)) {
    1 -> Color(0xFFC08552)
    2 -> Color(0xFF9FB2C6)
    else -> Color(0xFF8C96A6)
}

private fun tierName(vip: Int): String = when (tierGroup(vip)) {
    1 -> "青铜"
    2 -> "白银"
    else -> "普通"
}

@Composable
fun TunnelScreen(toast: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboardManager.current
    val status = remember { mutableStateOf("读取中…") }
    val address = remember { mutableStateOf("") }
    // 0.9.6：多条隧道同时运行时，逐条展示各自的公网地址。
    val addresses = remember { mutableStateListOf<String>() }
    val token = remember { mutableStateOf("") }
    val tokenHint = remember { mutableStateOf("") }
    // 0.9.4：登录成功后隐藏密钥输入框，点「更换密钥」才重新出现。
    val tokenEditing = remember { mutableStateOf(false) }
    val autostart = remember { mutableStateOf(false) }
    val hasToken = remember { mutableStateOf(false) }
    val ports = remember { mutableStateOf("") }
    val logs = remember { mutableStateOf("") }
    val tunnels = remember { mutableStateListOf<TunnelRow>() }
    val nodes = remember { mutableStateListOf<NodeRow>() }
    val account = remember { mutableStateOf("") }
    val createOpen = remember { mutableStateOf(false) }
    val newName = remember { mutableStateOf("") }
    val newPort = remember { mutableStateOf("25565") }
    val newNode = remember { mutableStateOf("") }
    val newType = remember { mutableStateOf("tcp") }
    val newIp = remember { mutableStateOf("127.0.0.1") }
    val newRemote = remember { mutableStateOf("") }
    // 0.9.6：按樱花官方创建表单补齐字段。
    val newNote = remember { mutableStateOf("") }
    val newPassword = remember { mutableStateOf("") }
    val domainMode = remember { mutableStateOf("auto") } // off / auto / custom
    val customRemote = remember { mutableStateOf("") }
    val pickerOpen = remember { mutableStateOf(false) }
    // 节点选择：当前档位 + 只看使用中
    val selectedTier = remember { mutableStateOf(-1) }
    val onlyUsed = remember { mutableStateOf(false) }

    fun loadStatus() {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) { NodeApi.get("/api/tunnel") }
                val running = data.optBoolean("running", false)
                val connected = data.optBoolean("connected", false)
                val configured = data.optBoolean("configured", false)
                status.value = when {
                    running && connected -> "运行中 · 已连接"
                    running -> "运行中 · 连接中"
                    configured -> "已配置 · 未启动"
                    else -> "未配置"
                }
                address.value = data.optString("address", "")
                addresses.clear()
                val addressRows = data.optJSONArray("addresses")
                if (addressRows != null && addressRows.length() > 0) {
                    for (i in 0 until addressRows.length()) {
                        addresses += addressRows.optString(i)
                    }
                } else if (address.value.isNotBlank()) {
                    addresses += address.value
                }
                autostart.value = data.optBoolean("autostart", false)
                hasToken.value = data.optBoolean("has_token", false)
                tokenHint.value = data.optString("token_hint", "")
                val lines = mutableListOf<String>()
                if (running) lines += "pid ${data.optInt("pid", 0)}"
                data.optJSONObject("last_exit")?.optString("text")?.takeIf { it.isNotBlank() }?.let { lines += "上次：$it" }
                data.optJSONObject("binary")?.let { binary ->
                    if (!binary.optBoolean("found", true)) lines += "⚠ 找不到 frpc 二进制，请重装 App"
                }
                status.value += if (lines.isEmpty()) "" else " · ${lines.joinToString(" · ")}"
                val portRows = data.optJSONArray("ports")
                ports.value = if (portRows == null || portRows.length() == 0) "" else
                    (0 until portRows.length()).joinToString("　") { i ->
                        val row = portRows.optJSONObject(i)
                        "${row?.optString("name").orEmpty()} · ${row?.optInt("port", 0)}"
                    }
            } catch (e: Exception) {
                status.value = "读取失败：${e.message}"
            }
        }
    }

    fun loadRemote() {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) { NodeApi.get("/api/tunnel/remote") }
                val user = data.optJSONObject("user") ?: JSONObject()
                account.value = if (user.length() == 0) {
                    data.optString("error", "没有读取到账号信息")
                } else {
                    (user.optString("name", "已登录")) +
                        " · 今日 ${formatBytes(user.optLong("traffic_today", 0))}" +
                        " · 剩余 ${formatBytes(user.optLong("traffic_left", 0))}"
                }
                val nodeRows = data.optJSONArray("nodes")
                val parsed = mutableListOf<NodeRow>()
                if (nodeRows != null) {
                    for (i in 0 until nodeRows.length()) {
                        val row = nodeRows.optJSONObject(i) ?: continue
                        val id = row.optString("id", row.optString("name", ""))
                        val flag = row.optLong("flag", 0)
                        parsed += NodeRow(
                            id = id,
                            name = row.optString("name", id),
                            vip = row.optInt("vip", 0),
                            band = row.optInt("band", 0),
                            host = row.optString("host", ""),
                            mainland = row.optBoolean("mainland", flag and (1L shl 3) != 0L),
                            inUse = row.optBoolean("in_use", false),
                            publicGame = row.optBoolean("public_game", flag and 2048L != 0L),
                            allowCreate = row.optBoolean("allow_create", true),
                        )
                    }
                }
                nodes.clear()
                nodes.addAll(parsed)
                // 默认落在第一个能建隧道的节点上，并把档位切到它那一档。
                val buildable = parsed.filter { it.allowCreate }
                val keep = parsed.firstOrNull { it.id == newNode.value }
                if (keep == null || !keep.allowCreate) {
                    val pick = buildable.firstOrNull { !it.inUse } ?: buildable.firstOrNull()
                    if (pick != null) {
                        newNode.value = pick.id
                        selectedTier.value = pick.vip
                    } else {
                        newNode.value = ""
                        selectedTier.value = -1
                    }
                } else {
                    selectedTier.value = keep.vip
                }
                val tunnelRows = data.optJSONArray("tunnels")
                tunnels.clear()
                val enabled = data.optJSONArray("enabled")
                val enabledSet = (0 until (enabled?.length() ?: 0)).map { enabled!!.optString(it) }.toSet()
                if (tunnelRows != null) {
                    for (i in 0 until tunnelRows.length()) {
                        val row = tunnelRows.optJSONObject(i) ?: continue
                        val id = row.optString("id")
                        tunnels += TunnelRow(
                            id = id, name = row.optString("name", "隧道 #$id"),
                            note = row.optString("note", ""), enabled = enabledSet.contains(id),
                            remote = row.optString("remote", "")
                        )
                    }
                }
            } catch (e: Exception) {
                account.value = "读取账号失败：${e.message}"
            }
        }
    }

    fun loadLog() {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) { NodeApi.get("/api/tunnel/log") }
                val rows = data.optJSONArray("lines") ?: return@launch
                val text = (0 until rows.length()).joinToString("\n") { rows.optString(it) }
                if (text.isNotBlank()) logs.value = (logs.value + "\n" + text).takeLast(60000)
            } catch (_: Exception) { }
        }
    }

    LaunchedEffect(Unit) {
        loadStatus()
        loadRemote()
        loadLog()
    }

    fun action(path: String, body: JSONObject = JSONObject()) {
        scope.launch {
            try {
                withContext(Dispatchers.IO) { NodeApi.post(path, body) }
                toast("操作成功")
                loadStatus()
            } catch (e: Exception) { toast("操作失败：${e.message}") }
        }
    }

    PullRefreshBox(onRefresh = {
        loadStatus(); loadRemote(); loadLog()
    }) {
        LazyColumn(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            item {
                SectionCard("内网穿透") {
                    Text(status.value, style = MaterialTheme.typography.titleMedium)
                    if (addresses.size > 1) {
                        addresses.forEachIndexed { index, value ->
                            Text("公网地址 ${index + 1}：$value", style = MaterialTheme.typography.bodySmall)
                        }
                    } else if (address.value.isNotBlank()) {
                        Text("公网地址：${address.value}")
                    }
                    if (ports.value.isNotBlank()) {
                        Text("本地端口：${ports.value}", style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { action("/api/tunnel/start") }, Modifier.weight(1f)) { Text("启动") }
                        FilledTonalButton(onClick = { action("/api/tunnel/stop") }, Modifier.weight(1f)) { Text("停止") }
                        FilledTonalButton(onClick = { loadStatus(); loadLog() }, Modifier.weight(1f)) { Text("刷新") }
                    }
                }
            }
            item {
                SectionCard("账号配置") {
                    Text(account.value, style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (hasToken.value && !tokenEditing.value) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text("访问密钥已保存", style = MaterialTheme.typography.titleSmall)
                                Text(
                                    tokenHint.value.ifBlank { "已登录樱花内网穿透" },
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                            TextButton(onClick = { tokenEditing.value = true }) { Text("更换密钥") }
                        }
                    } else {
                        if (tokenHint.value.isNotBlank()) {
                            Text("已保存 ${tokenHint.value}，留空表示不修改",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        OutlinedTextField(token.value, { token.value = it },
                            label = { Text("natfrp 访问密钥") }, singleLine = true,
                            visualTransformation = PasswordVisualTransformation(),
                            modifier = Modifier.fillMaxWidth())
                    }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("开机自启", Modifier.weight(1f))
                        Switch(autostart.value, { autostart.value = it })
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = {
                            val body = JSONObject().put("autostart", autostart.value)
                            if (token.value.isNotBlank()) body.put("token", token.value.trim())
                            action("/api/tunnel/config", body)
                            if (token.value.isNotBlank()) hasToken.value = true
                            token.value = ""
                            tokenEditing.value = false
                            loadRemote()
                        }, Modifier.weight(1f)) { Text("保存配置") }
                        FilledTonalButton(onClick = {
                            action("/api/tunnel/config", JSONObject().put("clear_token", true))
                            hasToken.value = false
                            tokenHint.value = ""
                            tokenEditing.value = false
                            tunnels.clear()
                        }, Modifier.weight(1f)) { Text("清除密钥") }
                    }
                }
            }
            item {
                SectionCard("隧道列表") {
                    if (tunnels.isEmpty()) {
                        Text("还没有隧道。保存访问密钥后会自动读取账号下的隧道，也可以新建。",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    tunnels.forEach { tunnel ->
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(tunnel.name, style = MaterialTheme.typography.bodyMedium)
                                if (tunnel.note.isNotBlank()) {
                                    Text(tunnel.note, style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                            Switch(tunnel.enabled, onCheckedChange = { on ->
                                scope.launch {
                                    try {
                                        withContext(Dispatchers.IO) {
                                            NodeApi.post("/api/tunnel/toggle",
                                                JSONObject().put("id", tunnel.id).put("on", on))
                                        }
                                        // 0.9.4：切换后立刻回读启用状态，否则开关会停在旧值像「失效」。
                                        toast("已切换"); loadStatus(); loadRemote()
                                    } catch (e: Exception) { toast("失败：${e.message}") }
                                }
                            })
                            TextButton(onClick = {
                                val addr = matchTunnelAddress(tunnel.remote, addresses)
                                if (addr.isBlank()) {
                                    toast("这条隧道还没有公网地址")
                                } else {
                                    clipboard.setText(AnnotatedString(addr))
                                    toast("已复制 $addr")
                                }
                            }) { Text("复制地址") }
                            TextButton(onClick = {
                                scope.launch {
                                    try {
                                        withContext(Dispatchers.IO) {
                                            NodeApi.post("/api/tunnel/remote/delete",
                                                JSONObject().put("id", tunnel.id))
                                        }
                                        toast("已删除"); loadRemote()
                                    } catch (e: Exception) { toast("失败：${e.message}") }
                                }
                            }) { Text("删除") }
                        }
                    }
                    Button(onClick = { createOpen.value = true }, Modifier.fillMaxWidth()) { Text("新建隧道") }
                    FilledTonalButton(onClick = {
                        // 一键填好「面板穿透」并直接打开确认框
                        newName.value = "面板穿透"
                        newNote.value = ""
                        newIp.value = "127.0.0.1"
                        newPort.value = "8081"
                        newType.value = "tcp"
                        domainMode.value = "auto"
                        createOpen.value = true
                    }, Modifier.fillMaxWidth()) { Text("为面板单独做内网穿透（8081）") }
                }
            }
            item {
                SectionCard("运行日志") {
                    androidx.compose.material3.Card(
                        Modifier.fillMaxWidth().height(220.dp),
                        colors = androidx.compose.material3.CardDefaults.cardColors(
                            containerColor = MaterialTheme.colorScheme.surfaceContainerHigh
                        )
                    ) {
                        Column(
                            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(10.dp)
                        ) {
                            Text(
                                logs.value.ifBlank { "（暂无日志）" },
                                style = MaterialTheme.typography.bodySmall,
                                fontFamily = FontFamily.Monospace
                            )
                        }
                    }
                    Text(
                        "窗口高度固定，超过 60000 字符自动清理最早的内容。",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    FilledTonalButton(onClick = { logs.value = ""; loadLog() }, Modifier.fillMaxWidth()) { Text("刷新日志") }
                }
            }
        }
    }

    LaunchedEffect(createOpen.value) {
        if (!createOpen.value || newRemote.value.isNotBlank()) return@LaunchedEffect
        try {
            val data = withContext(Dispatchers.IO) { NodeApi.get("/api/tunnel/domain") }
            val value = data.optString("suggested").ifBlank { data.optString("domain") }
            if (value.isNotBlank()) newRemote.value = value
        } catch (_: Exception) { }
    }

    if (createOpen.value) {
        val screenH = LocalConfiguration.current.screenHeightDp
        val screenW = LocalConfiguration.current.screenWidthDp
        val wide = screenW >= 420
        Dialog(
            onDismissRequest = { createOpen.value = false },
            properties = DialogProperties(usePlatformDefaultWidth = false)
        ) {
            Surface(
                modifier = Modifier
                    .fillMaxWidth(0.96f)
                    .heightIn(max = (screenH * 0.94f).dp),
                shape = RoundedCornerShape(20.dp),
                color = MaterialTheme.colorScheme.surface,
                tonalElevation = 6.dp
            ) {
                Column(
                    Modifier.verticalScroll(rememberScrollState()).padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        DialogTitle(
                            "创建隧道",
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.titleLarge
                        )
                        TextButton(onClick = { createOpen.value = false }) { Text("关闭") }
                    }
                    // 樱花官方同款风险提示
                    Surface(
                        Modifier.fillMaxWidth(),
                        shape = RoundedCornerShape(10.dp),
                        color = Color(0xFFFFB74D).copy(alpha = 0.14f)
                    ) {
                        Text(
                            "SakuraFrp 不是 DDoS 护盾，请不要用于主动攻击或挑衅；违规可能被封禁账号。",
                            style = MaterialTheme.typography.bodySmall,
                            color = Color(0xFFFFB74D),
                            modifier = Modifier.padding(10.dp)
                        )
                    }
                    Surface(
                        Modifier.fillMaxWidth(),
                        shape = RoundedCornerShape(14.dp),
                        color = MaterialTheme.colorScheme.surfaceContainerLow,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f))
                    ) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            // 第一行：节点 + 隧道类型
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                OutlinedButton(
                                    onClick = { pickerOpen.value = true },
                                    modifier = Modifier.weight(1.4f).height(54.dp)
                                ) {
                                    val picked = nodes.firstOrNull { it.id == newNode.value }
                                    Text(
                                        if (picked != null) "#${picked.id} ${picked.name}" else "选择节点",
                                        style = MaterialTheme.typography.bodySmall,
                                        maxLines = 1, overflow = TextOverflow.Ellipsis
                                    )
                                }
                                Column(Modifier.weight(1f)) {
                                    Text("隧道类型", style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                        listOf("tcp" to "TCP 隧道", "udp" to "UDP 隧道").forEach { (value, label) ->
                                            FilterChip(
                                                selected = newType.value == value,
                                                onClick = { newType.value = value },
                                                label = { Text(label, style = MaterialTheme.typography.labelSmall) }
                                            )
                                        }
                                    }
                                }
                            }
                            // 第二行：隧道名称 + 备注
                            TwoFields(wide,
                                first = {
                                    OutlinedTextField(newName.value, { newName.value = it },
                                        label = { Text("隧道名称 *") }, placeholder = { Text("请输入") },
                                        singleLine = true, modifier = Modifier.fillMaxWidth())
                                },
                                second = {
                                    OutlinedTextField(newNote.value, { newNote.value = it },
                                        label = { Text("备注") }, placeholder = { Text("方便自己查看，可空") },
                                        singleLine = true, modifier = Modifier.fillMaxWidth())
                                })
                            // 第三行：本地 IP + 本地端口
                            TwoFields(wide,
                                first = {
                                    OutlinedTextField(newIp.value, { newIp.value = it },
                                        label = { Text("本地 IP") }, placeholder = { Text("127.0.0.1") },
                                        singleLine = true, modifier = Modifier.fillMaxWidth())
                                },
                                second = {
                                    OutlinedTextField(newPort.value, { newPort.value = it },
                                        label = { Text("本地端口 *") }, placeholder = { Text("25565") },
                                        singleLine = true, modifier = Modifier.fillMaxWidth())
                                })
                            // 域名：禁用 / 自动 / 自定义
                            Text("域名", style = MaterialTheme.typography.labelLarge)
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                listOf("off" to "禁用", "auto" to "自动", "custom" to "自定义").forEach { (value, label) ->
                                    FilterChip(
                                        selected = domainMode.value == value,
                                        onClick = {
                                            domainMode.value = value
                                            if (value == "auto" && newRemote.value.isBlank()) {
                                                scope.launch {
                                                    try {
                                                        val data = withContext(Dispatchers.IO) { NodeApi.get("/api/tunnel/domain") }
                                                        val v = data.optString("suggested").ifBlank { data.optString("domain") }
                                                        if (v.isNotBlank()) newRemote.value = v
                                                    } catch (_: Exception) { }
                                                }
                                            }
                                        },
                                        label = { Text(label, style = MaterialTheme.typography.labelSmall) }
                                    )
                                }
                            }
                            if (domainMode.value == "auto") {
                                OutlinedTextField(newRemote.value, { newRemote.value = it },
                                    label = { Text("自动域名（账号绑定的域名）") }, singleLine = true,
                                    modifier = Modifier.fillMaxWidth())
                            } else if (domainMode.value == "custom") {
                                OutlinedTextField(customRemote.value, { customRemote.value = it },
                                    label = { Text("自定义域名（在樱花后台绑定）") }, singleLine = true,
                                    modifier = Modifier.fillMaxWidth())
                            }
                            // 访问密码 + 多端口模式
                            TwoFields(wide,
                                first = {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        OutlinedTextField(newPassword.value, { newPassword.value = it },
                                            label = { Text("访问密码") },
                                            placeholder = { Text("可空") },
                                            singleLine = true, modifier = Modifier.weight(1f))
                                        TextButton(onClick = {
                                            newPassword.value = java.util.UUID.randomUUID().toString().take(12)
                                        }) { Text("生成") }
                                    }
                                },
                                second = {
                                    OutlinedTextField("", {},
                                        label = { Text("多端口穿透模式") },
                                        placeholder = { Text("禁用（默认）") },
                                        enabled = false, singleLine = true,
                                        modifier = Modifier.fillMaxWidth())
                                })
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                TextButton(onClick = {
                                    newName.value = "面板穿透"
                                    newNote.value = "MC Node 面板专用"
                                    newIp.value = "127.0.0.1"
                                    newPort.value = "8081"
                                    newType.value = "tcp"
                                    domainMode.value = "auto"
                                }, Modifier.weight(1f)) { Text("面板穿透") }
                                Button(onClick = {
                                    val port = newPort.value.trim().toIntOrNull()
                                    if (port == null || port !in 1..65535) {
                                        toast("端口不合法"); return@Button
                                    }
                                    if (newName.value.isBlank()) {
                                        toast("先填隧道名称"); return@Button
                                    }
                                    if (newNode.value.isBlank()) {
                                        toast("先选一个节点"); return@Button
                                    }
                                    val remote = when (domainMode.value) {
                                        "off" -> ""
                                        "custom" -> customRemote.value.trim()
                                        else -> newRemote.value.trim()
                                    }
                                    scope.launch {
                                        try {
                                            withContext(Dispatchers.IO) {
                                                NodeApi.post("/api/tunnel/remote/create", JSONObject()
                                                    .put("name", newName.value.trim())
                                                    .put("node", newNode.value)
                                                    .put("port", port)
                                                    .put("local_ip", newIp.value.trim().ifEmpty { "127.0.0.1" })
                                                    .put("type", newType.value)
                                                    .put("remote", remote)
                                                    .put("note", newNote.value.trim())
                                                    .put("password", newPassword.value.trim()))
                                            }
                                            toast("隧道已创建"); createOpen.value = false; loadRemote()
                                        } catch (e: Exception) { toast("创建失败：${e.message}") }
                                    }
                                }, Modifier.weight(1.2f)) { Text("创建") }
                            }
                        }
                    }
                }
            }
        }
    }

    // 0.9.6：独立的「选择节点」窗口，按官方样式做筛选 + 分组卡片网格。
    if (pickerOpen.value) {
        val screenH = LocalConfiguration.current.screenHeightDp
        val screenW = LocalConfiguration.current.screenWidthDp
        val query = remember { mutableStateOf("") }
        val filter = remember { mutableStateOf("all") }
        val expanded = remember { mutableStateListOf<Int>() }
        Dialog(
            onDismissRequest = { pickerOpen.value = false },
            properties = DialogProperties(usePlatformDefaultWidth = false)
        ) {
            Surface(
                modifier = Modifier.fillMaxWidth(0.96f).heightIn(max = (screenH * 0.92f).dp),
                shape = RoundedCornerShape(20.dp),
                color = MaterialTheme.colorScheme.surface,
                tonalElevation = 6.dp
            ) {
                Column(Modifier.padding(14.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        DialogTitle(
                            "选择节点",
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.titleLarge
                        )
                        TextButton(onClick = { pickerOpen.value = false }) { Text("关闭") }
                    }
                    OutlinedTextField(query.value, { query.value = it },
                        label = { Text("过滤（节点名称 / ID / 拼音首字母）") }, singleLine = true,
                        modifier = Modifier.fillMaxWidth())
                    Row(
                        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        listOf("all" to "全部", "build" to "可建站", "used" to "使用中", "public" to "公开游戏").forEach { (value, label) ->
                            FilterChip(selected = filter.value == value, onClick = { filter.value = value },
                                label = { Text(label, style = MaterialTheme.typography.labelSmall) })
                        }
                    }
                    val q = query.value.trim().lowercase()
                    val filtered = nodes.filter { node ->
                        val hit = q.isBlank() || node.name.lowercase().contains(q)
                            || node.id.contains(q) || node.host.lowercase().contains(q)
                        hit && when (filter.value) {
                            "build" -> node.allowCreate
                            "used" -> node.inUse
                            "public" -> node.publicGame
                            else -> node.allowCreate
                        }
                    }
                    val tiers = filtered.map { tierGroup(it.vip) }.distinct().sorted()
                    LaunchedEffect(tiers.joinToString()) {
                        if (expanded.isEmpty()) expanded.addAll(tiers)
                    }
                    Spacer(Modifier.height(6.dp))
                    LazyColumn(Modifier.fillMaxWidth().weight(1f)) {
                        if (tiers.isEmpty()) {
                            item {
                                Text("没有符合条件的节点（可能需要先实名认证）",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.error,
                                    modifier = Modifier.padding(12.dp))
                            }
                        }
                        tiers.forEach { vip ->
                            val inTier = filtered.filter { tierGroup(it.vip) == vip }
                            val open = vip in expanded
                            item(key = "head-$vip") {
                                Surface(onClick = {
                                    if (open) expanded.remove(vip) else expanded.add(vip)
                                }, modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                                    shape = RoundedCornerShape(8.dp),
                                    color = MaterialTheme.colorScheme.surfaceContainerLow
                                ) {
                                    Row(Modifier.padding(10.dp), verticalAlignment = Alignment.CenterVertically) {
                                        Text("${tierName(vip)}节点（${if (inTier.any { it.mainland }) "内地" else "海外"}）",
                                            style = MaterialTheme.typography.bodyMedium,
                                            fontWeight = FontWeight.SemiBold,
                                            color = tierColor(vip), modifier = Modifier.weight(1f))
                                        Text("${inTier.size}", style = MaterialTheme.typography.labelSmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                                        Spacer(Modifier.width(8.dp))
                                        Text(if (open) "▲" else "▼", style = MaterialTheme.typography.labelSmall)
                                    }
                                }
                            }
                            if (open) {
                                val cols = if (screenW < 430) 1 else 2
                                inTier.chunked(cols).forEachIndexed { index, row ->
                                    item(key = "row-$vip-$index") {
                                        Row(Modifier.fillMaxWidth().padding(top = 6.dp),
                                            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                            row.forEach { node ->
                                                val selected = node.id == newNode.value
                                                Surface(
                                                    onClick = {
                                                        newNode.value = node.id
                                                        selectedTier.value = node.vip
                                                        pickerOpen.value = false
                                                    },
                                                    modifier = Modifier.weight(1f),
                                                    shape = RoundedCornerShape(10.dp),
                                                    color = if (selected) tierColor(vip).copy(alpha = 0.16f)
                                                    else MaterialTheme.colorScheme.surfaceContainerLow,
                                                    border = BorderStroke(
                                                        1.dp,
                                                        if (selected) tierColor(vip)
                                                        else MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.4f)
                                                    )
                                                ) {
                                                    Column(Modifier.padding(10.dp)) {
                                                        Text("#${node.id} ${node.name}",
                                                            style = MaterialTheme.typography.bodyMedium,
                                                            fontWeight = FontWeight.SemiBold,
                                                            maxLines = 2, overflow = TextOverflow.Ellipsis)
                                                        Row(Modifier.padding(top = 4.dp),
                                                            horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                                            if (node.publicGame) NodeTag("公开游戏", Color(0xFF3E9FD8))
                                                            if (node.inUse) NodeTag("使用中", tierColor(vip))
                                                            if (node.band > 0) NodeTag("${node.band}M", Color(0xFF7A8699))
                                                        }
                                                        Text(node.host.ifBlank { if (node.mainland) "国内" else "海外" },
                                                            style = MaterialTheme.typography.labelSmall,
                                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                                                            modifier = Modifier.padding(top = 4.dp))
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Spacer(Modifier.height(8.dp))
                    val picked = nodes.firstOrNull { it.id == newNode.value }
                    Text(if (picked != null) "已选：#${picked.id} ${picked.name}" else "还没有选节点",
                        style = MaterialTheme.typography.labelSmall,
                        color = picked?.let { tierColor(it.vip) }
                            ?: MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

/** 官方表单的两列字段：宽屏并排，窄屏上下排列。 */
@Composable
private fun TwoFields(
    wide: Boolean,
    first: @Composable () -> Unit,
    second: @Composable () -> Unit,
) {
    if (wide) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Box(Modifier.weight(1f)) { first() }
            Box(Modifier.weight(1f)) { second() }
        }
    } else {
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            first()
            second()
        }
    }
}

@Composable
private fun NodeTag(text: String, color: Color) {
    Surface(shape = RoundedCornerShape(4.dp), color = color.copy(alpha = 0.18f)) {
        Text(text, style = MaterialTheme.typography.labelSmall, color = color,
            modifier = Modifier.padding(horizontal = 5.dp, vertical = 1.dp))
    }
}
