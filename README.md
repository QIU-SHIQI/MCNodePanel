# MC Node

在 Android 手机上运行的 Minecraft 服务端节点面板：一个 APK 同时提供 **Jetpack Compose 手机原生界面** 和 **浏览器面板**，支持 Fabric / Paper / Purpur / Vanilla 等 Java 服务端在线搭建，以及 Horizon / Pumpkin Rust 引擎、多实例管理、模组下载与樱花内网穿透。

当前发布版本：**0.9.6**（versionCode 22）。

## 下载

最新安装包见 [GitHub Releases](https://github.com/QIU-SHIQI/MCNodePanel/releases/latest)。

| 项目 | 值 |
|---|---|
| 文件 | `mc-node-0.9.6.apk` |
| 版本 | 0.9.6（versionCode 22） |
| 大小 | 284,374,963 字节（约 271 MiB） |
| SHA-256 | `2a8588cf2a20cc97a042f8725c0ad1b193db7d744dfab5701d42af8515cd28d7` |
| 包名 | `com.mcserver.node.compose` |
| 最低系统 | Android 8.0（API 26），arm64-v8a |

> 发布包只发布 Compose 原生版。旧 WebView 壳改名为「MC Node 旧壳」，仅作兼容参考，不再作为正式安装包。

## 仓库结构

```
.
├─ android-compose/       发布版主体：Jetpack Compose 原生 UI + NetBridge
│  └─ app/src/main/
│     ├─ java/com/mcserver/node/compose/   首页/服务器/隧道/模组/设置等页面
│     └─ java/com/mcserver/node/NetBridge.java
├─ mc-node/               Rust 节点守护进程与 HTTP API
│  ├─ src/                API、实例管理、搭建、穿透、文件、备份等
│  └─ panel/              浏览器面板 index.html / app.js / panel.css
├─ android-app/           旧 WebView 壳（兼容参考，非发布包）
├─ server-android/        Rust + JNI 辅助库
├─ packaging/             APK / JRE / 面板资源打包脚本
├─ tools/                 APK 对比、检查等辅助脚本
├─ docs/                  架构、构建与开发心得
├─ .github/workflows/     旧壳 CI 构建
└─ Cargo.toml             Rust workspace
```

## 功能概览

- 五个主页面：首页 / 服务器 / 隧道 / 模组 / 设置，手机与浏览器布局一致。
- 多实例：新建、启停、重启、删除、控制台、文件管理、备份回档、配置同步。
- 在线搭建：自动选择游戏与 Java 版本，支持 Fabric / Paper / Purpur / Vanilla，断点续传与校验。
- 模组下载：Modrinth 风格卡片，按版本筛选并直接安装到目标实例。
- 樱花内网穿透：TCP / UDP 隧道，普通 / 青铜 / 白银节点分档，支持局域网地址、多隧道公网地址与一键复制。
- 主题：浅色 / 深色 / 跟随系统，主色、面板与卡片背景及透明度可调。
- 手机原生：下拉刷新、前台保活、电池优化豁免、动态权限与共享存储适配。

## 构建

完整步骤见 [docs/BUILD.md](docs/BUILD.md)，架构说明见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

> 出于体积与许可原因，仓库不提交 JRE、Fabric Installer、Horizon 资源包、frpc 与已编译 `.so` / APK。构建脚本会在本机准备这些二进制资源；`packaging/build_node_apk_local.py` 会在缺少 Fabric Installer 时从 Fabric 官方 Maven 下载并校验。

## 版本规则

三段式 `主.次.修订`，修订位 0-9 逐位递增，满 9 进次位：`0.9.6 → 0.9.7 → … → 0.9.9 → 1.0.0`。每次发布只 +1，不跳位。

版本号需同步：

- `android-compose/app/build.gradle.kts` 的 `versionName` / `versionCode`
- `android-compose/app/src/main/java/com/mcserver/node/compose/SettingsScreen.kt` 底部版本文案
- `android-app/AndroidManifest.xml` 的 `versionName` / `versionCode`
- `mc-node/src/main.rs` 的 `pub const VERSION`

## 许可

MIT，见 [LICENSE](LICENSE)。本项目非官方，与 Mojang / Microsoft 无关；APK 不含任何 Mojang 代码或资源。
