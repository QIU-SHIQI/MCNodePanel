package com.mcserver.node.compose

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.provider.Settings
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * 1.1.7：浏览器「设备控制」桥接。
 *
 * 浏览器面板写命令到节点，App 轮询白名单动作后执行，并把手机状态回写节点。
 * 修改系统亮度需要用户授予「修改系统设置」权限；不再提供网络快捷设置跳转。
 */
object DeviceBridge {
    private val errorHandler = CoroutineExceptionHandler { _, throwable ->
        message = "设备桥接异常：${throwable.message}"
    }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO + errorHandler)
    @Volatile
    private var started = false
    private var lastSeq = 0L
    @Volatile
    private var message = "设备桥接已就绪"

    fun start(context: Context) {
        if (started) return
        started = true
        val app = context.applicationContext
        scope.launch {
            lastSeq = runCatching {
                NodeApi.get("/api/device/command").optLong("seq", 0)
            }.getOrDefault(0)
            while (started && isActive) {
                try {
                    val command = NodeApi.get("/api/device/command")
                    val seq = command.optLong("seq", 0)
                    val action = command.optString("action", "")
                    if (seq > lastSeq && action.isNotBlank()) {
                        lastSeq = seq
                        execute(app, action, command.optJSONObject("payload") ?: JSONObject())
                        runCatching {
                            NodeApi.post("/api/device/command/ack", JSONObject().put("seq", seq))
                        }
                    }
                    publishStatus(app)
                } catch (_: Exception) {
                    // 节点未启动或网络抖动时静默重试，绝不影响主界面。
                }
                delay(1500)
            }
        }
    }

    private suspend fun execute(context: Context, action: String, payload: JSONObject) {
        val app = context.applicationContext
        withContext(Dispatchers.Main) {
            try {
                when (action) {
                    "set_brightness" -> {
                        if (!Settings.System.canWrite(app)) {
                            message = "请先授权「修改系统设置」，再调整亮度"
                            openWriteSettings(app)
                            return@withContext
                        }
                        val percent = payload.optInt("value", 50).coerceIn(1, 100)
                        val actual = (percent * 255 / 100f).toInt().coerceIn(1, 255)
                        Settings.System.putInt(
                            app.contentResolver,
                            Settings.System.SCREEN_BRIGHTNESS_MODE,
                            Settings.System.SCREEN_BRIGHTNESS_MODE_MANUAL
                        )
                        Settings.System.putInt(
                            app.contentResolver,
                            Settings.System.SCREEN_BRIGHTNESS,
                            actual
                        )
                        message = "屏幕亮度已设为 $percent%"
                    }
                    "brightness_auto" -> {
                        if (!Settings.System.canWrite(app)) {
                            message = "请先授权「修改系统设置」，再切换自动亮度"
                            openWriteSettings(app)
                            return@withContext
                        }
                        val enabled = payload.optBoolean("enabled", true)
                        Settings.System.putInt(
                            app.contentResolver,
                            Settings.System.SCREEN_BRIGHTNESS_MODE,
                            if (enabled) Settings.System.SCREEN_BRIGHTNESS_MODE_AUTOMATIC
                            else Settings.System.SCREEN_BRIGHTNESS_MODE_MANUAL
                        )
                        message = if (enabled) "已开启自动亮度" else "已关闭自动亮度"
                    }
                    "set_volume" -> {
                        val audio = app.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
                        if (audio == null) {
                            message = "无法访问系统音量"
                        } else {
                            val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
                            val percent = payload.optInt("value", 50).coerceIn(0, 100)
                            audio.setStreamVolume(
                                AudioManager.STREAM_MUSIC,
                                (max * percent / 100f).toInt().coerceIn(0, max),
                                AudioManager.FLAG_SHOW_UI
                            )
                            message = "媒体音量已设为 $percent%"
                        }
                    }
                    "open_write_settings" -> {
                        message = "请在系统设置中允许修改系统设置"
                        openWriteSettings(app)
                    }
                }
            } catch (e: Exception) {
                message = "操作失败：${e.message}"
            }
        }
    }

    private fun open(context: Context, action: String) {
        runCatching {
            context.startActivity(Intent(action).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }.onFailure { message = "无法打开设置：${it.message}" }
    }

    private fun openWriteSettings(context: Context) {
        runCatching {
            context.startActivity(
                Intent(
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) Settings.ACTION_MANAGE_WRITE_SETTINGS
                    else Settings.ACTION_SETTINGS,
                    Uri.parse("package:${context.packageName}")
                ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
        }.onFailure { message = "无法打开修改系统设置页面：${it.message}" }
    }

    private suspend fun publishStatus(context: Context) {
        val app = context.applicationContext
        val snapshot = withContext(Dispatchers.Main) {
            val resolver = app.contentResolver
            val canWrite = Settings.System.canWrite(app)
            val auto = runCatching {
                Settings.System.getInt(
                    resolver,
                    Settings.System.SCREEN_BRIGHTNESS_MODE,
                    Settings.System.SCREEN_BRIGHTNESS_MODE_MANUAL
                ) == Settings.System.SCREEN_BRIGHTNESS_MODE_AUTOMATIC
            }.getOrDefault(false)
            val raw = runCatching {
                Settings.System.getInt(resolver, Settings.System.SCREEN_BRIGHTNESS, 125)
            }.getOrDefault(125)
            val brightness = (raw * 100f / 255f).toInt().coerceIn(0, 100)
            val audio = app.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
            val volumeMax = audio?.getStreamMaxVolume(AudioManager.STREAM_MUSIC) ?: 100
            val volume = audio?.getStreamVolume(AudioManager.STREAM_MUSIC) ?: 0
            val cm = app.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            val active = cm?.activeNetwork
            val caps = active?.let { cm?.getNetworkCapabilities(it) }
            val wifi = caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
            val online = caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) == true
            val battery = app.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
            val level = battery?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
            val scale = battery?.getIntExtra(BatteryManager.EXTRA_SCALE, 100) ?: 100
            val batteryPercent = if (level >= 0 && scale > 0) level * 100 / scale else 0
            val charging = (battery?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0
            JSONObject()
                .put("brightness", brightness)
                .put("brightnessAuto", auto)
                .put("writeSettingsGranted", canWrite)
                .put("volume", if (volumeMax > 0) volume * 100 / volumeMax else 0)
                .put("volumeMax", volumeMax)
                .put("online", online)
                .put("wifiConnected", wifi)
                .put("ip", LanAddress.detect(app).orEmpty())
                .put("battery", batteryPercent)
                .put("charging", charging)
                .put("message", message)
        }
        withContext(Dispatchers.IO) {
            runCatching { NodeApi.post("/api/device/status", snapshot) }
        }
    }
}
