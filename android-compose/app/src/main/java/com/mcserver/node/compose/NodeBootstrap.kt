package com.mcserver.node.compose

import android.content.Context
import com.mcserver.node.NetBridge
import java.io.BufferedInputStream
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.util.zip.ZipInputStream

/** 把 Java 服务端（Fabric + JRE）随 APK 释放并启动节点。 */
object NodeBootstrap {
    private const val PANEL_PORT = 8081
    private const val JRE_MARKER = ".mcnode-jre-ready"
    private const val JRE_MARKER_VALUE = "termux-multi-2"
    private var nodeProcess: Process? = null

    fun bootstrap(context: Context, log: (String) -> Unit) {
        val base = File(context.filesDir, "mcnode")
        val dataDir = File(base, "node")
        val tmpDir = File(base, "tmp")
        dataDir.mkdirs()
        tmpDir.mkdirs()

        val libDir = context.applicationInfo.nativeLibraryDir
        val nodeBin = File(libDir, "libmcnode.so")
        require(nodeBin.exists()) { "缺少 libmcnode.so：$libDir" }
        log("节点 ELF：${nodeBin.length()} B")

        for (version in arrayOf("17", "21", "25")) {
            try {
                ensureJre(context, dataDir, version)
                val cacerts = File(dataDir, "jre/$version/lib/security/cacerts")
                if (!cacerts.isFile || cacerts.length() < 100_000L) {
                    cacerts.parentFile?.mkdirs()
                    copyAsset(context, "cacerts", cacerts)
                }
                log("Java $version 就绪")
            } catch (e: Exception) {
                log("Java $version 释放失败：${e.message}")
            }
        }

        val installer = File(base, "fabric-installer.jar")
        if (!installer.isFile || installer.length() < 100_000L) {
            copyAsset(context, "fabric-installer.jar", installer)
        }
        log("Fabric Installer：${installer.length()} B")

        // 0.1.4：融合包同时带 Horizon 引擎与预置资源，Rust 实例可直接创建。
        val horizonBin = File(libDir, "libhorizon-client.so")
        val horizonResources = ensureZipAsset(context, base, "horizon-resources.zip", "horizon-resources")
        val horizonWorld = ensureZipAsset(context, base, "horizon-world.zip", "horizon-world")
        if (horizonBin.isFile) log("Horizon 引擎：${horizonBin.length()} B")
        horizonResources?.let { log("Horizon 资源就绪：${it.absolutePath}") }

        val config = File(dataDir, "node.toml")
        config.writeText(
            "# MC Node Compose 生成，Java + Horizon 双引擎\n" +
                "bind = \"0.0.0.0:$PANEL_PORT\"\n" +
                "data_dir = \"instances\"\n" +
                "server_bin = \"\"\n" +
                "engine_bin = \"${if (horizonBin.isFile) horizonBin.absolutePath else ""}\"\n" +
                "resources_dir = \"${horizonResources?.absolutePath.orEmpty()}\"\n" +
                "engine = \"fabric\"\n" +
                "autostart = true\n" +
                "jvm_xmx_mb = 1536\n",
            Charsets.UTF_8
        )

        if (nodeProcess?.isAlive == true) {
            log("节点已在运行")
            return
        }

        // 0.9.6：实例可建在共享存储 /storage/emulated/0/MCNode，搭建时 server.jar、
        // libraries 等必须能写进该目录。之前只放行应用私有目录，下载桥接一律 400。
        val sharedRoots = arrayOf(
            context.getExternalFilesDir(null),
            android.os.Environment.getExternalStorageDirectory(),
            java.io.File("/storage/emulated/0/MCNode")
        )
        // 0.9.8：先把 Context 交给下载桥，搭建/下载期间持有唤醒锁，息屏不再卡住。
        NetBridge.attach(context.applicationContext)
        val bridgePort = NetBridge.start(context.filesDir, *sharedRoots)
        val builder = ProcessBuilder(nodeBin.absolutePath, "serve", "--dir", dataDir.absolutePath)
        builder.directory(base)
        builder.environment()["MC_NODE_NATIVE_LIB_DIR"] = libDir
        builder.environment()["MC_NODE_INSTALLER_JAR"] = installer.absolutePath
        builder.environment()["MC_NODE_TMP_DIR"] = tmpDir.absolutePath
        // 0.1.4：内网穿透 frpc 以 lib*.so 随包安装到 nativeLibraryDir，节点直接 spawn。
        File(libDir, "libnatfrp_frpc.so").takeIf { it.isFile }?.let {
            builder.environment()["MC_NODE_FRPC"] = it.absolutePath
            log("frpc 就绪：${it.length()} B")
        }
        if (horizonBin.isFile) {
            builder.environment()["HORIZON_BIN"] = horizonBin.absolutePath
            horizonResources?.let { builder.environment()["HORIZON_RESOURCES"] = it.absolutePath }
            horizonWorld?.let { builder.environment()["HORIZON_WORLD_TEMPLATE"] = it.absolutePath }
        }
        context.getExternalFilesDir(null)?.let {
            builder.environment()["MC_NODE_EXTERNAL_DIR"] = it.absolutePath
        }
        if (bridgePort > 0) {
            builder.environment()["MC_NODE_NET_BRIDGE"] = "http://127.0.0.1:$bridgePort"
            log("下载桥已启动：$bridgePort")
        } else {
            log("下载桥启动失败，在线搭建不可用")
        }
        nodeProcess = builder.start()
        // 部分 ROM 不让子进程读 /proc，主应用靠 Java 层每秒镜像；融合包补上同一套兜底。
        CpuMirror.start(context, dataDir)
        log("节点已启动，面板端口 $PANEL_PORT")
    }

    /** 释放随包 ZIP 资源（Horizon 资源 / 预置世界），带标记文件避免重复解压。 */
    private fun ensureZipAsset(context: Context, base: File, asset: String, dirName: String): File? {
        return try {
            val dir = File(base, dirName)
            val marker = File(dir, ".mcnode-unpacked")
            if (marker.isFile && marker.readText().trim() == "1") return dir
            dir.mkdirs()
            ZipInputStream(BufferedInputStream(context.assets.open(asset))).use { zip ->
                var entry = zip.nextEntry
                while (entry != null) {
                    val target = File(dir, entry.name)
                    if (!entry.isDirectory) {
                        target.parentFile?.mkdirs()
                        FileOutputStream(target).use { out -> zip.copyTo(out) }
                    }
                    zip.closeEntry()
                    entry = zip.nextEntry
                }
            }
            marker.writeText("1")
            dir
        } catch (e: Exception) {
            null
        }
    }

    private fun ensureJre(context: Context, dataDir: File, version: String) {
        val dir = File(dataDir, "jre/$version")
        val marker = File(dir, JRE_MARKER)
        val libjvm = File(dir, "lib/server/libjvm.so")
        if (marker.isFile && marker.readText(Charsets.UTF_8).trim() == "$version/$JRE_MARKER_VALUE"
            && libjvm.isFile
        ) {
            return
        }
        dir.mkdirs()
        ZipInputStream(BufferedInputStream(context.assets.open("jre$version.zip"))).use { zip ->
            var entry = zip.nextEntry
            while (entry != null) {
                val target = File(dir, entry.name)
                if (!entry.isDirectory) {
                    target.parentFile?.mkdirs()
                    FileOutputStream(target).use { out -> zip.copyTo(out) }
                }
                zip.closeEntry()
                entry = zip.nextEntry
            }
        }
        marker.writeText("$version/$JRE_MARKER_VALUE", Charsets.UTF_8)
    }

    private fun copyAsset(context: Context, name: String, target: File) {
        context.assets.open(name).use { input: InputStream ->
            FileOutputStream(target).use { out: OutputStream -> input.copyTo(out) }
        }
    }
}
