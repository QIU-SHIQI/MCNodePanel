package com.mcserver.node.compose

import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import java.io.File

/**
 * 主题自定义：面板背景、卡片背景、背景图片与透明度。
 *
 * 主色固定为蓝色（不再提供多色切换），所以这里没有 primary 的 setter；
 * 三个运行按钮（启动/停止/重启）用的是语义色，也不受主色影响。
 */
object ThemeStore {
    private const val PREFS = "mcnode-theme"
    private const val KEY_PANEL_BG = "panel_bg"
    private const val KEY_CARD_BG = "card_bg"
    private const val KEY_PANEL_ALPHA = "panel_alpha"
    private const val KEY_CARD_ALPHA = "card_alpha"
    private const val KEY_IMAGE = "image"
    private const val KEY_IMAGE_ALPHA = "image_alpha"
    private const val KEY_SCRIM = "scrim"

    /** 固定主色：Material 蓝。 */
    val primary = Color(0xFF1A66C8)

    /** 面板（整页）背景预设：浅蓝白 / 灰蓝 / 深色。 */
    val panelPresets = listOf(
        Color(0xFFE7EEF9),
        Color(0xFFDCE6F4),
        Color(0xFF1A1C20)
    )

    /** 卡片背景预设：纯白 / 浅灰蓝 / 深蓝灰。 */
    val cardPresets = listOf(
        Color(0xFFFFFFFF),
        Color(0xFFF1F5FB),
        Color(0xFF232A35)
    )

    /** null 表示跟随当前浅色/深色主题。 */
    var panelBackground by mutableStateOf<Color?>(null)
        private set
    var cardBackground by mutableStateOf<Color?>(null)
        private set
    /** 面板 / 卡片背景透明度，1 = 不透明。 */
    var panelAlpha by mutableStateOf(1f)
        private set
    var cardAlpha by mutableStateOf(1f)
        private set
    var imagePath by mutableStateOf<String?>(null)
        private set
    var imageAlpha by mutableStateOf(0.30f)
        private set
    var scrimAlpha by mutableStateOf(0.45f)
        private set

    var backgroundImage by mutableStateOf<ImageBitmap?>(null)
        private set

    fun load(context: Context) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        // 旧版本存过紫/青等主色，这里统一忽略，固定蓝色。
        panelBackground = prefs.getInt(KEY_PANEL_BG, 0).takeIf { it != 0 }?.let { Color(it) }
        cardBackground = prefs.getInt(KEY_CARD_BG, 0).takeIf { it != 0 }?.let { Color(it) }
        panelAlpha = prefs.getFloat(KEY_PANEL_ALPHA, 1f).coerceIn(0.15f, 1f)
        cardAlpha = prefs.getFloat(KEY_CARD_ALPHA, 1f).coerceIn(0.15f, 1f)
        imagePath = prefs.getString(KEY_IMAGE, null)?.takeIf { File(it).isFile }
        imageAlpha = prefs.getFloat(KEY_IMAGE_ALPHA, 0.30f)
        scrimAlpha = prefs.getFloat(KEY_SCRIM, 0.45f)
        backgroundImage = imagePath?.let { path ->
            runCatching { BitmapFactory.decodeFile(path)?.asImageBitmap() }.getOrNull()
        }
        if (backgroundImage == null) imagePath = null
    }

    fun setPanelBackground(context: Context, color: Color?) {
        panelBackground = color
        save(context)
    }

    fun setCardBackground(context: Context, color: Color?) {
        cardBackground = color
        save(context)
    }

    fun setPanelAlpha(context: Context, value: Float) {
        panelAlpha = value.coerceIn(0.15f, 1f)
        save(context)
    }

    fun setCardAlpha(context: Context, value: Float) {
        cardAlpha = value.coerceIn(0.15f, 1f)
        save(context)
    }

    fun setImageAlpha(context: Context, value: Float) {
        imageAlpha = value.coerceIn(0f, 1f)
        save(context)
    }

    fun setScrimAlpha(context: Context, value: Float) {
        scrimAlpha = value.coerceIn(0f, 1f)
        save(context)
    }

    /** 把选中的图片复制到私有目录并立即生效。 */
    fun setImage(context: Context, uri: Uri) {
        val target = File(context.filesDir, "theme-background.img")
        runCatching {
            context.contentResolver.openInputStream(uri)?.use { input ->
                target.outputStream().use { output -> input.copyTo(output) }
            }
        }.onSuccess {
            imagePath = target.absolutePath
            backgroundImage = BitmapFactory.decodeFile(target.absolutePath)?.asImageBitmap()
            save(context)
        }
    }

    fun clearImage(context: Context) {
        imagePath?.let { runCatching { File(it).delete() } }
        imagePath = null
        backgroundImage = null
        save(context)
    }

    private fun save(context: Context) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putInt(KEY_PANEL_BG, panelBackground?.value?.toLong()?.toInt() ?: 0)
            .putInt(KEY_CARD_BG, cardBackground?.value?.toLong()?.toInt() ?: 0)
            .putFloat(KEY_PANEL_ALPHA, panelAlpha)
            .putFloat(KEY_CARD_ALPHA, cardAlpha)
            .putString(KEY_IMAGE, imagePath)
            .putFloat(KEY_IMAGE_ALPHA, imageAlpha)
            .putFloat(KEY_SCRIM, scrimAlpha)
            .apply()
    }
}
