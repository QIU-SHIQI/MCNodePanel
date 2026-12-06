package com.mcserver.node.compose

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

@Composable
fun SettingsScreen(
    baseUrl: String,
    lanIp: String?,
    autoAddress: Boolean,
    bootLog: String,
    themeMode: Int,
    onTheme: (Int) -> Unit,
    onBaseUrl: (String) -> Unit,
    onAutoAddress: () -> Unit,
    reload: () -> Unit,
    onOpenTunnel: () -> Unit,
    onIgnoreBattery: () -> Unit,
    onAppSettings: () -> Unit,
    toast: (String) -> Unit
) {
    val clipboard = LocalClipboardManager.current
    val context = androidx.compose.ui.platform.LocalContext.current
    val imagePicker = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.GetContent()
    ) { uri ->
        if (uri != null) {
            ThemeStore.setImage(context, uri)
            toast("背景图片已更新")
        }
    }
    val scope = rememberCoroutineScope()
    val custom = remember { mutableStateOf(baseUrl) }
    val token = remember { mutableStateOf("") }
    val tokenHint = remember { mutableStateOf("") }
    val hasToken = remember { mutableStateOf(false) }
    val account = remember { mutableStateOf("") }
    val autostart = remember { mutableStateOf(true) }
    val apiKeyInput = remember { mutableStateOf("") }
    val apiKeyState = remember { mutableStateOf("读取中…") }
    val apiKeyLocked = remember { mutableStateOf(ApiKeyStore.locked) }

    fun loadTunnel() {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) { NodeApi.get("/api/tunnel") }
                hasToken.value = data.optBoolean("has_token", false)
                tokenHint.value = data.optString("token_hint", "")
                autostart.value = data.optBoolean("autostart", true)
            } catch (e: Exception) {
                account.value = "读取登录状态失败：${e.message}"
            }
            if (hasToken.value) {
                try {
                    val remote = withContext(Dispatchers.IO) { NodeApi.get("/api/tunnel/remote") }
                    val user = remote.optJSONObject("user") ?: JSONObject()
                    account.value = if (user.length() == 0) {
                        remote.optString("error", "账号信息读取失败")
                    } else {
                        "${user.optString("name", "已登录")} · 今日 ${formatBytes(user.optLong("traffic_today", 0))}" +
                            " · 剩余 ${formatBytes(user.optLong("traffic_left", 0))}"
                    }
                } catch (e: Exception) {
                    account.value = "账号读取失败：${e.message}"
                }
            }
        }
    }

    fun loadApiKey() {
        scope.launch {
            try {
                val data = withContext(Dispatchers.IO) { NodeApi.get("/api/auth/status") }
                val configured = data.optBoolean("configured", false)
                apiKeyState.value = if (configured) {
                    "已启用 ${data.optString("hint", "")}" +
                        if (ApiKeyStore.value.isNotBlank()) "（本机已保存）" else "（本机未保存，请填入密钥）"
                } else {
                    "未启用：外部脚本可直接控制节点，建议生成密钥（浏览器与 App 始终免密钥）。"
                }
            } catch (e: Exception) {
                apiKeyState.value = "读取状态失败：${e.message}"
            }
        }
    }

    LaunchedEffect(Unit) {
        loadTunnel()
        loadApiKey()
    }

    PullRefreshBox(onRefresh = {
        loadTunnel()
        loadApiKey()
    }) {
    ScrollColumn {
        Text("设置", style = MaterialTheme.typography.titleLarge)

        SectionCard("樱花内网穿透 · 登录") {
            Text(
                if (hasToken.value) "已登录 · ${account.value}" else "未登录。填 natfrp 访问密钥后即可读取账号下的隧道。",
                style = MaterialTheme.typography.bodyMedium,
                color = if (hasToken.value) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
            )
            // 已登录就不再显示密钥输入框，避免误以为还要再填一次。
            if (!hasToken.value) {
                if (tokenHint.value.isNotBlank()) {
                    Text("已保存 ${tokenHint.value}，留空表示不修改",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                OutlinedTextField(token.value, { token.value = it },
                    label = { Text("访问密钥（natfrp 控制台 → 用户信息）") },
                    singleLine = true, visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier.fillMaxWidth())
            }
            Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                Text("开机自动连接", Modifier.weight(1f))
                androidx.compose.material3.Switch(autostart.value, onCheckedChange = {
                    autostart.value = it
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.post("/api/tunnel/config", JSONObject().put("autostart", it))
                            }
                            toast("已保存")
                        } catch (e: Exception) { toast("失败：${e.message}") }
                    }
                })
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (!hasToken.value) {
                Button(onClick = {
                    if (token.value.isBlank()) {
                        toast("请先填写访问密钥"); return@Button
                    }
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.post("/api/tunnel/config", JSONObject()
                                    .put("token", token.value.trim())
                                    // 登录即视为「开机自动连接」，应用启动时节点会直接拉起隧道。
                                    .put("autostart", true))
                            }
                            token.value = ""
                            toast("登录信息已保存"); loadTunnel()
                        } catch (e: Exception) { toast("登录失败：${e.message}") }
                    }
                }, Modifier.weight(1f)) { Text("登录 / 保存") }
                }
                FilledTonalButton(onClick = { onOpenTunnel() }, Modifier.weight(1f)) { Text("隧道管理") }
            }
            if (hasToken.value) {
                FilledTonalButton(onClick = {
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                NodeApi.post("/api/tunnel/config", JSONObject().put("clear_token", true))
                            }
                            toast("已退出登录"); loadTunnel()
                        } catch (e: Exception) { toast("失败：${e.message}") }
                    }
                }, Modifier.fillMaxWidth()) { Text("退出登录") }
            }
        }

        SectionCard("后台保活") {
            Text("国产 ROM 常把后台进程清掉，导致面板打不开、服务器掉线。这里两项都打开后能显著降低被杀概率。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text("· 前台服务已随应用启动，通知栏会常驻一条「节点运行中」。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            FilledTonalButton(onClick = onIgnoreBattery, modifier = Modifier.fillMaxWidth()) {
                Text("申请忽略电池优化")
            }
            FilledTonalButton(onClick = onAppSettings, modifier = Modifier.fillMaxWidth()) {
                Text("打开应用设置（自启动 / 后台运行）")
            }
            Text("小米/红米：权限管理 → 自启动 + 省电策略「无限制」；华为/荣耀：应用启动管理 → 手动管理；OPPO/vivo：允许后台运行。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        SectionCard("主题") {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("浅色" to 0, "深色" to 1, "跟随系统" to 2).forEach { (label, value) ->
                    FilterChip(
                        selected = themeMode == value,
                        onClick = { onTheme(value) },
                        label = { Text(label) }
                    )
                }
            }

            Text("主色", style = MaterialTheme.typography.labelMedium)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                ColorSwatch(color = ThemeStore.primary, selected = true, onClick = { })
                Text(
                    "固定蓝色（已取消多色切换）",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }

            Text("面板背景", style = MaterialTheme.typography.labelMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                ColorSwatch(
                    color = MaterialTheme.colorScheme.background,
                    selected = ThemeStore.panelBackground == null,
                    label = "自动",
                    onClick = { ThemeStore.setPanelBackground(context, null) }
                )
                ThemeStore.panelPresets.forEach { color ->
                    ColorSwatch(
                        color = color,
                        selected = ThemeStore.panelBackground?.value == color.value,
                        onClick = { ThemeStore.setPanelBackground(context, color) }
                    )
                }
            }
            Text(
                "面板透明度 ${(ThemeStore.panelAlpha * 100).toInt()}%",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            androidx.compose.material3.Slider(
                value = ThemeStore.panelAlpha,
                onValueChange = { ThemeStore.setPanelAlpha(context, it) },
                valueRange = 0.15f..1f
            )

            Text("卡片背景", style = MaterialTheme.typography.labelMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                ColorSwatch(
                    color = MaterialTheme.colorScheme.surfaceContainerLow,
                    selected = ThemeStore.cardBackground == null,
                    label = "自动",
                    onClick = { ThemeStore.setCardBackground(context, null) }
                )
                ThemeStore.cardPresets.forEach { color ->
                    ColorSwatch(
                        color = color,
                        selected = ThemeStore.cardBackground?.value == color.value,
                        onClick = { ThemeStore.setCardBackground(context, color) }
                    )
                }
            }
            Text(
                "卡片透明度 ${(ThemeStore.cardAlpha * 100).toInt()}%",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            androidx.compose.material3.Slider(
                value = ThemeStore.cardAlpha,
                onValueChange = { ThemeStore.setCardAlpha(context, it) },
                valueRange = 0.15f..1f
            )
            Text(
                "两个背景的透明度可分别拖动调节，调到 15% 以下会自动停住，避免文字看不清。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )

            Text("背景图片", style = MaterialTheme.typography.labelMedium)
            Text(
                if (ThemeStore.backgroundImage == null) "未设置。可把任意图片设为面板背景。"
                else "已设置，滑动调整透明度。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilledTonalButton(
                    onClick = { imagePicker.launch("image/*") },
                    modifier = Modifier.weight(1f)
                ) { Text("选择图片") }
                if (ThemeStore.backgroundImage != null) {
                    FilledTonalButton(
                        onClick = {
                            ThemeStore.clearImage(context)
                            toast("已清除背景图片")
                        },
                        modifier = Modifier.weight(1f)
                    ) { Text("清除") }
                }
            }
            if (ThemeStore.backgroundImage != null) {
                Text("图片透明度 ${(ThemeStore.imageAlpha * 100).toInt()}%",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                androidx.compose.material3.Slider(
                    value = ThemeStore.imageAlpha,
                    onValueChange = { ThemeStore.setImageAlpha(context, it) },
                    valueRange = 0f..1f
                )
            }
        }

        SectionCard("节点地址") {
            Text("当前：$baseUrl", style = MaterialTheme.typography.bodyMedium)
            Text("本机局域网 IP：${lanIp ?: "未检测到（可能未连接 WiFi）"}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                if (autoAddress) "地址模式：自动跟随网络（切换 WiFi / 流量会自动更新）"
                else "地址模式：手动指定（切换网络不会更新）",
                style = MaterialTheme.typography.bodySmall,
                color = if (autoAddress) MaterialTheme.colorScheme.primary
                        else MaterialTheme.colorScheme.error
            )
            Button(onClick = {
                clipboard.setText(AnnotatedString(baseUrl))
                toast("已复制 $baseUrl")
            }, Modifier.fillMaxWidth()) { Text("复制局域网地址") }
            if (!autoAddress) {
                Button(onClick = onAutoAddress, Modifier.fillMaxWidth()) {
                    Text("恢复自动获取")
                }
            }
            OutlinedTextField(custom.value, { custom.value = it },
                label = { Text("手动指定节点地址，如 http://192.168.1.5:8081") },
                singleLine = true, modifier = Modifier.fillMaxWidth())
            Button(onClick = { onBaseUrl(custom.value.trim()) }, Modifier.fillMaxWidth()) {
                Text("应用节点地址")
            }
            Text("节点已监听 0.0.0.0:8081，同一网络下的设备都可以打开这个地址。切换网络后请复制新地址给其它设备。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        SectionCard("API Key（AI 控制）") {
            Text(apiKeyState.value, style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            OutlinedTextField(apiKeyInput.value, { apiKeyInput.value = it },
                label = { Text("自定义密钥，留空则自动生成") },
                singleLine = true, visualTransformation = PasswordVisualTransformation(),
                enabled = !apiKeyLocked.value,
                modifier = Modifier.fillMaxWidth())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = {
                    if (apiKeyLocked.value) { toast("已锁定，请先解锁"); return@Button }
                    scope.launch {
                        try {
                            val custom = apiKeyInput.value.trim()
                            val data = if (custom.isNotBlank()) {
                                withContext(Dispatchers.IO) {
                                    NodeApi.post("/api/auth/key", JSONObject().put("key", custom))
                                }
                            } else {
                                withContext(Dispatchers.IO) { NodeApi.post("/api/auth/key/regenerate") }
                            }
                            ApiKeyStore.save(context, data.optString("key", ""))
                            apiKeyInput.value = ""
                            toast(if (custom.isNotBlank()) "自定义 API Key 已生成" else "已生成新 API Key")
                            loadApiKey()
                        } catch (e: Exception) {
                            toast("生成失败：${e.message}")
                        }
                    }
                }, Modifier.weight(1f), enabled = !apiKeyLocked.value) { Text("生成") }
                Button(onClick = {
                    if (ApiKeyStore.value.isBlank()) {
                        toast("本机未保存密钥，请先生成")
                    } else {
                        clipboard.setText(AnnotatedString(ApiKeyStore.value))
                        toast("API Key 已复制")
                    }
                }, Modifier.weight(1f)) { Text("复制") }
                Button(onClick = {
                    if (apiKeyLocked.value) { toast("已锁定，请先解锁"); return@Button }
                    scope.launch {
                        try {
                            withContext(Dispatchers.IO) { NodeApi.delete("/api/auth/key") }
                            ApiKeyStore.clear(context)
                            toast("已清除 API Key，恢复免鉴权")
                            loadApiKey()
                        } catch (e: Exception) {
                            toast("清除失败：${e.message}")
                        }
                    }
                }, Modifier.weight(1f), enabled = !apiKeyLocked.value) { Text("清除") }
                Button(onClick = {
                    val next = !apiKeyLocked.value
                    ApiKeyStore.setLocked(context, next)
                    apiKeyLocked.value = next
                    toast(if (next) "API Key 已锁定" else "API Key 已解锁")
                }, Modifier.weight(1f)) {
                    Text(if (apiKeyLocked.value) "🔒 解锁" else "🔓 锁定")
                }
            }
            Text(if (apiKeyLocked.value)
                     "已锁定：生成 / 清除已禁用，点「解锁」后可改动。"
                 else "已解锁：可生成 / 清除；点「锁定」可防止误改。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text("浏览器面板与本机 App 访问不需要密钥；密钥只用于外部 AI / 脚本调用。\nAI 示例：curl -H \"X-API-Key: 密钥\" http://局域网IP:8081/api/status",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        SectionCard("运行状态") {
            Text(bootLog, style = MaterialTheme.typography.bodyMedium)
            Text("随包 Java 17 / 21 / 25、Fabric Installer 与下载桥，可在面板里新建 Java 服务器。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        SectionCard("数据") {
            Text("刷新会重新读取实例列表、运行状态与资源占用。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            Button(onClick = reload, Modifier.fillMaxWidth()) { Text("刷新数据") }
        }

        Text("MC Node Panel · Compose 原生版 1.0.5", style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    }
}

@Composable
private fun ColorSwatch(
    color: androidx.compose.ui.graphics.Color,
    selected: Boolean,
    label: String = "",
    onClick: () -> Unit
) {
    androidx.compose.foundation.layout.Box(
        Modifier
            .size(if (label.isBlank()) 34.dp else 46.dp)
            .clip(androidx.compose.foundation.shape.CircleShape)
            .background(color)
            .border(
                width = if (selected) 3.dp else 1.dp,
                color = if (selected) MaterialTheme.colorScheme.onSurface
                else MaterialTheme.colorScheme.outlineVariant,
                shape = androidx.compose.foundation.shape.CircleShape
            )
            .clickable(onClick = onClick),
        contentAlignment = androidx.compose.ui.Alignment.Center
    ) {
        if (label.isNotBlank()) {
            Text(label, style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
