package com.mcserver.node.compose

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** QQ 官方机器人配置页（1.0.4）。合规、不封号，手机无需公网地址。 */
@Composable
fun QqBotScreen(toast: (String) -> Unit) {
    val context = LocalContext.current
    var cfg by remember { mutableStateOf(QqOfficialEngine.Store.config) }
    var state by remember { mutableStateOf(QqOfficialEngine.state) }
    var detail by remember { mutableStateOf(QqOfficialEngine.detail) }
    var stats by remember { mutableIntStateOf(0) }
    var logVersion by remember { mutableIntStateOf(0) }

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
            Text("1. 打开 QQ 开放平台，用 QQ 扫码登录，创建机器人，记下 AppID 与 AppSecret。",
                style = MaterialTheme.typography.bodySmall)
            Text("2. 在机器人后台开通「群聊」能力，订阅 GROUP_AT_MESSAGE_CREATE（群 @ 消息）与 C2C_MESSAGE_CREATE（私聊）事件。",
                style = MaterialTheme.typography.bodySmall)
            Text("3. 在 QQ 群设置 → 群机器人 → 搜索你的机器人名称并添加（需群管理权限）；或在机器人后台用「添加到群」二维码让群主扫码授权。",
                style = MaterialTheme.typography.bodySmall)
            Text("4. 把 AppID / AppSecret 填到下面，点启动机器人，然后在群里 @它 说话即可。",
                style = MaterialTheme.typography.bodySmall)
            TextButton(onClick = { openUrl("https://q.qq.com/") }) { Text("打开 QQ 开放平台 →") }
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

        SectionCard("③ 大模型（OpenAI 兼容）") {
            OutlinedTextField(cfg.apiBase, { cfg = cfg.copy(apiBase = it) },
                label = { Text("API 地址，如 https://api.deepseek.com/v1") }, singleLine = true,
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
}
