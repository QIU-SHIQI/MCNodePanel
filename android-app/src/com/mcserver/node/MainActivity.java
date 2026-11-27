package com.mcserver.node;

import android.Manifest;
import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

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
    private final StringBuilder logBuffer = new StringBuilder();
    private java.lang.Process nodeProcess;
    private File logFile;
    private boolean showDiagnostics = false;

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
        // 0.2.2 起面板免令牌：WebView 直接打开本机端口，无需传 token。
        web.setWebViewClient(new WebViewClient());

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
        executor.execute(this::bootstrap);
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
            File pumpkinBin = new File(libDir, "libpumpkin.so");
            if (!nodeBin.exists()) {
                throw new Exception("缺少 libmcnode.so：" + nodeBin.getAbsolutePath());
            }
            if (!pumpkinBin.exists()) {
                throw new Exception("缺少 libpumpkin.so：" + pumpkinBin.getAbsolutePath());
            }
            appendLog("libmcnode.so  = " + nodeBin.length() + " bytes");
            appendLog("libpumpkin.so = " + pumpkinBin.length() + " bytes");

            // 清掉上次残留的 Rust 进程，避免 8081 / 25565 端口被占用。
            killStaleNodes();

            ensureConfig(new File(dataDir, "node.toml"), pumpkinBin.getAbsolutePath());
            appendLog("node.toml 已按免令牌模式写入");

            ProcessBuilder builder = new ProcessBuilder(
                    nodeBin.getAbsolutePath(),
                    "serve", "--dir", dataDir.getAbsolutePath());
            builder.directory(base);
            builder.environment().put("PUMPKIN_BIN", pumpkinBin.getAbsolutePath());
            builder.environment().put("MC_NODE_NATIVE_LIB_DIR", libDir);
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
            runOnUiThread(() -> {
                status.setText(message + " · 点标题可切换");
                showDiagnostics = true;
                applyVisibility();
            });
        }
    }

    /** 生成 node.toml：0.2.2 起不再写入 token，每次都刷新 server_bin 的绝对路径。 */
    private void ensureConfig(File config, String serverBin) throws Exception {
        // 0.2.2 起面板免鉴权；这里整份重写，旧文件里残留的 token 行会被自动清除。
        // 注意：mc-node 的 TOML 解析器是扁平的，加了 [section] 会读不到这些键。
        String content = "# MC Node 配置（由 Android 壳生成，请勿添加 [section]）\n"
                + "bind = \"0.0.0.0:" + PANEL_PORT + "\"\n"
                + "data_dir = \"instances\"\n"
                + "server_bin = \"" + serverBin + "\"\n"
                + "engine_bin = \"\"\n"
                + "resources_dir = \"\"\n"
                + "autostart = true\n";
        try (OutputStreamWriter writer = new OutputStreamWriter(
                new FileOutputStream(config), "UTF-8")) {
            writer.write(content);
        }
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
            if (cmd.contains("libmcnode.so") || cmd.contains("libpumpkin.so")) {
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
                    CHANNEL, "MC Node", NotificationManager.IMPORTANCE_LOW);
            NotificationManager manager =
                    (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
            if (manager != null) {
                manager.createNotificationChannel(channel);
            }
        }
    }

    private void requestNotificationPermission() {
        if (Build.VERSION.SDK_INT >= 33
                && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                        != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 1);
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
                .setContentTitle("MC Node")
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
        killStaleNodes();
        if (nodeProcess != null) {
            try {
                nodeProcess.destroy();
            } catch (Exception ignored) {
            }
        }
        executor.shutdownNow();
        super.onDestroy();
    }
}
