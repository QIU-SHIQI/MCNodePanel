# 架构说明

## 组件

| 目录 | 语言 | 作用 |
|---|---|---|
| `android-compose/` | Kotlin + Jetpack Compose | 发布版 App：首页 / 服务器 / 隧道 / 模组 / 设置五个原生页面，内嵌 WebView 面板 |
| `mc-node/` | Rust | 节点守护进程与 HTTP API：多实例、启停重启、日志、文件、备份、在线搭建、樱花穿透 |
| `mc-node/panel/` | HTML / CSS / JS | 浏览器面板，通过 `include_str!` 编入 `libmcnode.so` |
| `android-app/` | Java | 旧 WebView 壳，仅作兼容参考，不再是正式发布包 |
| `server-android/` | Rust | JNI / JRE 辅助库与默认配置模板 |
| `packaging/` | Python | 本地打包脚本：节点 ELF、面板资源热补丁、JRE 包、APK 组装 |

## 运行链路

1. Compose App 启动后由 `NodeBootstrap.kt` 从 `nativeLibraryDir` 拉起 `libmcnode.so`。
2. `libmcnode.so` 监听 `http://手机局域网 IP:8081/`，提供静态面板与 `/api/*` 接口。
3. Compose 页面通过 `NodeApi.kt` 调用同一套 HTTP API；内嵌 `PanelScreen` 用 WebView 展示完整浏览器面板。
4. `NetBridge.java` 提供下载桥、CPU /proc 镜像、共享存储与动态权限能力。
5. 樱花穿透使用 natfrp OpenAPI 建隧道，frpc 以 `libnatfrp_frpc.so` 形式随包安装，由节点进程管理。

## 关键约定

- 节点地址必须是**手机局域网 IP**（如 `192.168.x.x`），不能用 `127.0.0.1` 访问其它设备；面板穿透可用 `127.0.0.1:8081`。
- 隧道类型只有 TCP / UDP，没有 HTTPS 自动配置；节点分档只有普通 / 青铜 / 白银。
- 服务器运行状态以 `phase === 'running'` 为准，不能只看 `running` 字段。
- 多隧道公网地址由 frpc 日志解析成 `addresses[]`，面板逐条展示并支持复制。
- 下载桥白名单必须包含共享存储 `/storage/emulated/0/MCNode`，否则在共享存储目录在线搭建会 400。
- 停止操作一律需要二次确认，文案统一为「强行停止」。

## 数据流

```
Compose UI ──NodeApi──> libmcnode.so ──> 实例进程（Fabric / Paper / Horizon）
     │                       │
     └──WebView──────────────┴──> panel/index.html + app.js
                              │
                              └──> natfrp OpenAPI + frpc
```
