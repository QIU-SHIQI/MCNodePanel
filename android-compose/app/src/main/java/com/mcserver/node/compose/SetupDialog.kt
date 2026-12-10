package com.mcserver.node.compose

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

fun versionList(array: JSONArray?): List<String> {
    if (array == null) return emptyList()
    val rows = mutableListOf<String>()
    for (i in 0 until array.length()) {
        when (val value = array.opt(i)) {
            is String -> if (value.isNotBlank()) rows += value
            is JSONObject -> {
                val text = value.optString("version").ifBlank { value.optString("name") }
                if (text.isNotBlank()) rows += text
            }
        }
    }
    return rows
}

/** 在线搭建 Fabric 服务端：版本选择 + 实时进度 + 日志。 */
@Composable
fun SetupDialog(
    instanceId: String,
    instanceName: String,
    preferredGame: String,
    core: String,
    autoStart: Boolean,
    onDismiss: () -> Unit,
    onFinished: () -> Unit,
    toast: (String) -> Unit
) {
    val scope = rememberCoroutineScope()
    val games = remember { mutableStateListOf<String>() }
    val loaders = remember { mutableStateListOf<String>() }
    val installers = remember { mutableStateListOf<String>() }
    var game by remember { mutableStateOf("") }
    var loader by remember { mutableStateOf("") }
    var installer by remember { mutableStateOf("") }
    var online by remember { mutableStateOf<Boolean?>(null) }
    var note by remember { mutableStateOf("") }
    var task by remember { mutableStateOf("") }
    var progress by remember { mutableIntStateOf(0) }
    var step by remember { mutableStateOf("读取版本列表…") }
    var logs by remember { mutableStateOf("") }
    var state by remember { mutableStateOf("idle") }
    var picker by remember { mutableStateOf<String?>(null) }
    var search by remember { mutableStateOf("") }
    var autoStarted by remember { mutableStateOf(false) }
    val pureJar = !core.equals("fabric", true)
    val coreLabel = when (core.lowercase()) {
        "paper" -> "Paper"
        "purpur" -> "Purpur"
        "vanilla" -> "Vanilla"
        "nukkit" -> "Nukkit（基岩版）"
        "powernukkit" -> "PowerNukkit（基岩版）"
        else -> "Fabric"
    }

    fun appendLog(text: String) {
        if (text.isBlank()) return
        logs = (logs + "\n" + text).trim().takeLast(20000)
    }

    fun start() {
        if (task.isNotBlank() && state != "done" && state != "error") return
        if (game.isBlank() || (!pureJar && (loader.isBlank() || installer.isBlank()))) {
            toast("版本还没读完，请稍候")
            return
        }
        scope.launch {
            try {
                state = "running"
                step = "启动搭建任务"
                progress = 0
                val body = JSONObject()
                    .put("game", game)
                    .put("core", core)
                    .put("loader", loader)
                    .put("installer", installer)
                val data = withContext(Dispatchers.IO) {
                    NodeApi.post("/api/instances/${NodeApi.encode(instanceId)}/setup", body)
                }
                task = data.optString("task")
                appendLog("搭建任务已启动：$task")
            } catch (e: Exception) {
                state = "error"
                step = "启动失败"
                appendLog("错误：${e.message}")
                toast("启动搭建失败：${e.message}")
            }
        }
    }

    LaunchedEffect(instanceId) {
        try {
            val versions = withContext(Dispatchers.IO) { NodeApi.get("/api/setup/versions") }
            games.clear(); games.addAll(versionList(versions.optJSONArray("game")))
            loaders.clear(); loaders.addAll(versionList(versions.optJSONArray("loader")))
            installers.clear(); installers.addAll(versionList(versions.optJSONArray("installer")))
            online = versions.optBoolean("online", false)
            note = versions.optString("note", "")
            game = preferredGame.takeIf { it.isNotBlank() && games.contains(it) }
                ?: versions.optString("default_game").ifBlank { games.firstOrNull().orEmpty() }
            loader = versions.optString("default_loader").ifBlank { loaders.firstOrNull().orEmpty() }
            installer = versions.optString("default_installer").ifBlank { installers.firstOrNull().orEmpty() }
            step = "版本列表已就绪"
            appendLog("共 ${games.size} 个游戏版本 · ${if (online == true) "Fabric 官方实时列表" else "内置兜底列表"}")
            if (note.isNotBlank()) appendLog(note)
        } catch (e: Exception) {
            step = "版本列表读取失败"
            appendLog("错误：${e.message}")
            online = false
        }
    }

    LaunchedEffect(autoStart, games.size) {
        if (autoStart && !autoStarted && games.isNotEmpty()) {
            autoStarted = true
            start()
        }
    }

    LaunchedEffect(task) {
        if (task.isBlank()) return@LaunchedEffect
        while (true) {
            try {
                val data = withContext(Dispatchers.IO) {
                    NodeApi.get("/api/setup/status?task=${NodeApi.encode(task)}")
                }
                progress = data.optInt("progress", progress)
                step = data.optString("step", "搭建中")
                appendLog(data.optString("logs", ""))
                val next = data.optString("state", "running")
                state = next
                if (next == "done") {
                    progress = 100
                    step = "搭建完成"
                    onFinished()
                    toast("搭建完成，可以启动开服了")
                    break
                }
                if (next == "error") {
                    appendLog("失败：${data.optString("error", "未知错误")}")
                    toast("搭建失败：${data.optString("error", "未知错误")}")
                    break
                }
            } catch (e: Exception) {
                appendLog("读取任务状态失败：${e.message}")
            }
            delay(1500)
        }
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false)
    ) {
        Surface(shape = RoundedCornerShape(24.dp), color = MaterialTheme.colorScheme.surface) {
            Column(
                Modifier.fillMaxWidth(0.94f).widthIn(max = 560.dp)
                    .heightIn(max = 560.dp).padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                DialogTitle("在线搭建 · $instanceName", style = MaterialTheme.typography.titleLarge)
                Text("服务端核心：$coreLabel", style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.primary)
                Text(
                    when {
                        online == true -> "网络正常 · 版本列表来自 Fabric 官方"
                        online == false -> "连不上 Fabric 官方，已载入内置版本，仍可尝试搭建"
                        else -> "正在检查网络与版本列表…"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                LinearProgressIndicator(progress = { (progress.coerceIn(0, 100)) / 100f },
                    modifier = Modifier.fillMaxWidth())
                Row(Modifier.fillMaxWidth()) {
                    Text(step, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                    Text("$progress%", style = MaterialTheme.typography.labelLarge)
                }

                OutlinedButton(onClick = { picker = "game"; search = "" }, Modifier.fillMaxWidth()) {
                    Text("游戏版本：${game.ifBlank { "选择" }}")
                }
                if (!pureJar) {
                    OutlinedButton(onClick = { picker = "loader"; search = "" }, Modifier.fillMaxWidth()) {
                        Text("Loader：${loader.ifBlank { "选择" }}")
                    }
                    OutlinedButton(onClick = { picker = "installer"; search = "" }, Modifier.fillMaxWidth()) {
                        Text("Installer：${installer.ifBlank { "选择" }}")
                    }
                }

                Card(
                    Modifier.fillMaxWidth().height(120.dp),
                    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh)
                ) {
                    Text(
                        logs.ifBlank { "搭建日志会显示在这里" },
                        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(10.dp),
                        style = MaterialTheme.typography.bodySmall,
                        fontFamily = FontFamily.Monospace
                    )
                }

                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = onDismiss, Modifier.weight(1f)) { Text("关闭") }
                    Button(
                        onClick = { start() },
                        enabled = games.isNotEmpty() && state != "running",
                        modifier = Modifier.weight(1f)
                    ) {
                        Text(if (state == "running") "搭建中…" else "开始搭建")
                    }
                }
            }
        }
    }

    val selectedType = picker
    if (selectedType != null) {
        val source = when (selectedType) {
            "game" -> games
            "loader" -> loaders
            else -> installers
        }
        val filtered = source.filter { search.isBlank() || it.contains(search, true) }
        AlertDialog(
            onDismissRequest = { picker = null },
            title = {
                DialogTitle(
                    "选择${when (selectedType) { "game" -> "游戏版本"; "loader" -> "Loader"; else -> "Installer" }}",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(search, { search = it }, label = { Text("搜索") },
                        singleLine = true, modifier = Modifier.fillMaxWidth())
                    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 280.dp)) {
                        items(filtered) { value ->
                            TextButton(onClick = {
                                when (selectedType) {
                                    "game" -> game = value
                                    "loader" -> loader = value
                                    else -> installer = value
                                }
                                picker = null
                            }, modifier = Modifier.fillMaxWidth()) { Text(value) }
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { picker = null }) { Text("取消") } }
        )
    }
}
