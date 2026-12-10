package com.mcserver.node.compose

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Cloud
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Memory
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Storage
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/**
 * 1.1.6：启动器风格首页（参考 ZL2 / Pojav / HMCL-PE）。
 *
 * 结构：Hero 状态卡（账号位/版本/主操作） + 快速操作网格 + 资源监控 + 服务器卡片流。
 * 保持与 HomeScreen 完全相同的入参，行为不变，只重绘视觉与信息层级。
 */
@Composable
fun LauncherHomeScreen(
    servers: List<ServerItem>,
    total: Int,
    running: Int,
    metrics: MetricsInfo,
    loading: Boolean,
    error: String,
    baseUrl: String,
    bootLog: String,
    bootDone: Boolean,
    versionName: String,
    reload: () -> Unit,
    onCreate: () -> Unit,
    onOpen: (ServerItem) -> Unit,
    toast: (String) -> Unit
) {
    PullRefreshBox(onRefresh = reload) {
        LazyColumn(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp)
        ) {
            item {
                HeroCard(
                    bootDone = bootDone,
                    bootLog = bootLog,
                    running = running,
                    total = total,
                    versionName = versionName
                )
            }
            item {
                QuickActions(
                    onCreate = onCreate,
                    onCopyAddress = {
                        toast("局域网地址：$baseUrl")
                    },
                    onRefresh = reload,
                    baseUrl = baseUrl
                )
            }
            item {
                SectionTitle("运行资源", trailing = {
                    TextButton(onClick = reload) {
                        Icon(Icons.Filled.Refresh, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.size(4.dp))
                        Text("刷新")
                    }
                })
            }
            item {
                MetricsCard(metrics)
            }
            item {
                SectionTitle("服务器实例", trailing = {
                    Text("$total 个", style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                })
            }
            if (loading) {
                item {
                    Card(Modifier.fillMaxWidth(), colors = CardDefaults.cardColors(
                        containerColor = MaterialTheme.colorScheme.surfaceContainerLow)) {
                        Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) {
                            CircularProgressIndicator()
                        }
                    }
                }
            } else if (error.isNotEmpty()) {
                item { ErrorBox(error, reload) }
            } else if (servers.isEmpty()) {
                item {
                    Card(
                        modifier = Modifier.fillMaxWidth(),
                        shape = RoundedCornerShape(20.dp),
                        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
                    ) {
                        Column(
                            Modifier.fillMaxWidth().padding(24.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(12.dp)
                        ) {
                            Icon(Icons.Filled.Add, contentDescription = null,
                                modifier = Modifier.size(40.dp), tint = MaterialTheme.colorScheme.primary)
                            Text("还没有服务器实例", style = MaterialTheme.typography.titleMedium)
                            Text("创建第一个实例，开始搭建你的 Minecraft 服务器",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                            FilledTonalButton(onClick = onCreate, shape = RoundedCornerShape(14.dp)) {
                                Text("新建服务器")
                            }
                        }
                    }
                }
            } else {
                items(servers, key = { it.id }) { server ->
                    LauncherServerCard(server, onOpen, toast)
                }
            }
            item { Spacer(Modifier.height(8.dp)) }
        }
    }
}

/** Hero 卡：只展示应用标识、版本、节点状态与实例运行概况。 */
@Composable
private fun HeroCard(
    bootDone: Boolean,
    bootLog: String,
    running: Int,
    total: Int,
    versionName: String
) {
    val tone = if (bootDone) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.tertiary
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(24.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer)
    ) {
        Box(Modifier.fillMaxWidth()) {
            // 顶部渐变装饰带，呼应启动器首页的品牌区。
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(6.dp)
                    .background(Brush.horizontalGradient(
                        listOf(MaterialTheme.colorScheme.primary, MaterialTheme.colorScheme.tertiary)
                    ))
            )
            Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    AppLogo(size = 48.dp)
                    Spacer(Modifier.size(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text("MC Node", style = MaterialTheme.typography.headlineSmall,
                            fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onPrimaryContainer)
                        Text("本地 Minecraft 服务器面板 · v$versionName",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.8f))
                    }
                    Surface(shape = RoundedCornerShape(999.dp), color = MaterialTheme.colorScheme.surfaceContainerLow) {
                        Row(
                            Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            Box(Modifier.size(8.dp).clip(CircleShape).background(tone))
                            Text(if (bootDone) "节点在线" else "启动中",
                                style = MaterialTheme.typography.labelMedium)
                        }
                    }
                }

                Text(
                    if (bootDone) "$running / $total 个实例正在运行" else bootLog,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onPrimaryContainer
                )

            }
        }
    }
}

/** 快速操作网格：新建实例 / 复制地址 / 刷新。 */
@Composable
private fun QuickActions(
    onCreate: () -> Unit,
    onCopyAddress: () -> Unit,
    onRefresh: () -> Unit,
    baseUrl: String
) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        QuickActionCard(
            icon = Icons.Filled.Add,
            label = "新建实例",
            sub = "搭建服务器",
            modifier = Modifier.weight(1f),
            onClick = onCreate
        )
        QuickActionCard(
            icon = Icons.Filled.ContentCopy,
            label = "局域网地址",
            sub = if (baseUrl.length > 22) baseUrl.take(22) + "…" else baseUrl,
            modifier = Modifier.weight(1f),
            onClick = onCopyAddress
        )
        QuickActionCard(
            icon = Icons.Filled.Refresh,
            label = "刷新数据",
            sub = "同步状态",
            modifier = Modifier.weight(1f),
            onClick = onRefresh
        )
    }
}

@Composable
private fun QuickActionCard(
    icon: ImageVector,
    label: String,
    sub: String,
    modifier: Modifier = Modifier,
    onClick: () -> Unit
) {
    Card(
        onClick = onClick,
        modifier = modifier,
        shape = RoundedCornerShape(18.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
    ) {
        Column(
            Modifier.fillMaxWidth().padding(14.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Icon(icon, contentDescription = null, modifier = Modifier.size(26.dp),
                tint = MaterialTheme.colorScheme.primary)
            Text(label, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Medium)
            Text(sub, style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
    }
}

@Composable
private fun SectionTitle(title: String, trailing: @Composable (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold,
            modifier = Modifier.weight(1f))
        trailing?.invoke()
    }
}

/** 资源监控：CPU / 内存 / 存储三卡，数据缺失时显示占位。 */
@Composable
private fun MetricsCard(metrics: MetricsInfo) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(20.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
    ) {
        Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            MetricTile(Icons.Filled.Memory, "CPU", metrics.cpu, Modifier.weight(1f))
            MetricTile(Icons.Filled.Storage, "内存", metrics.ram, Modifier.weight(1f))
            MetricTile(Icons.Filled.Cloud, "存储", metrics.disk, Modifier.weight(1f))
        }
    }
}

@Composable
private fun MetricTile(icon: ImageVector, label: String, value: String, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(icon, contentDescription = null, modifier = Modifier.size(16.dp),
                tint = MaterialTheme.colorScheme.primary)
            Text(label, style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Text(value, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, maxLines = 2)
    }
}

/** 服务器卡片：状态色条 + 名称 + 引擎/版本 + 端口，点击进入详情。 */
@Composable
private fun LauncherServerCard(server: ServerItem, onOpen: (ServerItem) -> Unit, toast: (String) -> Unit) {
    val running = server.running || server.phase == "running"
    val statusColor = if (running) Color(0xFF2E7D32) else MaterialTheme.colorScheme.outline
    Card(
        onClick = { onOpen(server) },
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(20.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
    ) {
        Row(Modifier.fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier
                    .size(44.dp)
                    .clip(RoundedCornerShape(14.dp))
                    .background(statusColor.copy(alpha = 0.14f)),
                contentAlignment = Alignment.Center
            ) {
                Box(Modifier.size(12.dp).clip(CircleShape).background(statusColor))
            }
            Spacer(Modifier.size(14.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(server.name, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Text(
                    "${server.engine.uppercase()} · ${server.version.ifBlank { "默认版本" }}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                Text(
                    if (server.gamePort > 0) "游戏端口 ${server.gamePort}" else "未分配端口",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            Surface(shape = RoundedCornerShape(999.dp),
                color = if (running) Color(0xFFE6F4E9) else MaterialTheme.colorScheme.surfaceContainerHigh) {
                Text(
                    if (running) "运行中" else "已停止",
                    style = MaterialTheme.typography.labelMedium,
                    color = if (running) Color(0xFF1E5E23) else MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 5.dp)
                )
            }
        }
    }
}
