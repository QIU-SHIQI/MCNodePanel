package com.mcserver.node;

import android.content.Context;
import android.os.PowerManager;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.URL;
import java.net.URLDecoder;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * 0.5.0：本地 HTTPS 下载桥。
 *
 * <p>Rust 节点是零依赖实现，没有 TLS；App（Android Java 层）自带系统 CA 与
 * HttpsURLConnection，于是这里在 127.0.0.1 上开一个极简 HTTP 服务，让节点
 * 用明文 HTTP 就能安全地取 HTTPS 资源。端口由 start() 返回，MainActivity
 * 通过 MC_NODE_NET_BRIDGE 环境变量告诉节点。</p>
 *
 * <p>只监听回环地址、只接受 https、目标主机做白名单、下载落盘路径限制在
 * getFilesDir() 内，避免被局域网里其它设备滥用。</p>
 */
public final class NetBridge {
    private static final String[] HOST_SUFFIXES = {
        "fabricmc.net", "mojang.com", "minecraft.net", "minecraftservices.com",
        "minecraftforge.net", "curseforge.com", "modrinth.com", "github.com",
        "githubusercontent.com", "amazonaws.com", "akamaized.net",
        // 0.5.7：官方 server.jar 在部分网络下 TLS 被重置，允许走 BMCLAPI 镜像；
        // 落盘前仍用 Mojang 官方 version_manifest 的 SHA-1 校验，来源可验证。
        "bangbang93.com",
        // 0.5.8：natfrp 开放 API（隧道列表 / 节点 / 新建隧道），Bearer 鉴权。
        "natfrp.com"
    };

    private static ServerSocket server;
    private static File rootDir;
    /** 0.5.7：允许落盘的根目录。除应用私有目录外，还要覆盖外部私有目录与
     *  共享存储 —— 实例可以建在 /storage/emulated/0/MCNode 下，搭建时的
     *  依赖与 server.jar 就得能写到那里，否则整个在线搭建全被 400 拦掉。 */
    private static final java.util.List<File> allowedRoots = new java.util.ArrayList<>();
    private static final ExecutorService POOL = Executors.newCachedThreadPool();

    /** 0.9.8：搭建/下载期间的唤醒锁，避免息屏后 Doze 冻结下载桥导致进度卡住。 */
    private static PowerManager.WakeLock wakeLock;
    private static final Object WAKE_GUARD = new Object();
    private static int wakeRefs = 0;
    private static final long WAKE_TIMEOUT_MS = 30 * 60 * 1000L; // 30 分钟兜底，防止异常时永久持锁

    private NetBridge() {
    }

    /** 注入 Context 以取得唤醒锁；无 Context 时下载桥仍可用，只是不保活。 */
    public static synchronized void attach(Context context) {
        if (wakeLock != null || context == null) {
            return;
        }
        try {
            PowerManager pm = (PowerManager) context.getApplicationContext()
                .getSystemService(Context.POWER_SERVICE);
            if (pm != null) {
                wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mcnode:setup-download");
            }
        } catch (Exception ignored) {
        }
    }

    /** 持锁计数 +1；带超时兜底，节点异常退出也能在 30 分钟后自动释放。 */
    private static void wakeAcquire() {
        synchronized (WAKE_GUARD) {
            PowerManager.WakeLock lock = wakeLock;
            if (lock == null) {
                return;
            }
            try {
                if (!lock.isHeld()) {
                    lock.acquire(WAKE_TIMEOUT_MS);
                }
                wakeRefs++;
            } catch (Exception ignored) {
            }
        }
    }

    /** 持锁计数 -1，归零时释放。 */
    private static void wakeRelease() {
        synchronized (WAKE_GUARD) {
            PowerManager.WakeLock lock = wakeLock;
            if (lock == null || wakeRefs <= 0) {
                return;
            }
            try {
                wakeRefs--;
                if (wakeRefs == 0 && lock.isHeld()) {
                    lock.release();
                }
            } catch (Exception ignored) {
            }
        }
    }

    /** 幂等启动；返回实际端口，失败返回 0。 */
    public static synchronized int start(File filesDir, File... extraRoots) {
        if (server != null && !server.isClosed()) {
            return server.getLocalPort();
        }
        rootDir = filesDir.getAbsoluteFile();
        allowedRoots.clear();
        allowedRoots.add(rootDir);
        for (File extra : extraRoots) {
            if (extra == null) {
                continue;
            }
            try {
                File canonical = extra.getCanonicalFile();
                if (!allowedRoots.contains(canonical)) {
                    allowedRoots.add(canonical);
                }
            } catch (IOException ignored) {
            }
        }
        for (int port = 18082; port <= 18092; port++) {
            try {
                server = new ServerSocket(port, 16, InetAddress.getByName("127.0.0.1"));
                Thread accept = new Thread(NetBridge::acceptLoop, "mcnode-netbridge");
                accept.setDaemon(true);
                accept.start();
                return port;
            } catch (Exception ignored) {
                // 端口被占用就试下一个。
            }
        }
        return 0;
    }

    private static void acceptLoop() {
        ServerSocket listener = server;
        while (listener != null && !listener.isClosed()) {
            try {
                Socket socket = listener.accept();
                POOL.execute(() -> handle(socket));
            } catch (Exception ignored) {
                return;
            }
        }
    }

    private static void handle(Socket socket) {
        try (Socket s = socket) {
            s.setSoTimeout(30000);
            InputStream in = s.getInputStream();
            String requestLine = readLine(in);
            if (requestLine == null || requestLine.isEmpty()) {
                return;
            }
            // 丢弃剩余请求头（本桥只处理 GET，无请求体）。
            while (true) {
                String line = readLine(in);
                if (line == null || line.isEmpty()) {
                    break;
                }
            }
            String[] parts = requestLine.split(" ");
            String target = parts.length > 1 ? parts[1] : "/";
            OutputStream out = s.getOutputStream();
            // 0.9.8：下载类请求进来就短暂持锁，单个大文件下载期间 CPU 不被冻结。
            boolean needWake = target.startsWith("/fetch") || target.startsWith("/json");
            if (needWake) {
                wakeAcquire();
            }
            try {
                dispatch(out, target);
            } catch (Exception error) {
                respond(out, 500, "application/json; charset=utf-8",
                        jsonError(error.toString()).getBytes("UTF-8"));
            } finally {
                if (needWake) {
                    wakeRelease();
                }
            }
            out.flush();
        } catch (Exception ignored) {
        }
    }

    private static void dispatch(OutputStream out, String target) throws Exception {
        String path = target;
        Map<String, String> query = new HashMap<>();
        int mark = target.indexOf('?');
        if (mark >= 0) {
            path = target.substring(0, mark);
            for (String pair : target.substring(mark + 1).split("&")) {
                int eq = pair.indexOf('=');
                String key = eq >= 0 ? pair.substring(0, eq) : pair;
                String raw = eq >= 0 ? pair.substring(eq + 1) : "";
                try {
                    query.put(URLDecoder.decode(key, "UTF-8"), URLDecoder.decode(raw, "UTF-8"));
                } catch (Exception ignored) {
                }
            }
        }

        // 0.9.8：节点在线搭建开始/结束时调用，全程持 PARTIAL_WAKE_LOCK，
        // 息屏也能继续下载依赖与 server.jar，进度不再停在半路。
        if ("/wake".equals(path)) {
            boolean on = !"0".equals(query.get("on"));
            if (on) {
                wakeAcquire();
            } else {
                wakeRelease();
            }
            String body = "{\"ok\":true,\"held\":" + (wakeLock != null && wakeLock.isHeld())
                + ",\"refs\":" + wakeRefs + "}";
            respond(out, 200, "application/json; charset=utf-8", body.getBytes("UTF-8"));
            return;
        }

        if ("/ping".equals(path)) {
            boolean online = false;
            String detail = "";
            try {
                HttpURLConnection conn = open("https://meta.fabricmc.net/v2/versions/game", 5000, 5000);
                try (InputStream stream = conn.getInputStream()) {
                    online = stream.read() >= 0 || conn.getResponseCode() < 400;
                } finally {
                    conn.disconnect();
                }
            } catch (Exception error) {
                detail = String.valueOf(error.getMessage());
            }
            String body = "{\"ok\":true,\"online\":" + online
                    + ",\"detail\":" + jsonQuote(detail) + "}";
            respond(out, 200, "application/json; charset=utf-8", body.getBytes("UTF-8"));
            return;
        }

        String remote = query.get("url");
        if ("/json".equals(path)) {
            if (!allowed(remote)) {
                respond(out, 400, "application/json; charset=utf-8",
                        jsonError("url 缺失或不在允许的 HTTPS 主机白名单内").getBytes("UTF-8"));
                return;
            }
            HttpURLConnection conn = open(remote, 15000, 60000);
            // 0.5.8：带鉴权的 JSON 接口（natfrp v4）。method=POST 时 body 走表单编码，
            // 键值都已由节点侧 percent-encode 过，这里原样发出去即可。
            String method = query.getOrDefault("method", "GET").toUpperCase();
            if (!"POST".equals(method)) {
                method = "GET";
            }
            conn.setRequestMethod(method);
            String auth = query.get("auth");
            if (auth != null && !auth.isEmpty()) {
                conn.setRequestProperty("Authorization", "Bearer " + auth);
            }
            String body = query.get("body");
            if ("POST".equals(method)) {
                byte[] payload = (body == null ? "" : body).getBytes("UTF-8");
                conn.setDoOutput(true);
                conn.setRequestProperty("Content-Type",
                        "application/x-www-form-urlencoded; charset=utf-8");
                conn.setFixedLengthStreamingMode(payload.length);
                try (OutputStream os = conn.getOutputStream()) {
                    os.write(payload);
                }
            }
            int code = conn.getResponseCode();
            InputStream stream = code >= 400 ? conn.getErrorStream() : conn.getInputStream();
            byte[] bytes = readAll(stream == null ? new java.io.ByteArrayInputStream(new byte[0]) : stream);
            conn.disconnect();
            respond(out, code, "application/json; charset=utf-8", bytes);
            return;
        }

        if ("/fetch".equals(path)) {
            if (!allowed(remote)) {
                respond(out, 400, "application/json; charset=utf-8",
                        jsonError("url 缺失或不在允许的 HTTPS 主机白名单内").getBytes("UTF-8"));
                return;
            }
            String destRaw = query.get("dest");
            File dest = safeDest(destRaw);
            if (dest == null) {
                respond(out, 400, "application/json; charset=utf-8",
                        jsonError("dest 非法或超出允许目录（应用私有目录 / 外部私有目录 / 共享存储）").getBytes("UTF-8"));
                return;
            }
            File parent = dest.getParentFile();
            if (parent != null) {
                parent.mkdirs();
            }
            // 0.5.3：断点续传。resume > 0 且本地已有部分文件时带 Range 请求，
            // 手机网络拉 50~60 MB 的 server.jar 断流后不必从头再来。
            long resumeStart = 0;
            try {
                resumeStart = Long.parseLong(query.getOrDefault("resume", "0"));
            } catch (NumberFormatException ignored) {
            }
            boolean resumed = false;
            if (resumeStart > 0 && dest.isFile() && dest.length() > 0) {
                resumeStart = dest.length();
                resumed = true;
            } else {
                resumeStart = 0;
            }
            HttpURLConnection conn = open(remote, 20000, 300000);
            if (resumeStart > 0) {
                conn.setRequestProperty("Range", "bytes=" + resumeStart + "-");
            }
            int code = conn.getResponseCode();
            if (code == 416 && resumeStart > 0) {
                // 续传起点已到文件末尾：本地已经完整。
                conn.disconnect();
                respond(out, 200, "application/json; charset=utf-8",
                        ("{\"ok\":true,\"size\":" + resumeStart + ",\"resumed\":true}")
                                .getBytes("UTF-8"));
                return;
            }
            if (code >= 400) {
                conn.disconnect();
                respond(out, code, "application/json; charset=utf-8",
                        jsonError("远端返回 HTTP " + code).getBytes("UTF-8"));
                return;
            }
            // 206 = 服务器支持 Range，从断点追加；200 = 不支持，整份重下。
            boolean append = code == 206 && resumed;
            long written;
            try (InputStream stream = conn.getInputStream();
                 FileOutputStream fileOut = new FileOutputStream(dest, append)) {
                written = copy(stream, fileOut);
            } finally {
                conn.disconnect();
            }
            long size = dest.length();
            String body = "{\"ok\":true,\"size\":" + size
                    + ",\"written\":" + written
                    + ",\"resumed\":" + (append ? "true" : "false")
                    + ",\"path\":" + jsonQuote(dest.getAbsolutePath()) + "}";
            respond(out, 200, "application/json; charset=utf-8", body.getBytes("UTF-8"));
            return;
        }

        respond(out, 404, "application/json; charset=utf-8",
                jsonError("未知路径").getBytes("UTF-8"));
    }

    private static boolean allowed(String remote) {
        if (remote == null || remote.isEmpty()) {
            return false;
        }
        try {
            URL url = new URL(remote);
            if (!"https".equalsIgnoreCase(url.getProtocol())) {
                return false;
            }
            String host = url.getHost().toLowerCase();
            for (String suffix : HOST_SUFFIXES) {
                if (host.equals(suffix) || host.endsWith("." + suffix)) {
                    return true;
                }
            }
            return false;
        } catch (Exception e) {
            return false;
        }
    }

    private static HttpURLConnection open(String remote, int connectMs, int readMs) throws IOException {
        HttpURLConnection conn = (HttpURLConnection) new URL(remote).openConnection();
        conn.setInstanceFollowRedirects(true);
        conn.setConnectTimeout(connectMs);
        conn.setReadTimeout(readMs);
        conn.setRequestProperty("User-Agent", "MC-Node/0.5.3 (Android)");
        conn.setRequestProperty("Accept", "*/*");
        return conn;
    }

    private static File safeDest(String raw) {
        if (raw == null || raw.isEmpty() || raw.contains("..") || raw.contains("\\")) {
            return null;
        }
        try {
            File target = new File(raw).getCanonicalFile();
            String targetPath = target.getAbsolutePath();
            for (File base : allowedRoots) {
                String basePath = base.getCanonicalFile().getAbsolutePath();
                if (targetPath.equals(basePath) || targetPath.startsWith(basePath + File.separator)) {
                    return target;
                }
            }
            return null;
        } catch (Exception e) {
            return null;
        }
    }

    private static long copy(InputStream in, OutputStream out) throws IOException {
        byte[] buffer = new byte[64 * 1024];
        long total = 0;
        int read;
        while ((read = in.read(buffer)) > 0) {
            out.write(buffer, 0, read);
            total += read;
        }
        out.flush();
        return total;
    }

    private static byte[] readAll(InputStream in) throws IOException {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        copy(in, out);
        return out.toByteArray();
    }

    private static String readLine(InputStream in) throws IOException {
        ByteArrayOutputStream line = new ByteArrayOutputStream();
        int value;
        while ((value = in.read()) >= 0) {
            if (value == '\n') {
                break;
            }
            if (value != '\r') {
                line.write(value);
            }
        }
        if (value < 0 && line.size() == 0) {
            return null;
        }
        return new String(line.toByteArray(), "UTF-8");
    }

    private static void respond(OutputStream out, int code, String type, byte[] body) throws IOException {
        String reason = code == 200 ? "OK" : code == 400 ? "Bad Request"
                : code == 404 ? "Not Found" : "Server Error";
        String head = "HTTP/1.1 " + code + " " + reason + "\r\n"
                + "Content-Type: " + type + "\r\n"
                + "Content-Length: " + body.length + "\r\n"
                + "Cache-Control: no-store\r\n"
                + "Access-Control-Allow-Origin: *\r\n"
                + "Connection: close\r\n\r\n";
        out.write(head.getBytes("UTF-8"));
        out.write(body);
    }

    private static String jsonQuote(String value) {
        StringBuilder sb = new StringBuilder("\"");
        for (int i = 0; i < value.length(); i++) {
            char c = value.charAt(i);
            switch (c) {
                case '"': sb.append("\\\""); break;
                case '\\': sb.append("\\\\"); break;
                case '\n': sb.append("\\n"); break;
                case '\r': sb.append("\\r"); break;
                case '\t': sb.append("\\t"); break;
                default:
                    if (c < 0x20) {
                        sb.append(String.format("\\u%04x", (int) c));
                    } else {
                        sb.append(c);
                    }
            }
        }
        return sb.append('"').toString();
    }

    private static String jsonError(String message) {
        return "{\"ok\":false,\"error\":" + jsonQuote(message) + "}";
    }
}
