package com.mcserver.node.compose

import android.Manifest
import android.content.Context
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver

/**
 * 1.1.6：用户使用通知书 / 用户协议。
 *
 * 参考 ZL / ZPCL / HMCL-PE / Pojav 等手机启动器的首次启动流程：
 * 启动 LOGO → 协议弹窗（长文可滚动 + 拒绝/同意双按钮 + 拒绝即退出）→ 首次权限确认 → 进入主界面。
 * 同意状态写入 SharedPreferences，未同意不得使用应用；不提供「不再提示」跳过选项。
 */
object AgreementStore {
    private const val PREFS = "mcnode-agreement"
    private const val KEY_AGREED = "agreed"
    private const val KEY_VERSION = "version"
    // 1.1.8：新增首次权限引导，协议版本 +1，老用户下次进入会重新确认。
    private const val AGREEMENT_VERSION = 2

    fun isAgreed(context: Context): Boolean {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        return prefs.getBoolean(KEY_AGREED, false) && prefs.getInt(KEY_VERSION, 0) == AGREEMENT_VERSION
    }

    fun setAgreed(context: Context) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putBoolean(KEY_AGREED, true)
            .putInt(KEY_VERSION, AGREEMENT_VERSION)
            .apply()
    }
}

/** 应用退出：从 Activity 结束整个任务栈。 */
private fun exitApp(context: Context) {
    Toast.makeText(context, "未同意用户协议，无法使用 MC Node", Toast.LENGTH_SHORT).show()
    (context as? ComponentActivity)?.finish()
}

@Composable
fun AgreementScreen(onAgreed: () -> Unit) {
    val context = LocalContext.current
    var confirmReject by remember { mutableStateOf(false) }
    var showPermissionGuide by remember { mutableStateOf(false) }
    var permissionRevision by remember { mutableStateOf(0) }
    val scroll = rememberScrollState()

    val notificationLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        permissionRevision++
        if (!granted) {
            Toast.makeText(context, "未授予通知权限，搭建进度将不显示", Toast.LENGTH_SHORT).show()
        }
    }

    // 从系统设置页返回时刷新权限状态。
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) permissionRevision++
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    val notificationGranted = remember(permissionRevision) { AppPermissions.notificationGranted(context) }
    val allFilesGranted = remember(permissionRevision) { AppPermissions.allFilesGranted(context) }
    val writeSettingsGranted = remember(permissionRevision) { AppPermissions.writeSettingsGranted(context) }
    val batteryGranted = remember(permissionRevision) { AppPermissions.batteryOptimizationIgnored(context) }

    fun enterApp() {
        AgreementStore.setAgreed(context)
        onAgreed()
    }

    Column(
        Modifier
            .fillMaxSize()
            .padding(horizontal = 20.dp, vertical = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        Spacer(Modifier.height(12.dp))
        AppLogo(size = 64.dp)
        Text("MC Node", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold)
        Text(
            "用户使用通知书与隐私政策",
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )

        Card(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f, fill = true),
            shape = RoundedCornerShape(20.dp),
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
        ) {
            Column(
                Modifier
                    .fillMaxSize()
                    .verticalScroll(scroll)
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Text("感谢您选择 MC Node。使用前请仔细阅读并同意以下条款。", style = MaterialTheme.typography.bodyMedium)

                AgreementSection("一、服务说明") {
                    AgreementParagraph("MC Node 是一款运行在 Android 设备上的本地 Minecraft 服务器管理工具，可在手机本机启动并管理 Java 版 / 基岩版（Nukkit）服务器实例，提供面板访问、局域网地址、内网穿透、模组下载、控制台指令与 QQ 机器人接入等功能。")
                    AgreementParagraph("本应用为本地工具，不托管、不运营任何 Minecraft 服务器，也不提供游戏本体。游戏客户端、Java 运行环境及模组资源由您自行获取并确认其授权与兼容性。")
                }
                AgreementSection("二、权限与本地资源") {
                    AgreementParagraph("同意后会在本页引导您确认必要权限：通知权限用于展示后台搭建进度；所有文件访问权限用于把实例放到共享存储目录；修改系统设置权限用于浏览器「设备」窗口调整亮度；忽略电池优化用于避免后台搭建被系统停止。")
                    AgreementParagraph("网络访问、网络状态读取、前台服务与唤醒锁属于安装时声明的权限，无需单独弹窗授权。应用仅在您的设备本地读写服务器实例文件与配置，不会在未经您许可的情况下上传您的存档或文件。")
                    AgreementParagraph("若您使用内网穿透功能，相应流量会经由您配置的隧道服务端；请自行确认隧道服务提供方的条款与安全性。")
                }
                AgreementSection("三、QQ 机器人与第三方模型") {
                    AgreementParagraph("如您启用 QQ 机器人功能，应用会通过 QQ 官方开放平台接口与机器人网关通信，并按您的配置与您选择的大模型服务交互。AppID、AppSecret、API Key 等凭证仅保存在本机，不会由本应用主动上传至任何第三方；请妥善保管，避免泄露。")
                    AgreementParagraph("机器人执行的管理指令以您的配置为准。您应自行设定管理员、白名单与黑名单，并确认授予的权限范围，避免因配置不当造成服务器数据变更。")
                }
                AgreementSection("四、使用规范") {
                    AgreementParagraph("您承诺将本应用用于合法合规的用途，不用于侵犯他人权益、破坏网络安全或违反《我的世界》最终用户许可协议的行为。因违规使用导致的账号封禁、数据损失或其他后果，由您自行承担。")
                    AgreementParagraph("服务器存档与配置请定期备份。应用不对因设备故障、系统限制、网络中断、模组冲突或操作不当造成的数据丢失承担责任。")
                }
                AgreementSection("五、免责声明") {
                    AgreementParagraph("本应用按「现状」提供，不保证在所有设备与系统版本上完全兼容。模组、整合包与游戏版本的兼容性由其各自作者负责。继续下载或使用第三方资源所产生的风险，由您自行判断与承担。")
                }
                AgreementSection("六、条款更新") {
                    AgreementParagraph("本协议条款发生实质性变更时，应用会在下次启动重新展示本通知书并再次征得您的同意。若您不同意更新后的条款，可停止使用本应用。")
                }
                Text(
                    "点击「同意并继续」即表示您已阅读并同意上述全部条款，随后会进入首次权限确认。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Start
                )
                Spacer(Modifier.height(8.dp))
            }
        }

        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            OutlinedButton(
                onClick = { confirmReject = true },
                modifier = Modifier.weight(1f).height(52.dp),
                shape = RoundedCornerShape(16.dp)
            ) { Text("不同意") }
            Button(
                onClick = {
                    showPermissionGuide = true
                    if (!notificationGranted && android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.TIRAMISU) {
                        notificationLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                    }
                },
                modifier = Modifier.weight(1.4f).height(52.dp),
                shape = RoundedCornerShape(16.dp)
            ) { Text("同意并继续") }
        }
    }

    if (confirmReject) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { confirmReject = false },
            title = {
                DialogTitle(
                    "确认拒绝？",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = { Text("拒绝后将无法使用 MC Node，应用会立即退出。") },
            confirmButton = {
                TextButton(onClick = { exitApp(context) }) { Text("退出应用") }
            },
            dismissButton = {
                TextButton(onClick = { confirmReject = false }) { Text("返回阅读") }
            }
        )
    }

    if (showPermissionGuide) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { showPermissionGuide = false },
            title = {
                DialogTitle(
                    "首次权限确认",
                    iconSize = 22.dp,
                    style = MaterialTheme.typography.titleMedium
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        "以下权限用于后台保活、实例文件与设备控制。特殊权限需要跳转到系统设置开启，返回后状态会自动刷新。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    PermissionRow(
                        title = "通知权限",
                        description = "显示搭建进度与后台服务通知",
                        granted = notificationGranted,
                        action = "授权"
                    ) {
                        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.TIRAMISU) {
                            notificationLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                        }
                    }
                    PermissionRow(
                        title = "所有文件访问",
                        description = "把实例保存到共享存储目录",
                        granted = allFilesGranted,
                        action = "去开启"
                    ) { AppPermissions.openAllFilesSettings(context) }
                    PermissionRow(
                        title = "修改系统设置",
                        description = "浏览器「设备」窗口调整屏幕亮度",
                        granted = writeSettingsGranted,
                        action = "去开启"
                    ) { AppPermissions.openWriteSettings(context) }
                    PermissionRow(
                        title = "忽略电池优化",
                        description = "避免后台搭建时被系统停止",
                        granted = batteryGranted,
                        action = "去开启"
                    ) { AppPermissions.openBatterySettings(context) }
                }
            },
            confirmButton = {
                Button(onClick = { enterApp() }) { Text("完成并进入") }
            },
            dismissButton = {
                TextButton(onClick = { enterApp() }) { Text("暂不授权，直接进入") }
            }
        )
    }
}

@Composable
private fun PermissionRow(
    title: String,
    description: String,
    granted: Boolean,
    action: String,
    onClick: () -> Unit
) {
    Row(
        Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
            Text(
                description,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
        TextButton(onClick = onClick, enabled = !granted) {
            Text(if (granted) "已开启" else action)
        }
    }
}

@Composable
private fun AgreementSection(title: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.primary)
        content()
    }
}

@Composable
private fun AgreementParagraph(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant, lineHeight = MaterialTheme.typography.bodySmall.lineHeight)
}
