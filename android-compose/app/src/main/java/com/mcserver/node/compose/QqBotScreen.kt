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
import androidx.compose.material3.OutlinedButton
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

/** QQ 官方机器人配置页（1.0.10）：凭证与大模型分开配置、分开保存。 */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun QqBotScreen(toast: (String) -> Unit) {
    val context = LocalContext.current
    var cred by remember { mutableStateOf(QqOfficialEngine.Store.config) }
    var llm by remember { mutableStateOf(QqOfficialEngine.Store.config) }
    var lastStored by remember { mutableStateOf(QqOfficialEngine.Store.config) }
    var state by remember { mutableStateOf(QqOfficialEngine.state) }
    var detail by remember { mutableStateOf(QqOfficialEngine.detail) }
    var stats by remember { mutableIntStateOf(0) }
    var logVersion by remember { mutableIntStateOf(0) }
    var showCreate by remember { mutableStateOf(false) }
    var providerExpanded by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(Unit) {
        while (true) {
            // 面板/扫码弹窗保存了新凭证时，同步到本机页面（不覆盖用户未保存的编辑，
            // 除非 Store 里的配置确实被外部替换过）。
            val stored = QqOfficialEngine.Store.config
            if (stored !== lastStored) {
                lastStored = stored
                cred = stored
                llm = stored
            }
            state = QqOfficialEngine.state
            detail = QqOfficialEngine.detail
            stats = QqOfficialEngine.received + QqOfficialEngine.replied * 1000 + QqOfficialEngine.errors * 1000000
            logVersion++
            delay(1000)
        }
    }

    fun syncFromStore() {
        val stored = QqOfficialEngine.Store.config
        lastStored = stored
        cred = stored
        llm = stored
    }

    /** 1.1.2：访问控制独立保存，不受凭证锁定影响。 */
    fun saveAcl() {
        val base = QqOfficialEngine.Store.config
        QqOfficialEngine.Store.save(context, base.copy(
            adminOpenIds = cred.adminOpenIds.trim(),
            blacklistIds = cred.blacklistIds.trim(),
            whitelistIds = cred.whitelistIds.trim(),
            whitelistEnabled = cred.whitelistEnabled,
            adminsBypassGroupWhitelist = cred.adminsBypassGroupWhitelist,
            adminsBypassPrivateWhitelist = cred.adminsBypassPrivateWhitelist
        ))
        syncFromStore()
        toast("访问控制已保存")
    }

    /** 只保存机器人凭证与触发规则；大模型字段不参与。 */
    fun saveCredentials(restart: Boolean = false) {
        val base = QqOfficialEngine.Store.config
        if (base.locked) {
            toast("凭证已锁定，请先解锁")
            return
        }
        val next = base.copy(
            appId = cred.appId.trim(),
            appSecret = cred.appSecret,
            autoStart = cred.autoStart,
            groupAtOnly = cred.groupAtOnly,
            enablePrivate = cred.enablePrivate,
            adminOpenIds = cred.adminOpenIds.trim()
        )
        QqOfficialEngine.Store.save(context, next)
        syncFromStore()
        if (restart) QqOfficialEngine.restartIfRunning(context)
        toast(if (restart) "凭证已保存，正在重连…" else "机器人凭证已保存")
    }

    /** 只保存大模型配置；凭证锁定也能改，不会覆盖凭证。 */
    fun saveLlm() {
        val base = QqOfficialEngine.Store.config
        val next = base.copy(
            provider = llm.provider,
            apiBase = llm.apiBase.trim(),
            apiKey = llm.apiKey,
            model = llm.model.trim(),
            systemPrompt = llm.systemPrompt.ifBlank { QqOfficialEngine.DEFAULT_PROMPT },
            memoryRounds = llm.memoryRounds
        )
        QqOfficialEngine.Store.save(context, next)
        syncFromStore()
        toast("大模型配置已保存")
    }

    fun unlock() {
        QqOfficialEngine.Store.save(context, QqOfficialEngine.Store.config.copy(locked = false))
        syncFromStore()
        toast("已解锁，可修改凭证")
    }

    fun toggle() {
        val base = QqOfficialEngine.Store.config
        if (QqOfficialEngine.isRunning()) {
            QqOfficialEngine.stop()
            toast("机器人已停止")
        } else {
            if (base.appId.isBlank() || base.appSecret.isBlank()) {
                toast("请先保存机器人凭证")
                return
            }
            QqOfficialEngine.start(context)
            toast("机器人启动中（使用已保存配置）")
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
            Text("官方协议接入，合规不封号；App 会持有唤醒锁防止息屏断线。请先分别保存凭证和大模型配置，再启动。",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        SectionCard("① 创建机器人（扫码 / 添加到群）") {
            Button(onClick = { showCreate = true }, modifier = Modifier.fillMaxWidth()) {
                Text("创建机器人")
            }
            Text("扫码绑定只写入 AppID / AppSecret；大模型请在下方单独配置。",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            TextButton(onClick = { openUrl("https://bot.q.qq.com/wiki/develop/api-v2/") }) { Text("查看官方接入文档 →") }
        }

        SectionCard("② 机器人凭证（独立保存）") {
            Row(verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(if (cred.locked) "● 已锁定（扫码创建后自动锁定）" else "○ 未锁定",
                    style = MaterialTheme.typography.bodySmall,
                    color = if (cred.locked) Color(0xFF2E7D32) else MaterialTheme.colorScheme.onSurfaceVariant)
                if (cred.locked) {
                    TextButton(onClick = ::unlock) { Text("解锁配置") }
                }
            }
            OutlinedTextField(cred.appId, { cred = cred.copy(appId = it) }, enabled = !cred.locked,
                label = { Text("AppID（开放平台开发设置里的纯数字）") }, singleLine = true,
                modifier = Modifier.fillMaxWidth())
            OutlinedTextField(cred.appSecret, { cred = cred.copy(appSecret = it) }, enabled = !cred.locked,
                label = { Text("AppSecret") }, singleLine = true,
                visualTransformation = PasswordVisualTransformation(), modifier = Modifier.fillMaxWidth())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                OutlinedButton(onClick = { saveCredentials(false) }, enabled = !cred.locked,
                    modifier = Modifier.weight(1f)) { Text("保存凭证") }
                OutlinedButton(onClick = { saveCredentials(true) }, enabled = !cred.locked,
                    modifier = Modifier.weight(1f)) { Text("保存并重启") }
            }
            Text("凭证只保存在本机，不会上传到节点。修改凭证后会自动丢弃旧 token 并重连。",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        SectionCard("③ 大模型配置（独立保存，锁定也能改）") {
            ExposedDropdownMenuBox(expanded = providerExpanded, onExpandedChange = { providerExpanded = it }) {
                OutlinedTextField(
                    value = llm.provider, onValueChange = {}, readOnly = true,
                    label = { Text("模型厂商（选后自动填地址与模型）") },
                    trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(providerExpanded) },
                    modifier = Modifier.fillMaxWidth().menuAnchor()
                )
                ExposedDropdownMenu(expanded = providerExpanded, onDismissRequest = { providerExpanded = false }) {
                    QqOfficialEngine.PROVIDERS.forEach { preset ->
                        DropdownMenuItem(text = { Text(preset.name) }, onClick = {
                            llm = llm.copy(provider = preset.name, apiBase = preset.apiBase, model = preset.model)
                            providerExpanded = false
                        })
                    }
                }
            }
            OutlinedTextField(llm.apiBase, { llm = llm.copy(apiBase = it) },
                label = { Text("API 地址") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(llm.apiKey, { llm = llm.copy(apiKey = it) },
                label = { Text("API Key") }, singleLine = true,
                visualTransformation = PasswordVisualTransformation(), modifier = Modifier.fillMaxWidth())
            OutlinedTextField(llm.model, { llm = llm.copy(model = it) },
                label = { Text("模型名，如 deepseek-chat") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(llm.systemPrompt, { llm = llm.copy(systemPrompt = it) },
                label = { Text("系统提示词") }, maxLines = 3, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(llm.memoryRounds.toString(),
                { llm = llm.copy(memoryRounds = it.toIntOrNull()?.coerceIn(0, 20) ?: 0) },
                label = { Text("记忆轮数（0-20）") }, singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                OutlinedButton(onClick = {
                    scope.launch { toast(QqOfficialEngine.testConnection(llm)) }
                }, modifier = Modifier.weight(1f)) { Text("测试模型连接") }
                Button(onClick = ::saveLlm, modifier = Modifier.weight(1f)) { Text("保存大模型配置") }
            }
        }

        SectionCard("④ 触发规则（随凭证保存）") {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(cred.groupAtOnly, { cred = cred.copy(groupAtOnly = it) })
                Text("群聊需要 @机器人 才回复（官方机器人天然只收 @消息）")
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(cred.enablePrivate, { cred = cred.copy(enablePrivate = it) })
                Text("响应私聊消息")
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(cred.autoStart, { cred = cred.copy(autoStart = it) })
                Text("App 启动时自动连接（需先保存凭证）")
            }
            Text("群聊里群主 / 管理员自动获得管理权限。",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            TextButton(onClick = { saveCredentials(false) }) { Text("保存触发规则与凭证") }
        }

        SectionCard("⑤ 访问控制（独立保存，不受凭证锁定影响）") {
            OutlinedTextField(cred.adminOpenIds, { cred = cred.copy(adminOpenIds = it) },
                label = { Text("管理员 ID（逗号分隔，私聊发 /sid 获取）") },
                singleLine = true, modifier = Modifier.fillMaxWidth())
            Text("给机器人私聊发 /sid 获取你的会话 ID，填进上面即可获得管理权限；群聊群主/管理员自动放行。",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            OutlinedTextField(cred.blacklistIds, { cred = cred.copy(blacklistIds = it) },
                label = { Text("黑名单 ID（逗号分隔，优先于白名单，管理员也不豁免）") },
                singleLine = true, modifier = Modifier.fillMaxWidth())
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(cred.whitelistEnabled, { cred = cred.copy(whitelistEnabled = it) })
                Text("启用白名单（只允许名单内会话）")
            }
            OutlinedTextField(cred.whitelistIds, { cred = cred.copy(whitelistIds = it) },
                label = { Text("白名单 ID（逗号分隔，留空代表不启用）") },
                singleLine = true, modifier = Modifier.fillMaxWidth())
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(cred.adminsBypassGroupWhitelist, { cred = cred.copy(adminsBypassGroupWhitelist = it) })
                Text("管理员群消息无视白名单")
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(cred.adminsBypassPrivateWhitelist, { cred = cred.copy(adminsBypassPrivateWhitelist = it) })
                Text("管理员私聊消息无视白名单")
            }
            Button(onClick = ::saveAcl, modifier = Modifier.fillMaxWidth()) { Text("保存访问控制") }
        }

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

        Text("内置指令：/help 查看全部；查询 /status、/servers、/online、/backups、/logs；管理 /start、/stop、/restart、/backup、/cmd；玩家 /kick、/ban、/op、/gamemode、/tp、/whitelist 等。变更类指令仅管理员可用，由本机 App 直连节点执行，密钥不进聊天。",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }

    if (showCreate) {
        CreateBotDialog(
            current = QqOfficialEngine.Store.config,
            onDismiss = { showCreate = false },
            onSave = { _, appId, appSecret, boundByQr ->
                val base = QqOfficialEngine.Store.config
                val next = base.copy(
                    appId = appId,
                    appSecret = appSecret,
                    locked = boundByQr || base.locked
                )
                QqOfficialEngine.Store.save(context, next)
                syncFromStore()
                showCreate = false
                toast(if (boundByQr) "机器人已绑定并自动锁定凭证" else "机器人凭证已保存")
            },
            openUrl = ::openUrl
        )
    }
}

/**
 * 「创建机器人」弹窗：只处理 QQ 平台凭证（扫码 / 手动），大模型配置移到主页面独立卡片。
 * 扫码走 q.qq.com 官方 create_bind_task / poll_bind_result，成功后本地解密得到 AppID/AppSecret。
 */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun CreateBotDialog(
    current: QqOfficialEngine.Config,
    onDismiss: () -> Unit,
    onSave: (String, String, String, Boolean) -> Unit,
    openUrl: (String) -> Unit
) {
    val platforms = listOf("QQ 官方机器人(Websocket,推荐)", "QQ 官方机器人(Webhook)")
    var expanded by remember { mutableStateOf(false) }
    var platform by remember { mutableStateOf(platforms[0]) }
    var scanMode by remember { mutableStateOf(true) }
    var botId by remember { mutableStateOf("default") }
    var appId by remember { mutableStateOf(current.appId) }
    var appSecret by remember { mutableStateOf(current.appSecret) }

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

    LaunchedEffect(bindTask?.taskId) {
        val task = bindTask ?: return@LaunchedEffect
        while (true) {
            delay(2000)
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
                DialogTitle("创建机器人", style = MaterialTheme.typography.headlineSmall)

                Text("① 选择消息平台类别", style = MaterialTheme.typography.titleMedium)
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

                Text("② 选择创建方式", style = MaterialTheme.typography.titleSmall)
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.clickable { scanMode = true }) {
                    RadioButton(selected = scanMode, onClick = { scanMode = true })
                    Text("扫码一键创建")
                }
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.clickable { scanMode = false }) {
                    RadioButton(selected = !scanMode, onClick = { scanMode = false })
                    Text("手动创建")
                }

                OutlinedTextField(botId, { botId = it }, label = { Text("机器人 ID（仅用于区分）") },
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
                    Text("扫码后手机 QQ 会显示「连接到 QQ Bot」列表，选一个机器人点「连接」即可自动拿到凭证。大模型请回主页面单独配置。",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                } else {
                    OutlinedTextField(appId, { appId = it }, label = { Text("AppID") },
                        singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(appSecret, { appSecret = it }, label = { Text("AppSecret") },
                        singleLine = true, visualTransformation = PasswordVisualTransformation(),
                        modifier = Modifier.fillMaxWidth())
                }

                TextButton(onClick = { openUrl("https://q.qq.com/") }) { Text("打开 QQ 开放平台 →") }

                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End,
                    verticalAlignment = Alignment.CenterVertically) {
                    TextButton(onClick = onDismiss) { Text("取消") }
                    Button(enabled = appId.isNotBlank() && appSecret.isNotBlank(), onClick = {
                        onSave(botId.ifBlank { "default" }, appId.trim(), appSecret, bindStatus.startsWith("✓"))
                    }) { Text("保存凭证") }
                }
            }
        }
    }
}
