# MC Node

在 Android 手机上运行的 Minecraft 服务端节点面板：一个 APK 同时提供 **Jetpack Compose 手机原生界面** 和 **浏览器面板**，支持 Fabric / Paper / Purpur / Vanilla 等 Java 服务端在线搭建，以及 Horizon / Pumpkin Rust 引擎、多实例管理、模组下载与樱花内网穿透。

当前版本：**1.1.3**（versionCode 41）。当前仅本地构建，不上传 GitHub。

## 下载

最新安装包见 [GitHub Releases](https://github.com/QIU-SHIQI/MCNodePanel/releases/latest)。

| 项目 | 值 |
|---|---|
| 文件 | `../output/mc-node-1.2.0.apk`（本地构建，不上传 GitHub） |
| 版本 | 1.2.0（versionCode 48） |
| 包名 | `com.mcserver.node.compose` |
| 最低系统 | Android 8.0（API 26），arm64-v8a |

1.0.6 安装包：[GitHub Release v1.0.6](https://github.com/QIU-SHIQI/MCNodePanel/releases/tag/v1.0.6)。

> 发布包只发布 Compose 原生版。旧 WebView 壳改名为「MC Node 旧壳」，仅作兼容参考，不再作为正式安装包。

## 仓库结构

```
.
├─ android-compose/       发布版主体：Jetpack Compose 原生 UI + NetBridge
│  └─ app/src/main/
│     ├─ java/com/mcserver/node/compose/   首页/服务器/隧道/模组/设置等页面
│     ├─ java/com/mcserver/node/NetBridge.java
│     ├─ res/                        图标与主题资源
│     ├─ assets/                     构建脚本生成（JRE / Fabric Installer / Horizon 资源）
│     └─ jniLibs/arm64-v8a/          构建脚本生成（libmcnode.so / frpc / Horizon 等）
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
- 樱花内网穿透：TCP / UDP 隧道，普通 / 青铜 / 白银节点分档，支持局域网地址、多隧道公网地址与一键复制域名地址。
- 主题：浅色 / 深色 / 跟随系统，主色、面板与卡片背景及透明度可调。
- 手机原生：下拉刷新、前台保活、电池优化豁免、Wi-Fi/移动网络切换自动更新局域网地址、动态权限与共享存储适配。
- API Key（1.0.3）：可选启用，只约束外部 AI / 脚本调用（需带 `X-API-Key` / `Bearer` / `?api_key=`）；浏览器面板与手机 App 访问永远免密钥。详见 [docs/API.md](docs/API.md)。
- QQ 官方机器人（1.0.4，1.1.1 增强）：App 内置机器人引擎，主动连官方网关（无需公网地址/协议端），群内 @ 与私聊接大模型回复，合规不封号；1.0.6 起支持官方真扫码绑定，1.0.7 起浏览器面板可直接操作，1.0.10 起凭证与大模型分开配置、扫码回填后自动重连，1.1.0 修复回调递归闪退，1.1.1 起可通过 QQ 指令访问与管理面板及玩家（管理员权限）。详见 [docs/QQBOT_OFFICIAL.md](docs/QQBOT_OFFICIAL.md)。

## 从 GitHub 下载后修改 / 构建

```bash
git clone https://github.com/QIU-SHIQI/MCNodePanel.git
cd MCNodePanel
```

仓库只保存源码，不保存 JRE、Fabric Installer、Horizon 资源包、frpc 与已编译 `.so` / APK（体积与许可原因）。这些二进制资源由 `packaging/build_node_apk_local.py` 在本机准备：

1. 本机工具链：Android SDK Platform 35 / Build-Tools 35.0.0、JDK 17、Gradle 8.7、Rust + `aarch64-linux-android` target、NDK clang。本机脚本默认从项目同级目录的 `.toolchain/` 读取这些工具，克隆后按需修改 `packaging/build_node_apk_local.py` 顶部的 `WORKSPACE` / `SDK` / `JDK` 路径，或用环境变量指向自己的 SDK/NDK。
2. 准备资源：从 [Releases](https://github.com/QIU-SHIQI/MCNodePanel/releases) 下载对应版本的资源包，或按 `packaging/build_jre_zip_multi.py`、`packaging/build_node_apk_local.py` 生成 JRE / Fabric Installer / Horizon / frpc。`fabric-installer.jar` 缺失时脚本会从 Fabric 官方 Maven 下载并校验 SHA-256。
3. 构建节点与面板（面板由 `include_str!` 编进 ELF，**改了 panel 必须重新编译**）：

   ```bash
   cd mc-server-android
   python packaging/build_node_apk_local.py
   cp build-local/lib/arm64-v8a/libmcnode.so ../android-compose/app/src/main/jniLibs/arm64-v8a/
   ```

4. 构建 Compose 发布包：

   ```bash
   cd ../android-compose
   ../gradle-8.7/bin/gradle assembleDebug --offline
   # 产物：app/build/outputs/apk/debug/app-debug.apk
   ```

**签名必须保持一致**：`android-compose/app/build.gradle.kts` 使用用户目录下的 `~/.android/debug.keystore`（证书 SHA-256 `609d7d45…920c`），与已发布版本一致，这样 `assembleDebug` 产物可直接覆盖安装。**不要改成仓库里曾经出现过的 `universal.jks`（`9b2fd7c5…`）**，那套证书会导致「签名冲突 / 应用未安装」。

完整步骤见 [docs/BUILD.md](docs/BUILD.md)，架构说明见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

## 版本规则

三段式 `主.次.修订`，修订位 0-9 逐位递增，满 9 进次位：`0.9.6 → 0.9.7 → … → 1.0.0 → … → 1.0.10 → 1.1.0 → 1.1.1 → 1.1.2 → 1.1.3 → 1.1.4 → 1.1.5 → 1.1.6 → 1.1.7 → 1.1.8 → 1.1.9 → 1.2.0`（1.1.0 按用户要求进入次版本）。每次改动只 +1，不跳位。

版本号需同步：

- `android-compose/app/build.gradle.kts` 的 `versionName` / `versionCode`
- `android-compose/app/src/main/java/com/mcserver/node/compose/SettingsScreen.kt` 底部版本文案
- `android-app/AndroidManifest.xml` 的 `versionName` / `versionCode`
- `mc-node/src/main.rs` 的 `pub const VERSION`

## 许可

MIT，见 [LICENSE](LICENSE)。本项目非官方，与 Mojang / Microsoft 无关；APK 不含任何 Mojang 代码或资源。
