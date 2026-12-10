package com.mcserver.node.compose

import android.widget.Toast
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.ScrollableTabRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

private data class Shortcut(val label: String, val cmd: String, val player: Boolean = false, val note: String = "")

private val shortcutGroups = listOf(
    "常用指令" to listOf(
        Shortcut("TPS", "tps"),
        Shortcut("玩家列表", "list"),
        Shortcut("保存世界", "save-all"),
        Shortcut("设为白天", "time set day"),
        Shortcut("晴天", "weather clear"),
        Shortcut("难度简单", "difficulty easy"),
        Shortcut("生存模式", "gamemode survival @a"),
        Shortcut("白名单列表", "whitelist list")
    ),
    "运维" to listOf(
        Shortcut("广播公告", "say 服务器运行中", note = "可自行修改公告内容"),
        Shortcut("查看存档", "save-all flush"),
        Shortcut("列出插件", "plugins"),
        Shortcut("重载插件", "reload confirm")
    ),
    "LuckPerms（需安装）" to listOf(
        Shortcut("给予建造权限", "lp user {player} permission set minecraft.command.teleport true", true),
        Shortcut("给予创造权限", "lp user {player} permission set minecraft.command.gamemode true", true),
        Shortcut("给予给予权限", "lp user {player} permission set minecraft.command.give true", true),
        Shortcut("给予修改时间", "lp user {player} permission set minecraft.command.time true", true)
    )
)

private fun instancePath(item: ServerItem) = "/api/instances/${NodeApi.encode(item.id)}"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ServerDetailScreen(
    item: ServerItem,
    onBack: () -> Unit,
    onChanged: () -> Unit,
    onSetup: (ServerItem) -> Unit,
    toast: (String) -> Unit
) {
    val tab = remember { mutableIntStateOf(0) }
    val tabs = listOf("控制台", "管理", "文件", "Mods", "备份", "设置")

    Scaffold(
        topBar = {
            Column {
                TopAppBar(
                    title = {
                        Column {
                            Text(item.name)
                            Text("${item.engine} · ${if (item.running) "运行中" else "已停止"} · ${item.id}",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    },
                    navigationIcon = {
                        androidx.compose.material3.IconButton(onClick = onBack) {
                            androidx.compose.material3.Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "返回")
                        }
                    },
                    colors = TopAppBarDefaults.topAppBarColors(
                        containerColor = MaterialTheme.colorScheme.surface,
                        titleContentColor = MaterialTheme.colorScheme.onSurface
                    )
                )
                ScrollableTabRow(
                    selectedTabIndex = tab.intValue,
                    edgePadding = 8.dp,
                    containerColor = MaterialTheme.colorScheme.surface
                ) {
                    tabs.forEachIndexed { index, label ->
                        Tab(
                            selected = tab.intValue == index,
                            onClick = { tab.intValue = index },
                            text = { Text(label) }
                        )
                    }
                }
            }
        }
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            when (tab.intValue) {
                0 -> ConsoleTab(item, toast)
                1 -> ManageTab(item, onChanged, onSetup, toast)
                2 -> FilesTab(item, toast)
                3 -> ModsTab(item, toast)
                4 -> BackupsTab(item, toast)
                else -> InstanceConfigTab(item, toast)
            }
        }
    }
}

@Composable
fun ConsoleTab(item: ServerItem, toast: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboardManager.current
    val log = remember { mutableStateOf("连接中…") }
    val command = remember { mutableStateOf("") }
    val clearToken = remember { mutableIntStateOf(0) }
    val scroll = rememberScrollState()
    val base = instancePath(item)

    LaunchedEffect(item.id, clearToken.intValue) {
        var seq = 0
        while (true) {
            try {
                val data = withContext(Dispatchers.IO) {
                    NodeApi.get("$base/console?since=$seq&limit=800")
                }
                val lines = data.optJSONArray("lines")
                if (lines != null && lines.length() > 0) {
                    val chunk = StringBuilder()
                    for (i in 0 until lines.length()) {
                        val row = lines.optJSONObject(i) ?: continue
                        val text = row.optString("text")
                        if (text.isNotEmpty()) chunk.append(if (chunk.isEmpty()) text else "\n$text")
                        val next = row.optInt("seq", seq)
                        if (next > seq) seq = next
                    }
                    if (chunk.isNotEmpty()) {
                        // 60000 字符上限：超出后只保留最新内容
                        log.value = (log.value + "\n" + chunk).takeLast(60000)
                    }
                } else if (log.value == "连接中…" || log.value == "（控制台已清空）") {
                    log.value = "（服务端暂无日志输出，等待中…）"
                }
            } catch (e: Exception) {
                if (log.value.length < 200) log.value = "读取失败：${e.message}"
            }
            delay(1500)
        }
    }

    LaunchedEffect(log.value) {
        scroll.animateScrollTo(scroll.maxValue)
    }

    fun sendCommand(line: String) {
        if (line.isBlank()) return
        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    NodeApi.post("$base/console", JSONObject().put("line", line))
                }
                toast("指令已发送")
            } catch (e: Exception) {
                toast("发送失败：${e.message}")
            }
        }
    }

    Column(Modifier.fillMaxSize().padding(12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilledTonalButton(onClick = {
                scope.launch {
                    try {
                        withContext(Dispatchers.IO) { NodeApi.post("$base/console/clear") }
                        log.value = "（控制台已清空）"
                        clearToken.intValue++
                        toast("控制台已清空")
                    } catch (e: Exception) {
                        toast("清理失败：${e.message}")
                    }
                }
            }, Modifier.weight(1f)) { Text("清理") }
            FilledTonalButton(onClick = {
                clipboard.setText(AnnotatedString(log.value))
                toast("日志已复制")
            }, Modifier.weight(1f)) { Text("复制日志") }
        }
        Card(
            Modifier.weight(1f).fillMaxWidth(),
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh)
        ) {
            Column(Modifier.fillMaxSize().verticalScroll(scroll).padding(12.dp)) {
                Text(log.value, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
            }
        }
        OutlinedTextField(command.value, { command.value = it },
            label = { Text("输入指令") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        Button(onClick = {
            sendCommand(command.value.trim())
            command.value = ""
        }, Modifier.fillMaxWidth()) { Text("发送") }
        val quick = remember { mutableStateOf(false) }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            listOf("tps", "list", "save-all", "time set day", "weather clear", "whitelist list").forEach {
                FilterChip(selected = false, onClick = { sendCommand(it); quick.value = !quick.value }, label = { Text(it) })
            }
        }
    }
}

@Composable
fun ManageTab(
    item: ServerItem,
    onChanged: () -> Unit,
    onSetup: (ServerItem) -> Unit,
    toast: (String) -> Unit
) {
    val scope = rememberCoroutineScope()
    val base = instancePath(item)
    val port = remember { mutableStateOf("—") }
    val newPort = remember { mutableStateOf("") }
    val players = remember { mutableStateOf("读取中…") }
    val whitelist = remember { mutableStateListOf<String>() }
    val whiteEnabled = remember { mutableStateOf(false) }
    val whiteEnforce = remember { mutableStateOf(false) }
    val whiteName = remember { mutableStateOf("") }
    val shortcutDialog = remember { mutableStateOf<Shortcut?>(null) }
    val pendingAction = remember { mutableStateOf<String?>(null) }
    val stopConfirm = remember { mutableStateOf(false) }
    val shortcutPlayer = remember { mutableStateOf("") }

    fun load() {
        scope.launch {
            try {
                val p = withContext(Dispatchers.IO) { NodeApi.get("$base/port") }
                port.value = p.optInt("game_port", 0).toString()
                newPort.value = port.value
            } catch (e: Exception) { port.value = "读取失败：${e.message}" }
            try {
                val p = withContext(Dispatchers.IO) { NodeApi.get("$base/players") }
                val names = p.optJSONArray("online")
                val online = if (names == null) emptyList() else (0 until names.length()).map { names.optString(it) }
                players.value = "在线 ${p.optInt("online_count", online.size)} / ${p.optInt("max_players", 0)}" +
                    (if (online.isNotEmpty()) " · ${online.joinToString("、")}" else " · 暂无玩家在线")
            } catch (e: Exception) { players.value = "读取失败：${e.message}" }
            try {
                val w = withContext(Dispatchers.IO) { NodeApi.get("$base/whitelist") }
                whiteEnabled.value = w.optBoolean("enabled", false)
                whiteEnforce.value = w.optBoolean("enforce", false)
                whitelist.clear()
                val entries = w.optJSONArray("entries")
                if (entries != null) {
                    for (i in 0 until entries.length()) {
                        whitelist += entries.optJSONObject(i)?.optString("name").orEmpty()
                    }
                }
            } catch (_: Exception) { }
        }
    }

    LaunchedEffect(item.id) { load() }

    fun act(action: String) {
        pendingAction.value = action
        scope.launch {
            try {
                withContext(Dispatchers.IO) { NodeApi.post("$base/$action") }
                toast(
                    when (action) {
                        "start" -> "正在启动"
                        "stop" -> "正在停止"
                        else -> "正在重启"
                    }
                )
                onChanged()
                load()
            } catch (e: Exception) { toast("操作失败：${e.message}") } finally { pendingAction.value = null }
        }
    }

    fun sendShortcut(def: Shortcut) {
        val line = def.cmd.replace("{player}", shortcutPlayer.value.trim().ifEmpty { "Player" })
        scope.launch {
            try {
                withContext(Dispatchers.IO) { NodeApi.post("$base/console", JSONObject().put("line", line)) }
                toast("已发送：$line")
                shortcutDialog.value = null
            } catch (e: Exception) { toast("发送失败：${e.message}") }
        }
    }

    ScrollColumn {
        SectionCard("运行控制") {
            val running = item.running || item.phase == "running"
            val idle = pendingAction.value == null
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ActionChip("启动", ActionTone.Start, active = !running,
                    busy = pendingAction.value == "start", enabled = idle,
                    modifier = Modifier.weight(1f)) { act("start") }
                ActionChip("停止", ActionTone.Stop, active = running,
                    busy = pendingAction.value == "stop", enabled = idle,
                    modifier = Modifier.weight(1f)) { stopConfirm.value = true }
                ActionChip("重启", ActionTone.Restart, active = running,
                    busy = pendingAction.value == "restart", enabled = idle,
                    modifier = Modifier.weight(1f)) { act("restart") }
            }
            if (item.engine == "fabric") {
                Button(onClick = { onSetup(item) }, modifier = Modifier.fillMaxWidth()) {
                    Text("在线搭建 / 重新搭建 Fabric 服务端")
                }
            }
            Text("状态：${if (item.running) "运行中" else "已停止"} · 游戏端口 $port")
        }

        SectionCard("玩家") {
            Text(players.value, style = MaterialTheme.typography.bodyMedium)
        }

        SectionCard("游戏端口") {
            InfoRow("当前端口", port.value)
            OutlinedTextField(newPort.value, { newPort.value = it },
                label = { Text("新端口") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = {
                    scope.launch {
                        try {
                            val value = newPort.value.toInt()
                            withContext(Dispatchers.IO) {
                                NodeApi.put("$base/port", JSONObject().put("port", value))
                            }
                            toast("端口已保存，重启后生效"); load()
                        } catch (e: Exception) { toast("保存失败：${e.message}") }
                    }
                }, Modifier.weight(1f)) { Text("应用") }
                FilledTonalButton(onClick = {
                    scope.launch {
                        try {
                            val result = withContext(Dispatchers.IO) { NodeApi.post("$base/port/random") }
                            toast("随机端口：${result.optInt("port", 0)}"); load()
                        } catch (e: Exception) { toast("失败：${e.message}") }
                    }
                }, Modifier.weight(1f)) { Text("随机") }
            }
        }

        SectionCard("白名单") {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("启用白名单", Modifier.weight(1f))
                Switch(whiteEnabled.value, onCheckedChange = {
                    whiteEnabled.value = it
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.put("$base/whitelist", JSONObject().put("enabled", it))
                            }
                            toast("已保存，重启实例后生效"); load()
                        } catch (e: Exception) { toast("失败：${e.message}") }
                    }
                })
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("踢出未在名单的玩家", Modifier.weight(1f))
                Switch(whiteEnforce.value, onCheckedChange = {
                    whiteEnforce.value = it
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.put("$base/whitelist", JSONObject().put("enforce", it))
                            }
                            toast("已保存，重启实例后生效")
                        } catch (e: Exception) { toast("失败：${e.message}") }
                    }
                })
            }
            whitelist.forEach { name ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(name, Modifier.weight(1f))
                    TextButton(onClick = {
                        scope.launch {
                            try {
                                withContext(Dispatchers.IO) {
                                    NodeApi.delete("$base/whitelist", JSONObject().put("name", name))
                                }
                                toast("已移除"); load()
                            } catch (e: Exception) { toast("失败：${e.message}") }
                        }
                    }) { Text("移除") }
                }
            }
            OutlinedTextField(whiteName.value, { whiteName.value = it },
                label = { Text("玩家名") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Button(onClick = {
                val name = whiteName.value.trim()
                if (name.isEmpty()) return@Button
                scope.launch {
                    try {
                        withContext(Dispatchers.IO) {
                            NodeApi.post("$base/whitelist", JSONObject().put("name", name))
                        }
                        whiteName.value = ""; toast("已添加"); load()
                    } catch (e: Exception) { toast("失败：${e.message}") }
                }
            }, Modifier.fillMaxWidth()) { Text("添加") }
        }

        SectionCard("快捷指令") {
            Text("点按钮把指令写入控制台，需要实例正在运行。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            shortcutGroups.forEach { (group, defs) ->
                Text(group, style = MaterialTheme.typography.labelLarge,
                    modifier = Modifier.padding(top = 6.dp))
                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    defs.forEach { def ->
                        FilterChip(selected = false, onClick = {
                            shortcutPlayer.value = ""
                            shortcutDialog.value = def
                        }, label = { Text(def.label) })
                    }
                }
            }
        }
    }

    val dialog = shortcutDialog.value
    if (dialog != null) {
        AlertDialog(
            onDismissRequest = { shortcutDialog.value = null },
            title = {
                DialogTitle(
                    dialog.label,
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(dialog.cmd, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                    if (dialog.player) {
                        OutlinedTextField(shortcutPlayer.value, { shortcutPlayer.value = it },
                            label = { Text("玩家名") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    }
                    if (dialog.note.isNotEmpty()) {
                        Text(dialog.note, style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            },
            confirmButton = { Button(onClick = { sendShortcut(dialog) }) { Text("发送") } },
            dismissButton = { TextButton(onClick = { shortcutDialog.value = null }) { Text("取消") } }
        )
    }

    if (stopConfirm.value) {
        StopConfirmDialog(
            name = item.name,
            onConfirm = {
                stopConfirm.value = false
                act("stop")
            },
            onDismiss = { stopConfirm.value = false }
        )
    }
}
