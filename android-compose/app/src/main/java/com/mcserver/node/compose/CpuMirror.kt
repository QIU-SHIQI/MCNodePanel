package com.mcserver.node.compose

import android.content.Context
import java.io.File
import java.io.FileReader
import java.io.FileWriter
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * 资源监测兜底：部分定制 ROM 不允许子进程读 /proc/stat。
 * 这里每秒把 /proc 里的 CPU 数据镜像到节点目录，节点读不到 /proc 时改用这些文件；
 * 连 /proc 都读不到时，再用 Android 系统接口与压力值兜底，避免只显示「读取失败」。
 */
object CpuMirror {
    @Volatile
    private var started = false
    private var executor = Executors.newSingleThreadScheduledExecutor()

    fun start(context: Context, nodeRoot: File) {
        if (started) return
        started = true
        val app = context.applicationContext
        executor.scheduleWithFixedDelay({
            runCatching {
                if (!nodeRoot.isDirectory && !nodeRoot.mkdirs()) return@runCatching
                mirrorOne("/proc/stat", File(nodeRoot, "cpu-stat.txt"))
                mirrorOne("/proc/loadavg", File(nodeRoot, "cpu-loadavg.txt"))
                mirrorExtras(app, nodeRoot)
            }
        }, 0, 1, TimeUnit.SECONDS)
    }

    private fun mirrorExtras(context: Context, dir: File) {
        write(File(dir, "cpu-cores.txt"), Runtime.getRuntime().availableProcessors().toString())
        write(File(dir, "cpu-app.txt"), android.os.Process.getElapsedCpuTime().toString())
        write(
            File(dir, "cpu-amt.txt"),
            runCatching { systemCpuNanos(context).toString() }
                .getOrElse { "ERROR: $it" }
        )
        write(
            File(dir, "cpu-pressure.txt"),
            runCatching {
                val line = firstLine("/proc/pressure/cpu") ?: throw java.io.IOException("no PSI")
                val at = line.indexOf("avg10=")
                if (at < 0) throw java.io.IOException("no PSI avg10")
                val end = line.indexOf(' ', at)
                line.substring(at + 6, if (end < 0) line.length else end)
            }.getOrElse { "ERROR: $it" }
        )
    }

    /** 系统累计 CPU 时间（纳秒）；接口被禁时抛异常，由调用方写成 ERROR。 */
    private fun systemCpuNanos(context: Context): Long {
        var am: Any? = null
        runCatching {
            am = Class.forName("android.app.ActivityManagerNative")
                .getMethod("getDefault").invoke(null)
        }
        if (am == null) {
            runCatching {
                am = Class.forName("android.app.ActivityManager")
                    .getMethod("getService").invoke(null)
            }
        }
        val manager = am ?: context.getSystemService(Context.ACTIVITY_SERVICE)
        if (manager == null) throw NoSuchMethodException("ActivityManager 不可用")
        val value = manager.javaClass.getMethod("getProcessCpuTime").invoke(manager)
        return (value as? Number)?.toLong() ?: throw NoSuchMethodException("getProcessCpuTime 不可用")
    }

    private fun firstLine(path: String): String? = FileReader(path).use { reader ->
        java.io.BufferedReader(reader).readLine()
    }

    private fun write(target: File, text: String) {
        val tmp = File(target.absolutePath + ".tmp")
        try {
            FileWriter(tmp, false).use { it.write(text) }
        } catch (_: Throwable) {
            return
        }
        tmp.renameTo(target)
    }

    private fun mirrorOne(source: String, target: File) {
        val builder = StringBuilder()
        try {
            FileReader(source).use { reader ->
                val buffered = java.io.BufferedReader(reader)
                while (true) {
                    val line = buffered.readLine() ?: break
                    builder.append(line).append('\n')
                    if (builder.length > 262144) break
                }
            }
        } catch (error: Throwable) {
            builder.setLength(0)
            builder.append("ERROR: ").append(error)
        }
        write(target, builder.toString())
    }
}
