package com.mcserver.node.compose

import android.app.DownloadManager
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.util.Base64
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

private data class FileEntry(val name: String, val path: String, val dir: Boolean, val size: Long)
private data class ModEntry(val file: String, val id: String, val size: Long, val isMod: Boolean, val enabled: Boolean)
private data class BackupEntry(val id: String, val name: String, val mode: String, val note: String, val size: Long)
private data class ConfigField(
    val key: String, val label: String, val type: String, val value: Any?, val original: Any?, val options: List<String>
)

private fun joinPath(dir: String, name: String): String =
    if (dir.isBlank()) name else "$dir/$name"

@Composable
fun FilesTab(item: ServerItem, toast: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val base = "${instanceBase(item)}/files"
    val apiBase = instanceBase(item)
    val path = remember { mutableStateOf("") }
    val entries = remember { mutableStateListOf<FileEntry>() }
    val selected = remember { mutableStateListOf<String>() }
    val editorPath = remember { mutableStateOf<String?>(null) }
    val editorText = remember { mutableStateOf("") }
    val newItem = remember { mutableStateOf<Boolean?>(null) }
    val newName = remember { mutableStateOf("") }
    val renameTarget = remember { mutableStateOf<String?>(null) }
    val renameValue = remember { mutableStateOf("") }
    val archiveName = remember { mutableStateOf("archive.zip") }
    val showCompress = remember { mutableStateOf(false) }
    val uploadTarget = remember { mutableStateOf("") }

    fun load(next: String = path.value) {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) {
                    NodeApi.get("$base?path=${NodeApi.encode(next)}")
                }
                path.value = data.optString("path", next)
                val rows = data.optJSONArray("items")
                entries.clear()
                selected.clear()
                if (rows != null) {
                    for (i in 0 until rows.length()) {
                        val row = rows.optJSONObject(i) ?: continue
                        entries += FileEntry(
                            name = row.optString("name"),
                            path = row.optString("path"),
                            dir = row.optBoolean("dir", false),
                            size = row.optLong("size", 0)
                        )
                    }
                }
            } catch (e: Exception) {
                toast("读取目录失败：${e.message}")
            }
        }
    }

    fun toggleSelect(entry: FileEntry) {
        if (selected.contains(entry.path)) selected.remove(entry.path) else selected.add(entry.path)
    }

    suspend fun readBytes(uri: Uri): Pair<String, String> {
        val name = context.contentResolver.query(uri, null, null, null, null)?.use { cursor ->
            val index = cursor.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
            if (index >= 0 && cursor.moveToFirst()) cursor.getString(index) else "upload.bin"
        } ?: "upload.bin"
        val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: byteArrayOf()
        return name to Base64.encodeToString(bytes, Base64.NO_WRAP)
    }

    val uploadLauncher = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            try {
                val (name, data) = withContext(Dispatchers.IO) { readBytes(uri) }
                val target = joinPath(uploadTarget.value, name)
                withContext(Dispatchers.IO) {
                    NodeApi.post("$apiBase/upload", JSONObject().put("path", target).put("data", data))
                }
                toast("已上传 $name")
                load(uploadTarget.value)
            } catch (e: Exception) {
                toast("上传失败：${e.message}")
            }
        }
    }

    fun download(name: String, url: String) {
        try {
            val request = DownloadManager.Request(Uri.parse(url))
                .setTitle(name)
                .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                .setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name)
            (context.getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager).enqueue(request)
            toast("已加入下载队列：$name")
        } catch (e: Exception) {
            toast("下载失败：${e.message}")
        }
    }

    LaunchedEffect(item.id) { load("") }

    Column(Modifier.fillMaxWidth()) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            modifier = Modifier.padding(8.dp).horizontalScroll(rememberScrollState())
        ) {
            FilledTonalButton(onClick = {
                val parent = path.value.split('/').dropLastWhile { it.isEmpty() }.dropLast(1).joinToString("/")
                load(parent)
            }) { Text("上级") }
            FilledTonalButton(onClick = { load() }) { Text("刷新") }
            FilledTonalButton(onClick = {
                uploadTarget.value = path.value
                uploadLauncher.launch("*/*")
            }) { Text("上传") }
            FilledTonalButton(onClick = { newItem.value = true; newName.value = "" }) { Text("新建") }
        }
        Text("当前：${path.value.ifBlank { "/" }}　文件夹双击进入，单击勾选",
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 12.dp))
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            items(entries, key = { it.path }) { entry ->
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 6.dp)
                        .pointerInput(entry.path) {
                            detectTapGestures(
                                onTap = { toggleSelect(entry) },
                                onDoubleTap = {
                                    if (entry.dir) load(entry.path) else {
                                        scope.launch {
                                            try {
                                                val result = withContext(Dispatchers.IO) {
                                                    NodeApi.get("$apiBase/file?path=${NodeApi.encode(entry.path)}")
                                                }
                                                editorPath.value = entry.path
                                                editorText.value = result.optString("content", "")
                                            } catch (e: Exception) { toast("读取失败：${e.message}") }
                                        }
                                    }
                                }
                            )
                        },
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Checkbox(selected.contains(entry.path), onCheckedChange = { toggleSelect(entry) })
                    Text(if (entry.dir) "📁" else "📄")
                    Text(entry.name, Modifier.weight(1f).padding(start = 8.dp),
                        style = MaterialTheme.typography.bodyMedium)
                    if (!entry.dir) {
                        Text(formatBytes(entry.size), style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                        TextButton(onClick = {
                            download(entry.name,
                                "${NodeApi.base}$apiBase/download?path=${NodeApi.encode(entry.path)}")
                        }) { Text("下载") }
                    }
                    TextButton(onClick = { renameTarget.value = entry.path; renameValue.value = entry.name }) {
                        Text("改名")
                    }
                }
            }
        }
        if (selected.isNotEmpty()) {
            Row(Modifier.fillMaxWidth().padding(8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("已选 ${selected.size} 项", Modifier.weight(1f))
                FilledTonalButton(onClick = { showCompress.value = true }) { Text("压缩") }
                FilledTonalButton(onClick = {
                    scope.launch {
                        selected.toList().forEach { target ->
                            try {
                                withContext(Dispatchers.IO) {
                                    NodeApi.delete("$apiBase/file", JSONObject().put("path", target))
                                }
                            } catch (e: Exception) { toast("删除失败：${e.message}") }
                        }
                        toast("已删除 ${selected.size} 项")
                        load()
                    }
                }) { Text("删除") }
            }
        }
    }

    val editing = editorPath.value
    if (editing != null) {
        AlertDialog(
            onDismissRequest = { editorPath.value = null },
            title = {
                DialogTitle(
                    editing,
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                OutlinedTextField(editorText.value, { editorText.value = it },
                    label = { Text("文件内容") }, modifier = Modifier.fillMaxWidth(),
                    minLines = 8, maxLines = 16)
            },
            confirmButton = {
                Button(onClick = {
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.put("$apiBase/file", JSONObject()
                                    .put("path", editing).put("content", editorText.value))
                            }
                            toast("已保存"); editorPath.value = null; load()
                        } catch (e: Exception) { toast("保存失败：${e.message}") }
                    }
                }) { Text("保存") }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = {
                        scope.launch {
                            try {
                                withContext(Dispatchers.IO) {
                                    NodeApi.delete("$apiBase/file", JSONObject().put("path", editing))
                                }
                                toast("已删除"); editorPath.value = null; load()
                            } catch (e: Exception) { toast("删除失败：${e.message}") }
                        }
                    }) { Text("删除") }
                    TextButton(onClick = { editorPath.value = null }) { Text("取消") }
                }
            }
        )
    }

    val creating = newItem.value
    if (creating != null) {
        AlertDialog(
            onDismissRequest = { newItem.value = null },
            title = {
                DialogTitle(
                    if (creating) "新建文件夹" else "新建文件",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                OutlinedTextField(newName.value, { newName.value = it },
                    label = { Text("名称") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            },
            confirmButton = {
                Button(onClick = {
                    val name = newName.value.trim()
                    if (name.isBlank()) return@Button
                    val full = joinPath(path.value, name)
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                if (creating) NodeApi.post("$apiBase/mkdir", JSONObject().put("path", full))
                                else NodeApi.put("$apiBase/file", JSONObject().put("path", full).put("content", ""))
                            }
                            toast("已创建"); newItem.value = null; load()
                        } catch (e: Exception) { toast("创建失败：${e.message}") }
                    }
                }) { Text("创建") }
            },
            dismissButton = { TextButton(onClick = { newItem.value = null }) { Text("取消") } }
        )
    }

    val renaming = renameTarget.value
    if (renaming != null) {
        AlertDialog(
            onDismissRequest = { renameTarget.value = null },
            title = {
                DialogTitle(
                    "重命名",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                OutlinedTextField(renameValue.value, { renameValue.value = it },
                    label = { Text("新名称") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            },
            confirmButton = {
                Button(onClick = {
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.post("$apiBase/rename", JSONObject()
                                    .put("path", renaming).put("name", renameValue.value.trim()))
                            }
                            toast("已重命名"); renameTarget.value = null; load()
                        } catch (e: Exception) { toast("失败：${e.message}") }
                    }
                }) { Text("确定") }
            },
            dismissButton = { TextButton(onClick = { renameTarget.value = null }) { Text("取消") } }
        )
    }

    if (showCompress.value) {
        AlertDialog(
            onDismissRequest = { showCompress.value = false },
            title = {
                DialogTitle(
                    "压缩选中文件",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                OutlinedTextField(archiveName.value, { archiveName.value = it },
                    label = { Text("压缩包名称") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            },
            confirmButton = {
                Button(onClick = {
                    scope.launch {
                        try {
                            val names = JSONArray()
                            selected.forEach { names.put(it.substringAfterLast('/')) }
                            withContext(Dispatchers.IO) {
                                NodeApi.post("$apiBase/compress", JSONObject()
                                    .put("dir", path.value).put("names", names)
                                    .put("name", archiveName.value.trim()))
                            }
                            toast("压缩完成"); showCompress.value = false; load()
                        } catch (e: Exception) { toast("压缩失败：${e.message}") }
                    }
                }) { Text("压缩") }
            },
            dismissButton = { TextButton(onClick = { showCompress.value = false }) { Text("取消") } }
        )
    }
}

private fun instanceBase(item: ServerItem) = "/api/instances/${NodeApi.encode(item.id)}"

@Composable
fun ModsTab(item: ServerItem, toast: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val base = instanceBase(item)
    val mods = remember { mutableStateListOf<ModEntry>() }
    val info = remember { mutableStateOf("读取中…") }

    fun load() {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) { NodeApi.get("$base/mods") }
                val rows = data.optJSONArray("mods")
                mods.clear()
                if (rows != null) {
                    for (i in 0 until rows.length()) {
                        val row = rows.optJSONObject(i) ?: continue
                        mods += ModEntry(
                            file = row.optString("file"), id = row.optString("id"),
                            size = row.optLong("size", 0), isMod = row.optBoolean("is_mod", false),
                            enabled = row.optBoolean("enabled", true)
                        )
                    }
                }
                info.value = "${data.optString("dir", "horizon-mods")} · ${mods.size} 个文件 · 开关表 ${data.optString("index", "horizon-mods.txt")}"
            } catch (e: Exception) { info.value = "读取失败：${e.message}" }
        }
    }

    val uploadLauncher = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            try {
                val name = context.contentResolver.query(uri, null, null, null, null)?.use { cursor ->
                    val index = cursor.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
                    if (index >= 0 && cursor.moveToFirst()) cursor.getString(index) else "mod.hmod"
                } ?: "mod.hmod"
                val bytes = withContext(Dispatchers.IO) {
                    context.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: byteArrayOf()
                }
                val data = Base64.encodeToString(bytes, Base64.NO_WRAP)
                withContext(Dispatchers.IO) {
                    NodeApi.post("$base/mods", JSONObject().put("name", name).put("data", data).put("enabled", true))
                }
                toast("已安装 $name")
                load()
            } catch (e: Exception) { toast("上传失败：${e.message}") }
        }
    }

    LaunchedEffect(item.id) { load() }

    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.padding(8.dp).horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilledTonalButton(onClick = { uploadLauncher.launch("*/*") }) { Text("上传Mods") }
            FilledTonalButton(onClick = { load() }) { Text("刷新") }
        }
        Text(info.value, style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = 12.dp))
        LazyColumn(Modifier.weight(1f).fillMaxWidth()) {
            items(mods, key = { it.file }) { mod ->
                Row(Modifier.fillMaxWidth().padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(if (mod.isMod) "🧩" else "📄")
                    Column(Modifier.weight(1f).padding(start = 8.dp)) {
                        Text(mod.file, style = MaterialTheme.typography.bodyMedium)
                        Text(formatBytes(mod.size), style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    if (mod.isMod) {
                        Switch(mod.enabled, onCheckedChange = {
                            scope.launch {
                                try {
                                    withContext(Dispatchers.IO) {
                                        NodeApi.put("$base/mods", JSONObject()
                                            .put("file", mod.file).put("enabled", it))
                                    }
                                    toast("已保存，重启实例后生效"); load()
                                } catch (e: Exception) { toast("失败：${e.message}") }
                            }
                        })
                    }
                    TextButton(onClick = {
                        scope.launch {
                            try {
                                withContext(Dispatchers.IO) {
                                    NodeApi.delete("$base/mods", JSONObject().put("file", mod.file))
                                }
                                toast("已删除"); load()
                            } catch (e: Exception) { toast("失败：${e.message}") }
                        }
                    }) { Text("删除") }
                }
            }
        }
    }
}

@Composable
fun BackupsTab(item: ServerItem, toast: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val base = instanceBase(item)
    val items = remember { mutableStateListOf<BackupEntry>() }
    val info = remember { mutableStateOf("读取中…") }
    val createOpen = remember { mutableStateOf(false) }
    val backupName = remember { mutableStateOf("") }
    val backupMode = remember { mutableStateOf("full") }
    val backupNote = remember { mutableStateOf("") }

    fun load() {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) { NodeApi.get("$base/backups") }
                val rows = data.optJSONArray("items")
                items.clear()
                if (rows != null) {
                    for (i in 0 until rows.length()) {
                        val row = rows.optJSONObject(i) ?: continue
                        items += BackupEntry(
                            id = row.optString("id"), name = row.optString("name", row.optString("id")),
                            mode = row.optString("mode", ""), note = row.optString("note", ""),
                            size = row.optLong("size", 0)
                        )
                    }
                }
                info.value = "${items.size} 份 · 共 ${formatBytes(data.optLong("total_size", 0))}"
            } catch (e: Exception) { info.value = "读取失败：${e.message}" }
        }
    }

    LaunchedEffect(item.id) { load() }

    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.padding(8.dp).horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilledTonalButton(onClick = { createOpen.value = true }) { Text("立即备份") }
            FilledTonalButton(onClick = { load() }) { Text("刷新") }
        }
        Text(info.value, style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = 12.dp))
        LazyColumn(Modifier.weight(1f).fillMaxWidth()) {
            items(items, key = { it.id }) { backup ->
                Column(Modifier.fillMaxWidth().padding(12.dp)) {
                    Text(backup.name, style = MaterialTheme.typography.titleSmall)
                    Text("${backup.mode} · ${formatBytes(backup.size)} ${if (backup.note.isNotBlank()) " · ${backup.note}" else ""}",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        Button(onClick = {
                            scope.launch {
                                try {
                                    withContext(Dispatchers.IO) {
                                        NodeApi.post("$base/backups/${NodeApi.encode(backup.id)}/restore",
                                            JSONObject().put("safety_backup", true).put("keep_running", false))
                                    }
                                    toast("回档已开始"); load()
                                } catch (e: Exception) { toast("回档失败：${e.message}") }
                            }
                        }) { Text("回档") }
                        TextButton(onClick = {
                            try {
                                val request = DownloadManager.Request(Uri.parse(
                                    "${NodeApi.base}$base/backups/${NodeApi.encode(backup.id)}/download"))
                                    .setTitle(backup.name)
                                    .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                                    .setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, "${backup.name}.zip")
                                (context.getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager).enqueue(request)
                                toast("已加入下载队列")
                            } catch (e: Exception) { toast("下载失败：${e.message}") }
                        }) { Text("下载") }
                        TextButton(onClick = {
                            scope.launch {
                                try {
                                    withContext(Dispatchers.IO) {
                                        NodeApi.delete("$base/backups/${NodeApi.encode(backup.id)}")
                                    }
                                    toast("已删除"); load()
                                } catch (e: Exception) { toast("失败：${e.message}") }
                            }
                        }) { Text("删除") }
                    }
                }
            }
        }
    }

    if (createOpen.value) {
        AlertDialog(
            onDismissRequest = { createOpen.value = false },
            title = {
                DialogTitle(
                    "立即备份",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(backupName.value, { backupName.value = it },
                        label = { Text("备份名称（留空自动生成）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf("full", "world", "config").forEach { mode ->
                            androidx.compose.material3.FilterChip(
                                selected = backupMode.value == mode,
                                onClick = { backupMode.value = mode },
                                label = { Text(mode) }
                            )
                        }
                    }
                    OutlinedTextField(backupNote.value, { backupNote.value = it },
                        label = { Text("备注") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                }
            },
            confirmButton = {
                Button(onClick = {
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.post("$base/backups", JSONObject()
                                    .put("name", backupName.value.trim())
                                    .put("mode", backupMode.value)
                                    .put("note", backupNote.value.trim())
                                    .put("keep_running", true))
                            }
                            toast("备份已开始"); createOpen.value = false; load()
                        } catch (e: Exception) { toast("失败：${e.message}") }
                    }
                }) { Text("开始") }
            },
            dismissButton = { TextButton(onClick = { createOpen.value = false }) { Text("取消") } }
        )
    }
}

@Composable
fun InstanceConfigTab(item: ServerItem, toast: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val base = instanceBase(item)
    val fields = remember { mutableStateListOf<ConfigField>() }
    val info = remember { mutableStateOf("读取中…") }
    val portValue = remember { mutableStateOf("") }

    fun load() {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) { NodeApi.get("$base/config") }
                val schema = data.optJSONObject("schema")
                fields.clear()
                val sections = schema?.optJSONArray("sections")
                if (sections != null) {
                    for (i in 0 until sections.length()) {
                        val section = sections.optJSONObject(i) ?: continue
                        val rows = section.optJSONArray("fields") ?: continue
                        for (j in 0 until rows.length()) {
                            val row = rows.optJSONObject(j) ?: continue
                            val key = row.optString("key")
                            if (key.isBlank()) continue
                            val value = if (row.has("value")) row.get("value") else row.opt("default")
                            val options = mutableListOf<String>()
                            val opts = row.optJSONArray("options")
                            if (opts != null) for (k in 0 until opts.length()) options += opts.optString(k)
                            fields += ConfigField(
                                key = key, label = row.optString("label", key),
                                type = row.optString("type", "string"), value = value,
                                original = value, options = options
                            )
                        }
                    }
                }
                info.value = "${data.optString("file", "server.properties")} · ${fields.size} 项"
            } catch (e: Exception) { info.value = "读取失败：${e.message}" }
            try {
                val p = withContext(Dispatchers.IO) { NodeApi.get("$base/port") }
                portValue.value = p.optInt("game_port", 0).toString()
            } catch (_: Exception) { }
        }
    }

    LaunchedEffect(item.id) { load() }

    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.padding(8.dp).horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilledTonalButton(onClick = { load() }) { Text("刷新") }
            FilledTonalButton(onClick = {
                scope.launch {
                    try {
                        val updates = JSONObject()
                        fields.forEach { field ->
                            if (field.value.toString() != field.original.toString()) {
                                updates.put(field.key, field.value)
                            }
                        }
                        withContext(Dispatchers.IO) { NodeApi.put("$base/config", JSONObject().put("updates", updates)) }
                        toast("配置已保存，重启后生效"); load()
                    } catch (e: Exception) { toast("保存失败：${e.message}") }
                }
            }) { Text("保存配置") }
        }
        Text(info.value, style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = 12.dp))
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            items(fields, key = { it.key }) { field ->
                val index = fields.indexOf(field)
                Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(field.label, style = MaterialTheme.typography.bodyMedium)
                        Text(field.key, style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (field.options.isNotEmpty()) {
                            Text("可选：${field.options.joinToString(" / ")}",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    if (field.type == "bool") {
                        Switch(field.value == true || field.value == "true", onCheckedChange = {
                            fields[index] = field.copy(value = it)
                        })
                    } else {
                        OutlinedTextField(field.value?.toString().orEmpty(),
                            { fields[index] = field.copy(value = it) },
                            label = { Text("值") }, singleLine = true,
                            modifier = Modifier.weight(1f).padding(start = 8.dp))
                    }
                }
            }
        }
    }
}
