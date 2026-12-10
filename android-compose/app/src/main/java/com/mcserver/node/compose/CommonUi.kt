package com.mcserver.node.compose

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import kotlinx.coroutines.launch
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.ui.geometry.Offset
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp

@Composable
fun SectionCard(
    title: String,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit
) {
    Card(
        modifier = modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            content()
        }
    }
}

@Composable
fun InfoRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(label, style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
        Text(value, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1.4f))
    }
}

@Composable
fun LoadingBox() {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        CircularProgressIndicator()
    }
}

@Composable
fun ErrorBox(message: String, retry: (() -> Unit)? = null) {
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(message, color = MaterialTheme.colorScheme.onErrorContainer)
            if (retry != null) {
                androidx.compose.material3.TextButton(onClick = retry) {
                    Text("重试", color = MaterialTheme.colorScheme.onErrorContainer)
                }
            }
        }
    }
}

@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun PullRefreshBox(
    modifier: Modifier = Modifier,
    showHint: Boolean = false,
    onRefresh: () -> Unit,
    content: @Composable () -> Unit
) {
    // Material3 的官方下拉刷新：内容不足一屏时也能拉动，
    // 指示器是圆形进度，不显示「下拉刷新」这类文字。
    var refreshing by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    androidx.compose.material3.pulltorefresh.PullToRefreshBox(
        isRefreshing = refreshing,
        onRefresh = {
            refreshing = true
            onRefresh()
            scope.launch {
                kotlinx.coroutines.delay(600)
                refreshing = false
            }
        },
        modifier = modifier.fillMaxSize()
    ) {
        content()
    }
}

/** 可搜索的版本选择弹窗：新建服务器与在线搭建共用。 */
@Composable
fun VersionPickerDialog(
    title: String,
    values: List<String>,
    onPick: (String) -> Unit,
    onDismiss: () -> Unit
) {
    var search by remember { mutableStateOf("") }
    val filtered = values.filter { search.isBlank() || it.contains(search, true) }
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { DialogTitle(title, iconSize = 22.dp, style = MaterialTheme.typography.titleMedium) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                androidx.compose.material3.OutlinedTextField(
                    search, { search = it }, label = { Text("搜索版本") },
                    singleLine = true, modifier = Modifier.fillMaxWidth()
                )
                androidx.compose.foundation.lazy.LazyColumn(
                    Modifier.fillMaxWidth().height(300.dp)
                ) {
                    items(filtered) { value ->
                        androidx.compose.material3.TextButton(
                            onClick = { onPick(value) },
                            modifier = Modifier.fillMaxWidth()
                        ) { Text(value) }
                    }
                }
            }
        },
        confirmButton = {
            androidx.compose.material3.TextButton(onClick = onDismiss) { Text("取消") }
        }
    )
}

@Composable
fun ScrollColumn(content: @Composable ColumnScope.() -> Unit) {
    val scroll = rememberScrollState()
    Column(
        Modifier.fillMaxSize().verticalScroll(scroll).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        content = content
    )
}

/** 1.1.7：全应用统一使用启动器图标，不再单独画拼图等占位图标。 */
@Composable
fun AppLogo(size: androidx.compose.ui.unit.Dp = 40.dp, modifier: Modifier = Modifier) {
    androidx.compose.foundation.Image(
        painter = painterResource(R.mipmap.ic_launcher),
        contentDescription = null,
        modifier = modifier.size(size)
    )
}

/** 1.1.8：所有弹窗统一使用应用图标 + 标题的标题栏。 */
@Composable
fun DialogTitle(
    text: String,
    modifier: Modifier = Modifier,
    iconSize: androidx.compose.ui.unit.Dp = 24.dp,
    style: androidx.compose.ui.text.TextStyle = MaterialTheme.typography.titleLarge
) {
    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically
    ) {
        AppLogo(size = iconSize)
        Spacer(Modifier.size(10.dp))
        Text(text, style = style, modifier = Modifier.weight(1f, fill = false))
    }
}

/** 1.1.7：统一输入框外观——描边圆角、聚焦主色、标签与占位提示分离。 */
@Composable
fun AppTextField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    singleLine: Boolean = true,
    maxLines: Int = 1,
    enabled: Boolean = true,
    visualTransformation: VisualTransformation = VisualTransformation.None,
    keyboardOptions: androidx.compose.foundation.text.KeyboardOptions =
        androidx.compose.foundation.text.KeyboardOptions.Default,
    trailingIcon: (@Composable () -> Unit)? = null
) {
    androidx.compose.material3.OutlinedTextField(
        value = value,
        onValueChange = onValueChange,
        label = { Text(label) },
        placeholder = placeholder?.let { text -> { Text(text) } },
        singleLine = singleLine,
        maxLines = if (singleLine) 1 else maxLines,
        enabled = enabled,
        visualTransformation = visualTransformation,
        keyboardOptions = keyboardOptions,
        trailingIcon = trailingIcon,
        shape = RoundedCornerShape(14.dp),
        colors = androidx.compose.material3.OutlinedTextFieldDefaults.colors(
            focusedBorderColor = MaterialTheme.colorScheme.primary,
            unfocusedBorderColor = MaterialTheme.colorScheme.outline
        ),
        modifier = modifier.fillMaxWidth()
    )
}

fun formatBytes(value: Number?): String {
    var size = (value?.toDouble() ?: 0.0).takeIf { it > 0 } ?: return "0 B"
    val units = arrayOf("B", "KB", "MB", "GB", "TB")
    var index = 0
    while (size >= 1024 && index < units.lastIndex) {
        size /= 1024
        index++
    }
    return (if (index == 0) size.toLong().toString() else String.format("%.1f", size)) + " " + units[index]
}

/** 运行按钮的语义色：启动绿、停止红、重启琥珀。三者都不跟随主题主色。 */
enum class ActionTone { Start, Stop, Restart }

private data class ActionToneColors(val solid: Color, val container: Color, val content: Color)

@Composable
private fun actionToneColors(tone: ActionTone): ActionToneColors {
    val light = MaterialTheme.colorScheme.background.luminance() > 0.5f
    return when (tone) {
        ActionTone.Start -> if (light) {
            ActionToneColors(Color(0xFF2E7D32), Color(0xFFE6F4E9), Color(0xFF1E5E23))
        } else {
            ActionToneColors(Color(0xFF43A047), Color(0xFF1E3524), Color(0xFF8FD79B))
        }
        ActionTone.Stop -> if (light) {
            ActionToneColors(Color(0xFFC62828), Color(0xFFFBEAE8), Color(0xFF9B1C1C))
        } else {
            ActionToneColors(Color(0xFFE53935), Color(0xFF3A1F1E), Color(0xFFFF9E97))
        }
        ActionTone.Restart -> if (light) {
            ActionToneColors(Color(0xFFE07B00), Color(0xFFFDF1DE), Color(0xFF8A4B00))
        } else {
            ActionToneColors(Color(0xFFFB8C00), Color(0xFF3A2C18), Color(0xFFFFC178))
        }
    }
}

/**
 * 运行按钮：颜色固定按动作语义（启动绿 / 停止红 / 重启琥珀），
 * 但深浅随服务器状态切换——
 * - 动作可用：语义色浅底 + 彩字 + 描边；
 * - 动作不可用（比如已停止时的「停止」）：灰色禁用；
 * - 正在执行：实心语义色 + 白字，并显示省略号。
 */
@Composable
fun ActionChip(
    label: String,
    tone: ActionTone,
    active: Boolean = true,
    busy: Boolean = false,
    enabled: Boolean = true,
    modifier: Modifier = Modifier,
    onClick: () -> Unit
) {
    val colors = actionToneColors(tone)
    val clickable = active && enabled && !busy
    val bgTarget = when {
        !active -> MaterialTheme.colorScheme.surfaceContainerHigh
        busy -> colors.solid
        else -> colors.container
    }
    val fgTarget = when {
        !active -> MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.45f)
        busy -> Color.White
        else -> colors.content
    }
    val background by animateColorAsState(bgTarget, tween(240), label = "act-bg")
    val content by animateColorAsState(fgTarget, tween(240), label = "act-fg")
    Button(
        onClick = onClick,
        enabled = clickable,
        modifier = modifier,
        shape = androidx.compose.foundation.shape.RoundedCornerShape(999.dp),
        border = if (clickable) BorderStroke(1.dp, colors.solid.copy(alpha = 0.5f)) else null,
        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 6.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = background,
            contentColor = content,
            disabledContainerColor = background,
            disabledContentColor = content
        )
    ) {
        Text(
            text = if (busy) "$label…" else label,
            style = MaterialTheme.typography.labelLarge,
            maxLines = 1
        )
    }
}

/**
 * 强行停止确认：所有「停止」按钮统一走这个弹窗。
 * 服务端是先发 stop 指令、超时再强杀，所以提示里把风险说清楚。
 */
@Composable
fun StopConfirmDialog(
    name: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit
) {
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { DialogTitle("强行停止", iconSize = 22.dp, style = MaterialTheme.typography.titleMedium) },
        text = {
            Text("确定强行停止「$name」？服务端会先收到 stop 指令，若超时未退出将被强制结束进程，未保存的世界进度可能丢失。")
        },
        confirmButton = {
            Button(
                onClick = onConfirm,
                colors = ButtonDefaults.buttonColors(
                    containerColor = MaterialTheme.colorScheme.error,
                    contentColor = MaterialTheme.colorScheme.onError
                )
            ) { Text("强行停止") }
        },
        dismissButton = {
            androidx.compose.material3.TextButton(onClick = onDismiss) { Text("取消") }
        }
    )
}
