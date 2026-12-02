package com.mcserver.node.compose

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * 新建实例：与浏览器面板「新建实例」表单一致的完整字段。
 * 基础信息 / 版本与运行时 / 世界与玩法 / 网络与选项 / 存放路径。
 */
@Composable
fun CreateServerDialog(
    gameVersions: List<String>,
    onDismiss: () -> Unit,
    onCreate: (JSONObject) -> Unit,
    toast: (String) -> Unit
) {
    val scope = rememberCoroutineScope()

    var name by remember { mutableStateOf("我的世界") }
    var engine by remember { mutableStateOf("fabric") }
    var game by remember { mutableStateOf(gameVersions.firstOrNull().orEmpty()) }
    var java by remember { mutableStateOf("0") }
    var motd by remember { mutableStateOf("A MC Node Server") }
    var mode by remember { mutableStateOf("survival") }
    var difficulty by remember { mutableStateOf("easy") }
    var maxPlayers by remember { mutableStateOf("20") }
    var viewDistance by remember { mutableStateOf("10") }
    var port by remember { mutableStateOf("") }
    var portHint by remember { mutableStateOf("留空则自动随机分配未占用端口") }
    var portOk by remember { mutableStateOf<Boolean?>(null) }
    var onlineMode by remember { mutableStateOf(false) }
    var autostart by remember { mutableStateOf(false) }
    var storage by remember { mutableStateOf("default") }
    var customPath by remember { mutableStateOf("") }
    var externalDir by remember { mutableStateOf("") }
    var versionOpen by remember { mutableStateOf(false) }
    var versionSearch by remember { mutableStateOf("") }
    var storageHint by remember {
        mutableStateOf("实例文件将放在节点数据目录下的 <实例ID>/ 子目录（应用私有目录，最稳妥）。")
    }
    val context = LocalContext.current
    var allFilesGranted by remember { mutableStateOf(hasAllFilesAccess()) }

    val isJava = engine != "horizon"

    LaunchedEffect(gameVersions) {
        if (game.isBlank() || !gameVersions.contains(game)) {
            game = gameVersions.firstOrNull().orEmpty()
        }
    }

    LaunchedEffect(Unit) {
        externalDir = runCatching {
            withContext(Dispatchers.IO) { NodeApi.get("/api/storage-roots") }.optString("external")
        }.getOrDefault("")
    }

    // 端口可用性检测
    LaunchedEffect(port) {
        val text = port.trim()
        if (text.isEmpty()) {
            portOk = null
            portHint = "留空则自动随机分配未占用端口"
            return@LaunchedEffect
        }
        val value = text.toIntOrNull()
        if (value == null || value < 1 || value > 65535) {
            portOk = false
            portHint = "端口必须在 1-65535 之间"
            return@LaunchedEffect
        }
        portHint = "检测中…"
        portOk = runCatching {
            withContext(Dispatchers.IO) { NodeApi.get("/api/ports/check?port=$value") }
                .optBoolean("available", true)
        }.getOrNull()
        portHint = when (portOk) {
            true -> "端口 $value 可用"
            false -> "端口 $value 已被占用，请换一个"
            null -> "无法检测，留空则由节点自动分配"
        }
    }

    LaunchedEffect(storage) {
        while (storage == "shared" && !allFilesGranted) {
            allFilesGranted = hasAllFilesAccess()
            kotlinx.coroutines.delay(700)
        }
    }

    LaunchedEffect(storage) {
        storageHint = when (storage) {
            "external" -> "实例文件将放在应用外部私有目录（卸载应用后可保留，需系统支持）。"
            "shared" -> "实例文件将放在手机共享存储 /storage/emulated/0/MCNode/<实例ID>/，可用文件管理器直接查看。"
            "custom" -> "填写父目录后，实例文件会创建在 <父目录>/<实例ID>/；必须在节点目录、应用外部目录或手机共享存储内。"
            else -> "实例文件将放在节点数据目录下的 <实例ID>/ 子目录（应用私有目录，最稳妥）。"
        }
    }

    fun submit() {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) {
            toast("请填写实例名称")
            return
        }
        val portText = port.trim()
        val gamePort = if (portText.isEmpty()) 0 else (portText.toIntOrNull() ?: -1)
        if (portText.isNotEmpty() && (gamePort < 1 || gamePort > 65535)) {
            toast("游戏端口必须在 1-65535 之间，留空则自动分配")
            return
        }
        if (storage == "shared" && !hasAllFilesAccess()) {
            toast("请先授予「所有文件访问权限」，或改选应用外部目录")
            openAllFilesSettings(context)
            return
        }
        val storageDir = when (storage) {
            "shared" -> "/storage/emulated/0/MCNode"
            "external" -> externalDir
            "custom" -> customPath.trim()
            else -> ""
        }
        if (storageDir.contains("..") || storageDir.contains("\\")) {
            toast("存放路径不能包含 .. 或反斜杠")
            return
        }
        val body = JSONObject().apply {
            put("name", trimmed)
            put("motd", motd.trim().ifBlank { trimmed })
            put("game_mode", mode)
            put("difficulty", difficulty)
            put("max_players", maxPlayers.toIntOrNull() ?: 20)
            put("view_distance", viewDistance.toIntOrNull() ?: 10)
            put("online_mode", onlineMode)
            put("autostart", autostart)
            put("game_port", gamePort)
            put("engine", engine)
            put("game_version", game.ifBlank { "1.21.1" })
            if (isJava) put("java_version", java.toIntOrNull() ?: 0)
            if (storageDir.isNotBlank()) put("storage_dir", storageDir)
        }
        onCreate(body)
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false)
    ) {
        Surface(
            shape = MaterialTheme.shapes.extraLarge,
            color = MaterialTheme.colorScheme.surface,
            modifier = Modifier.fillMaxWidth(0.94f).widthIn(max = 620.dp).heightIn(max = 760.dp)
        ) {
            Column(Modifier.fillMaxSize()) {
                Row(
                    Modifier.fillMaxWidth().padding(start = 18.dp, end = 10.dp, top = 12.dp, bottom = 10.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text("新建实例", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                    TextButton(onClick = onDismiss) { Text("关闭") }
                }
                HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)

                Column(
                    Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    // ---------- 基础信息 ----------
                    FormSection("基础信息") {
                        OutlinedTextField(
                            name, { name = it },
                            label = { Text("实例名称") }, singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        Text("引擎类型", style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Row(
                            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            listOf(
                                "fabric" to "Fabric",
                                "paper" to "Paper",
                                "purpur" to "Purpur",
                                "vanilla" to "Vanilla",
                                "horizon" to "Horizon"
                            ).forEach { (key, label) ->
                                FilterChip(
                                    selected = engine == key,
                                    onClick = { engine = key },
                                    label = { Text(label) }
                                )
                            }
                        }
                        Text(
                            if (isJava) {
                                "Java 版可选 Fabric / Paper / Purpur / Vanilla，创建后自动在线搭建并下载服务端；也可以自己把电脑上装好的整份服务端上传进来。"
                            } else {
                                "Rust(Horizon) 引擎使用随包 26.3 预编译产物与预置世界，创建后可直接启动。"
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }

                    // ---------- 版本与运行时 ----------
                    FormSection("版本与运行时") {
                        OutlinedButton(
                            onClick = { versionOpen = !versionOpen; versionSearch = "" },
                            modifier = Modifier.fillMaxWidth(),
                            contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp)
                        ) {
                            Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.Start) {
                                Text("游戏版本", style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                                Text(
                                    game.ifBlank { "读取版本列表…" },
                                    style = MaterialTheme.typography.bodyMedium
                                )
                            }
                        }
                        if (versionOpen) {
                            OutlinedTextField(
                                versionSearch, { versionSearch = it },
                                label = { Text("搜索版本：1.21 / 26.3 / snapshot") },
                                singleLine = true, modifier = Modifier.fillMaxWidth()
                            )
                            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 220.dp)) {
                                val list = gameVersions.filter {
                                    versionSearch.isBlank() || it.contains(versionSearch, true)
                                }
                                items(list) { value ->
                                    TextButton(
                                        onClick = { game = value; versionOpen = false },
                                        modifier = Modifier.fillMaxWidth()
                                    ) {
                                        Text(
                                            value,
                                            modifier = Modifier.fillMaxWidth(),
                                            style = MaterialTheme.typography.bodyMedium
                                        )
                                    }
                                }
                            }
                        }
                        FieldSelect(
                            label = "Java 版本",
                            value = javaLabel(java),
                            options = listOf(
                                "0" to "自动（按游戏版本匹配）",
                                "17" to "Java 17",
                                "21" to "Java 21",
                                "25" to "Java 25"
                            ),
                            enabled = isJava,
                            onPick = { java = it }
                        )
                    }

                    // ---------- 世界与玩法 ----------
                    FormSection("世界与玩法") {
                        OutlinedTextField(
                            motd, { motd = it },
                            label = { Text("MOTD（服务器列表显示的名称）") }, singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        FieldSelect(
                            label = "游戏模式",
                            value = modeLabel(mode),
                            options = listOf(
                                "survival" to "survival（生存）",
                                "creative" to "creative（创造）",
                                "adventure" to "adventure（冒险）",
                                "spectator" to "spectator（旁观）",
                                "hardcore" to "hardcore（极限 · 死亡即旁观）"
                            ),
                            onPick = { mode = it }
                        )
                        FieldSelect(
                            label = "难度",
                            value = difficultyLabel(difficulty),
                            options = listOf(
                                "peaceful" to "peaceful（和平 · 不刷怪）",
                                "easy" to "easy（简单）",
                                "normal" to "normal（普通）",
                                "hard" to "hard（困难）"
                            ),
                            onPick = { difficulty = it }
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            OutlinedTextField(
                                maxPlayers, { maxPlayers = it.filter { c -> c.isDigit() } },
                                label = { Text("人数上限") }, singleLine = true,
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                modifier = Modifier.weight(1f)
                            )
                            OutlinedTextField(
                                viewDistance, { viewDistance = it.filter { c -> c.isDigit() } },
                                label = { Text("视距") }, singleLine = true,
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                modifier = Modifier.weight(1f)
                            )
                        }
                    }

                    // ---------- 网络与选项 ----------
                    FormSection("网络与选项") {
                        Row(verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(
                                port, { port = it.filter { c -> c.isDigit() } },
                                label = { Text("游戏端口") }, singleLine = true,
                                placeholder = { Text("留空 = 自动随机") },
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                modifier = Modifier.weight(1f)
                            )
                            OutlinedButton(onClick = {
                                scope.launch {
                                    runCatching {
                                        val data = withContext(Dispatchers.IO) { NodeApi.get("/api/ports/random") }
                                        port = data.optInt("port", 0).toString()
                                    }.onFailure { toast("随机端口失败：${it.message}") }
                                }
                            }) { Text("随机") }
                        }
                        Text(
                            portHint,
                            style = MaterialTheme.typography.bodySmall,
                            color = when (portOk) {
                                true -> MaterialTheme.colorScheme.primary
                                false -> MaterialTheme.colorScheme.error
                                else -> MaterialTheme.colorScheme.onSurfaceVariant
                            }
                        )
                        CheckRow("正版验证 (online-mode)", onlineMode) { onlineMode = it }
                        CheckRow("随节点自启", autostart) { autostart = it }
                    }

                    // ---------- 存放路径 ----------
                    FormSection("存放路径") {
                        FieldSelect(
                            label = "存储位置",
                            value = storageLabel(storage),
                            options = buildList {
                                add("default" to "应用私有目录（默认，推荐）")
                                if (externalDir.isNotBlank()) add("external" to "应用外部目录（卸载可保留）")
                                add("shared" to "手机共享存储（/storage/emulated/0/MCNode）")
                                add("custom" to "自定义路径…")
                            },
                            onPick = { storage = it }
                        )
                        if (storage == "custom") {
                            OutlinedTextField(
                                customPath, { customPath = it },
                                label = { Text("自定义父目录") },
                                placeholder = { Text("例如 /storage/emulated/0/MyServers") },
                                singleLine = true,
                                modifier = Modifier.fillMaxWidth()
                            )
                        }
                        if (storage == "shared" && !allFilesGranted) {
                            Text(
                                "系统限制：写入 /storage/emulated/0 需要「所有文件访问权限」，否则创建会失败。",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.error
                            )
                            OutlinedButton(
                                onClick = { openAllFilesSettings(context) },
                                modifier = Modifier.fillMaxWidth()
                            ) { Text("去授予所有文件访问权限") }
                        }
                        Text(
                            storageHint,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }

                HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                Row(
                    Modifier.fillMaxWidth().padding(14.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    TextButton(onClick = onDismiss) { Text("取消") }
                    Button(onClick = { submit() }) { Text("创建实例") }
                }
            }
        }
    }
}

@Composable
private fun FormSection(title: String, content: @Composable ColumnScope.() -> Unit) {
    Card(
        Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(title, style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.primary)
            content()
        }
    }
}

@Composable
private fun CheckRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Checkbox(checked, onCheckedChange = onChange)
        Text(label, style = MaterialTheme.typography.bodyMedium,
            modifier = Modifier.padding(start = 2.dp))
    }
}

@Composable
private fun FieldSelect(
    label: String,
    value: String,
    options: List<Pair<String, String>>,
    enabled: Boolean = true,
    onPick: (String) -> Unit
) {
    var open by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxWidth()) {
        OutlinedButton(
            onClick = { if (enabled) open = true },
            enabled = enabled,
            modifier = Modifier.fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp)
        ) {
            Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.Start) {
                Text(label, style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(value, style = MaterialTheme.typography.bodyMedium,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { (key, text) ->
                DropdownMenuItem(
                    text = { Text(text) },
                    onClick = { onPick(key); open = false }
                )
            }
        }
    }
}

private fun javaLabel(value: String): String = when (value) {
    "17" -> "Java 17"
    "21" -> "Java 21"
    "25" -> "Java 25"
    else -> "自动（按游戏版本匹配）"
}

private fun difficultyLabel(value: String): String = when (value) {
    "normal" -> "normal（普通）"
    "hard" -> "hard（困难）"
    "peaceful" -> "peaceful（和平 · 不刷怪）"
    else -> "easy（简单）"
}

private fun modeLabel(value: String): String = when (value) {
    "creative" -> "creative（创造）"
    "adventure" -> "adventure（冒险）"
    "spectator" -> "spectator（旁观）"
    "hardcore" -> "hardcore（极限 · 死亡即旁观）"
    else -> "survival（生存）"
}

private fun storageLabel(value: String): String = when (value) {
    "external" -> "应用外部目录（卸载可保留）"
    "shared" -> "手机共享存储（/storage/emulated/0/MCNode）"
    "custom" -> "自定义路径…"
    else -> "应用私有目录（默认，推荐）"
}

/** Android 11+ 写共享存储需要 MANAGE_EXTERNAL_STORAGE。 */
fun hasAllFilesAccess(): Boolean =
    android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.R ||
        android.os.Environment.isExternalStorageManager()

fun openAllFilesSettings(context: android.content.Context) {
    runCatching {
        val intent = if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.R) {
            android.content.Intent(
                android.provider.Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                android.net.Uri.parse("package:${context.packageName}")
            )
        } else {
            android.content.Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                android.net.Uri.parse("package:${context.packageName}"))
        }
        context.startActivity(intent)
    }
}
