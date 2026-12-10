package com.mcserver.node.compose

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

@Composable
fun HomeScreen(
    servers: List<ServerItem>,
    total: Int,
    running: Int,
    metrics: MetricsInfo,
    loading: Boolean,
    error: String,
    baseUrl: String,
    bootLog: String,
    bootDone: Boolean,
    reload: () -> Unit,
    onCreate: () -> Unit,
    onOpen: (ServerItem) -> Unit,
    toast: (String) -> Unit
) {
    PullRefreshBox(onRefresh = reload) {
        LazyColumn(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            item {
                Text("概览", style = MaterialTheme.typography.titleLarge)
            }
            item {
                StatGrid(
                    listOf(
                        "实例总数" to total.toString(),
                        "运行中" to running.toString(),
                        "CPU" to metrics.cpu,
                        "内存" to metrics.ram,
                        "存储" to metrics.disk,
                        "节点" to if (bootDone) "已启动" else "准备中"
                    )
                )
            }
            item {
                SectionCard("节点") {
                    InfoRow("局域网地址", baseUrl)
                    Text("同一 WiFi 下的设备打开这个地址即可使用完整面板。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                    InfoRow("节点状态", if (bootDone) "已启动" else bootLog)
                }
            }
            item {
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text("服务器", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                    TextButton(onClick = reload) {
                        androidx.compose.material3.Icon(Icons.Filled.Refresh, contentDescription = null)
                        Text("刷新")
                    }
                }
            }
            if (loading) {
                item { androidx.compose.material3.CircularProgressIndicator() }
            } else if (error.isNotEmpty()) {
                item { ErrorBox(error, reload) }
            } else if (servers.isEmpty()) {
                item {
                    Card(Modifier.fillMaxWidth()) {
                        Text("还没有实例，去「服务器」页新建一个。", Modifier.padding(16.dp))
                    }
                }
            } else {
                items(servers, key = { it.id }) { server ->
                    HomeServerCard(server, onOpen, toast, reload)
                }
            }
        }
    }
}

@Composable
fun ServerListScreen(
    servers: List<ServerItem>,
    loading: Boolean,
    error: String,
    reload: () -> Unit,
    onCreate: () -> Unit,
    onOpen: (ServerItem) -> Unit,
    toast: (String) -> Unit
) {
    val scope = rememberCoroutineScope()
    var pendingDelete by remember { mutableStateOf<ServerItem?>(null) }
    var pendingStop by remember { mutableStateOf<ServerItem?>(null) }
    val pendingAction = remember { mutableStateOf<String?>(null) }

    fun runAction(item: ServerItem, action: String, label: String) {
        pendingAction.value = item.id + ":" + action
        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    NodeApi.post("/api/instances/${NodeApi.encode(item.id)}/$action")
                }
                toast(label)
                reload()
            } catch (e: Exception) {
                toast("$label 失败：${e.message}")
            } finally {
                pendingAction.value = null
            }
        }
    }

    PullRefreshBox(onRefresh = reload) {
        LazyColumn(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            item { Text("全部服务器", style = MaterialTheme.typography.titleLarge) }
            if (loading) {
                item { androidx.compose.material3.CircularProgressIndicator() }
            } else if (error.isNotEmpty()) {
                item { ErrorBox(error, reload) }
            } else {
                items(servers, key = { it.id }) { server ->
                    Card(
                        onClick = { onOpen(server) },
                        modifier = Modifier.fillMaxWidth(),
                        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
                    ) {
                        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(server.name, style = MaterialTheme.typography.titleMedium)
                            Text("${server.engine} · ${if (server.running) "运行中" else "已停止"} · ${server.version}",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text("游戏端口 ${server.gamePort} · ID ${server.id}",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Row(
                                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                                horizontalArrangement = Arrangement.spacedBy(8.dp)
                            ) {
                                val running = server.running || server.phase == "running"
                                val idle = pendingAction.value == null
                                ActionChip(
                                    label = "启动",
                                    tone = ActionTone.Start,
                                    active = !running,
                                    busy = pendingAction.value == server.id + ":start",
                                    enabled = idle,
                                    onClick = { runAction(server, "start", "正在启动") }
                                )
                                ActionChip(
                                    label = "停止",
                                    tone = ActionTone.Stop,
                                    active = running,
                                    busy = pendingAction.value == server.id + ":stop",
                                    enabled = idle,
                                    onClick = { pendingStop = server }
                                )
                                ActionChip(
                                    label = "重启",
                                    tone = ActionTone.Restart,
                                    active = running,
                                    busy = pendingAction.value == server.id + ":restart",
                                    enabled = idle,
                                    onClick = { runAction(server, "restart", "正在重启") }
                                )
                                TextButton(onClick = { pendingDelete = server }) {
                                    Text("删除", color = MaterialTheme.colorScheme.error)
                                }
                            }
                        }
                    }
                }
            }
            item {
                Button(onClick = onCreate, Modifier.fillMaxWidth()) { Text("新建服务器") }
            }
        }
    }

    val target = pendingDelete
    if (target != null) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { pendingDelete = null },
            title = {
                DialogTitle(
                    "删除实例",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = { Text("确定删除「${target.name}」？实例目录（世界存档、配置、日志）会被一并删除，无法恢复。") },
            confirmButton = {
                Button(onClick = {
                    pendingDelete = null
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.delete("/api/instances/${NodeApi.encode(target.id)}")
                            }
                            toast("实例已删除")
                            reload()
                        } catch (e: Exception) {
                            toast("删除失败：${e.message}")
                        }
                    }
                }) { Text("删除") }
            },
            dismissButton = {
                TextButton(onClick = { pendingDelete = null }) { Text("取消") }
            }
        )
    }

    val stopTarget = pendingStop
    if (stopTarget != null) {
        StopConfirmDialog(
            name = stopTarget.name,
            onConfirm = {
                pendingStop = null
                runAction(stopTarget, "stop", "正在停止")
            },
            onDismiss = { pendingStop = null }
        )
    }
}

/** 按可用宽度自动排 2 / 3 / 4 列，手机与平板都不留窄条。 */
@Composable
fun StatGrid(items: List<Pair<String, String>>) {
    androidx.compose.foundation.layout.BoxWithConstraints {
        val columns = when {
            maxWidth >= 880.dp -> 4
            maxWidth >= 600.dp -> 3
            else -> 2
        }
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            items.chunked(columns).forEach { rowItems ->
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    rowItems.forEach { (label, value) ->
                        StatCard(label, value, Modifier.weight(1f))
                    }
                    repeat(columns - rowItems.size) {
                        androidx.compose.foundation.layout.Spacer(Modifier.weight(1f))
                    }
                }
            }
        }
    }
}

@Composable
fun StatCard(label: String, value: String, modifier: Modifier = Modifier) {
    Card(modifier, colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(label, style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(value, style = MaterialTheme.typography.titleMedium)
        }
    }
}

@Composable
private fun HomeServerCard(
    server: ServerItem,
    onOpen: (ServerItem) -> Unit,
    toast: (String) -> Unit,
    reload: () -> Unit
) {
    val scope = rememberCoroutineScope()
    val preview = remember { mutableStateOf("控制台读取中…") }
    val command = remember { mutableStateOf("") }
    var stopConfirm by remember(server.id) { mutableStateOf(false) }

    LaunchedEffect(server.id) {
        try {
            val data = withContext(Dispatchers.IO) {
                NodeApi.get("/api/instances/${NodeApi.encode(server.id)}/console?since=0&limit=12")
            }
            val lines = data.optJSONArray("lines")
            val text = if (lines == null || lines.length() == 0) "（暂无日志输出）" else
                (0 until lines.length()).map { lines.optJSONObject(it)?.optString("text").orEmpty() }
                    .takeLast(6).joinToString("\n")
            preview.value = text.takeLast(6000)
        } catch (e: Exception) {
            preview.value = "控制台读取失败：${e.message}"
        }
    }

    var pending by remember(server.id) { mutableStateOf<String?>(null) }

    fun act(action: String) {
        pending = action
        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    NodeApi.post("/api/instances/${NodeApi.encode(server.id)}/$action")
                }
                toast(
                    when (action) {
                        "start" -> "正在启动"
                        "stop" -> "正在停止"
                        else -> "正在重启"
                    }
                )
                reload()
            } catch (e: Exception) {
                toast("操作失败：${e.message}")
            } finally {
                pending = null
            }
        }
    }

    fun send() {
        val line = command.value.trim()
        if (line.isEmpty()) return
        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    NodeApi.post("/api/instances/${NodeApi.encode(server.id)}/console",
                        JSONObject().put("line", line))
                }
                command.value = ""
                toast("指令已发送")
            } catch (e: Exception) {
                toast("发送失败：${e.message}")
            }
        }
    }

    Card(
        Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(server.name, style = MaterialTheme.typography.titleMedium)
                    Text("${server.engine} · ${server.version} · ${if (server.running) "运行中" else "已停止"}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                TextButton(onClick = { onOpen(server) }) { Text("管理") }
            }
            Text(preview.value, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace,
                maxLines = 4, modifier = Modifier.fillMaxWidth())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val running = server.running || server.phase == "running"
                ActionChip("启动", ActionTone.Start, active = !running, busy = pending == "start",
                    enabled = pending == null, modifier = Modifier.weight(1f)) { act("start") }
                ActionChip("停止", ActionTone.Stop, active = running, busy = pending == "stop",
                    enabled = pending == null, modifier = Modifier.weight(1f)) { stopConfirm = true }
                ActionChip("重启", ActionTone.Restart, active = running, busy = pending == "restart",
                    enabled = pending == null, modifier = Modifier.weight(1f)) { act("restart") }
            }
            OutlinedTextField(command.value, { command.value = it },
                label = { Text("控制台指令") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Button(onClick = { send() }, Modifier.fillMaxWidth()) { Text("发送") }
        }
    }

    if (stopConfirm) {
        StopConfirmDialog(
            name = server.name,
            onConfirm = {
                stopConfirm = false
                act("stop")
            },
            onDismiss = { stopConfirm = false }
        )
    }
}
