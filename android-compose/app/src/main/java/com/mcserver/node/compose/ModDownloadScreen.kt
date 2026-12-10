package com.mcserver.node.compose

import androidx.compose.foundation.Image
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.util.concurrent.TimeUnit

private data class ModResult(
    val id: String,
    val title: String,
    val author: String,
    val description: String,
    val iconUrl: String,
    val downloads: Long,
    val follows: Long,
    val updated: String,
    val categories: List<String>,
    val clientSide: String,
    val serverSide: String
)

private data class ModVersion(val id: String, val name: String, val version: String, val filename: String, val url: String)
private data class DownloadTarget(val id: String, val name: String, val engine: String, val modsDir: String)

/** 图标缓存，避免列表滚动时反复下载。 */
private object ModIconCache {
    private val map = HashMap<String, ImageBitmap?>()
    fun get(url: String): ImageBitmap? = map[url]
    fun put(url: String, bitmap: ImageBitmap?) { map[url] = bitmap }
    fun has(url: String): Boolean = map.containsKey(url)
}

private val iconClient = OkHttpClient.Builder()
    .connectTimeout(8, TimeUnit.SECONDS)
    .readTimeout(20, TimeUnit.SECONDS)
    .build()

private val LOADER_NAMES = mapOf(
    "fabric" to "Fabric", "forge" to "Forge", "neoforge" to "NeoForge",
    "quilt" to "Quilt", "liteloader" to "LiteLoader", "rift" to "Rift"
)

@Composable
fun ModDownloadScreen(servers: List<ServerItem>, toast: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val query = remember { mutableStateOf("") }
    val loader = remember { mutableStateOf("fabric") }
    val gameVersion = remember { mutableStateOf("") }
    val results = remember { mutableStateListOf<ModResult>() }
    val hint = remember { mutableStateOf("输入关键词搜索 Modrinth 模组") }
    val selected = remember { mutableStateOf<ModResult?>(null) }
    val versions = remember { mutableStateListOf<ModVersion>() }
    val chosenVersion = remember { mutableStateOf<ModVersion?>(null) }
    val targets = remember { mutableStateListOf<DownloadTarget>() }
    val chosenTarget = remember { mutableStateOf<DownloadTarget?>(null) }
    val targetPath = remember { mutableStateOf("mods") }
    val browseOpen = remember { mutableStateOf(false) }
    val browsePath = remember { mutableStateOf("") }
    val browseItems = remember { mutableStateListOf<Pair<String, Boolean>>() }
    var searching by remember { mutableStateOf(false) }

    fun search() {
        scope.launch {
            searching = true
            hint.value = "搜索中…"
            try {
                val path = "/api/mod-download/search?query=${NodeApi.encode(query.value.trim())}" +
                    "&loader=${NodeApi.encode(loader.value)}&version=${NodeApi.encode(gameVersion.value.trim())}"
                val data = withContext(Dispatchers.IO) { NodeApi.get(path) }
                val rows = data.optJSONArray("mods")
                results.clear()
                if (rows != null) {
                    for (i in 0 until rows.length()) {
                        val row = rows.optJSONObject(i) ?: continue
                        val cats = mutableListOf<String>()
                        row.optJSONArray("categories")?.let { array ->
                            for (j in 0 until array.length()) {
                                val name = array.optString(j)
                                if (name.isNotBlank()) cats += name
                            }
                        }
                        results += ModResult(
                            id = row.optString("id"),
                            title = row.optString("title", row.optString("id")),
                            author = row.optString("author", ""),
                            description = row.optString("description", ""),
                            iconUrl = row.optString("icon_url", ""),
                            downloads = row.optLong("downloads", 0),
                            follows = row.optLong("follows", 0),
                            updated = row.optString("updated", ""),
                            categories = cats,
                            clientSide = row.optString("client_side", ""),
                            serverSide = row.optString("server_side", "")
                        )
                    }
                }
                hint.value = "Modrinth · ${results.size} 个结果"
            } catch (e: Exception) {
                hint.value = "搜索失败：${e.message}"
            } finally {
                searching = false
            }
        }
    }

    fun loadTargets() {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) { NodeApi.get("/api/mod-download/targets") }
                val rows = data.optJSONArray("instances")
                targets.clear()
                if (rows != null) {
                    for (i in 0 until rows.length()) {
                        val row = rows.optJSONObject(i) ?: continue
                        targets += DownloadTarget(
                            id = row.optString("id"), name = row.optString("name"),
                            engine = row.optString("engine", "fabric"),
                            modsDir = row.optString("mods_dir", "mods")
                        )
                    }
                }
                if (chosenTarget.value == null && targets.isNotEmpty()) {
                    chosenTarget.value = targets[0]
                    targetPath.value = targets[0].modsDir
                }
            } catch (e: Exception) { toast("读取下载位置失败：${e.message}") }
        }
    }

    fun loadBrowse(path: String) {
        val target = chosenTarget.value ?: return
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) {
                    NodeApi.get("/api/instances/${NodeApi.encode(target.id)}/files?path=${NodeApi.encode(path)}")
                }
                browsePath.value = data.optString("path", path)
                val rows = data.optJSONArray("items")
                browseItems.clear()
                if (rows != null) {
                    for (i in 0 until rows.length()) {
                        val row = rows.optJSONObject(i) ?: continue
                        if (row.optBoolean("dir", false)) {
                            browseItems += row.optString("path") to true
                        }
                    }
                }
            } catch (e: Exception) { toast("浏览失败：${e.message}") }
        }
    }

    // 进入模组页自动加载一批热门模组，不用先手动点搜索。
    LaunchedEffect(Unit) {
        loadTargets()
        search()
    }

    PullRefreshBox(onRefresh = {
        if (results.isNotEmpty() || query.value.isNotBlank()) search() else loadTargets()
    }) {
    Column(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            OutlinedTextField(query.value, { query.value = it },
                label = { Text("搜索关键词（建议英文，如 sodium）") }, singleLine = true,
                modifier = Modifier.fillMaxWidth())
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                listOf("fabric", "forge", "neoforge", "quilt").forEach { item ->
                    FilterChip(selected = loader.value == item, onClick = { loader.value = item },
                        label = { Text(item) })
                }
            }
            OutlinedTextField(gameVersion.value, { gameVersion.value = it },
                label = { Text("游戏版本（留空不限）") }, singleLine = true,
                modifier = Modifier.fillMaxWidth())
            Button(onClick = { search() }, Modifier.fillMaxWidth(), enabled = !searching) {
                Text(if (searching) "搜索中…" else "搜索")
            }
            Text(hint.value, style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            items(results, key = { it.id }) { result ->
                ModCard(result) {
                    selected.value = result
                    chosenVersion.value = null
                    scope.launch {
                        hint.value = "读取版本中…"
                        try {
                            val path = "/api/mod-download/versions?project=${NodeApi.encode(result.id)}" +
                                "&loader=${NodeApi.encode(loader.value)}&version=${NodeApi.encode(gameVersion.value.trim())}"
                            val data = withContext(Dispatchers.IO) { NodeApi.get(path) }
                            val rows = data.optJSONArray("versions")
                            versions.clear()
                            if (rows != null) {
                                for (i in 0 until rows.length()) {
                                    val row = rows.optJSONObject(i) ?: continue
                                    versions += ModVersion(
                                        id = row.optString("id"), name = row.optString("name"),
                                        version = row.optString("version"),
                                        filename = row.optString("filename"), url = row.optString("url")
                                    )
                                }
                            }
                            if (versions.isNotEmpty()) chosenVersion.value = versions[0]
                            loadTargets()
                            hint.value = "Modrinth · ${results.size} 个结果 · ${versions.size} 个匹配版本"
                        } catch (e: Exception) {
                            hint.value = "读取版本失败：${e.message}"
                        }
                    }
                }
            }
        }
    }
    }

    val current = selected.value
    if (current != null) {
        AlertDialog(
            onDismissRequest = { selected.value = null },
            title = {
                DialogTitle(
                    "安装 · ${current.title}",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("版本", style = MaterialTheme.typography.labelMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        versions.take(6).forEach { version ->
                            FilterChip(
                                selected = chosenVersion.value?.id == version.id,
                                onClick = { chosenVersion.value = version },
                                label = { Text(version.version) }
                            )
                        }
                    }
                    val version = chosenVersion.value
                    Text(if (version == null) "没有匹配版本" else "文件：${version.filename}",
                        style = MaterialTheme.typography.bodySmall)
                    Text("下载到实例", style = MaterialTheme.typography.labelMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        targets.forEach { target ->
                            FilterChip(
                                selected = chosenTarget.value?.id == target.id,
                                onClick = {
                                    chosenTarget.value = target
                                    targetPath.value = target.modsDir
                                },
                                label = { Text(target.name) }
                            )
                        }
                    }
                    OutlinedTextField(targetPath.value, { targetPath.value = it },
                        label = { Text("下载位置（实例内相对路径）") }, singleLine = true,
                        modifier = Modifier.fillMaxWidth())
                    FilledTonalButton(onClick = {
                        browsePath.value = ""
                        browseItems.clear()
                        browseOpen.value = true
                        loadBrowse("")
                    }, Modifier.fillMaxWidth()) { Text("浏览目录") }
                }
            },
            confirmButton = {
                Button(onClick = {
                    val version = chosenVersion.value
                    val target = chosenTarget.value
                    if (version == null || target == null) {
                        toast("请先选择版本和实例"); return@Button
                    }
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.post("/api/mod-download/install", JSONObject()
                                    .put("instance", target.id)
                                    .put("path", targetPath.value.trim().ifBlank { "mods" })
                                    .put("url", version.url)
                                    .put("filename", version.filename))
                            }
                            toast("已下载 ${version.filename} 到 ${target.name}")
                            selected.value = null
                        } catch (e: Exception) { toast("下载失败：${e.message}") }
                    }
                }) { Text("下载安装") }
            },
            dismissButton = { TextButton(onClick = { selected.value = null }) { Text("取消") } }
        )
    }

    if (browseOpen.value) {
        AlertDialog(
            onDismissRequest = { browseOpen.value = false },
            title = {
                DialogTitle(
                    "选择目录 · ${browsePath.value.ifBlank { "/" }}",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    TextButton(onClick = {
                        val parent = browsePath.value.split('/').dropLastWhile { it.isEmpty() }
                            .dropLast(1).joinToString("/")
                        loadBrowse(parent)
                    }) { Text("↑ 返回上级") }
                    browseItems.forEach { (path, _) ->
                        TextButton(onClick = { loadBrowse(path) }) { Text(path.substringAfterLast('/')) }
                    }
                    if (browseItems.isEmpty()) Text("当前目录没有子文件夹")
                }
            },
            confirmButton = {
                Button(onClick = {
                    targetPath.value = browsePath.value.ifBlank { "mods" }
                    browseOpen.value = false
                }) { Text("选择当前目录") }
            },
            dismissButton = { TextButton(onClick = { browseOpen.value = false }) { Text("取消") } }
        )
    }
}

/** 与浏览器端一致的 Modrinth 风格卡片：图标 / 标题+作者 / 描述 / 标签 / 下载量与更新时间 / 安装。 */
@Composable
private fun ModCard(mod: ModResult, onInstall: () -> Unit) {
    Card(
        Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
    ) {
        Row(Modifier.padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            ModIcon(mod.iconUrl)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        mod.title,
                        style = MaterialTheme.typography.titleSmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f)
                    )
                    if (mod.downloads > 0) {
                        Text(
                            "⤓ ${compactCount(mod.downloads)}",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
                if (mod.author.isNotBlank()) {
                    Text("by ${mod.author}", style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (mod.description.isNotBlank()) {
                    Text(mod.description, style = MaterialTheme.typography.bodySmall,
                        maxLines = 2, overflow = TextOverflow.Ellipsis,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    val env = envLabel(mod.clientSide, mod.serverSide)
                    if (env.isNotBlank()) ModChip(env)
                    var categoryCount = 0
                    var loaders = 0
                    mod.categories.forEach { raw ->
                        val loaderName = LOADER_NAMES[raw.lowercase()]
                        if (loaderName != null) {
                            ModChip(loaderName, highlight = true)
                            loaders++
                        } else if (categoryCount < 3) {
                            ModChip(raw)
                            categoryCount++
                        }
                    }
                    if (loaders == 0 && categoryCount == 0 && env.isBlank()) {
                        ModChip("Modrinth")
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    val meta = buildString {
                        if (mod.follows > 0) append("♥ ${compactCount(mod.follows)}")
                        val ago = timeAgo(mod.updated)
                        if (ago.isNotBlank()) {
                            if (isNotEmpty()) append(" · ")
                            append(ago)
                        }
                    }
                    Text(meta, style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f))
                    FilledTonalButton(onClick = onInstall) { Text("安装") }
                }
            }
        }
    }
}

@Composable
private fun ModChip(text: String, highlight: Boolean = false) {
    Surface(
        shape = RoundedCornerShape(999.dp),
        color = if (highlight) MaterialTheme.colorScheme.primaryContainer
        else MaterialTheme.colorScheme.surfaceContainerHighest
    ) {
        Text(
            text,
            style = MaterialTheme.typography.labelSmall,
            color = if (highlight) MaterialTheme.colorScheme.onPrimaryContainer
            else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp)
        )
    }
}

@Composable
private fun ModIcon(url: String) {
    var bitmap by remember(url) { mutableStateOf(ModIconCache.get(url)) }
    LaunchedEffect(url) {
        if (url.isBlank() || ModIconCache.has(url)) {
            bitmap = ModIconCache.get(url)
            return@LaunchedEffect
        }
        val loaded = withContext(Dispatchers.IO) {
            runCatching {
                val request = Request.Builder().url(url).build()
                iconClient.newCall(request).execute().use { response ->
                    val bytes = response.body?.bytes() ?: return@use null
                    android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
                }
            }.getOrNull()
        }
        ModIconCache.put(url, loaded)
        bitmap = loaded
    }
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
        modifier = Modifier.size(56.dp)
    ) {
        val image = bitmap
        if (image != null) {
            Image(image, contentDescription = null, modifier = Modifier.fillMaxSize(),
                contentScale = ContentScale.Crop)
        } else {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text("M", style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

private fun envLabel(client: String, server: String): String {
    val hasClient = client.isNotBlank() && client != "unsupported"
    val hasServer = server.isNotBlank() && server != "unsupported"
    return when {
        hasClient && hasServer -> "Client or server"
        hasClient -> "Client"
        hasServer -> "Server"
        else -> ""
    }
}

private fun compactCount(value: Long): String = when {
    value >= 100_000_000 -> String.format("%.2f亿", value / 100_000_000.0).trimEnd('0').trimEnd('.')
    value >= 10_000 -> String.format("%.2f万", value / 10_000.0).trimEnd('0').trimEnd('.')
    else -> value.toString()
}

/** ISO 时间转「x 分钟前 / 天前」，与浏览器端一致。 */
private fun timeAgo(iso: String): String {
    if (iso.isBlank()) return ""
    val stamp = runCatching {
        java.time.Instant.parse(iso).toEpochMilli()
    }.getOrElse { return "" }
    val diff = ((System.currentTimeMillis() - stamp) / 1000).coerceAtLeast(0)
    return when {
        diff < 3600 -> "${maxOf(1, diff / 60)} 分钟前"
        diff < 86400 -> "${diff / 3600} 小时前"
        diff < 86400 * 30 -> "${diff / 86400} 天前"
        diff < 86400L * 365 -> "${diff / (86400 * 30)} 个月前"
        else -> "${diff / (86400L * 365)} 年前"
    }
}
