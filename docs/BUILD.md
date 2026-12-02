# 构建说明

## 前置条件

- Windows / Linux / macOS，64 位
- JDK 17（Compose Gradle 构建）与 JDK 25（本地打包脚本生成 cacerts）
- Android SDK build-tools 35.0.0、platform android-35、NDK 28.2.13676358
- Rust 1.90+，带 `aarch64-linux-android` target
- Gradle 8.7（工程内可自带 `.toolchain/gradle/gradle-8.7`）
- 本机准备好以下二进制资源（仓库不含）：
  - `work/jre17.zip`、`work/jre21.zip`、`work/jre25.zip`
  - `work/horizon-resources.zip`、`work/horizon-world.zip`
  - `work/frpc_linux_arm64_noupx`（脚本会按官方 SHA-256 校验，缺失时自动下载）
  - `work/mc-node-android.base`（可选，首次全量编译后可缓存复用）

> `packaging/build_node_apk_local.py` 在缺少 `packaging/assets/fabric-installer.jar` 时，会从 Fabric 官方 Maven 下载 `fabric-installer-1.1.2.jar` 并校验 SHA-256，因此不需要把 jar 提交到仓库。

## 1. 构建节点 ELF 与旧壳

```bash
cd mc-server-android
python packaging/build_node_apk_local.py
```

产物：

- `build-local/lib/arm64-v8a/libmcnode.so` —— 节点 ELF，需同步到 Compose 工程
- `output/mc-node-shell-<版本>.apk` —— 旧 WebView 壳，仅作兼容参考

## 2. 同步节点 ELF 到 Compose 工程

```bash
cp mc-server-android/build-local/lib/arm64-v8a/libmcnode.so \
   android-compose/app/src/main/jniLibs/arm64-v8a/
```

> 每次修改 `mc-node/src/*.rs` 或 `mc-node/panel/*` 后都必须重跑第 1、2 步。面板资源通过 `include_str!` 编译进 ELF，只改 `panel/` 而不重新生成 `libmcnode.so` 会导致 APK 里仍是旧面板。

## 3. 构建发布包（Compose 原生版）

```bash
cd android-compose
../.toolchain/gradle/gradle-8.7/bin/gradle assembleDebug --offline
# 产物：app/build/outputs/apk/debug/app-debug.apk
```

把产物复制为 `output/mc-node-<版本>.apk`。发布包包名是 `com.mcserver.node.compose`。

## 版本号同步

每次发版需同步以下位置：

- `android-compose/app/build.gradle.kts`：`versionCode` / `versionName`
- `android-compose/app/src/main/java/com/mcserver/node/compose/SettingsScreen.kt`：底部版本文案
- `android-app/AndroidManifest.xml`：`versionCode` / `versionName`
- `mc-node/src/main.rs`：`pub const VERSION`

## 校验产物

```bash
sha256sum output/mc-node-0.9.6.apk
```
