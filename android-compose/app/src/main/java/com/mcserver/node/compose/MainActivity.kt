package com.mcserver.node.compose

import android.content.Intent
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Android
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.VpnKey
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

private val BlueLight = lightColorScheme(
    primary = Color(0xFF1A66C8), onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFD6E4F7), onPrimaryContainer = Color(0xFF07203D),
    secondary = Color(0xFF3C608C), secondaryContainer = Color(0xFFDCE8F7),
    onSecondaryContainer = Color(0xFF12283F), tertiaryContainer = Color(0xFFD8E6F8),
    onTertiaryContainer = Color(0xFF0B2440), surface = Color(0xFFF4F8FD),
    background = Color(0xFFF4F8FD),
    surfaceContainerLow = Color(0xFFFFFFFF), surfaceContainer = Color(0xFFEDF3FB),
    surfaceContainerHigh = Color(0xFFE6EEF8), onSurface = Color(0xFF16202B),
    onSurfaceVariant = Color(0xFF5B6B7F), outline = Color(0xFF7A8B9E),
    error = Color(0xFFB3261E), onError = Color(0xFFFFFFFF)
)
private val BlueDark = darkColorScheme(
    primary = Color(0xFF8FB8F0), onPrimary = Color(0xFF07203D),
    primaryContainer = Color(0xFF14355F), onPrimaryContainer = Color(0xFFC9DEFB),
    secondary = Color(0xFF8FB4DC), secondaryContainer = Color(0xFF2A3B4F),
    onSecondaryContainer = Color(0xFFD4E4F7), tertiaryContainer = Color(0xFF1B3C5C),
    onTertiaryContainer = Color(0xFFCFE3F8), surface = Color(0xFF10141A),
    background = Color(0xFF10141A),
    surfaceContainerLow = Color(0xFF171D26), surfaceContainer = Color(0xFF1E2530),
    surfaceContainerHigh = Color(0xFF27303C), onSurface = Color(0xFFE6EDF7),
    onSurfaceVariant = Color(0xFF9FB0C6), outline = Color(0xFF7C8DA3),
    error = Color(0xFFF2B8B5), onError = Color(0xFF601410)
)

data class ServerItem(
    val id: String,
    val name: String,
    val engine: String,
    val phase: String,
    val gamePort: Int,
    val apiPort: Int,
    val version: String
) {
    val running: Boolean get() = phase == "running"
}

data class MetricsInfo(val cpu: String, val ram: String, val disk: String)

fun parseServers(json: JSONObject): List<ServerItem> {
    val array = json.optJSONArray("instances") ?: return emptyList()
    return (0 until array.length()).map { i ->
        val obj = array.getJSONObject(i)
        ServerItem(
            id = obj.optString("id"),
            name = obj.optString("name", obj.optString("id")),
            engine = obj.optString("engine", "fabric"),
            phase = if (obj.has("phase")) obj.optString("phase") else if (obj.optBoolean("running")) "running" else "stopped",
            gamePort = obj.optInt("game_port", -1),
            apiPort = obj.optInt("api_port", -1),
            version = obj.optString("game_version", obj.optString("version", ""))
        )
    }
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // 前后台保活：先挂前台通知，再启动节点，降低被系统回收的概率。
        KeepAliveService.start(this)
        // 1.1.5：全局网络守卫。断网不退出应用，恢复后驱动面板/机器人自动校准。
        NetworkGuard.start(this)
        ThemeStore.load(this)
        ApiKeyStore.load(this)
        QqOfficialEngine.Store.load(this)
        // 1.0.7：浏览器面板通过节点桥接 API 操作 QQ 机器人，App 内轮询执行。
        QqBotBridge.start(this)
        // 1.1.7：浏览器「设备控制」桥接（亮度 / 音量 / 网络快捷设置）。
        DeviceBridge.start(this)
        if (QqOfficialEngine.Store.config.autoStart) {
            QqOfficialEngine.start(this)
        }
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.TIRAMISU) {
            runCatching {
                requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), 1001)
            }
        }
        setContent { NodeApp() }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NodeApp() {
    val context = LocalContext.current
    // 直接从安装包读版本号，改 build.gradle.kts 后自动同步，不用再手改界面。
    val versionName = remember {
        runCatching {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName
        }.getOrNull().orEmpty()
    }
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()

    // 1.1.6：首次启动须阅读并同意《用户使用通知书与隐私政策》，否则不进入主界面。
    val agreed = remember { mutableStateOf(AgreementStore.isAgreed(context)) }
    val tab = remember { mutableStateOf(0) }
    val selected = remember { mutableStateOf<ServerItem?>(null) }
    val themeMode = remember { mutableStateOf(0) } // 0 浅色 1 深色 2 跟随系统
    val baseUrl = remember { mutableStateOf(NodeApi.base) }
    val lanIp = remember { mutableStateOf<String?>(null) }
    // true = 地址自动跟随当前网络；手动指定后暂停跟随，设置页可恢复自动。
    val autoAddress = remember { mutableStateOf(true) }
    val bootLog = remember { mutableStateOf("正在准备 Java 服务端…") }
    val bootDone = remember { mutableStateOf(false) }
    val createOpen = remember { mutableStateOf(false) }
    val setupId = remember { mutableStateOf<String?>(null) }
    val setupName = remember { mutableStateOf("") }
    val setupAuto = remember { mutableStateOf(false) }
    val setupVersion = remember { mutableStateOf("") }
    val setupCore = remember { mutableStateOf("fabric") }
    val gameVersions = remember { mutableStateListOf<String>() }
    val servers = remember { mutableStateListOf<ServerItem>() }
    val metrics = remember { mutableStateOf(MetricsInfo("—", "—", "—")) }
    val loading = remember { mutableStateOf(true) }
    val error = remember { mutableStateOf("") }
    val total = remember { mutableStateOf(0) }
    val runningCount = remember { mutableStateOf(0) }

    val systemDark = androidx.compose.foundation.isSystemInDarkTheme()
    val dark = themeMode.value == 1 || (themeMode.value == 2 && systemDark)

    fun toast(message: String) {
        Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
    }

    /** 申请忽略电池优化：国产 ROM 不忽略的话，息屏几分钟后台进程就会被清掉。 */
    fun ignoreBattery() {
        runCatching {
            context.startActivity(
                Intent(
                    android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                    android.net.Uri.parse("package:${context.packageName}")
                )
            )
        }.onFailure { toast("无法打开电池优化设置：${it.message}") }
    }

    fun appSettings() {
        runCatching {
            context.startActivity(
                Intent(
                    android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    android.net.Uri.parse("package:${context.packageName}")
                )
            )
        }.onFailure { toast("无法打开应用设置：${it.message}") }
    }

    fun refreshAll() {
        scope.launch {
            error.value = ""
            try {
                val status = withContext(Dispatchers.IO) { NodeApi.get("/api/status") }
                val items = parseServers(status)
                servers.clear()
                servers.addAll(items)
                total.value = status.optInt("total", items.size)
                runningCount.value = status.optInt("running", items.count { it.running })
                try {
                    val m = withContext(Dispatchers.IO) { NodeApi.get("/api/metrics") }
                    val cpu = m.optJSONObject("cpu") ?: JSONObject()
                    val ram = m.optJSONObject("ram") ?: JSONObject()
                    val disk = (m.optJSONArray("storage")?.optJSONObject(0)) ?: JSONObject()
                    metrics.value = MetricsInfo(
                        cpu = "${cpu.optDouble("percent", 0.0).toInt()}% · ${cpu.optInt("cores", 0)} 核",
                        ram = "${formatBytes(ram.optLong("used", 0))} / ${formatBytes(ram.optLong("total", 0))}",
                        disk = "${formatBytes(disk.optLong("used", 0))} / ${formatBytes(disk.optLong("total", 0))}"
                    )
                } catch (_: Exception) { /* 资源卡失败不打断主流程 */ }
            } catch (e: Exception) {
                error.value = e.message ?: "读取节点状态失败"
            } finally {
                loading.value = false
            }
        }
    }

    fun createServer(body: JSONObject) {
        val name = body.optString("name")
        val engine = body.optString("engine", "fabric")
        val version = body.optString("game_version")
        if (name.isBlank()) {
            toast("请先填写实例名称")
            return
        }
        scope.launch {
            try {
                val result = withContext(Dispatchers.IO) { NodeApi.post("/api/instances", body) }
                createOpen.value = false
                refreshAll()
                if (engine != "horizon" && engine != "bds") {
                    val created = result.optJSONObject("instance")
                    val id = created?.optString("id").orEmpty()
                    if (id.isNotBlank()) {
                        setupId.value = id
                        setupName.value = created?.optString("name", name) ?: name
                        setupVersion.value = version
                        setupCore.value = engine
                        setupAuto.value = true
                        toast("服务器已创建，正在自动搭建")
                    }
                } else {
                    toast(if (engine == "bds") "服务器已创建；官方 BDS 需自行上传服务端文件" else "服务器已创建")
                }
            } catch (e: Exception) {
                toast("创建失败：${e.message}")
            }
        }
    }

    LaunchedEffect(createOpen.value) {
        if (!createOpen.value || gameVersions.isNotEmpty()) return@LaunchedEffect
        try {
            val versions = withContext(Dispatchers.IO) { NodeApi.get("/api/setup/versions") }
            gameVersions.addAll(versionList(versions.optJSONArray("game")))
        } catch (_: Exception) {
            gameVersions.addAll(listOf("26.4", "26.3", "1.21.1", "1.21", "1.20.1", "1.19.2"))
        }
    }

    LaunchedEffect(Unit) {
        val ip = withContext(Dispatchers.IO) { LanAddress.detect(context) }
        lanIp.value = ip
        if (autoAddress.value) {
            NodeApi.use(LanAddress.url(ip))
            baseUrl.value = NodeApi.base
        }
        scope.launch(Dispatchers.IO) {
            try {
                NodeBootstrap.bootstrap(context) { message -> bootLog.value = message }
                bootDone.value = true
                delay(800)
                refreshAll()
            } catch (e: Exception) {
                bootLog.value = "启动失败：${e.message}"
                bootDone.value = true
            }
        }
    }

    // 网络切换（WiFi 变更 / 切流量 / 断开重连）时重新取本机 IP，自动模式下同步节点地址。
    DisposableEffect(Unit) {
        val stop = LanAddress.watch(context) { ip ->
            lanIp.value = ip
            if (autoAddress.value) {
                val url = LanAddress.url(ip)
                if (NodeApi.base != url) {
                    NodeApi.use(url)
                    baseUrl.value = NodeApi.base
                    if (bootDone.value) refreshAll()
                }
            }
        }
        // 1.1.5：网络恢复时“自动校准”——重新探测 IP 并刷新全部面板数据。
        // 节点跑在本机，断网期间 127.0.0.1 一直可用，面板不会退出、功能照常；
        // 这里只在真正恢复联网后重连刷新，避免断网瞬间疯狂重试。
        val netListener: (Boolean) -> Unit = { isOnline ->
            if (isOnline) {
                val ip = LanAddress.detect(context)
                lanIp.value = ip
                if (autoAddress.value) {
                    val url = LanAddress.url(ip)
                    if (NodeApi.base != url) {
                        NodeApi.use(url)
                        baseUrl.value = NodeApi.base
                    }
                }
                if (bootDone.value) refreshAll()
            }
        }
        NetworkGuard.addListener(netListener)
        onDispose {
            stop()
            NetworkGuard.removeListener(netListener)
        }
    }

    fun applyAutoAddress() {
        autoAddress.value = true
        val ip = LanAddress.detect(context)
        lanIp.value = ip
        NodeApi.use(LanAddress.url(ip))
        baseUrl.value = NodeApi.base
        refreshAll()
        toast("已恢复自动获取：$baseUrl")
    }

    fun applyManualAddress(value: String) {
        val trimmed = value.trim()
        if (trimmed.isBlank()) {
            toast("请输入节点地址")
            return
        }
        autoAddress.value = false
        NodeApi.use(trimmed)
        baseUrl.value = NodeApi.base
        refreshAll()
        toast("已手动指定：$baseUrl（网络切换不再自动更新）")
    }

    val base = if (dark) BlueDark else BlueLight
    // 主色固定蓝；面板背景与卡片背景分开覆盖，各自带透明度。
    val panelColor = (ThemeStore.panelBackground ?: base.background).copy(alpha = ThemeStore.panelAlpha)
    val cardColor = (ThemeStore.cardBackground ?: base.surfaceContainerLow).copy(alpha = ThemeStore.cardAlpha)
    val scheme = base.copy(
        primary = ThemeStore.primary,
        primaryContainer = if (dark) Color(0xFF14355F) else Color(0xFFD6E4F7),
        onPrimaryContainer = if (dark) Color(0xFFC9DEFB) else Color(0xFF07203D),
        secondary = if (dark) Color(0xFF8FB4DC) else Color(0xFF3C608C),
        secondaryContainer = if (dark) Color(0xFF2A3B4F) else Color(0xFFDCE8F7),
        onSecondaryContainer = if (dark) Color(0xFFD4E4F7) else Color(0xFF12283F),
        background = panelColor,
        surface = panelColor,
        surfaceContainerLow = cardColor
    )
    MaterialTheme(colorScheme = scheme) {
        androidx.compose.foundation.layout.Box(
            Modifier
                .fillMaxSize()
                .background(panelColor)
        ) {
            ThemeStore.backgroundImage?.let { bitmap ->
                androidx.compose.foundation.Image(
                    bitmap = bitmap,
                    contentDescription = null,
                    modifier = Modifier.fillMaxSize(),
                    contentScale = androidx.compose.ui.layout.ContentScale.Crop,
                    alpha = ThemeStore.imageAlpha
                )
            }
        // 1.1.6：未同意用户协议时只显示协议页，不加载面板。
        if (!agreed.value) {
            AgreementScreen(onAgreed = { agreed.value = true })
            return@MaterialTheme
        }
        val current = selected.value
        if (current != null) {
            ServerDetailScreen(
                item = current,
                onBack = { selected.value = null },
                onChanged = { refreshAll() },
                onSetup = {
                    setupId.value = it.id
                    setupName.value = it.name
                    setupVersion.value = it.version
                    setupCore.value = it.engine
                    setupAuto.value = false
                },
                toast = ::toast
            )
            val detailSetupId = setupId.value
            if (detailSetupId != null) {
                SetupDialog(
                    instanceId = detailSetupId,
                    instanceName = setupName.value,
                    preferredGame = setupVersion.value,
                    core = setupCore.value,
                    autoStart = setupAuto.value,
                    onDismiss = { setupId.value = null },
                    onFinished = { refreshAll() },
                    toast = ::toast
                )
            }
            return@MaterialTheme
        }

        // 1.1.6：参考 Pojav v2.1「标签在左、内容在右」——横屏/平板用 NavigationRail，
        // 竖屏手机保持底部 NavigationBar。用 LocalConfiguration 宽度判断，避免新增依赖。
        val navItems = listOf(
            Triple("首页", Icons.Filled.Home, 0),
            Triple("服务器", Icons.Filled.PlayArrow, 1),
            Triple("穿透", Icons.Filled.VpnKey, 2),
            Triple("模组", Icons.Filled.Download, 3),
            Triple("QQ", Icons.Filled.Android, 4),
            Triple("设置", Icons.Filled.Settings, 5)
        )
        val wideScreen = androidx.compose.ui.platform.LocalConfiguration.current.screenWidthDp >= 600

        @Composable
        fun ScreenContent() {
            androidx.compose.foundation.layout.Box(
                Modifier.fillMaxSize().widthIn(max = 960.dp)
            ) {
                when (tab.value) {
                    0 -> LauncherHomeScreen(
                        servers = servers, total = total.value, running = runningCount.value,
                        metrics = metrics.value, loading = loading.value, error = error.value,
                        baseUrl = baseUrl.value, bootLog = bootLog.value, bootDone = bootDone.value,
                        versionName = versionName,
                        reload = ::refreshAll, onCreate = { createOpen.value = true },
                        onOpen = { selected.value = it },
                        toast = ::toast
                    )
                    1 -> ServerListScreen(
                        servers = servers, loading = loading.value, error = error.value,
                        reload = ::refreshAll, onCreate = { createOpen.value = true },
                        toast = ::toast,
                        onOpen = { selected.value = it }
                    )
                    2 -> TunnelScreen(toast = ::toast)
                    3 -> ModDownloadScreen(servers = servers, toast = ::toast)
                    4 -> QqBotScreen(toast = ::toast)
                    else -> SettingsScreen(
                        baseUrl = baseUrl.value,
                        lanIp = lanIp.value,
                        autoAddress = autoAddress.value,
                        bootLog = bootLog.value,
                        themeMode = themeMode.value,
                        onTheme = { themeMode.value = it },
                        onBaseUrl = ::applyManualAddress,
                        onAutoAddress = ::applyAutoAddress,
                        reload = ::refreshAll,
                        onOpenTunnel = { tab.value = 2 },
                        onIgnoreBattery = ::ignoreBattery,
                        onAppSettings = ::appSettings,
                        toast = ::toast
                    )
                }
            }
        }

        if (wideScreen) {
            Row(Modifier.fillMaxSize()) {
                NavigationRail(
                    containerColor = MaterialTheme.colorScheme.surfaceContainer,
                    header = {
                        AppLogo(size = 32.dp, modifier = Modifier.padding(vertical = 10.dp))
                    }
                ) {
                    navItems.forEach { (label, icon, index) ->
                        NavigationRailItem(
                            selected = tab.value == index,
                            onClick = { tab.value = index },
                            icon = { Icon(icon, contentDescription = label) },
                            label = { Text(label) }
                        )
                    }
                }
                Scaffold(
                    containerColor = Color.Transparent,
                    topBar = {
                        TopAppBar(
                            title = {
                                Column {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        AppLogo(size = 28.dp)
                                        Text(
                                            when (tab.value) {
                                                0 -> "MC Node 面板"
                                                1 -> "服务器列表"
                                                2 -> "内网穿透"
                                                3 -> "模组下载"
                                                4 -> "QQ 机器人"
                                                else -> "设置"
                                            },
                                            modifier = Modifier.padding(start = 8.dp)
                                        )
                                    }
                                    Text(baseUrl.value, style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            },
                            actions = {
                                IconButton(onClick = {
                                    clipboard.setText(AnnotatedString(baseUrl.value))
                                    toast("已复制局域网地址 ${baseUrl.value}")
                                }) { Icon(Icons.Filled.ContentCopy, contentDescription = "复制局域网地址") }
                                IconButton(onClick = { refreshAll() }) {
                                    Icon(Icons.Filled.Refresh, contentDescription = "刷新数据")
                                }
                            },
                            colors = TopAppBarDefaults.topAppBarColors(
                                containerColor = MaterialTheme.colorScheme.surface,
                                titleContentColor = MaterialTheme.colorScheme.onSurface
                            )
                        )
                    }
                ) { padding ->
                    androidx.compose.foundation.layout.Box(
                        Modifier.fillMaxSize().padding(padding),
                        contentAlignment = androidx.compose.ui.Alignment.TopCenter
                    ) { ScreenContent() }
                }
            }
        } else {
            Scaffold(
                containerColor = Color.Transparent,
                topBar = {
                    TopAppBar(
                        title = {
                            Column {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    AppLogo(size = 28.dp)
                                    Text(
                                        when (tab.value) {
                                            0 -> "MC Node 面板"
                                            1 -> "服务器列表"
                                            2 -> "内网穿透"
                                            3 -> "模组下载"
                                            4 -> "QQ 机器人"
                                            else -> "设置"
                                        },
                                        modifier = Modifier.padding(start = 8.dp)
                                    )
                                    if (versionName.isNotBlank()) {
                                        Text(
                                            "v$versionName",
                                            style = MaterialTheme.typography.labelSmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            modifier = Modifier.padding(start = 6.dp)
                                        )
                                    }
                                }
                                Text(baseUrl.value, style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        },
                        actions = {
                            IconButton(onClick = {
                                clipboard.setText(AnnotatedString(baseUrl.value))
                                toast("已复制局域网地址 ${baseUrl.value}")
                            }) { Icon(Icons.Filled.ContentCopy, contentDescription = "复制局域网地址") }
                            IconButton(onClick = { refreshAll() }) {
                                Icon(Icons.Filled.Refresh, contentDescription = "刷新数据")
                            }
                        },
                        colors = TopAppBarDefaults.topAppBarColors(
                            containerColor = MaterialTheme.colorScheme.surface,
                            titleContentColor = MaterialTheme.colorScheme.onSurface
                        )
                    )
                },
                bottomBar = {
                    NavigationBar(containerColor = MaterialTheme.colorScheme.surfaceContainer) {
                        navItems.forEach { (label, icon, index) ->
                            NavigationBarItem(
                                selected = tab.value == index,
                                onClick = { tab.value = index },
                                icon = { Icon(icon, contentDescription = label) },
                                label = { Text(label) },
                                alwaysShowLabel = true
                            )
                        }
                    }
                }
            ) { padding ->
                androidx.compose.foundation.layout.Box(
                    Modifier.fillMaxSize().padding(padding),
                    contentAlignment = androidx.compose.ui.Alignment.TopCenter
                ) { ScreenContent() }
            }
        }

        if (createOpen.value) {
            CreateServerDialog(
                gameVersions = gameVersions.toList(),
                onDismiss = { createOpen.value = false },
                onCreate = { body -> createServer(body) },
                toast = ::toast
            )
        }

        val sid = setupId.value
        if (sid != null) {
            SetupDialog(
                instanceId = sid,
                instanceName = setupName.value,
                preferredGame = setupVersion.value,
                core = setupCore.value,
                autoStart = setupAuto.value,
                onDismiss = { setupId.value = null },
                onFinished = { refreshAll() },
                toast = ::toast
            )
        }
            }
    }
}
