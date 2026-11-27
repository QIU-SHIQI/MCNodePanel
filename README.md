---
AIGC:
    Label: "1"
    ContentProducer: 001191440300708461136T1XGW3
    ProduceID: eb6bbc8240c399ad93cfe6bcaed41dac_257354acea4e11f1aa8b525400dc9a98
    ReservedCode1: thsqu7e7N47xanhP5cF1YjAt6XOwi0NE661NisJKTKOrYKGMuU3tZR8eD7DOYgWbkeQGPLELbRrfcH8OfxlnbMUyNyMUwTTCPYQ6u0i5jNUMvoz5yNA7Lhk+YaKQgu/FR+3Jndvys5gZZmosrSmQaYPlOQLC2xExKZ89If88rkvJrbKetxFCkYqyaTc=
    ContentPropagator: 001191440300708461136T1XGW3
    PropagateID: eb6bbc8240c399ad93cfe6bcaed41dac_257354acea4e11f1aa8b525400dc9a98
    ReservedCode2: thsqu7e7N47xanhP5cF1YjAt6XOwi0NE661NisJKTKOrYKGMuU3tZR8eD7DOYgWbkeQGPLELbRrfcH8OfxlnbMUyNyMUwTTCPYQ6u0i5jNUMvoz5yNA7Lhk+YaKQgu/FR+3Jndvys5gZZmosrSmQaYPlOQLC2xExKZ89If88rkvJrbKetxFCkYqyaTc=
---

# MC Node：手机上的 Rust Minecraft 服务器面板（APK 工程）

在 Android 手机上跑一个 **MCSManager / Pterodactyl 式的多实例服务器节点面板**，但被管理的服务端**不是 Java，而是 Rust**：底层是 [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) 0.2.2+26.3-26.60 的官方 aarch64 Android 构建，对应 **Minecraft Java 版 26.3**（协议 777 / 数据版本 5023）。

APK 不含任何 Mojang 代码与资源，需要你自己合法准备 26.3 游戏资源。

## 一、架构

| 组件 | 语言 | 作用 | 在 APK 里的位置 |
|---|---|---|---|
| `mc-node` | Rust（零外部依赖） | 节点面板 + 守护进程：实例 CRUD、启停重启、日志、文件管理、令牌鉴权、HTTP API | `lib/arm64-v8a/libmcnode.so` |
| Pumpkin | Rust（官方预编译） | 每个实例实际的 Minecraft 26.3 服务端 | `lib/arm64-v8a/libpumpkin.so` |
| `android-app` | Java | 壳：从 `nativeLibraryDir` 拉起 `libmcnode.so`、生成 `node.toml`、WebView 显示面板、日志与诊断 | `classes.dex` |

两个 Rust 可执行文件以 `lib*.so` 命名随 APK 安装，配合 `android:extractNativeLibs="true"` 由系统解压到**只读、可执行**的 `nativeLibraryDir`。这是 Android 10+ 下唯一合规的做法，详见第四节。

| MCSManager / Pterodactyl | 本工程 |
|---|---|
| Web 面板 + 守护进程 | `mc-node` 单进程，`http://手机IP:8081/` |
| 多实例、独立目录与端口 | 面板「新建实例」，游戏端口**默认随机**分配（25565-25999 内挑未占用项），同实例的 query / management / bedrock / 面板 / API 端口互不重复 |
| pumpkin.toml 图形化配置 | 面板「设置」，覆盖官方默认配置全部 154 项（顶层 17 键 + 36 个子节），分类折叠表单，保存前做 TOML 语法自校验并生成 `.bak` |
| 启动 / 停止 / 重启 | 面板按钮，直接管理 Pumpkin 子进程 |
| 实例控制台 | 面板「控制台」抽屉：**真实进程 stdout/stderr**（管道读取，800 行环形缓冲）+ stdin 命令下发 + 运行状态，1 秒增量短轮询（0.2.4 新增） |
| 日志弹窗（旧） | 面板「日志」弹窗（2 秒轮询 `logs/node-supervisor.log`），与控制台并存 |
| 明暗主题 | 顶栏「主题」按钮三态循环（跟随系统 / 浅色 / 深色），CSS 变量实现，`localStorage` 持久化（0.2.4 新增） |
| 存储权限引导 | 首次启动弹说明框并直达「所有文件访问权限」设置页，返回即复查；旧系统走读写/媒体运行时权限（0.2.5 新增） |
| 文件管理 | 面板「文件」，目录浏览、读取、编辑，带目录穿越防护 |
| 多用户权限 | **未实现**；0.2.2 起面板完全不鉴权，同网段任何设备打开 `http://手机IP:8081/` 即可操作 |
| Java `-jar server.jar` | **完全没有**，服务端是 Rust ELF |

## 二、0.2.3 新增：配置设置页与端口规则

### 1. pumpkin.toml 全量图形化配置

实例卡片点「设置」即可打开设置抽屉，不再需要手改 `pumpkin.toml`。

- **覆盖范围**：官方默认配置的 **154 项（顶层 17 键 + 36 个子节的 137 键）**全部有对应控件，包含顶层基础项（`seed`、`default_difficulty`、`op_permission_level`、`allow_nether`、`allow_end`、`hardcore`、`tps`、`default_gamemode`、`force_gamemode`、`scrub_ips`、`use_favicon`、`default_level_name`、`allow_chat_reports`、`white_list`、`enforce_whitelist`、`accepts_transfers`、`spawn_protection`）、`logging`、`resource_pack.java/bedrock`、`world`（含 `world.chunk`、`world.entity_islands`）、`networking`（`query`、`management`、`proxy.velocity/bungeecord/vine`、`lan_broadcast`、`java` 及其 `compression`、`authentication.player_profile`、`authentication.textures(.types)`、`packet_limiter`、`bedrock` 及其 `compression`、`authentication`、`nethernet`、`packet_limiter`）、`commands`、`chat` 与 `chat.anti_spam`、`pvp`、`server_links`、`player_data`、`fun`、`recipe`、`plugins`、`advancement`、`telemetry`。
- **控件类型自动匹配**：布尔 → 开关；整数 / 浮点 → 数字输入（带 `min` / `max` / `step`）；枚举（`default_difficulty`、`default_gamemode`、`world.lighting`、`world.chunk.type`、`logging.level` 等）→ 下拉；数组（`allowed_origins`、`fallbacks`、`stun_servers`、`packs` 等）→ 可增删的标签输入；其余 → 文本框。每项都带中文标签与一行说明。
- **保守写回**：只替换已知键的值行，**保留原有注释、键顺序与未知自定义键**（如 `commands.overrides`、`server_links.custom`、`plugins.overrides` 下的自定义内容，以及用户自行添加的键）；文件中缺失的键追加到对应节末尾，缺失的节按 schema 顺序补齐。
- **落盘安全**：保存前先对生成的全文做 TOML 行级语法自校验（节名、等号、值类型、跨行数组括号、重复键），**校验通过才写盘**；写盘前自动把原文件备份为 `pumpkin.toml.bak`；校验失败直接返回错误位置（第 N 行原因），不落盘。
- **后端接口**：`GET /api/instances/{id}/config` 返回 `{id, file, schema}`，其中 `schema` 含 `sections[].{path,label,help,fields[].{key,label,help,type,value,default,present,options,min,max,step}}`、`unknown[]`（未知键原文）、`total`、`file_keys`；`PUT /api/instances/{id}/config` 提交 `{updates:{"节路径.键":值}}`，返回 `{ok, changed, count, backup}`。
- 设置页含「保存」「恢复默认值」「放弃修改」三个操作。

### 2. 游戏端口可自定义、默认随机

- **新建实例默认随机端口**：在 `25565-25999` 区间内随机取一个当前未被占用的端口；同一实例的 `query` / `management` / `bedrock`（含 `nethernet`） / 实例面板 / 实例管理 API 端口在同一批次内做唯一性排除，`pick_unique` 先随机 40 次，失败则顺序扫描区间兜底，保证不会两两撞车。
- **设置页端口字段**：可点「随机」重新摇一个（`POST /api/instances/{id}/port/random`），也可手动输入；输入即时做 350ms 防抖校验（`GET /api/instances/{id}/port/check?port=N`）：范围 1-65535、`0` 拒绝、是否与节点面板自身 `bind` 端口（默认 8081）冲突、是否与其它实例的游戏/面板/API/query/management/bedrock 端口冲突、是否已被系统内其它程序占用。任一不通过则按钮禁用并显示中文原因。
- **写回方式**：`PUT /api/instances/{id}/port` 只替换 `[networking.java] address` 的**端口部分**（`with_port` 用最后一个 `:` 切分），监听地址（如 `0.0.0.0`）保持不变，改动同样先 `validate` 再备份 `pumpkin.toml.bak`，并同步 `node.json` 里的 `game_port`。
- **生效提示**：实例正在运行时，保存后弹窗明确提示「端口修改只写入配置，正在运行的进程仍监听旧端口」，并提供「立即重启」直接执行 restart；未运行时仅提示重启后生效。

## 二·五、0.2.4 新增：实例控制台与明暗主题

### 1. 实例控制台（真实进程管道）

- **真实来源**：`mc-node/src/console.rs`。`manager::start()` 用 `Stdio::piped()` 拉起子进程后，`console::attach()` 取走 `ChildStdin` / `ChildStdout` / `ChildStderr` 三个句柄，起后台线程 **逐字节读取** stdout 与 stderr，实时写入该实例自己的环形缓冲；不读日志文件、不写死内容。
- **缓冲**：每实例一个 `Console`，**800 行**环形缓冲（超过 500 行要求），每行带自增 `seq`、通道标记（out / err / system），自动剥除 ANSI 转义、`\r` 与空行。
- **历史可续**：`GET /api/instances/{id}/console?since=<seq>&limit=<n>` 返回 `{lines:[{seq,channel,text}], last_seq, running, phase}`；首次打开 `since=0` 即拿到最近历史，之后按 `since=last_seq` 增量拉取，前端 1 秒短轮询，无新增时不重绘。
- **命令下发**：`POST /api/instances/{id}/console`，body `{"line":"命令"}`，写入**该实例**子进程的 stdin 并补 `\n`，同时回显一行 `< 命令`；实例未运行时返回 409 与中文原因（`实例未运行，命令无法发送`）。进程句柄挂在 `Instance` 上，**逐实例隔离，不串实例**。
- **状态呈现**：控制台标题栏状态 pill 显示「运行中 / 已停止 / 连接断开」；进程退出（手动停止、崩溃、自然结束）由 `mark_exited()` 写入一行 `进程已退出，exit code = N`（无法取得时为 -1），并在 `status()` 探测到进程消失时同样落痕。
- **清屏**：`POST /api/instances/{id}/console/clear` 只清空内存缓冲，不动磁盘日志。
- **兼容**：原「日志」弹窗（读 `logs/node-supervisor.log`）保留，控制台是新增入口，两者互不影响。

### 2. 明暗主题切换

- **入口**：顶栏按钮 `#theme-toggle`，点击在 **跟随系统 → 浅色 → 深色** 三态间循环，按钮文案同步（`主题：跟随系统 / 浅色 / 深色`），切换后 toast 提示。
- **持久化**：选择写入 `localStorage["mc-node-theme"]`（`system|light|dark`），页面加载时在 `<head>` 内联脚本中**先于渲染**读出并设置 `<html data-theme>` / `data-theme-mode`，避免闪白；跟随系统模式下监听 `prefers-color-scheme` 变化实时跟随。
- **实现方式**：`panel.css` 中 `:root` 定义深色变量集，`:root[data-theme="light"]` 覆盖为浅色变量集，`bg / panel / text / muted / line / ok / danger / warn / console-* / input / pill / overlay / toast` 等全部走 CSS 变量，实例卡片、控制台抽屉、文件管理、设置页、弹窗在同一切换下整体生效。
- **无外部依赖**：不引用 CDN、不加载网络字体，全部为本地内联 CSS/JS，随面板一起 `include_str!` 编入 `libmcnode.so`。

### 3. 版本

- `0.2.4` / `versionCode 7`，四处版本来源保持一致：`mc-node/Cargo.toml`、`android-app/AndroidManifest.xml`、`mc-node/src/main.rs` 的 `VERSION`，以及由 `AndroidManifest.xml` 动态读取的打包脚本产物名。

## 二·六、0.2.5 新增：首次启动申请完整文件存储与读取权限

### 1. 清单声明（`android-app/AndroidManifest.xml`，targetSdk 35）

- `MANAGE_EXTERNAL_STORAGE`：Android 11（API 30）及以上的「所有文件访问」。
- `READ_EXTERNAL_STORAGE`（`android:maxSdkVersion="32"`）/ `WRITE_EXTERNAL_STORAGE`（`android:maxSdkVersion="29"`）：旧版本运行时读写。
- `READ_MEDIA_IMAGES` / `READ_MEDIA_VIDEO` / `READ_MEDIA_AUDIO`：Android 13（API 33）及以上媒体读取。
- `<application android:requestLegacyExternalStorage="true">`：适配 Android 10 的分区存储过渡。

### 2. 首次进入主动引导（`MainActivity.java`）

- **只在第一次主动弹**：`SharedPreferences("mcnode_permissions")` 的 `first_storage_guide_done` 标记，弹过一次即写入；后续启动若仍未授权只做一次 Toast 温和提示，不反复弹窗。
- **普通说明对话框**：标题「需要文件存储权限」，中文说明用途（读写服务器实例目录、世界存档、插件与配置文件；数据落在手机存储，卸载不误删，便于导入导出），按钮「去授权」/「暂不」。
- **跳转路径**：API 30+ 用 `Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION` + `Uri.parse("package:<包名>")` 直达本应用授权页；若系统无此页面（`ActivityNotFoundException`）降级到 `ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION`，再失败则 Toast 指引手动开启「设置 - 应用 - 特殊应用权限 - 所有文件访问权限」。
- **运行时权限**：API ≥ 33 申请三个 `READ_MEDIA_*`；API 30-32 申请 `READ_EXTERNAL_STORAGE`；API ≤ 29 申请读写两项。
- **返回复查**：`onResume()` 用 `waitingAllFilesSettings` 标记识别「从设置页返回」，用 `Environment.isExternalStorageManager()` 复查结果，写诊断日志并 Toast 告知已授予/仍未授予。
- **不崩溃兜底**：所有判定（`isExternalStorageManager`、`checkSelfPermission`、`startActivity`、`Toast`、弹窗构建）均包 `try/catch`，用户拒绝、反复返回、页面缺失都降级为无害提示。

### 3. 版本

- `0.2.5` / `versionCode 8`，三处版本来源保持一致：`mc-node/Cargo.toml`、`android-app/AndroidManifest.xml`、`mc-node/src/main.rs` 的 `VERSION`（打包脚本产物名仍从 `AndroidManifest.xml` 动态读取）。

## 三、云端构建（GitHub Actions，0.2.2 起的主力方式）

维护机的 Windows「智能应用控制（Smart App Control）」在 2026-11 之后连 `rustc` 本身都会拦截
（`os error 4551 / VerifiedAndReputablePolicyState=1`），本机已无法编译 `mc-node`，
因此 0.2.2 起把**编译 + 打包 + 签名**整体搬到 GitHub Actions：

- 工作流文件：`.github/workflows/build.yml`（`ubuntu-latest`，手动 `workflow_dispatch` 或推送 `main` 触发）
- 产物：`mc-node-<versionName>.apk`，artifact 名同为 `mc-node-<versionName>-apk`，版本号从 `android-app/AndroidManifest.xml` 读取（当前 `0.2.3 / versionCode 6`）

工作流步骤：

1. 读取 `android-app/AndroidManifest.xml` 的 `versionName` / `versionCode`；
2. 装 JDK 17、Android SDK（platform 35 / build-tools 35.0.0 / NDK 28.2.13676358）、Rust stable + `aarch64-linux-android` 目标；
3. 下载 Pumpkin 官方 `aarch64-android` 二进制（`0.2.2+26.3-26.60`），校验**大小 125,817,776 字节 + SHA-256 `77a0fc7f…171ab1`**，不符直接失败；
4. 用 `rustc --target aarch64-linux-android -C linker=<NDK>/aarch64-linux-android26-clang` 直出 `libmcnode.so`（零 cargo、零外部依赖；面板资源经 `include_str!` 一起编进 ELF，**因此不需要本机那套等长热补丁**）；
5. Pumpkin 改名为 `libpumpkin.so`，两者放进 `lib/arm64-v8a/`；
6. `aapt2 compile/link` → `javac`（`MainActivity.java` + 生成的 `R.java`）→ `d8` 出 `classes.dex`；
7. 组装 ZIP（`resources.arsc` 强制 `ZIP_STORED`）→ `zipalign -f -p 4` → `apksigner`（v1+v2+v3）；
8. 校验：`apksigner verify --print-certs`、`zipalign -c -v 4`、ZIP 完整性、`lib/arm64-v8a/*.so` 必须是 aarch64 ELF；
9. 上传 artifact。

签名密钥**不进仓库**，全部走 GitHub Secrets（见第五节）。未配置 Secrets 时工作流会退回
debug 签名并在日志里打 `::warning::`，该产物只能测试、不能覆盖安装正式版。

## 四、本机实际构建链（仅在 `rustc` 可用的机器上用）

> 2026-11 之后本机 `rustc` 被策略拦截，这条链在本机**已跑不通**，保留作为可编译环境下的备选。

原 Windows 机器的应用控制策略会拦截 `cargo` 构建脚本与 `rust-lld`，但纯 `rustc` + NDK clang 能直出 Android ELF，JDK / aapt2 / d8 / zipalign / apksigner 可用。因此工程还保留了一条不依赖 cargo 的链：

```bash
cd mc-server-android
python packaging/build_node_apk_local.py
```

脚本依次：

1. 校验 `../work/pumpkin-aarch64-android` 的 SHA-256（必须是完整的 125,817,776 字节）；
2. 复用或编译 `mc-node`（`rustc --target aarch64-linux-android -C linker=<NDK clang>`，零外部依赖所以单命令可编）；
3. 把两个 ELF 放到 `build-local/lib/arm64-v8a/libmcnode.so`、`libpumpkin.so`；
4. `aapt2 compile/link` → `javac` → `d8` 生成 `classes.dex`；
5. 组装 ZIP（`resources.arsc` 必须 `ZIP_STORED`）→ `zipalign -f 4` → `apksigner` v1/v2/v3 签名。

产物：`output/mc-node-0.2.1.apk`（约 34.7 MB，arm64-v8a）。

**面板资源热补丁**：`mc-node` 用 `include_str!` 把 `index.html` / `panel.css` / `app.js` 编进 ELF 的 `.rodata`，而本机 `rustc` 被策略拦截无法重编译。构建脚本会在打包前，从 `../work/mc-node-android.base`（未打补丁的原始 ELF）复制一份，以 `packaging/panel-base/` 里的原始资源为定位键，把 `mc-node/panel/` 下的修正版**等长覆盖**进去（`&str` 长度是编译期常量，不能变长，多余空间补空格；JS 先做去缩进/空行/注释的轻量压缩）。因此改面板只须编辑 `mc-node/panel/`，不必编译 Rust。约束：压缩后 JS ≤ 8649 字节、HTML ≤ 3327 字节，脚本会强制检查长度与槽位唯一性；改完 JS 建议自行 `node --check` 验证语法。

工具链位置：`../.toolchain/android-sdk`（platform 35、build-tools 35.0.0、NDK 28.2.13676358）、`../.toolchain/jdk25`。签名密钥 `../output/universal.jks`（CN=Starling Universal）。

PC 上单独跑节点（不打包 APK）：

```bash
cargo run -p mc-node -- serve --dir ./node
# 浏览器打开 http://127.0.0.1:8081/
```

## 五、安装与使用

1. 安装 `output/mc-node-0.2.3.apk`（允许未知来源；0.2.2 产物由 GitHub Actions 构建，见第三、八节）。`versionCode` 已升到 6（0.2.3），同签名可覆盖安装旧版。
2. 启动 App：壳会生成 `node.toml`（**0.2.2 起不含任何令牌**，只写 `server_bin` 绝对路径等），拉起节点、等待 8081 端口就绪，然后 WebView 打开 `http://127.0.0.1:8081/?lan_ip=...`。**打开即用，页面没有令牌输入框。**
3. **从电脑/其它设备访问**（例如手机是 `192.168.10.5`）：
   - 浏览器直接打开 `http://192.168.10.5:8081/` 即可，无需令牌、无需登录；
   - 面板右上角「复制访问链接」复制的就是这个纯 URL（不再拼接 `?token=`）。
   - 节点绑定 `0.0.0.0:8081`，手机与电脑需在同一 Wi-Fi。若连不上，点 App 标题栏看诊断日志里的 `LAN 自检: ...` 一行：显示「可连接」说明是电脑侧网络/路由器 AP 隔离问题，显示「不可连接」说明节点没起来。
4. 点标题栏文字可在「面板 / 诊断日志」之间切换；日志同时写到 `files/mcnode/node.log`，并给出一条可直接粘到电脑浏览器的局域网 URL（免令牌）。启动失败时会直接显示 mc-node 的完整 stdout/stderr。
5. 点「新建实例」→「启动」。同一 Wi-Fi 下用 Java 版 26.3 客户端连 `手机IP:25565`；卡片上的「游戏地址」按钮可一键复制该地址。

`node.toml` 是扁平 TOML（**不要加 `[section]`**），0.2.2 起关键字段：`bind`、`data_dir`、`server_bin`、`engine_bin`、`resources_dir`、`autostart`。壳每次启动都会刷新 `server_bin`。
旧版本遗留的 `token = "..."` 会被**安全忽略**（`config.rs::from_table` 不读取该键），不会导致启动失败，可留可删。

### 面板免鉴权说明（0.2.2 起，可恢复）

- **现状**：`mc-node` 不再生成/写入/校验令牌，所有 API 与静态资源一律放行；前端没有令牌输入框，也不会从 URL 或 `localStorage` 读令牌；Java 壳不再生成随机令牌，标题栏不展示令牌（Wi-Fi IP 探测与自检保留）。
- **风险**：任何能访问到 8081 端口的设备都能操作实例（建/删/启停/改文件）。仅在可信局域网使用，**不要直接暴露公网**。
- **如需重新启用鉴权，修改此处配置**：
  1. `mc-node/src/config.rs`：在 `NodeConfig` 加回 `pub token: String` 字段，`from_table` 读 `token`、`to_toml` 写出 `token = "{}"`；
  2. `mc-node/src/http.rs`：按文件头部注释的说明，在请求分派入口加回 `authorised()` 校验（支持 `Authorization: Bearer <token>` 与 `?token=`），未通过返回 401；
  3. `mc-node/src/api.rs`：把注释标记处替换为令牌校验（文件内已标注「如需恢复鉴权，在此处插入 token 校验」）；
  4. `mc-node/panel/app.js`：恢复启动时读取 `?token=` / `localStorage` 并附加到请求头，`401` 时提示重新输入令牌；`mc-node/panel/index.html` 恢复顶部令牌输入框；
  5. `android-app/src/com/mcserver/node/MainActivity.java`：恢复生成随机令牌写入 `node.toml` 并在标题栏展示/拼进 WebView URL。

> **没有「实例面板」**：旧版卡片上的「实例面板 ↗」指向 8082+ 端口，那是 Horizon supervisor 遗留的链接，而 Pumpkin 不提供任何独立 Web 面板，所以必定打不开。该死链已移除，实例统一在节点面板管理（启停 / 日志 / 文件）。

## 六、为什么之前"安装包损害"和"启动失败"

两次问题都已修复，根因记录在此，避免以后重犯：

| 现象 | 根因 | 修复 |
|---|---|---|
| 安装包损害（解析包失败） | `resources.arsc` 被 DEFLATE 压缩。targetSdk 35 / Android 11+ 要求它**未压缩且 4 字节对齐** | 组装时该条目用 `ZIP_STORED`，再 `zipalign -f 4` |
| 安装包损害 | Pumpkin 只下载到 45 MB 的截断文件（完整 125,817,776 字节） | 16 段 HTTP Range 并行下载 + 构建脚本强制 SHA-256 校验 |
| **启动失败** | 旧壳把 ELF 复制到 `/data/data/.../files/` 后 `setExecutable(true)` 再 exec。Android 10 (API 29) 起对 `targetSdk>=29` 强制 **W^X**：应用可写目录里的文件一律不可执行，`ProcessBuilder.start()` 抛 `error=13 Permission denied` | 改为 `lib/arm64-v8a/lib*.so` + `android:extractNativeLibs="true"`，直接 exec `getApplicationInfo().nativeLibraryDir` 下的只读文件；不再复制、不再 `setExecutable` |
| 启动失败（连带） | 用了 Android 上不存在的 `pkill`；`server_bin` 回退路径硬编码了 Starling 的包名；进程输出无人消费、端口无健康检查 | 改用 `/proc` 扫描按 cmdline 精确清理同应用残留进程；`server_bin` / `PUMPKIN_BIN` / `MC_NODE_NATIVE_LIB_DIR` 三重指向 `nativeLibraryDir`；持续消费 stdout/stderr 并落盘；启动后轮询 8081 端口，失败显示完整日志 |
| **实例面板无法访问** | 卡片上的「实例面板 ↗」指向 `panel_port`（8082+），是 Horizon supervisor 的遗留链接；Pumpkin 不提供独立 Web 面板，这些端口无人监听。另外从电脑打开主面板时没有令牌，API 全部 401 | 移除死链，改为「游戏地址」一键复制；文件管理默认文件 `server.toml` → `pumpkin.toml`；新增「复制访问链接」生成带令牌的局域网 URL；Java 壳自动探测 Wi-Fi IP 并做 LAN 连通性自检，令牌经 URL 传入面板 |

另外给子进程设了 `LD_LIBRARY_PATH=<nativeLibraryDir>`（`exec` 出来的 ELF 不会像 `System.loadLibrary()` 那样自动解析依赖库）和 `TMPDIR`（Android 没有 `/tmp`）。

## 七、已知限制

- **0.2.2 / 0.2.3 均未在本机编译**：维护机的 Smart App Control 拦截 `rustc`（`os error 4551`），因此 `mc-node` 的 0.2.2 改动（免令牌、文件管理、CORS/局域网探测）与 0.2.3 改动（pumpkin.toml 图形化配置、端口随机与校验）**必须由 GitHub Actions 编出 APK 后才会进产物**。本仓库 `output/` 里现存的 `mc-node-0.2.0.apk` / `mc-node-0.2.1.apk` 仍是旧逻辑（带令牌、面板资源靠等长热补丁），0.2.3 未删除也未覆盖这些既有产物。
- **0.2.4 已在本机编译**：`VerifiedAndReputablePolicyState=0` 关闭 Smart App Control 后 `rustc` 恢复正常，0.2.4（实例控制台 + 明暗主题）改用 `packaging/build_node_apk_local.py` 配合 `MC_NODE_FORCE_REBUILD=1` 强制全量重编，产出 `output/mc-node-0.2.4.apk`（34,853,412 字节），新面板与新逻辑已通过 ELF 字符串实证编入 `libmcnode.so`；云端 Actions 路径依旧保留可用。
- 云端构建不再走「缓存 ELF + 二进制热补丁」：工作流每次都重新 `rustc` 编译，`mc-node/panel/*` 经 `include_str!` 一起编进 `.rodata`，所以**不再受 8649/3327 字节槽位限制**；该限制仅在第三节那套本机脚本里仍存在。
- **尚未在真机验证**。APK 的结构、清单、对齐、签名、ELF 架构与哈希均已静态校验通过，但 App 内执行 ELF、Pumpkin 实际起服仍需实机确认。若失败，点标题栏看诊断日志，或取 `files/mcnode/node.log`。
- **实例控制台已于 0.2.4 提供**：走本机管道（stdout/stderr/stdin），不依赖 Pumpkin 的控制 API，因此 `/api/v1/command` 仍未就绪不影响控制台；面板「在线玩家」按钮保持移除状态（它走的是 Horizon 控制 API）。
- 面板资源槽位限制（JS 8649 字节 / HTML 3327 字节）**只影响第三节的本机热补丁脚本**；云端构建直接重编 ELF，不受此限。
- **Pumpkin 需要 26.3 游戏资源**。缺失时实例点「启动」会立刻退出，具体原因看实例的 `logs/node-supervisor.log`。资源需自行合法准备，APK 不含。
- 只出 **arm64-v8a**；32 位设备装不上。
- App 切到后台后，系统可能回收进程；目前用常驻通知保活，不是完整的前台 Service。
- **没有任何鉴权**（0.2.2 起）：同网段任何人都能打开面板并操作实例，没有多用户/权限体系。需要限制时请靠路由器/防火墙或按第五节「面板免鉴权说明」自行恢复。
- 面板绑定 `0.0.0.0`，仅适合可信局域网；公网请走内网穿透，不要直接裸露端口。

## 八、推送到 GitHub 与 Secrets 配置

前提：本机需先装 Git（当前机器 `git` 不在 PATH：`winget install --id Git.Git -e`），并在 GitHub 上新建一个**空仓库**（不要勾选自动生成 README/.gitignore）。`.gitignore` 已排除 `target/`、`build-local/`、`packaging/frpc_linux_arm64_noupx`、`output/*.apk` 与所有 `*.jks`，仓库体积约几 MB。

### 1. 推送代码

```powershell
cd C:\Users\QIUSHIQI\Desktop\APK\mc-server-android
git init
git branch -M main
git add -A
git commit -m "0.2.3: pumpkin.toml 全量图形化配置面板 + 游戏端口随机/可自定义 + 版本号 0.2.3"
git remote add origin https://github.com/<你的账号>/<仓库名>.git
git push -u origin main
```

已存在远程时改用：`git remote set-url origin https://github.com/<账号>/<仓库名>.git`。

### 2. 配置签名 Secrets（4 个，名称必须完全一致）

| Secret 名称 | 内容 | 生成方式 |
|---|---|---|
| `KEYSTORE_BASE64` | 整个 `.jks` 文件的 Base64 单行文本 | `[Convert]::ToBase64String([IO.File]::ReadAllBytes("release.jks"))` |
| `KEYSTORE_PASSWORD` | keystore 口令（storepass） | 建库时设定 |
| `KEY_ALIAS` | 密钥别名 | 建库时设定（如 `mcnode`） |
| `KEY_PASSWORD` | 该别名对应的 keypass | 建库时设定 |

没有现成 keystore 时先创建（有效期 10000 天，请妥善备份，丢失后无法覆盖安装）：

```powershell
keytool -genkeypair -v -keystore release.jks -alias mcnode `
  -keyalg RSA -keysize 2048 -validity 10000 `
  -storepass <storepass> -keypass <keypass> `
  -dname "CN=MC Node, OU=Dev, O=Personal, L=Local, S=Local, C=CN"
# 把 Base64 写进剪贴板，直接粘到 GitHub 的 Secret 输入框
[Convert]::ToBase64String([IO.File]::ReadAllBytes("release.jks")) | Set-Clipboard
```

写入 Secrets 两种方式，任选其一：

- **网页**：仓库 → Settings → Secrets and variables → Actions → New repository secret，逐个粘贴上面 4 个名称；
- **gh CLI**（需已 `gh auth login`）：

```powershell
gh secret set KEYSTORE_BASE64 --body "$([Convert]::ToBase64String([IO.File]::ReadAllBytes('release.jks')))"
gh secret set KEYSTORE_PASSWORD --body "<storepass>"
gh secret set KEY_ALIAS --body "mcnode"
gh secret set KEY_PASSWORD --body "<keypass>"
```

> 未配置这 4 个 Secrets 时，工作流仍会构建成功，但**退回 debug 签名**并在日志与 Step Summary 里打 `::warning::`：该 APK 只能测试，无法覆盖安装正式签名的版本。

### 3. 触发构建并取产物

```powershell
gh workflow run build.yml          # 或网页 Actions → Build MC Node APK → Run workflow
gh run watch                       # 看进度
gh run download --name mc-node-0.2.3-apk --dir .\output
```

推送 `main`/`master` 也会自动触发。产物文件名 `mc-node-0.2.3.apk`，下载后即可安装到手机，覆盖旧版要求**同签名**。

## 九、许可证

`mc-node`、`android-app`、构建脚本为 MIT；Pumpkin 按其仓库许可证。本项目非官方，与 Mojang / Microsoft 无关。
*（内容由AI生成，仅供参考）*
