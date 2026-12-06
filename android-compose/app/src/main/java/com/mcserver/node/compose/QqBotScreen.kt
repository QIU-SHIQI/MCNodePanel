package com.mcserver.node.compose

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** QQ 官方机器人配置页（1.0.4）。合规、不封号，手机无需公网地址。 */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun QqBotScreen(toast: (String) -> Unit) {
    val context = LocalContext.current
    var cfg by remember { mutableStateOf(QqOfficialEngine.Store.config) }
    var state by remember { mutableStateOf(QqOfficialEngine.state) }
    var detail by remember { mutableStateOf(QqOfficialEngine.detail) }
    var stats by remember { mutableIntStateOf(0) }
    var logVersion by remember { mutableIntStateOf(0) }
    var showCreate by remember { mutableStateOf(false) }
    var providerExpanded by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        while (true) {
            state = QqOfficialEngine.state
            detail = QqOfficialEngine.detail
            stats = QqOfficialEngine.received + QqOfficialEngine.replied * 1000 + QqOfficialEngine.errors * 1000000
            logVersion++
            delay(1000)
        }
    }

    fun save() {
        QqOfficialEngine.Store.save(context, cfg)
        toast("配置已保存到本机")
    }

    fun toggle() {
        if (QqOfficialEngine.isRunning()) {
            QqOfficialEngine.stop()
            toast("机器人已停止")
        } else {
            QqOfficialEngine.Store.save(context, cfg)
            QqOfficialEngine.start(context)
            toast("机器人启动中")
        }
    }

    fun openUrl(url: String) {
        runCatching {
            context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }.onFailure { toast("无法打开浏览器") }
    }

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        val connected = state == "已连接"
        val running = QqOfficialEngine.isRunning()
        SectionCard("运行状态") {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically) {
                Text(when {
                    connected -> "● 已连接 · $detail"
                    running -> "◌ $state · $detail"
                    else -> "○ $state"
                }, style = MaterialTheme.typography.bodyMedium,
                    color = if (connected) Color(0xFF2E7D32) else MaterialTheme.colorScheme.onSurface)
                Text("收 ${QqOfficialEngine.received} / 回 ${QqOfficialEngine.replied} / 错 ${QqOfficialEngine.errors}",
                    style = MaterialTheme.typography.labelSmall)
            }
            Button(onClick = ::toggle, modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(
                    containerColor = if (running) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary)) {
                Text(if (running) "停止机器人" else "启动机器人")
            }
            Text("官方协议接入，合规不封号；App 会持有唤醒锁防止息屏断线。",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        SectionCard("① 创建机器人（扫码 / 添加到群）") {
            Button(onClick = { showCreate = true }, modifier = Modifier.fillMaxWidth()) {
                Text("创建机器人")
            }
            Text("扫码绑定 → 配置大模型 → 启动 → 群里 @机器人 即可。",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            TextButton(onClick = { openUrl("https://bot.q.qq.com/wiki/develop/api-v2/") }) { Text("查看官方接入文档 →") }
        }

        SectionCard("② QQ 机器人凭证") {
            OutlinedTextField(cfg.appId, { cfg = cfg.copy(appId = it) },
                label = { Text("AppID") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(cfg.appSecret, { cfg = cfg.copy(appSecret = it) },
                label = { Text("AppSecret") }, singleLine = true,
                visualTransformation = PasswordVisualTransformation(), modifier = Modifier.fillMaxWidth())
            Text("凭证只保存在本机，不会上传到节点。AppSecret 泄露后他人可完全控制机器人，请勿外传。",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        SectionCard("③ 大模型（兼容主流厂商）") {
            ExposedDropdownMenuBox(expanded = providerExpanded, onExpandedChange = { providerExpanded = it }) {
                OutlinedTextField(
                    value = cfg.provider, onValueChange = {}, readOnly = true,
                    label = { Text("模型厂商（选后自动填地址与模型）") },
                    trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(providerExpanded) },
                    modifier = Modifier.fillMaxWidth().menuAnchor()
                )
                ExposedDropdownMenu(expanded = providerExpanded, onDismissRequest = { providerExpanded = false }) {
                    QqOfficialEngine.PROVIDERS.forEach { preset ->
                        DropdownMenuItem(text = { Text(preset.name) }, onClick = {
                            cfg = cfg.copy(provider = preset.name, apiBase = preset.apiBase, model = preset.model)
                            providerExpanded = false
                        })
                    }
                }
            }
            OutlinedTextField(cfg.apiBase, { cfg = cfg.copy(apiBase = it) },
                label = { Text("API 地址") }, singleLine = true,
                modifier = Modifier.fillMaxWidth())
            OutlinedTextField(cfg.apiKey, { cfg = cfg.copy(apiKey = it) },
                label = { Text("API Key") }, singleLine = true,
                visualTransformation = PasswordVisualTransformation(), modifier = Modifier.fillMaxWidth())
            OutlinedTextField(cfg.model, { cfg = cfg.copy(model = it) },
                label = { Text("模型名，如 deepseek-chat") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(cfg.systemPrompt, { cfg = cfg.copy(systemPrompt = it) },
                label = { Text("系统提示词") }, maxLines = 3, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(cfg.memoryRounds.toString(),
                { cfg = cfg.copy(memoryRounds = it.toIntOrNull()?.coerceIn(0, 20) ?: 0) },
                label = { Text("记忆轮数（0-20）") }, singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth())
        }

        SectionCard("④ 触发规则") {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(cfg.groupAtOnly, { cfg = cfg.copy(groupAtOnly = it) })
                Text("群聊需要 @机器人 才回复（官方机器人天然只收 @消息）")
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(cfg.enablePrivate, { cfg = cfg.copy(enablePrivate = it) })
                Text("响应私聊消息")
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(cfg.autoStart, { cfg = cfg.copy(autoStart = it) })
                Text("App 启动时自动连接（需先保存）")
            }
        }

        Button(onClick = ::save, modifier = Modifier.fillMaxWidth()) { Text("保存配置") }

        SectionCard("运行日志（最近 100 条）") {
            TextButton(onClick = {
                QqOfficialEngine.clearLogs()
                toast("日志已清空")
            }) { Text("清空日志") }
            val logs = remember(logVersion) { QqOfficialEngine.logs() }
            if (logs.isEmpty()) {
                Text("暂无日志", style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
            } else {
                logs.takeLast(30).forEach {
                    Text(it, style = MaterialTheme.typography.labelSmall)
                }
            }
        }

        Text("内置指令：/help 帮助，/clear 清除当前会话记忆。官方机器人仅在你有管理权限的群生效。",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }

    if (showCreate) {
        CreateBotDialog(
            current = cfg,
            onDismiss = { showCreate = false },
            onSave = { botId, updated ->
                cfg = updated.copy()
                QqOfficialEngine.Store.save(context, cfg)
                showCreate = false
                toast("机器人「$botId」已保存，接着配置大模型并启动")
            },
            openUrl = ::openUrl
        )
    }
}

/**
 * 「创建机器人」弹窗 —— 照搬 LangBot Cloud 同款布局：
 * ① 选择消息平台类别（下拉）② 选择创建方式（扫码一键创建 / 手动创建）
 * ③ 机器人 ID ④ 手机 QQ 扫码二维码 + 等待扫码确认 ⑤ 配置文件（可选）⑥ 取消 / 保存。
 *
 * 说明：扫码二维码指向 QQ 开放平台官方登录/创建页（真实可扫）。二维码本身不能像
 * LangBot Cloud 那样把凭证自动回传到本机（那是它的私有云端服务），所以扫码后
 * 在开放平台完成创建，把 AppID / AppSecret 回填到下方「配置文件」即可。
 */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun CreateBotDialog(
    current: QqOfficialEngine.Config,
    onDismiss: () -> Unit,
    onSave: (String, QqOfficialEngine.Config) -> Unit,
    openUrl: (String) -> Unit
) {
    val platforms = listOf("QQ 官方机器人(Websocket,推荐)", "QQ 官方机器人(Webhook)")
    var expanded by remember { mutableStateOf(false) }
    var platform by remember { mutableStateOf(platforms[0]) }
    var scanMode by remember { mutableStateOf(true) }
    var botId by remember { mutableStateOf("default") }
    var appId by remember { mutableStateOf(current.appId) }
    var appSecret by remember { mutableStateOf(current.appSecret) }
    var showConfig by remember { mutableStateOf(false) }
    var apiBase by remember { mutableStateOf(current.apiBase) }
    var apiKey by remember { mutableStateOf(current.apiKey) }
    var model by remember { mutableStateOf(current.model) }
    var provider by remember { mutableStateOf(current.provider) }
    var cfgExpanded by remember { mutableStateOf(false) }

    // 1.0.6：真实扫码绑定状态机 —— create_bind_task -> 动态二维码 -> 轮询 -> 解密凭证。
    var bindTask by remember { mutableStateOf<QqBind.Task?>(null) }
    var bindStatus by remember { mutableStateOf("点下方按钮获取二维码") }
    var bindError by remember { mutableStateOf("") }
    var qrBitmap by remember { mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null) }
    val scope = rememberCoroutineScope()

    fun startBindTask() {
        scope.launch {
            bindStatus = "正在创建绑定任务…"; bindError = ""
            try {
                val task = QqBind.createTask()
                bindTask = task
                qrBitmap = QrCode.imageBitmap(task.qrUrl, 7)
                bindStatus = "等待手机 QQ 扫码确认"
            } catch (e: Exception) {
                bindError = "获取二维码失败：${e.message}"
                bindStatus = "获取失败"
            }
        }
    }

    // 有任务时每 2 秒轮询一次，扫码成功后自动回填凭证与状态。
    LaunchedEffect(bindTask?.taskId) {
        val task = bindTask ?: return@LaunchedEffect
        while (true) {
            kotlinx.coroutines.delay(2000)
            val poll = QqBind.poll(task.taskId, task.bindKey)
            when (poll.status) {
                QqBind.Status.COMPLETED -> {
                    poll.result?.let {
                        appId = it.appId
                        appSecret = it.appSecret
                        bindStatus = "✓ 绑定成功，已自动填入 AppID / AppSecret"
                        bindTask = null
                        qrBitmap = null
                    }
                    break
                }
                QqBind.Status.EXPIRED -> {
                    bindStatus = "二维码已过期，请重新获取"
                    bindTask = null; qrBitmap = null
                    break
                }
                QqBind.Status.ERROR -> {
                    bindError = "轮询失败：${poll.message}"
                    // 网络抖动不中断，继续轮询
                }
                QqBind.Status.PENDING -> {
                    bindStatus = "等待手机 QQ 扫码确认…"
                }
            }
        }
    }

    Dialog(onDismissRequest = onDismiss) {
        Surface(
            shape = RoundedCornerShape(20.dp),
            color = MaterialTheme.colorScheme.surface,
            modifier = Modifier.fillMaxWidth()
        ) {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp)
            ) {
                Text("创建机器人", style = MaterialTheme.typography.headlineSmall)

                // ① 选择消息平台类别
                Text("① 选择消息平台类别", style = MaterialTheme.typography.titleMedium)
                Text("想把机器人接入到哪里？如 QQ、企业微信、飞书、Discord、Telegram 等。",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                ExposedDropdownMenuBox(expanded = expanded, onExpandedChange = { expanded = it }) {
                    OutlinedTextField(
                        value = platform, onValueChange = {}, readOnly = true,
                        label = { Text("消息平台类别") },
                        trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded) },
                        modifier = Modifier.fillMaxWidth().menuAnchor()
                    )
                    ExposedDropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
                        platforms.forEach {
                            DropdownMenuItem(text = { Text(it) }, onClick = { platform = it; expanded = false })
                        }
                    }
                }

                // ② 选择创建方式
                Text("选择创建方式", style = MaterialTheme.typography.titleSmall)
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.clickable { scanMode = true }) {
                    RadioButton(selected = scanMode, onClick = { scanMode = true })
                    Text("扫码一键创建")
                }
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.clickable { scanMode = false }) {
                    RadioButton(selected = !scanMode, onClick = { scanMode = false })
                    Text("手动创建")
                }

                OutlinedTextField(botId, { botId = it }, label = { Text("机器人 ID") },
                    singleLine = true, modifier = Modifier.fillMaxWidth())

                if (scanMode) {
                    Text("请使用手机 QQ 扫码绑定", style = MaterialTheme.typography.bodyMedium)
                    Box(Modifier.fillMaxWidth().height(230.dp), contentAlignment = Alignment.Center) {
                        val bmp = qrBitmap
                        if (bmp != null) {
                            Image(bmp, contentDescription = "QQ 机器人绑定二维码",
                                modifier = Modifier.size(210.dp))
                        } else {
                            Column(horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text("二维码未生成", style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                                Button(onClick = { startBindTask() }) { Text("获取二维码") }
                            }
                        }
                    }
                    Row(verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (bindTask != null) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                        Text(bindStatus, style = MaterialTheme.typography.bodySmall,
                            color = if (bindStatus.startsWith("✓")) Color(0xFF2E7D32)
                                    else MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    if (bindError.isNotBlank()) {
                        Text(bindError, style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error)
                    }
                    TextButton(onClick = { startBindTask() }) { Text("刷新二维码") }
                    Text("扫码后手机 QQ 会显示「连接到 QQ Bot」列表，选一个机器人点「连接」即可自动拿到凭证，无需手填。",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                } else {
                    OutlinedTextField(appId, { appId = it }, label = { Text("AppID") },
                        singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(appSecret, { appSecret = it }, label = { Text("AppSecret") },
                        singleLine = true, visualTransformation = PasswordVisualTransformation(),
                        modifier = Modifier.fillMaxWidth())
                }

                // ⑤ 配置文件（可选）
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.clickable { showConfig = !showConfig }) {
                    Text("② 配置文件", style = MaterialTheme.typography.titleMedium)
                    Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = RoundedCornerShape(4.dp)) {
                        Text("可选", style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onPrimaryContainer, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
                    }
                    TextButton(onClick = { showConfig = !showConfig }) { Text(if (showConfig) "收起" else "展开") }
                }
                if (showConfig) {
                    ExposedDropdownMenuBox(expanded = cfgExpanded, onExpandedChange = { cfgExpanded = it }) {
                        OutlinedTextField(
                            value = provider, onValueChange = {}, readOnly = true,
                            label = { Text("模型厂商") },
                            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(cfgExpanded) },
                            modifier = Modifier.fillMaxWidth().menuAnchor()
                        )
                        ExposedDropdownMenu(expanded = cfgExpanded, onDismissRequest = { cfgExpanded = false }) {
                            QqOfficialEngine.PROVIDERS.forEach { preset ->
                                DropdownMenuItem(text = { Text(preset.name) }, onClick = {
                                    provider = preset.name; apiBase = preset.apiBase; model = preset.model
                                    cfgExpanded = false
                                })
                            }
                        }
                    }
                    OutlinedTextField(apiBase, { apiBase = it }, label = { Text("大模型 API 地址") },
                        singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(apiKey, { apiKey = it }, label = { Text("API Key") },
                        singleLine = true, visualTransformation = PasswordVisualTransformation(),
                        modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(model, { model = it }, label = { Text("模型名") },
                        singleLine = true, modifier = Modifier.fillMaxWidth())
                }

                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End,
                    verticalAlignment = Alignment.CenterVertically) {
                    TextButton(onClick = onDismiss) { Text("取消") }
                    Button(enabled = appId.isNotBlank() && appSecret.isNotBlank(), onClick = {
                        val updated = current.copy(appId = appId, appSecret = appSecret,
                            provider = provider, apiBase = apiBase, apiKey = apiKey, model = model)
                        onSave(botId.ifBlank { "default" }, updated)
                    }) { Text("保存") }
                }
            }
        }
    }
}
