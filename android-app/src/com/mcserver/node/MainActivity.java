package com.mcserver.node;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.Settings;
import android.webkit.JavascriptInterface;
import android.webkit.WebChromeClient;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.FileWriter;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStreamWriter;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.NetworkInterface;
import java.net.Socket;
import java.net.URLEncoder;
import java.util.Enumeration;
import java.util.UUID;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.TimeUnit;

/**
 * MC Node 的 Android 壳。
 *
 * 关键点：两个 Rust ELF 以 lib/arm64-v8a/lib*.so 形式随 APK 安装，
 * 由系统解压到只读的 nativeLibraryDir；Android 10+ 禁止执行
 * /data/data/.../files 下的二进制，所以这里绝不把 ELF 复制到私有目录。
 */
public class MainActivity extends Activity {
    private static final String CHANNEL = "mcnode";
    private static final int PANEL_PORT = 8081;

    private WebView web;
    private TextView status;
    private TextView diagnostics;
    private ScrollView diagnosticsScroll;
    private final ExecutorService executor = Executors.newSingleThreadExecutor();
    /** 0.6.8：部分 ROM 拦 Rust 进程读 /proc/stat，Java 层镜像一份供节点兜底。 */
    private ScheduledExecutorService cpuMirrorExecutor;
    private final StringBuilder logBuffer = new StringBuilder();
    private java.lang.Process nodeProcess;
    private File logFile;
    private boolean showDiagnostics = false;

    // 0.2.6：Horizon 资源随包（assets/horizon-resources.zip），首次启动释放到私有持久目录。
    private static final String ASSET_RESOURCES = "horizon-resources.zip";
    private static final String RESOURCE_DIR = "horizon-resources";
    private static final String RESOURCE_MARKER = ".mcnode-resources";
    private static final String RESOURCE_VERSION = "26.3-1";

    // 0.4.0：PC 上 Horizon 客户端 saves/新的世界 的字节级副本，随包作为预置世界。
    // 专用服按 saves/<world>/ 读取世界；之前启动没传 --world，引擎每次都在开
    // 默认的空世界 "New World"，玩家的建筑、游戏规则、数据包设置全都没被加载。
    private static final String ASSET_WORLD = "horizon-world.zip";
    private static final String WORLD_DIR = "horizon-world";
    private static final String WORLD_NAME = "新的世界";
    private static final String WORLD_MARKER = ".mcnode-world";
    private static final String WORLD_VERSION = "26.3-world-1";

    // 0.5.0：随包 cacerts 信任库与 bionic/glibc 兼容 stub。
    // Termux 精简 JRE 没有 lib/security/cacerts，导致 authlib / 下载器
    // 报 "the trustAnchors parameter must be non-empty" 而无法联网。
    private static final String ASSET_CACERTS = "cacerts";
    private static final String ASSET_COMPAT = "compat";
    private static final String COMPAT_DIR = "compat";
    // 0.5.2：随包官方 Fabric Installer 1.1.2。在线搭建时直接用它生成
    // 任意版本的 Fabric 服务端，不再依赖 meta.fabricmc.net 的 server/json
    // （该端点已下线）或 server/jar 下载（可能受网络限制）。
    private static final String ASSET_INSTALLER = "fabric-installer.jar";
    private static final String INSTALLER_JAR = "fabric-installer.jar";
    // 0.2.9：随包多版本 JRE（Termux openjdk 17/21/25 精简版，各带 libandroid-spawn.so 与 libz.so.1）。
    // 首启解压到 <节点根>/jre/<版本>（节点根 = filesDir/mcnode/node），由 mc-node 进程内
    // dlopen lib/server/libjvm.so + JNI_CreateJavaVM 启动 Fabric，无需可执行的 java。
    private static final String[] JRE_VERSIONS = {"17", "21", "25"};
    private static final String JRE_DIR = "jre";
    private static final String JRE_MARKER = ".mcnode-jre-ready";
    // 标记内容为 "<版本>/<解压方案版本>"；改动解压逻辑时改这一项即可让旧目录自动重解压。
    private static final String JRE_VERSION = "termux-multi-2";
    private static final String ENGINE_LIB = "libhorizon-client.so";
    private volatile boolean destroyed = false;
    private int restartCount = 0;

    // 0.2.5：首次启动的存储权限引导状态
    private static final String PREF_PERM = "mcnode_permissions";
    private static final String KEY_FIRST_GUIDE_DONE = "first_storage_guide_done";
    private static final int REQ_STORAGE_LEGACY = 2;
    private static final int REQ_STORAGE_MEDIA = 3;
    private boolean storageDialogShowing = false;
    private boolean waitingAllFilesSettings = false;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        status = new TextView(this);
        status.setText("正在启动 Rust 服务器节点…");
        status.setPadding(24, 20, 24, 12);
        status.setTextSize(14f);
        status.setOnClickListener(v -> {
            showDiagnostics = !showDiagnostics;
            applyVisibility();
        });

        diagnostics = new TextView(this);
        diagnostics.setPadding(20, 12, 20, 12);
        diagnostics.setTextSize(11f);
        diagnostics.setTypeface(android.graphics.Typeface.MONOSPACE);
        diagnostics.setTextIsSelectable(true);

        diagnosticsScroll = new ScrollView(this);
        diagnosticsScroll.addView(diagnostics);
        diagnosticsScroll.setVisibility(android.view.View.GONE);

        web = new WebView(this);
        web.getSettings().setJavaScriptEnabled(true);
        web.getSettings().setDomStorageEnabled(true);
        // 0.6.1：给面板一个极小的宿主桥，内网穿透「设置」页用它发通知、开链接、
        // 申请电池优化豁免。只暴露这三个不需要参数校验的动作，不碰文件与令牌。
        web.addJavascriptInterface(new HostBridge(), "MCNodeHost");
        // 0.2.2 起面板免令牌：WebView 直接打开本机端口，无需传 token。
        web.setWebViewClient(new WebViewClient());
        // 0.3.0：面板里 window.open / target=_blank 默认被 WebView 吞掉导致白屏，
        // 这里开多窗口策略并把新窗口请求转回当前 WebView。
        web.getSettings().setSupportMultipleWindows(true);
        web.getSettings().setJavaScriptCanOpenWindowsAutomatically(false);
        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onCreateWindow(WebView view, boolean isDialog, boolean isUserGesture,
                    android.os.Message resultMsg) {
                WebView.HitTestResult hit = view.getHitTestResult();
                String url = hit == null ? null : hit.getExtra();
                if (url != null && (url.startsWith("http://") || url.startsWith("https://"))) {
                    view.loadUrl(url);
                }
                return false;
            }
        });

        LinearLayout layout = new LinearLayout(this);
        layout.setOrientation(LinearLayout.VERTICAL);
        layout.addView(status);
        layout.addView(diagnosticsScroll, new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        layout.addView(web, new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        setContentView(layout);

        createChannel();
        requestNotificationPermission();
        startNodeService();
        ensureStoragePermission();
        executor.execute(this::bootstrap);
        startCpuMirror();
    }

    private void bootstrap() {
        try {
            File base = new File(getFilesDir(), "mcnode");
            File dataDir = new File(base, "node");
            File tmpDir = new File(base, "tmp");
            dataDir.mkdirs();
            tmpDir.mkdirs();

            logFile = new File(base, "node.log");
            try {
                // 每次启动清空，避免日志无限增长。
                logFile.delete();
            } catch (Exception ignored) {
            }

            String libDir = getApplicationInfo().nativeLibraryDir;
            appendLog("nativeLibraryDir = " + libDir);
            File nodeBin = new File(libDir, "libmcnode.so");
            File engineBin = new File(libDir, ENGINE_LIB);
            if (!nodeBin.exists()) {
                throw new Exception("缺少 libmcnode.so：" + nodeBin.getAbsolutePath());
            }
            if (!engineBin.exists()) {
                throw new Exception("缺少 " + ENGINE_LIB + "：" + engineBin.getAbsolutePath());
            }
            appendLog("libmcnode.so        = " + nodeBin.length() + " bytes");
            appendLog(ENGINE_LIB + " = " + engineBin.length() + " bytes");

            // 0.2.6：Horizon 引擎需要 prepared 资源（约 232 MB），随包放在 assets，
            // 首次启动释放到 filesDir（系统不会自动清理，与 cacheDir 不同）。
            File resources = ensureHorizonResources(base);

            // 0.4.0：释放 PC 上那个真实世界存档（32 个文件，11.7 MB，逐字节未改动），
            // mc-node 首次启动实例时会把它挂到 <实例目录>/saves/新的世界/ 并用 --world 加载。
            File worldTemplate = ensureHorizonWorld(base);
            appendLog("预置世界模板 = " + worldTemplate.getAbsolutePath());

            // 0.2.9：Java 17/21/25 全部随包，逐个释放；单版本失败不影响其它版本与 Rust(Horizon) 链路。
            for (String javaVersion : JRE_VERSIONS) {
                try {
                    File jre = ensureJre(dataDir, javaVersion);
                    // 0.5.0：JRE 包里不含信任库，单独补上，Java 侧 HTTPS 才可用。
                    ensureCacerts(dataDir, javaVersion);
                    appendLog("Java " + javaVersion + " 就绪: " + jre.getAbsolutePath());
                } catch (Throwable error) {
                    appendLog("Java " + javaVersion + " 释放失败（该版本实例将不可用）: " + error);
                }
            }
            // 0.5.0：兼容 stub 主要随 lib/arm64-v8a 安装，这里额外释放一份做兜底。
            File compatDir = ensureCompat(base);
            // 0.5.2：随包官方 Fabric Installer，在线搭建优先直接调用它。
            File installerJar = ensureInstaller(base);
            // 新布局就绪后再清理 0.2.8 的单版本残留，避免清理失败反而让 Fabric 不可用。
            try {
                cleanupLegacyJre(dataDir);
            } catch (Throwable error) {
                appendLog("清理旧版 JRE 残留失败（不影响使用）: " + error);
            }

            // 清掉上次残留的 Rust 进程，避免 8081 / 25565 端口被占用。
            killStaleNodes();

            ensureConfig(new File(dataDir, "node.toml"),
                    engineBin.getAbsolutePath(), resources.getAbsolutePath());
            appendLog("node.toml 已写入（engine=horizon，免令牌）");

            ProcessBuilder builder = new ProcessBuilder(
                    nodeBin.getAbsolutePath(),
                    "serve", "--dir", dataDir.getAbsolutePath());
            builder.directory(base);
            builder.environment().put("HORIZON_BIN", engineBin.getAbsolutePath());
            builder.environment().put("HORIZON_RESOURCES", resources.getAbsolutePath());
            builder.environment().put("HORIZON_WORLD_TEMPLATE", worldTemplate.getAbsolutePath());
            builder.environment().put("MC_NODE_NATIVE_LIB_DIR", libDir);
            builder.environment().put("MC_NODE_COMPAT_DIR", compatDir.getAbsolutePath());
            builder.environment().put("MC_NODE_INSTALLER_JAR", installerJar.getAbsolutePath());
            // 0.5.6：内网穿透的 frpc。以 lib*.so 名随包安装，系统已解压到
            // nativeLibraryDir（可执行）；节点只负责 spawn，不再拷贝/赋权。
            File frpcBinary = new File(libDir, "libnatfrp_frpc.so");
            if (frpcBinary.exists()) {
                builder.environment().put("MC_NODE_FRPC", frpcBinary.getAbsolutePath());
            }
            // 0.5.3：创建实例时可选「应用外部私有目录」作为存放位置。
            File externalFiles = getExternalFilesDir(null);
            if (externalFiles != null) {
                builder.environment().put("MC_NODE_EXTERNAL_DIR", externalFiles.getAbsolutePath());
            }
            // 0.5.0：本地 HTTPS 下载桥，节点通过它访问 Fabric Meta / Mojang。
            // 0.5.7：把外部私有目录与共享存储也交给下载桥——实例可以建在
            // /storage/emulated/0/MCNode 下，搭建依赖与 server.jar 必须能落到那里。
            int bridgePort = NetBridge.start(
                    getFilesDir(),
                    getExternalFilesDir(null),
                    new File("/storage/emulated/0"));
            if (bridgePort > 0) {
                builder.environment().put("MC_NODE_NET_BRIDGE",
                        "http://127.0.0.1:" + bridgePort);
                appendLog("HTTPS 下载桥已启动: 127.0.0.1:" + bridgePort);
            } else {
                appendLog("HTTPS 下载桥启动失败：在线搭建将不可用（离线启动不受影响）");
            }
            // exec 出来的 ELF 不会像 System.loadLibrary() 那样自动解析依赖库路径。
            builder.environment().put("LD_LIBRARY_PATH", libDir);
            builder.environment().put("HOME", base.getAbsolutePath());
            builder.environment().put("TMPDIR", tmpDir.getAbsolutePath());
            builder.environment().put("RUST_BACKTRACE", "1");
            builder.redirectErrorStream(true);

            appendLog("exec: " + nodeBin.getName() + " serve --dir " + dataDir.getAbsolutePath());
            nodeProcess = builder.start();
            appendLog("node process started");

            Thread drain = new Thread(() -> drainLog(nodeProcess.getInputStream()));
            drain.setDaemon(true);
            drain.start();

            if (!waitForPanel(15000)) {
                String detail = "节点 15 秒内未监听 " + PANEL_PORT + " 端口";
                if (nodeProcess != null && !isAlive(nodeProcess)) {
                    try {
                        detail = "节点进程已退出，exit=" + nodeProcess.exitValue();
                    } catch (Exception ignored) {
                    }
                }
                throw new Exception(detail + "（详见下方日志）");
            }
            appendLog("panel is listening on 127.0.0.1:" + PANEL_PORT);
            startSupervisor();

            final String lanIp = findLanIp();
            final String host = lanIp.isEmpty() ? "127.0.0.1" : lanIp;
            if (!lanIp.isEmpty()) {
                probeLan(lanIp);
            } else {
                appendLog("未检测到局域网 IP（可能未连 Wi-Fi），面板仅本机可访问");
            }
            // 0.2.2 起面板免令牌：诊断日志里直接给出可复制的局域网链接。
            final String accessUrl = "http://" + host + ":" + PANEL_PORT + "/";
            appendLog("局域网访问链接: " + accessUrl);
            final String webUrl = "http://127.0.0.1:" + PANEL_PORT
                    + "/?lan_ip=" + enc(lanIp);

            runOnUiThread(() -> {
                showNotification();
                status.setText("节点运行中 · " + host + ":" + PANEL_PORT
                        + " · 免令牌 · 点标题看日志/链接");
                applyVisibility();
                web.loadUrl(webUrl);
            });
        } catch (Exception e) {
            appendLog("[FATAL] " + e);
            final String message = "启动失败：" + e.getMessage();
            final boolean retryable = e instanceof ResourceException;
            runOnUiThread(() -> {
                status.setText(message + " · 点标题可切换");
                showDiagnostics = true;
                applyVisibility();
                if (retryable) {
                    showResourceRetryDialog(message);
                }
            });
        }
    }

    /** 生成 node.toml：0.2.2 起不再写入 token；0.2.6 起写入 Horizon 引擎与资源目录。 */
    private void ensureConfig(File config, String engineBin, String resourcesDir) throws Exception {
        // 0.2.2 起面板免鉴权；这里整份重写，旧文件里残留的 token 行会被自动清除。
        // 注意：mc-node 的 TOML 解析器是扁平的，加了 [section] 会读不到这些键。
        String content = "# MC Node 配置（由 Android 壳生成，请勿添加 [section]）\n"
                + "bind = \"0.0.0.0:" + PANEL_PORT + "\"\n"
                + "data_dir = \"instances\"\n"
                + "server_bin = \"\"\n"
                + "engine_bin = \"" + engineBin + "\"\n"
                + "resources_dir = \"" + resourcesDir + "\"\n"
                + "engine = \"horizon\"\n"
                + "autostart = true\n";
        try (OutputStreamWriter writer = new OutputStreamWriter(
                new FileOutputStream(config), "UTF-8")) {
            writer.write(content);
        }
    }

    // ===== 0.2.6：Horizon prepared 资源释放（assets → filesDir，带进度/重试/跳过）=====

    /** 资源释放失败：UI 上给出「重试」，避免用户只能杀进程重来。 */
    private static class ResourceException extends Exception {
        ResourceException(String message) {
            super(message);
        }
    }

    private void showResourceRetryDialog(String message) {
        try {
            new AlertDialog.Builder(this)
                    .setTitle("资源释放失败")
                    .setMessage(message + "\n\n已解压的残片会被清理，可点击「重试」重新释放。")
                    .setPositiveButton("重试", (dialog, which) -> executor.execute(this::bootstrap))
                    .setNegativeButton("稍后", null)
                    .show();
        } catch (Throwable ignored) {
        }
    }

    /**
     * 把 assets/horizon-resources.zip 释放到 filesDir/mcnode/horizon-resources。
     * 已释放过（标记文件版本一致）则直接跳过，不重复解压。
     */
    /**
     * 0.2.8：首启把 assets/jre.zip 解压到 {@code <节点根>/jre}。
     *
     * <p>判定就绪的条件与 Rust 侧 fabric::jre_ready 一致：lib/server/libjvm.so 与
     * lib/libz.so.1 同时存在，且标记文件版本匹配。宿主机不需要可执行的 java 二进制，
     * mc-node 会在自己进程内 dlopen libjvm.so。</p>
     */
    /**
     * 0.2.9：清理 0.2.8 的单版本 JRE 布局（<节点根>/jre/{bin,lib,conf,...}）。
     * 只删 JRE 自带的固定目录与标记文件，不触碰 jre/17|21|25 子目录和实例数据。
     */
    private void cleanupLegacyJre(File dataDir) {
        File root = new File(dataDir, JRE_DIR);
        if (!root.isDirectory()) {
            return;
        }
        String[] legacyNames = {
            "bin", "lib", "conf", "include", "jmods", "legal", "man", "release", JRE_MARKER
        };
        long freed = 0;
        int touched = 0;
        for (String name : legacyNames) {
            File target = new File(root, name);
            if (!target.exists()) {
                continue;
            }
            freed += dirSize(target);
            deleteTree(target);
            touched++;
        }
        if (touched > 0) {
            appendLog("已清理 0.2.8 单版本 JRE 残留 " + touched + " 项，释放 " + megabyte(freed));
        }
    }

    private File ensureJre(File dataDir, String javaVersion) throws ResourceException {
        String asset = "jre" + javaVersion + ".zip";
        String markerValue = javaVersion + "/" + JRE_VERSION;
        File jreDir = new File(new File(dataDir, JRE_DIR), javaVersion);
        File marker = new File(jreDir, JRE_MARKER);
        File libjvm = new File(jreDir, "lib/server/libjvm.so");
        File libz = new File(jreDir, "lib/libz.so.1");
        // libjvm.so 的间接依赖：缺了它们进程内 dlopen 会直接失败，一并纳入完整性判断。
        File spawn = new File(jreDir, "lib/libandroid-spawn.so");
        File cxx = new File(jreDir, "lib/libc++_shared.so");
        if (marker.isFile() && libjvm.isFile() && libz.isFile()
                && spawn.isFile() && cxx.isFile() && markerValue.equals(readSmall(marker))) {
            appendLog("JRE 已释放，跳过解压: " + jreDir.getAbsolutePath());
            return jreDir;
        }

        long total = 0L;
        try (android.content.res.AssetFileDescriptor fd = getAssets().openFd(asset)) {
            total = fd.getLength();
        } catch (Throwable ignored) {
        }
        appendLog("开始释放 Java " + javaVersion + "：" + (total > 0 ? megabyte(total) : "体积未知")
                + "（首次启动约 1-2 分钟，请勿退出）");
        setStatus("正在释放 Java " + javaVersion + "（首次启动，请耐心等待）…");

        deleteTree(jreDir);
        if (!jreDir.exists() && !jreDir.mkdirs()) {
            throw new ResourceException("无法创建 JRE 目录：" + jreDir.getAbsolutePath());
        }

        int files = 0;
        try (CountingInputStream counting = new CountingInputStream(
                getAssets().open(asset))) {
            java.util.zip.ZipInputStream zip = new java.util.zip.ZipInputStream(counting);
            byte[] buffer = new byte[1 << 16];
            java.util.zip.ZipEntry entry;
            while ((entry = zip.getNextEntry()) != null) {
                String name = entry.getName();
                if (name.indexOf("..") >= 0 || name.startsWith("/")) {
                    throw new ResourceException("JRE 包条目非法：" + name);
                }
                File target = new File(jreDir, name);
                if (entry.isDirectory()) {
                    target.mkdirs();
                    continue;
                }
                File parent = target.getParentFile();
                if (parent != null && !parent.isDirectory() && !parent.mkdirs()
                        && !parent.isDirectory()) {
                    throw new ResourceException("无法创建目录：" + parent.getAbsolutePath());
                }
                try (FileOutputStream out = new FileOutputStream(target)) {
                    int read;
                    while ((read = zip.read(buffer)) > 0) {
                        out.write(buffer, 0, read);
                    }
                }
                files++;
                if (files % 20 == 0) {
                    long done = counting.count();
                    String text = total > 0
                            ? ("释放 Java " + javaVersion + "：" + (done * 100 / total) + "%，" + files + " 个文件，"
                                    + megabyte(done) + "/" + megabyte(total))
                            : ("释放 Java " + javaVersion + "：已解压 " + files + " 个文件");
                    setStatus(text);
                    appendLog(text);
                }
            }
            zip.close();
        } catch (ResourceException error) {
            deleteTree(jreDir);
            throw error;
        } catch (Exception error) {
            deleteTree(jreDir);
            throw new ResourceException("解压 JRE 失败：" + error);
        }
        if (files == 0) {
            throw new ResourceException("assets/" + asset + " 为空或不是 zip");
        }
        if (!libjvm.isFile() || !libz.isFile()) {
            appendLog("警告：JRE 缺少 libjvm.so 或 libz.so.1，Fabric 引擎将不可用");
        }
        try {
            FileOutputStream out = new FileOutputStream(marker);
            out.write(markerValue.getBytes("UTF-8"));
            out.close();
        } catch (Exception error) {
            appendLog("写入 JRE 标记失败（下次会重新解压）：" + error);
        }
        appendLog("Java " + javaVersion + " 释放完成：" + files + " 个文件，" + megabyte(dirSize(jreDir))
                + " → " + jreDir.getAbsolutePath());
        return jreDir;
    }

    /**
     * 0.5.0：把随包 cacerts（JDK 25 的 JKS 信任库，约 150 KB）释放到
     * &lt;节点根&gt;/jre/&lt;版本&gt;/lib/security/cacerts。
     *
     * <p>Termux 精简 JRE 只带了 blocked.certs / public_suffix_list.dat，缺 cacerts
     * 会让所有 HTTPS 握手在 PKIX 初始化时抛
     * "the trustAnchors parameter must be non-empty"（真机日志实证）。
     * JVM 参数里会显式指向这个文件。</p>
     */
    private void ensureCacerts(File dataDir, String javaVersion) {
        File target = new File(
                new File(new File(dataDir, JRE_DIR), javaVersion),
                "lib/security/cacerts");
        try {
            if (target.isFile() && target.length() > 100_000L) {
                return;
            }
            File parent = target.getParentFile();
            if (parent != null) {
                parent.mkdirs();
            }
            try (InputStream in = getAssets().open(ASSET_CACERTS);
                 FileOutputStream out = new FileOutputStream(target)) {
                byte[] buffer = new byte[1 << 16];
                int read;
                while ((read = in.read(buffer)) > 0) {
                    out.write(buffer, 0, read);
                }
            }
            appendLog("Java " + javaVersion + " cacerts 已释放：" + target.length() + " B → "
                    + target.getAbsolutePath());
        } catch (Throwable error) {
            appendLog("Java " + javaVersion + " cacerts 释放失败（联网功能将不可用）：" + error);
        }
    }

    /**
     * 0.5.0：把 assets/compat 里的 glibc SONAME 兼容 stub 释放一份做兜底。
     * 主路径是 lib/arm64-v8a/libgcompat_*.so（系统解压到只读 nativeLibraryDir），
     * 这里只是兼容目录的备份，失败完全不影响启动。
     */
    private File ensureCompat(File base) {
        File dir = new File(base, COMPAT_DIR);
        try {
            dir.mkdirs();
            String[] names = getAssets().list(ASSET_COMPAT);
            if (names == null || names.length == 0) {
                return dir;
            }
            int copied = 0;
            for (String name : names) {
                if (name == null || name.contains("/") || name.contains("..")) {
                    continue;
                }
                File target = new File(dir, name);
                if (target.isFile() && target.length() > 0) {
                    continue;
                }
                try (InputStream in = getAssets().open(ASSET_COMPAT + "/" + name);
                     FileOutputStream out = new FileOutputStream(target)) {
                    byte[] buffer = new byte[1 << 16];
                    int read;
                    while ((read = in.read(buffer)) > 0) {
                        out.write(buffer, 0, read);
                    }
                }
                copied++;
            }
            appendLog("glibc 兼容 stub 兜底目录：" + copied + " 个新文件 → "
                    + dir.getAbsolutePath());
        } catch (Throwable error) {
            appendLog("兼容 stub 兜底释放失败（不影响启动）：" + error);
        }
        return dir;
    }

    /** 0.5.2：把随包 Fabric Installer 释放到节点根目录（私有目录，可写）。 */
    private File ensureInstaller(File base) {
        File target = new File(base, INSTALLER_JAR);
        try {
            if (target.isFile() && target.length() > 100_000L) {
                return target;
            }
            try (InputStream in = getAssets().open(ASSET_INSTALLER);
                 FileOutputStream out = new FileOutputStream(target)) {
                byte[] buffer = new byte[1 << 16];
                int read;
                while ((read = in.read(buffer)) > 0) {
                    out.write(buffer, 0, read);
                }
            }
            appendLog("随包 Fabric Installer 已释放：" + target.length() + " B → "
                    + target.getAbsolutePath());
        } catch (Throwable error) {
            appendLog("随包 Fabric Installer 释放失败（将回退联网下载）：" + error);
        }
        return target;
    }

    /** 读文件前 256 字节（标记文件很小）。 */
    private String readSmall(File file) {
        try (java.io.FileInputStream in = new java.io.FileInputStream(file)) {
            byte[] data = new byte[(int) Math.min(file.length(), 256L)];
            int read = in.read(data);
            return read > 0 ? new String(data, 0, read, "UTF-8").trim() : "";
        } catch (Exception ignored) {
            return "";
        }
    }

    private long dirSize(File dir) {
        long sum = 0L;
        File[] children = dir.listFiles();
        if (children == null) {
            return 0L;
        }
        for (File child : children) {
            sum += child.isDirectory() ? dirSize(child) : child.length();
        }
        return sum;
    }

    /**
     * 0.4.0：把 assets/horizon-world.zip 释放到
     * filesDir/mcnode/horizon-world/新的世界/。
     *
     * <p>这是 PC 上 Horizon 客户端 saves/新的世界 的字节级副本（32 个文件、
     * 11,722,159 字节，含 level.dat / game_rules.dat / datapacks.json /
     * dimensions/minecraft/overworld/{region,entities,poi} 等），不改动任何一个字节。
     * 存档里保留着玩家搭的粘性活塞 / 黏液块 / 侦测器 / 死珊瑚扇 / 白色地毯装置，
     * 以及禁用 redstone_experiments 的数据包设置与原版游戏规则。</p>
     *
     * <p>mc-node 首次启动实例时会把它复制到 &lt;实例目录&gt;/saves/新的世界/，
     * 并用 --world 新的世界 让专用服真正加载这个世界，而不是默认的空世界。</p>
     */
    private File ensureHorizonWorld(File base) throws ResourceException {
        File root = new File(base, WORLD_DIR);
        File world = new File(root, WORLD_NAME);
        File marker = new File(root, WORLD_MARKER);
        File level = new File(world, "level.dat");
        if (marker.isFile() && level.isFile()) {
            try {
                if (WORLD_VERSION.equals(readAll(marker).trim())) {
                    appendLog("预置世界已就绪，跳过解压：" + world.getAbsolutePath());
                    return world;
                }
            } catch (Exception ignored) {
            }
        }

        appendLog("开始释放预置世界存档（26.3 / 11.7 MB）…");
        setStatus("正在释放预置世界存档…");
        deleteTree(root);
        if (!world.exists() && !world.mkdirs() && !world.isDirectory()) {
            throw new ResourceException("无法创建预置世界目录：" + world.getAbsolutePath());
        }

        int files = 0;
        try (java.util.zip.ZipInputStream zip = new java.util.zip.ZipInputStream(
                getAssets().open(ASSET_WORLD))) {
            byte[] buffer = new byte[1 << 16];
            java.util.zip.ZipEntry entry;
            while ((entry = zip.getNextEntry()) != null) {
                String name = entry.getName();
                if (name.indexOf("..") >= 0 || name.startsWith("/")) {
                    throw new ResourceException("预置世界包条目非法：" + name);
                }
                File target = new File(world, name);
                if (entry.isDirectory()) {
                    target.mkdirs();
                    continue;
                }
                File parent = target.getParentFile();
                if (parent != null && !parent.isDirectory() && !parent.mkdirs()
                        && !parent.isDirectory()) {
                    throw new ResourceException("无法创建目录：" + parent.getAbsolutePath());
                }
                try (FileOutputStream out = new FileOutputStream(target)) {
                    int read;
                    while ((read = zip.read(buffer)) > 0) {
                        out.write(buffer, 0, read);
                    }
                }
                files++;
            }
        } catch (ResourceException e) {
            deleteTree(root);
            throw e;
        } catch (Exception e) {
            deleteTree(root);
            throw new ResourceException("解压预置世界失败：" + e);
        }
        if (files == 0 || !level.isFile()) {
            deleteTree(root);
            throw new ResourceException("assets/" + ASSET_WORLD + " 为空或缺少 level.dat");
        }
        try (OutputStreamWriter writer = new OutputStreamWriter(
                new FileOutputStream(marker), "UTF-8")) {
            writer.write(WORLD_VERSION);
        } catch (Exception e) {
            appendLog("写入预置世界标记失败（下次启动会重新解压）：" + e);
        }
        appendLog("预置世界释放完成：" + files + " 个文件 → " + world.getAbsolutePath());
        return world;
    }

    private File ensureHorizonResources(File base) throws ResourceException {
        File resDir = new File(base, RESOURCE_DIR);
        File marker = new File(resDir, RESOURCE_MARKER);
        if (marker.isFile()) {
            try {
                if (RESOURCE_VERSION.equals(readAll(marker).trim())) {
                    appendLog("Horizon 资源已就绪，跳过解压：" + resDir.getAbsolutePath());
                    return resDir;
                }
            } catch (Exception ignored) {
            }
        }

        long total = 0L;
        try (android.content.res.AssetFileDescriptor fd = getAssets().openFd(ASSET_RESOURCES)) {
            total = fd.getLength();
        } catch (Throwable ignored) {
        }
        appendLog("开始释放 Horizon 资源（" + (total > 0 ? megabyte(total) : "体积未知")
                + "，首次启动约 1-3 分钟，请勿退出）");
        setStatus("正在释放 Horizon 资源（首次启动，请耐心等待）…");

        deleteTree(resDir);
        if (!resDir.exists() && !resDir.mkdirs()) {
            throw new ResourceException("无法创建资源目录：" + resDir.getAbsolutePath());
        }

        int files = 0;
        try (CountingInputStream counting = new CountingInputStream(
                getAssets().open(ASSET_RESOURCES))) {
            java.util.zip.ZipInputStream zip = new java.util.zip.ZipInputStream(counting);
            byte[] buffer = new byte[1 << 16];
            java.util.zip.ZipEntry entry;
            while ((entry = zip.getNextEntry()) != null) {
                String name = entry.getName();
                if (name.indexOf("..") >= 0 || name.startsWith("/")) {
                    throw new ResourceException("资源包条目非法：" + name);
                }
                File target = new File(resDir, name);
                if (entry.isDirectory()) {
                    target.mkdirs();
                    continue;
                }
                File parent = target.getParentFile();
                if (parent != null && !parent.isDirectory() && !parent.mkdirs()
                        && !parent.isDirectory()) {
                    throw new ResourceException("无法创建目录：" + parent.getAbsolutePath());
                }
                try (FileOutputStream out = new FileOutputStream(target)) {
                    int read;
                    while ((read = zip.read(buffer)) > 0) {
                        out.write(buffer, 0, read);
                    }
                }
                files++;
                if (files % 200 == 0) {
                    long done = counting.count();
                    String text = total > 0
                            ? ("释放 Horizon 资源 " + (done * 100 / total) + "%（"
                                    + files + " 个文件，" + megabyte(done) + "/" + megabyte(total) + "）")
                            : ("释放 Horizon 资源：已解压 " + files + " 个文件");
                    setStatus(text);
                    appendLog(text);
                }
            }
        } catch (ResourceException e) {
            deleteTree(resDir);
            throw e;
        } catch (Exception e) {
            deleteTree(resDir);
            throw new ResourceException("解压资源失败：" + e);
        }

        if (files == 0) {
            deleteTree(resDir);
            throw new ResourceException("assets/" + ASSET_RESOURCES + " 为空或不是 zip");
        }
        try (OutputStreamWriter writer = new OutputStreamWriter(
                new FileOutputStream(marker), "UTF-8")) {
            writer.write(RESOURCE_VERSION);
        } catch (Exception e) {
            appendLog("写入资源标记失败（下次启动会重新解压）：" + e);
        }
        appendLog("资源释放完成：" + files + " 个文件 → " + resDir.getAbsolutePath());
        return resDir;
    }

    private void setStatus(String text) {
        runOnUiThread(() -> status.setText(text));
    }

    private static String megabyte(long bytes) {
        return String.format(java.util.Locale.US, "%.1f MB", bytes / 1048576.0);
    }

    private static void deleteTree(File file) {
        if (file == null || !file.exists()) {
            return;
        }
        if (file.isDirectory()) {
            File[] children = file.listFiles();
            if (children != null) {
                for (File child : children) {
                    deleteTree(child);
                }
            }
        }
        try {
            file.delete();
        } catch (Exception ignored) {
        }
    }

    /** 统计已读取字节数，用于解压进度（ZipInputStream 不提供总进度）。 */
    private static class CountingInputStream extends java.io.FilterInputStream {
        private long count = 0L;

        CountingInputStream(InputStream in) {
            super(in);
        }

        long count() {
            return count;
        }

        @Override
        public int read() throws java.io.IOException {
            int value = super.read();
            if (value >= 0) {
                count++;
            }
            return value;
        }

        @Override
        public int read(byte[] buffer, int offset, int length) throws java.io.IOException {
            int read = super.read(buffer, offset, length);
            if (read > 0) {
                count += read;
            }
            return read;
        }
    }

    /** 节点进程监控：异常退出后自动重拉，重拉次数上限 5 次并写日志。 */
    private void startSupervisor() {
        Thread supervisor = new Thread(() -> {
            while (true) {
                try {
                    Thread.sleep(2000);
                } catch (InterruptedException e) {
                    return;
                }
                java.lang.Process process = nodeProcess;
                if (process == null) {
                    return;
                }
                if (isAlive(process)) {
                    continue;
                }
                int code;
                try {
                    code = process.exitValue();
                } catch (Exception e) {
                    code = -1;
                }
                appendLog("[supervisor] 节点进程已退出，exit=" + code);
                if (destroyed) {
                    return;
                }
                if (restartCount >= 5) {
                    appendLog("[supervisor] 已连续重拉 5 次，停止自动重启（请看日志排查）");
                    setStatus("节点反复退出，已停止自动重启 · 点标题看日志");
                    return;
                }
                restartCount++;
                appendLog("[supervisor] 3 秒后第 " + restartCount + " 次重拉节点");
                try {
                    Thread.sleep(3000);
                } catch (InterruptedException e) {
                    return;
                }
                if (destroyed) {
                    return;
                }
                bootstrap();
                return;
            }
        });
        supervisor.setDaemon(true);
        supervisor.start();
    }

    /** 等待面板端口可用；若节点进程提前退出立即返回 false。 */
    private boolean waitForPanel(int timeoutMs) {
        long deadline = System.currentTimeMillis() + timeoutMs;
        while (System.currentTimeMillis() < deadline) {
            if (nodeProcess != null && !isAlive(nodeProcess)) {
                return false;
            }
            try (Socket socket = new Socket()) {
                socket.connect(new InetSocketAddress("127.0.0.1", PANEL_PORT), 300);
                return true;
            } catch (Exception ignored) {
            }
            try {
                Thread.sleep(250);
            } catch (InterruptedException e) {
                return false;
            }
        }
        return false;
    }

    private static boolean isAlive(java.lang.Process process) {
        try {
            process.exitValue();
            return false;
        } catch (IllegalThreadStateException e) {
            return true;
        }
    }

    private void drainLog(InputStream in) {
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(in, "UTF-8"))) {
            String line;
            while ((line = reader.readLine()) != null) {
                appendLog(line);
            }
        } catch (Exception e) {
            appendLog("[log] " + e);
        }
    }

    private void appendLog(String line) {
        synchronized (logBuffer) {
            logBuffer.append(line).append('\n');
            if (logBuffer.length() > 200000) {
                logBuffer.delete(0, logBuffer.length() - 100000);
            }
        }
        if (logFile != null) {
            try (FileWriter writer = new FileWriter(logFile, true)) {
                writer.write(line);
                writer.write('\n');
            } catch (Exception ignored) {
            }
        }
        runOnUiThread(() -> {
            if (showDiagnostics) {
                diagnostics.setText(logText());
            }
        });
    }

    private String logText() {
        synchronized (logBuffer) {
            return logBuffer.toString();
        }
    }

    private void applyVisibility() {
        diagnosticsScroll.setVisibility(
                showDiagnostics ? android.view.View.VISIBLE : android.view.View.GONE);
        web.setVisibility(
                showDiagnostics ? android.view.View.GONE : android.view.View.VISIBLE);
        if (showDiagnostics) {
            diagnostics.setText(logText());
            diagnosticsScroll.post(() -> diagnosticsScroll.fullScroll(android.view.View.FOCUS_DOWN));
        }
    }

    /** 杀掉本应用上次遗留的 Rust 进程（Android 没有 pkill）。 */
    private void killStaleNodes() {
        File[] entries = new File("/proc").listFiles();
        if (entries == null) {
            return;
        }
        int myPid = android.os.Process.myPid();
        for (File entry : entries) {
            String name = entry.getName();
            if (name.isEmpty() || !Character.isDigit(name.charAt(0))) {
                continue;
            }
            int pid;
            try {
                pid = Integer.parseInt(name);
            } catch (NumberFormatException ignored) {
                continue;
            }
            if (pid == myPid) {
                continue;
            }
            String cmd = readCmdline(new File(entry, "cmdline"));
            if (cmd.contains("libmcnode.so")
                    || cmd.contains("libpumpkin.so")
                    || cmd.contains(ENGINE_LIB)) {
                appendLog("kill stale pid " + pid + " (" + cmd + ")");
                android.os.Process.killProcess(pid);
            }
        }
    }

    private static String readCmdline(File file) {
        try (FileInputStream in = new FileInputStream(file)) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[1024];
            int read;
            while ((read = in.read(buffer)) > 0) {
                for (int i = 0; i < read; i++) {
                    if (buffer[i] == 0) {
                        buffer[i] = ' ';
                    }
                }
                out.write(buffer, 0, read);
            }
            return out.toString("UTF-8").trim();
        } catch (Exception e) {
            return "";
        }
    }

    private static String readAll(File file) throws Exception {
        try (FileInputStream in = new FileInputStream(file)) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[4096];
            int read;
            while ((read = in.read(buffer)) > 0) {
                out.write(buffer, 0, read);
            }
            return out.toString("UTF-8");
        }
    }

    /** 找出本机 Wi-Fi 的 site-local IPv4（例如 192.168.10.5），用于生成局域网访问链接。 */
    private static String findLanIp() {
        try {
            Enumeration<NetworkInterface> interfaces = NetworkInterface.getNetworkInterfaces();
            while (interfaces != null && interfaces.hasMoreElements()) {
                NetworkInterface nif = interfaces.nextElement();
                if (!nif.isUp() || nif.isLoopback()) {
                    continue;
                }
                Enumeration<InetAddress> addresses = nif.getInetAddresses();
                while (addresses.hasMoreElements()) {
                    InetAddress address = addresses.nextElement();
                    if (address instanceof Inet4Address
                            && !address.isLoopbackAddress()
                            && address.isSiteLocalAddress()) {
                        return address.getHostAddress();
                    }
                }
            }
        } catch (Exception ignored) {
        }
        return "";
    }

    private static String enc(String value) {
        try {
            return URLEncoder.encode(value, "UTF-8");
        } catch (Exception e) {
            return value;
        }
    }

    /** 自检：用局域网 IP 能否连上节点端口，用于区分「节点没起来」和「网络不通」。 */
    private void probeLan(String ip) {
        try (Socket socket = new Socket()) {
            socket.connect(new InetSocketAddress(ip, PANEL_PORT), 1000);
            appendLog("LAN 自检: " + ip + ":" + PANEL_PORT + " 可连接");
        } catch (Exception e) {
            appendLog("LAN 自检: " + ip + ":" + PANEL_PORT + " 不可连接（" + e + "）");
        }
    }

    private void createChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationChannel channel = new NotificationChannel(
                    CHANNEL, "MC Node 面板", NotificationManager.IMPORTANCE_LOW);
            NotificationManager manager =
                    (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
            if (manager != null) {
                manager.createNotificationChannel(channel);
            }
        }
    }

    // ===== 0.2.5：完整的文件存储与读取权限（首次启动主动引导）=====

    private SharedPreferences permPrefs() {
        return getSharedPreferences(PREF_PERM, MODE_PRIVATE);
    }

    /** Android 11（API 30）及以上：是否已授予「所有文件访问」。 */
    private boolean hasAllFilesAccess() {
        if (Build.VERSION.SDK_INT < 30) {
            return true;
        }
        try {
            return Environment.isExternalStorageManager();
        } catch (Throwable t) {
            return false;
        }
    }

    /** 旧版本（API <= 32）的读写运行时权限是否已授予。 */
    private boolean hasLegacyStorageAccess() {
        if (Build.VERSION.SDK_INT > 32) {
            return true;
        }
        boolean read;
        try {
            read = checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE)
                    == PackageManager.PERMISSION_GRANTED;
        } catch (Throwable t) {
            read = false;
        }
        if (Build.VERSION.SDK_INT > 29) {
            return read;
        }
        boolean write;
        try {
            write = checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE)
                    == PackageManager.PERMISSION_GRANTED;
        } catch (Throwable t) {
            write = false;
        }
        return read && write;
    }

    private boolean storageReady() {
        return hasAllFilesAccess() && hasLegacyStorageAccess();
    }

    /** 首次进入主动引导；非首次只在缺失时温和提示，不反复弹窗。 */
    private void ensureStoragePermission() {
        if (storageReady()) {
            appendLog("存储权限已就绪（所有文件访问=" + (hasAllFilesAccess() ? "是" : "否") + "）");
            return;
        }
        boolean firstRun = !permPrefs().getBoolean(KEY_FIRST_GUIDE_DONE, false);
        if (firstRun) {
            permPrefs().edit().putBoolean(KEY_FIRST_GUIDE_DONE, true).apply();
            showStorageIntroDialog();
        } else {
            appendLog("存储权限不完整（非首次启动，仅提示）");
            toast("存储权限未完全授予，实例存档可能无法写入手机存储；可在系统设置中为本应用开启「所有文件访问权限」。");
        }
    }

    private void showStorageIntroDialog() {
        if (isFinishing() || storageDialogShowing) {
            return;
        }
        storageDialogShowing = true;
        try {
            new AlertDialog.Builder(this)
                    .setTitle("需要文件存储权限")
                    .setMessage("MC Node 要在手机上运行 Minecraft 服务器，需要读写服务器实例目录、世界存档、插件与配置文件。\n\n"
                            + "开启「所有文件访问权限」后，实例数据会保存在手机存储中，卸载应用不会误删，"
                            + "也方便直接导入导出存档和配置。\n\n"
                            + "下一步：在系统设置页找到本应用，打开「允许访问所有文件」开关，再返回本应用即可。")
                    .setPositiveButton("去授权", (dialog, which) -> {
                        storageDialogShowing = false;
                        gotoAllFilesSettings();
                    })
                    .setNegativeButton("暂不", (dialog, which) -> {
                        storageDialogShowing = false;
                        appendLog("用户选择暂不授予所有文件访问权限");
                        requestRuntimeStoragePermissions();
                    })
                    .setCancelable(false)
                    .show();
        } catch (Throwable t) {
            storageDialogShowing = false;
            appendLog("权限说明弹窗失败：" + t);
            requestRuntimeStoragePermissions();
        }
    }

    /** 跳转本应用的「所有文件访问权限」设置页；页面不存在时逐级降级为无害提示。 */
    private void gotoAllFilesSettings() {
        if (Build.VERSION.SDK_INT < 30) {
            requestRuntimeStoragePermissions();
            return;
        }
        try {
            Intent intent = new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:" + getPackageName()));
            waitingAllFilesSettings = true;
            startActivity(intent);
        } catch (ActivityNotFoundException e) {
            try {
                Intent fallback = new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION);
                waitingAllFilesSettings = true;
                startActivity(fallback);
            } catch (Throwable inner) {
                waitingAllFilesSettings = false;
                appendLog("无法跳转所有文件访问权限页：" + inner);
                toast("请手动进入「设置 - 应用 - 特殊应用权限 - 所有文件访问权限」为本应用开启。");
                requestRuntimeStoragePermissions();
            }
        } catch (Throwable t) {
            waitingAllFilesSettings = false;
            appendLog("跳转权限设置页异常：" + t);
            toast("请手动进入「设置 - 应用 - 特殊应用权限 - 所有文件访问权限」为本应用开启。");
            requestRuntimeStoragePermissions();
        }
    }

    /** 运行时权限：Android 13+ 申请媒体读取，Android 11/12 申请读，Android 10 及以下申请读写。 */
    private void requestRuntimeStoragePermissions() {
        try {
            if (Build.VERSION.SDK_INT >= 33) {
                requestPermissions(new String[]{
                        Manifest.permission.READ_MEDIA_IMAGES,
                        Manifest.permission.READ_MEDIA_VIDEO,
                        Manifest.permission.READ_MEDIA_AUDIO
                }, REQ_STORAGE_MEDIA);
            } else if (Build.VERSION.SDK_INT >= 30) {
                requestPermissions(new String[]{
                        Manifest.permission.READ_EXTERNAL_STORAGE
                }, REQ_STORAGE_LEGACY);
            } else {
                requestPermissions(new String[]{
                        Manifest.permission.READ_EXTERNAL_STORAGE,
                        Manifest.permission.WRITE_EXTERNAL_STORAGE
                }, REQ_STORAGE_LEGACY);
            }
        } catch (Throwable t) {
            appendLog("申请运行时存储权限失败：" + t);
        }
    }

    private void toast(String message) {
        try {
            Toast.makeText(this, message, Toast.LENGTH_LONG).show();
        } catch (Throwable ignored) {
        }
    }

    private static String shortPermission(String permission) {
        if (permission == null) {
            return "";
        }
        int dot = permission.lastIndexOf('.');
        return dot >= 0 ? permission.substring(dot + 1) : permission;
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (!waitingAllFilesSettings) {
            return;
        }
        // 用户从系统设置页返回，复查授权结果并回写日志/提示
        waitingAllFilesSettings = false;
        boolean granted = hasAllFilesAccess();
        appendLog("从设置页返回：所有文件访问=" + (granted ? "已授予" : "未授予"));
        if (granted) {
            toast("已获得所有文件访问权限，实例目录、存档与配置可以正常读写了。");
            requestRuntimeStoragePermissions();
        } else {
            toast("仍未开启所有文件访问权限，实例数据将保存在应用私有目录；可稍后在系统设置中开启。");
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode != REQ_STORAGE_LEGACY && requestCode != REQ_STORAGE_MEDIA) {
            return;
        }
        int grantedCount = 0;
        StringBuilder denied = new StringBuilder();
        int total = permissions == null ? 0 : permissions.length;
        for (int i = 0; i < total; i++) {
            boolean ok = grantResults != null && i < grantResults.length
                    && grantResults[i] == PackageManager.PERMISSION_GRANTED;
            if (ok) {
                grantedCount++;
            } else {
                if (denied.length() > 0) {
                    denied.append("、");
                }
                denied.append(shortPermission(permissions[i]));
            }
        }
        appendLog("存储权限申请结果：授予 " + grantedCount + "/" + total
                + (denied.length() > 0 ? "，未授予：" + denied : ""));
        if (denied.length() > 0) {
            toast("部分权限未授予（" + denied + "），可在系统设置中手动开启。");
        }
    }

    private void requestNotificationPermission() {
        if (Build.VERSION.SDK_INT >= 33
                && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                        != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 1);
        }
    }

    /** 0.2.6：前台服务提升进程优先级，降低服务端被系统回收的概率。 */
    private void startNodeService() {
        try {
            Intent intent = new Intent(this, NodeService.class);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                startForegroundService(intent);
            } else {
                startService(intent);
            }
            appendLog("前台服务已启动（NodeService）");
        } catch (Throwable t) {
            appendLog("前台服务启动失败（不影响服务端运行）：" + t);
        }
    }

    private void showNotification() {
        if (Build.VERSION.SDK_INT >= 33
                && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                        != PackageManager.PERMISSION_GRANTED) {
            return;
        }
        Intent intent = new Intent(this, MainActivity.class);
        PendingIntent pending = PendingIntent.getActivity(this, 0, intent,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(this, CHANNEL)
                : new Notification.Builder(this);
        Notification notification = builder
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setContentTitle("MC Node 面板")
                .setContentText("Rust Minecraft 26.3 节点运行中")
                .setContentIntent(pending)
                .setOngoing(true)
                .build();
        NotificationManager manager =
                (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (manager != null) {
            manager.notify(1, notification);
        }
    }

    /** 0.6.8：每 1 秒把 /proc/stat 与 /proc/loadavg 镜像到节点目录，失败原因也写进去。 */
    private void startCpuMirror() {
        if (cpuMirrorExecutor != null) {
            return;
        }
        cpuMirrorExecutor = Executors.newSingleThreadScheduledExecutor();
        cpuMirrorExecutor.scheduleWithFixedDelay(this::mirrorCpuFiles, 0, 1, TimeUnit.SECONDS);
    }

    private void mirrorCpuFiles() {
        File nodeRoot = new File(new File(getFilesDir(), "mcnode"), "node");
        if (!nodeRoot.isDirectory() && !nodeRoot.mkdirs()) {
            return;
        }
        mirrorOne("/proc/stat", new File(nodeRoot, "cpu-stat.txt"));
        mirrorOne("/proc/loadavg", new File(nodeRoot, "cpu-loadavg.txt"));
        mirrorCpuExtras(nodeRoot);
    }

    /** 0.7.3：/proc 被 ROM 拒读时，用不依赖 /proc/stat 的来源补 CPU 数据。 */
    private void mirrorCpuExtras(File dir) {
        writeMirrorText(new File(dir, "cpu-cores.txt"),
                String.valueOf(Runtime.getRuntime().availableProcessors()));
        writeMirrorText(new File(dir, "cpu-app.txt"),
                String.valueOf(android.os.Process.getElapsedCpuTime()));
        try {
            writeMirrorText(new File(dir, "cpu-amt.txt"), String.valueOf(systemCpuNanos()));
        } catch (Throwable error) {
            writeMirrorText(new File(dir, "cpu-amt.txt"), "ERROR: " + error);
        }
        try {
            String line = readFirstLine("/proc/pressure/cpu");
            int at = line == null ? -1 : line.indexOf("avg10=");
            if (at < 0) {
                throw new java.io.IOException("no PSI avg10");
            }
            int end = line.indexOf(' ', at);
            writeMirrorText(new File(dir, "cpu-pressure.txt"),
                    line.substring(at + 6, end < 0 ? line.length() : end));
        } catch (Throwable error) {
            writeMirrorText(new File(dir, "cpu-pressure.txt"), "ERROR: " + error);
        }
    }

    /** 试几条隐藏接口拿系统累计 CPU 时间（纳秒）；拿不到就抛给上层写 ERROR。 */
    private long systemCpuNanos() throws Throwable {
        Object am = null;
        try {
            am = Class.forName("android.app.ActivityManagerNative")
                    .getMethod("getDefault").invoke(null);
        } catch (Throwable ignored) {
        }
        if (am == null) {
            try {
                am = Class.forName("android.app.ActivityManager")
                        .getMethod("getService").invoke(null);
            } catch (Throwable ignored) {
            }
        }
        if (am == null) {
            am = getSystemService(Context.ACTIVITY_SERVICE);
        }
        if (am == null) {
            throw new NoSuchMethodError("ActivityManager unavailable");
        }
        Object value = am.getClass().getMethod("getProcessCpuTime").invoke(am);
        if (value instanceof Number) {
            return ((Number) value).longValue();
        }
        throw new NoSuchMethodError("getProcessCpuTime not available");
    }

    private String readFirstLine(String path) throws java.io.IOException {
        java.io.BufferedReader reader = new java.io.BufferedReader(new java.io.FileReader(path));
        try {
            return reader.readLine();
        } finally {
            reader.close();
        }
    }

    private void writeMirrorText(File target, String text) {
        File tmp = new File(target.getAbsolutePath() + ".tmp");
        try (java.io.FileWriter out = new java.io.FileWriter(tmp, false)) {
            out.write(text);
        } catch (Throwable ignored) {
            return;
        }
        tmp.renameTo(target);
    }

    private void mirrorOne(String source, File target) {
        File tmp = new File(target.getAbsolutePath() + ".tmp");
        StringBuilder text = new StringBuilder();
        try (java.io.BufferedReader reader = new java.io.BufferedReader(new java.io.FileReader(source))) {
            String line;
            while ((line = reader.readLine()) != null) {
                text.append(line).append('\n');
                if (text.length() > 262144) {
                    break;
                }
            }
        } catch (Throwable error) {
            text.setLength(0);
            text.append("ERROR: ").append(error);
        }
        try (java.io.FileWriter out = new java.io.FileWriter(tmp, false)) {
            out.write(text.toString());
        } catch (Throwable ignored) {
            return;
        }
        tmp.renameTo(target);
    }

    /** 0.6.1：面板 → App 的最小宿主能力（内网穿透设置页用）。 */
    private class HostBridge {
        @JavascriptInterface
        public void notify(String title, String text) {
            final String head = title == null || title.isEmpty() ? "MC Node 面板" : title;
            final String body = text == null ? "" : text;
            runOnUiThread(new Runnable() {
                @Override
                public void run() {
                    postTunnelNotification(head, body);
                }
            });
        }

        @JavascriptInterface
        public void openUrl(String url) {
            if (url == null || url.isEmpty()) {
                return;
            }
            final String target = url;
            runOnUiThread(new Runnable() {
                @Override
                public void run() {
                    try {
                        startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(target)));
                    } catch (Throwable error) {
                        Toast.makeText(MainActivity.this, "打不开链接：" + error,
                                Toast.LENGTH_SHORT).show();
                    }
                }
            });
        }

        @JavascriptInterface
        public void requestIgnoreBattery() {
            runOnUiThread(new Runnable() {
                @Override
                public void run() {
                    try {
                        startActivity(new Intent(
                                Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                                Uri.parse("package:" + getPackageName())));
                    } catch (Throwable first) {
                        try {
                            startActivity(new Intent(
                                    Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS));
                        } catch (Throwable second) {
                            Toast.makeText(MainActivity.this,
                                    "请在系统设置 → 应用 → 电池 里手动关闭优化",
                                    Toast.LENGTH_LONG).show();
                        }
                    }
                }
            });
        }
    }

    /** 内网穿透连上时发一条普通通知（不覆盖常驻的前台服务通知，id 用 2）。 */
    private void postTunnelNotification(String title, String text) {
        createChannel();
        Intent intent = new Intent(this, MainActivity.class);
        PendingIntent pending = PendingIntent.getActivity(this, 0, intent,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(this, CHANNEL)
                : new Notification.Builder(this);
        Notification notification = builder
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setContentTitle(title)
                .setContentText(text)
                .setAutoCancel(true)
                .setContentIntent(pending)
                .build();
        NotificationManager manager =
                (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (manager != null) {
            manager.notify(2, notification);
        }
    }

    @Override
    public void onBackPressed() {
        if (web.canGoBack()) {
            web.goBack();
        } else {
            super.onBackPressed();
        }
    }

    @Override
    protected void onDestroy() {
        destroyed = true;
        try {
            stopService(new Intent(this, NodeService.class));
        } catch (Throwable ignored) {
        }
        killStaleNodes();
        if (nodeProcess != null) {
            try {
                nodeProcess.destroy();
            } catch (Exception ignored) {
            }
        }
        executor.shutdownNow();
        if (cpuMirrorExecutor != null) {
            cpuMirrorExecutor.shutdownNow();
            cpuMirrorExecutor = null;
        }
        super.onDestroy();
    }
}
