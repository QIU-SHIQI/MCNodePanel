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

> 本工程仅包含自行编写的节点面板、Android 壳与打包脚本；不附带 Mojang 的 `server.jar`、游戏资源或任何商业素材。Java 服务端由 App 内的 Fabric 安装器在设备本地按需生成，前提是你已合法持有对应版本的游戏。

## 下载安装

最新安装包见 [Releases](../../releases/latest)：

| 项目 | 值 |
|---|---|
| 文件 | `mc-node-0.8.7.apk` |
| 版本 | 0.8.7（versionCode 58） |
| 大小 | 512,416,679 字节（约 489 MiB，含内置 frpc） |
| SHA-256 | `a7ed4a0733a8517c49b5e23202f58d908c8655491118e47e20f38a40faafd380` |
| 最低系统 | Android 8.0（API 26），arm64-v8a |

安装前请核对哈希：`sha256sum mc-node-0.8.7.apk`。这是自签名构建，与历史版本同签名，可直接覆盖升级。

### 版本命名规则

`主.次.修订` 三段，**修订位只到 9**：0.0.1 → … → 0.0.9 之后进 **0.1.0**，0.1.9 之后进 0.2.0，依此类推；
修复走修订位，功能变化走次位，不出现 `0.0.10` 这种写法（字符串排序会乱，`0.0.10 < 0.0.9`）。
按此规则，上一版的 `0.5.10` 已更正为 **0.6.0**（内容与 versionCode 不变，只改名字）。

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

## 二·七、0.3.0 新增：Horizon 白名单修复与 Mods 管理

### 1. 白名单为什么"加了还是不生效"

旧面板把 `white_list` / `enforce_whitelist` 写进 `pumpkin.toml`，但 Rust 引擎（Horizon 26.3）只读实例目录下 `server.properties` 的
`white-list` / `enforce-whitelist`，且 Horizon 的属性默认值是 `white-list=true` 而 `whitelist.json` 为空 —— 于是无论面板勾了什么，
客户端一律被拒：`You are not white-listed on this server!`。

0.3.0 的对齐方式：

- `mc-node/src/fabric.rs`、`mc-node/src/manager.rs` 生成 `server.properties` 时显式写入 `white-list=false`、`enforce-whitelist=false`，新实例默认不锁门；
- 面板的白名单开关不再写 `pumpkin.toml`，改为**直接改写 `server.properties`**（`crate::whitelist::set_property`）；
- 名单读写 `whitelist.json`（与 Vanilla/Horizon 同格式，按 UUID 匹配）。

### 2. 白名单管理（实例卡片「白名单」）

后端：`mc-node/src/whitelist.rs`，路由挂在 `/api/instances/{id}/whitelist`。

| 方法 | 路径 | 请求体 | 说明 |
| --- | --- | --- | --- |
| GET | `/api/instances/{id}/whitelist` | — | 返回 `{enabled, enforce, online_mode, count, entries:[{uuid,name}]}` |
| POST | `/api/instances/{id}/whitelist` | `{"name":"QIUSHIQI","uuid":"可选"}` | 缺省按离线模式 MD5 生成 UUID，写 `whitelist.json` |
| PUT | `/api/instances/{id}/whitelist` | `{"enabled":true,"enforce":false}` | 改写 `server.properties`，返回 `changed` / `restart_required` |
| DELETE | `/api/instances/{id}/whitelist` | `{"target":"名字或UUID"}` | 移除条目 |

面板：`mc-node/panel` 新增白名单抽屉（开关、`enforce` 开关、玩家列表、添加/移除）。改完属性需**重启实例**才被服务端读取。

### 3. Mods 管理（实例卡片「Mods」，仅 Horizon 引擎）

Horizon 自带沙箱 mod 加载器：服务端 mod 是 `wasm32-unknown-unknown` 编译出的 `.hmod` 组件，放在实例的 `horizon-mods/`，
开关表是 `horizon-mods.txt` 里的 `mod.<id>:true|false`。后端 `mc-node/src/mods.rs`，路由 `/api/instances/{id}/mods`。

| 方法 | 路径 | 请求体 | 说明 |
| --- | --- | --- | --- |
| GET | `/api/instances/{id}/mods` | — | `{dir, index, mods:[{file,id,size,enabled}]}` |
| POST | `/api/instances/{id}/mods` | `{"name":"a.hmod","data":"<base64>","enabled":true}` | 落盘并写开关，返回 201 |
| PUT | `/api/instances/{id}/mods` | `{"file":"a.hmod","enabled":false}` | 只改开关表 |
| DELETE | `/api/instances/{id}/mods` | `{"file":"a.hmod"}` | 删文件并清开关项 |

非 `engine == "horizon"` 的实例（Fabric / Pumpkin）统一返回 400「只有 Horizon 引擎加载 .hmod 服务端 mod」，
避免把 Java 版 mod 混进 Rust 引擎目录。

### 4. 其余改动

- `MainActivity.java`：WebView 打开 `setSupportMultipleWindows(true)` 并实现 `WebChromeClient.onCreateWindow`，
  面板里 `target=_blank` / `window.open` 不再退化成白屏（改为当前 WebView 内跳转）。
- `Cargo.toml`：workspace `members` 只剩 `mc-node`，`server-android` 死 crate 退出构建（源码目录保留备查）。
- 版本：`0.3.0` / `versionCode 14`，`mc-node/Cargo.toml`、`mc-node/src/main.rs` 的 `VERSION`、`android-app/AndroidManifest.xml` 三处一致。

## 三、云端构建（GitHub Actions，0.2.2 起的主力方式）

维护机的 Windows「智能应用控制（Smart App Control）」在 2026-11 之后连 `rustc` 本身都会拦截
（`os error 4551 / VerifiedAndReputablePolicyState=1`），本机已无法编译 `mc-node`，
因此 0.2.2 起把**编译 + 打包 + 签名**整体搬到 GitHub Actions：

- 工作流文件：`.github/workflows/build.yml`（`ubuntu-latest`，手动 `workflow_dispatch` 或推送 `main` 触发）
- 产物：`mc-node-<versionName>.apk`，artifact 名同为 `mc-node-<versionName>-apk`，版本号从 `android-app/AndroidManifest.xml` 读取（当前 `0.3.0 / versionCode 14`）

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

> 0.3.0 起本机已验证 `cargo build --target aarch64-linux-android`（NDK clang 作 linker）可正常出 `libmcnode.so`，
> 打包脚本的「复用 ELF 基线」只用于纯面板微调；**只要动了 Rust 代码，必须先全量重编并刷新 `../work/mc-node-android.base`**，
> 否则打进包里的仍是旧逻辑。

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

产物：`output/mc-node-0.3.0.apk`（约 468.7 MB，arm64-v8a；体积主要是随包 JRE 17/21/25 与 Horizon 26.3 资源）。

**面板资源热补丁**：`mc-node` 用 `include_str!` 把 `index.html` / `panel.css` / `app.js` 编进 ELF 的 `.rodata`，而本机 `rustc` 被策略拦截无法重编译。构建脚本会在打包前，从 `../work/mc-node-android.base`（未打补丁的原始 ELF）复制一份，以 `packaging/panel-base/` 里的原始资源为定位键，把 `mc-node/panel/` 下的修正版**等长覆盖**进去（`&str` 长度是编译期常量，不能变长，多余空间补空格；JS 先做去缩进/空行/注释的轻量压缩）。因此改面板只须编辑 `mc-node/panel/`，不必编译 Rust。约束：热补丁是**等长覆盖**，超出 ELF 槽位会直接中止，因此面板大改（0.3.0 的 app.js 已达约 65 KB）必须走全量重编：
先 `cargo build -p mc-node --release --target aarch64-linux-android`，把 `target/aarch64-linux-android/release/mc-node` 复制成
`../work/mc-node-android.base` 与 `../work/mc-node-android`，再把 `mc-node/panel/*` 同步到 `packaging/panel-base/`，最后跑打包脚本。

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

## 六·五、0.3.2：Fabric 实例「启动失败」的完整诊断与离线方案

### 1. 日志里的三层失败

真机反馈的控制台日志（Fabric 26.3 / Loader 0.20.1 / Java 25，三次 `pid` 都是 17644）其实是**两个独立问题叠加**：

| 次序 | 现象 | 根因 |
|---|---|---|
| 第 1 次 | `JVM 已创建：java.version=25.0.5.1` → `正在下载服务端……` → `Failed to setup fabric server` → `SSLHandshakeException: Remote host terminated the handshake` → `EOFException: SSL peer shut down incorrectly` | **不是 JRE 问题**。Fabric 官方 `server/jar` 是**在线安装器**（主类 `net.fabricmc.installer.ServerLauncher`），首次运行需访问 `launchermeta.mojang.com` / `piston-data.mojang.com` / `maven.fabricmc.net` 下载原版 server.jar 与依赖。手机网络下 TLS 握手被远端重置，安装器抛异常退出。 |
| 第 2 次 | `JNI_CreateJavaVM 返回错误码 -1` | **JNI 硬限制**：一个进程只能创建一个 JVM，且 `DestroyJavaVM` 之后不可重建（-1 = `JNI_ERR`）。 |
| 第 3 次 | `JNI_CreateJavaVM 返回错误码 -5` | -5 = `JNI_EEXIST`，VM 仍被判定存在。 |

Fabric 是**进程内 JVM**（与面板同进程，`pid` 恒为节点 PID）。第一次只要成功创建了 VM，无论 Java 层正常退出还是抛异常，这个进程的 JVM 名额就永久作废。**反复点「启动」必然失败**，唯一办法是完全退出 App 再重开；而重开只解决 JVM 名额，不解决联网下载。

旧版把 `-1/-5` 统一提示成「请确认 JRE 完整、libz.so.1 已随包」是彻底误导——日志里 `PRELOAD ... -> ok` 与 `JVM 已创建` 已证明 JRE 完全正常。

### 2. 0.3.2 的修复

- `jvm.rs` 增加 `JVM_SLOT_CLAIMED` 一次性闸门：真正调用 `JNI_CreateJavaVM` 前抢占，重复启动直接拒绝，控制台明确写「请从最近任务完全划掉 App 后重开」，不再让用户撞错误码。
- JNI 错误码按 `-1/-2/-3/-4/-5/-6` 逐条翻译成中文原因，并注明「只有首次创建失败才需检查 libjvm.so / libz.so.1」。
- `fabric.rs` 新增 `resolve_launch()`：**优先识别离线完整服务端**（`fabric-server-launch.jar` + `libraries/`），改用 `FabricServerLauncher` 主类，完全跳过在线安装；installer 模式会把联网依赖、常见 TLS 失败与离线方案逐条写进控制台。
- 启动前做一次纯 TCP 预检（`launchermeta.mojang.com:443`，3 秒超时）。只能粗判 DNS/网络是否完全不通，**TLS 握手被干扰仍会失败**，故只提示不阻断。
- 所有启动前置失败（`fabric_fail()`）都写进实例控制台，而不是只在面板 toast 里一闪而过。
- 顺带修掉审查报告里的 P0：`start_fabric` 不再把节点自身 PID 写进 `node.pid`，`kill_stale()` 遇到自身 PID 直接跳过，`delete()` 的「运行中」判断纳入 `java` 句柄——避免删除 Fabric 实例时把面板进程自己 kill 掉。
- `fabric_api.rs` 增加 `launch_mode`（offline / installer / missing）、`offline_ready`、`jvm_slot_consumed` 三个诊断字段。

### 3. 让 Fabric 真正跑起来：离线完整服务端

手机直接跑在线安装器在国内网络下不可靠。**推荐在 PC 上预先装好，再上传到手机**：

1. PC 上用 Fabric installer 生成服务端：`java -jar fabric-installer.jar server -mcversion <游戏版本> -loader <loader 版本> -downloadMinecraft`（或用图形界面选 Server），得到目录里应有：
   - `fabric-server-launch.jar`
   - `libraries/`（全部依赖）
   - `versions/`（原版 server jar，路径以 `fabric-server-launcher.properties` 为准）
2. 在面板实例卡片点「文件」，把上述内容按原相对路径上传到该实例目录。
3. 启动实例：控制台会显示「检测到离线完整服务端…使用 FabricServerLauncher 直接启动，跳过在线安装」。
4. 若只上传了 `fabric-server-launch.jar` 而缺 `libraries/`，启动会被拦截并明确提示缺什么。

> 注意：进程内 JVM 的 `-Djava.class.path` 只指向 `fabric-server-launch.jar`，其余依赖由 `FabricServerLauncher` 读 jar 内 `fabric-server-launcher.properties` 自行加载，因此 `libraries/` 的相对路径不能改。**离线方案尚未真机验证**。

### 4. 一键判断当前该做什么

| 控制台首行 | 结论 |
|---|---|
| `网络预检：无法连接…` | 网络不通，直接用离线完整服务端 |
| `网络预检：…TCP 可达` 但随后 `Failed to setup fabric server` / SSL 握手错误 | 网络层通、TLS 被干扰，仍须换离线完整服务端 |
| `本进程已创建过 Java 虚拟机` | 完全退出 App 重开；重开后若仍报 SSL 错误，还是要换离线包 |
| `检测到离线完整服务端` | 已是离线模式，若仍失败再看具体 Java 异常 |

版本 `0.3.2` / `versionCode 16`，与 0.3.1 同签名，可直接覆盖安装。**0.3.3 起下面这套「联网预检 / installer 模式」已被彻底移除，见六·六节。**

## 六·六、0.3.3：手机只做运行环境，服务端文件由玩家放入

### 1. 定位变更

按需求把产品重新定位：**手机 App = 运行环境**（随包 Java 17/21/25、JVM 启动器、面板、文件管理、控制台），**服务器文件 = 玩家自备**。App 不再联网、不再下载、不再安装任何服务端文件：

- 删除创建实例后自动下载 Fabric launcher jar 的 `provisionFabric()`；删除面板向 `meta.fabricmc.net` 拉取版本列表的 `fetch`；`engines()` 的四个下载地址字段全部置空，`launcher_url` 恒为空。
- 删除 `probe_mojang_tcp()` 网络预检及「在线安装器」启动分支。`resolve_launch()` 只认玩家放入实例目录的现成 jar；遇到 `fabric-server.jar`（在线安装器，主类 `net.fabricmc.installer.ServerLauncher`）直接拒绝并给出替换指引。
- 启动前**全量校验**（jar / 主类 / `libraries/` / JRE / eula），任一不满足就在创建 JVM 之前拦下并写进控制台——JNI 一个进程只能建一次 JVM，不能把这次机会浪费在必然失败的尝试上。
- 新增 `POST /api/instances/{id}/upload-chunk` 分块上传（`path` / `offset` / `data`，带偏移连续性校验，单块 ≤ 8 MB），面板对应「上传服务器目录」（`webkitdirectory`，2 MB 分块、自动建子目录、进度显示）。

### 2. 玩家怎么把服务器文件放进去

1. **电脑上先装好完整服务端**（关键）。Fabric 官方 `server/jar` 是在线安装器，只放它一个文件没用。在 PC 上用 Java 25 跑一次，让它把 `libraries/`、原版 server jar、`versions/` 全部下到本地，出现 `Done` 后 `stop`，删掉 `world/`、`logs/`。最终目录至少包含：
   ```
   fabric-server-launch.jar
   libraries/
   versions/        # 部分 Fabric 版本需要
   .fabric/         # 若有，一并保留
   ```
   原版 / Paper / Spigot 同理：把 `server.jar`（或对应 jar）连同它的 `libraries/` 一起准备。
2. 手机与电脑同一局域网，打开 `http://手机IP:8081/`。新建实例，引擎选「Java 版（运行环境，服务器文件自备）」，Java 版本选 25（对应 26.3）；创建后会自动打开「文件管理」。
3. 点「**上传服务器目录**」，选中电脑上准备好的那个文件夹。面板按原相对路径、2 MB 分块逐文件上传（支持几百 MB，顶部显示进度），自动创建子目录。单文件也可用「上传文件」，超过 8 MB 自动分块。
4. 确认根目录能看到 `fabric-server-launch.jar` 和 `libraries/`，回实例列表点「启动」，在「控制台」看日志。

### 3. 主类识别与 mcnode.conf

`resolve_launch()` 按优先级确定 jar 与主类：`mcnode.conf` 指定 > `fabric-server-launch.jar` / `server.jar` 等常用名 > 根目录其它 `.jar`；主类 = conf 的 `main=` > Fabric launcher 固定值 > jar 的 `MANIFEST.MF` > 已知入口猜测（`net.minecraft.server.Main` / Paper / CraftBukkit）。

实例目录可新建 `mcnode.conf`（支持 `#` 注释）自定义：

```ini
jar=fabric-server-launch.jar
main=net.fabricmc.loader.impl.launch.server.FabricServerLauncher
classpath=extra.jar:libs/*
jvm_args=-Xmx1536M -Dsome.key=value
```

`classpath=` 相对实例目录（也可绝对路径），会追加到 `-Djava.class.path`；`jvm_args=` 空格分隔追加给 JVM。

### 4. 排错

| 控制台提示 | 处置 |
|---|---|
| `实例目录里还没有服务端文件` | 点「上传服务器目录」把电脑装好的整个目录放进来 |
| `检测到 fabric-server-launch.jar，但缺少 libraries/` | 电脑端没装全，把 `libraries/`（和 `versions/`）一起放进来 |
| `… 是 Fabric 在线安装器` | 换用 `fabric-server-launch.jar + libraries/`，别放 `fabric-server.jar` |
| `无法从 … 自动识别主类` | 在 `mcnode.conf` 写 `main=` 显式指定 |
| `本进程已经启动过一次 Java 服务器` | JNI 单例：从最近任务彻底划掉 App 重开再启动；Rust（Horizon）引擎无此限制 |

### 5. 产物

`output/mc-node-0.3.3.apk`，`493,024,342` 字节，`versionCode 17`，v2/v3 签名 Verified、`zipalign -c 4` 通过、`resources.arsc` 为 `ZIP_STORED`；ELF 内实证包含 `0.3.3` / `mcnode.conf` / `upload-chunk` / `上传服务器目录` / `本 App 不联网、不安装服务端`，且不再包含 `0.3.1` / `0.3.2` 字样。与 0.3.2 同签名，可直接覆盖安装。

> 0.3.3 未再次真机验证；离线 classpath 与 Fabric 完整包的相对目录布局仍需实机确认一次。

## 六·七、0.4.0：让 Rust 服务端真正加载「新的世界」，恢复完整原版特性

### 1. 先澄清：`horizon` 目录不是 Rust 服务端源码

`C:\Users\QIUSHIQI\Desktop\APK\horizon` 里**没有任何 `.rs` / `Cargo.toml`**。它是 PC 上 **Horizon 客户端**
（Nightly 2026-11-18，Vulkan/wgpu，`play.playhorizon.dev`）的运行目录：

```
horizon/
  options.txt / horizon-extras.txt / horizon-graphics.txt   # 客户端设置
  .horizon-cache/behaviours-v3.bin / registry-v1.bin         # 方块行为 / 注册表缓存
  saves/新的世界/                                            # 真实存档 26.3 / DataVersion 5023
  logs/latest.log / servers.dat / sessions/ / config/
```

`logs/latest.log` 有 `Starting integrated minecraft server version 26.3`、
`35723 block states, 1658 items, 67 biomes`。手机 APK 里的 `libhorizon-client.so`（48 MB）是它的
Android 专用服形态，**0.4.0 对它的 SHA-256 与 0.3.3 完全一致，一行代码未改**。

所以「能搬运就不要修改一行代码」在这里落地成：**把 PC 上那份权威世界数据字节级原样搬到手机上**，
而不是重写活塞逻辑。

### 2. 根因：引擎一直在开一个空世界

0.3.3 的启动命令是：

```
libhorizon-client.so --resources <...> --dedicated --nogui --universe <实例目录> --port 25565
server.properties:  level-name=world
```

但引擎 CLI 帮助明确写着 `--world NAME  World folder under saves/ (default "New World")`、
`--universe <String> (default: .)`；`mc-node` 自己的注释也写着「`--dedicated` 之后只认
`--nogui/--port/--world/--universe`」。对 48 MB ELF 做字符串扫描，**`level-name` 这个键根本不存在**。

→ **没传 `--world`**，引擎就按默认 `New World` 在 `<实例>/saves/New World/` 开一个全新空世界。
`--universe` 对应 PC 上 `horizon/` 这个根（其内部正好有 `saves/`），正确路径是
`<实例>/saves/新的世界/`。

后果：玩家搭的红石装置、`level.dat` 的 `DataVersion 5023 / GameType 1`、
`game_rules.dat`（`tnt_explodes=1` / `block_drops=1` / `tnt_explosion_drop_decay=0`）、
`datapacks.json`（**禁用 `redstone_experiments`**）从来没进过服务端进程——
表现就是「游戏里的特性没完全保存下来」；世界里没有复制机，TNT / 地毯复制自然「没朝正确方向运作」。

### 3. 官方 / 社区对这两个特性的定义（据此对齐，未改引擎逻辑）

| 特性 | 依据 | 关键机制 |
|---|---|---|
| TNT 复制 | 中文 Minecraft Wiki《教程:TNT复制》 | 活塞生成「待移动方块列表」后、TNT 被覆盖或删除前，NC 更新点燃 TNT 生成实体；方块列表不会重算，2 游戏刻后「移动的活塞」变回普通方块 → TNT 方块重新生成，达成复制。**Java 版独有**，依赖活塞方块事件顺序。 |
| 地毯复制 | 同页 | 「移动 TNT 的活塞同时移动的地毯和珊瑚扇的破坏同样也不影响其对应的『移动的活塞』方块的产生，移动到位后它们也会正常生成，不会消耗」；推出 / 收回 / 两者都复制取决于更新顺序。 |
| 实验性红石 | 中文 Minecraft Wiki《实验性内容》 | `redstone_experiments` 是 1.21.2(24w33a) 加入的内置实验数据包，会**修改原有红石机制**；启用它的存档 `level.dat` 会多出 `enabled_features`。PC 存档 `datapacks.json` 明确**禁用**了它，这是保持原版活塞行为的前提，必须原样保留。 |
| 服务端会主动修掉 | PaperMC / Shockbyte / BisectHosting 文档 | Paper 默认 `allow-piston-duplication: false`，会主动修补 TNT、地毯、铁轨复制；要恢复得改 `config/paper-global.yml` 的 `unsupported-settings`。 |

对 `libhorizon-client.so` 做符号扫描可确认它**不属于**「主动修掉」那一类：

- 有完整活塞实现：`horizon_world::level::pistons` 的 `set_moving_piston` / `moving_piston_tick` /
  `moving_piston_final_tick` / `remove_moving_piston` / `run_block_events`；
- 有 `horizon_world::level::redstone` 的 `observer_tick` / `observer_start_signal`、
  `horizon_client::game::tnt` 的 `tick_tnt`，以及 `enabled_features` / `pack.mcmeta` / `gamerules` 读取；
- **没有** `allow-piston-duplication` / `dupe` / `redstone_experiments` 之类的开关字符串。

即：引擎按原版行为实现，没有 Paper 式反复制补丁。只要加载正确的世界、保持原版数据包与游戏规则，
复制机就由引擎自己的方块事件顺序决定，不需要（也无法从外部）改它的代码。

### 4. 0.4.0 具体做了什么

**A. 字节级搬运（零修改）** — `work/horizon-world/SHA256SUMS.txt` 可逐项 `sha256sum -c`

把 `horizon/saves/新的世界/` 的 **32 个文件、11,722,159 字节**全部原样复制：`level.dat`、
`game_rules.dat`、`datapacks.json`、`dimensions/minecraft/overworld/{region,entities,poi}/*.mca`
（4 个 region 共约 11 MB）、`players/`、图标、`session.lock`。源与副本 SHA-256 **逐文件 0 处不符**。

存档里实证含有复制机零件（扫 region 内 `minecraft:` 命名空间 ID，1420 个 chunk / 258 种方块）：
`sticky_piston`、`slime_block`、`observer`、`dead_tube_coral_wall_fan`、
`white_carpet` ×2 / `moss_carpet` ×6 / `light_gray_carpet`、`white_wool` ×2、`redstone_torch`、
`stone_bricks` 系列、`rail` 等——与 Wiki「黏液块 + 失活扇状珊瑚 + BUD 态 + 侦测器」的配方一致。

**B. 官方特性数据本来就是完整的** — 不需要「补」

`horizon-resources.zip`（250 MB / 23,216 项）里 `facts.json` 与 `gameplay-facts.json`
都是 **35,723 个方块状态**，`block-behaviours.json` 有 1,286 个行为类，
`horizon-resources.json` 带 `client_sha256` / `server_sha256` / `facts_sha256` 全套官方导出校验和
（`schema 7 / minecraft 26.3 / data_version 5023`）。TNT、地毯、黏液块在 `gameplay-facts.json` 里
`push = PUSH_PULL`，活塞 `push = IMMOVEABLE`——正是复制依赖的底层属性。三个 `*-export.log` 为
0 字节只是空日志，不代表导出缺失。

**C. 只补「接线」**

| 位置 | 改动 |
|---|---|
| 启动命令 | 增加 `--world 新的世界`，与 `--universe <实例目录>` 配对 |
| `prepare_horizon_instance()` | 新增 `prepare_horizon_world()`：实例缺 `saves/新的世界/level.dat` 时从模板复制；**已存在则绝不覆盖**玩家后来保存的进度 |
| App 层 | 首启把 `assets/horizon-world.zip` 释放到 `filesDir/mcnode/horizon-world/新的世界/`，经 `HORIZON_WORLD_TEMPLATE` 把绝对路径传给节点 |
| 打包 | `build_assets()` 新增 `assets/horizon-world.zip`（ZIP_STORED） |
| 配置 | 两处 `server.properties` 的 `level-name` 由 `world` 对齐为 `新的世界`；默认 `gamemode=creative`（存档 `GameType=1`） |
| 版本 | `0.4.0` / `versionCode 18` |

`libhorizon-client.so`、`libpumpkin.so`、`horizon-resources.zip` 与 0.3.3 完全相同。

### 5. 怎么确认修好了

1. 覆盖安装 0.4.0（同签名）→ 启动 Rust(Horizon) 实例。
2. 控制台 / `node.log` 里引擎应加载 `saves/新的世界` 而不是 `New World`。
3. 进游戏应在出生点附近看到自己搭的装置；`datapacks.json` 里 `redstone_experiments` 仍在 `disabled`。
4. 退出再进，建筑与物品应保留（世界现在落在实例目录 `saves/新的世界/`，与实例同生命周期，不再每次新建）。

### 6. 边界与保留风险

- **没有重写 Rust 服务端**：`horizon` 目录里没有服务端源码，手机里的引擎是预编译 ELF；
  本次严格按「能搬运就不改代码」执行，只做世界数据搬运与路径接线。
- TNT / 地毯复制最终取决于 `libhorizon-client.so` 内部活塞方块事件的执行顺序。
  已排除「世界没加载」「实验红石包被启用」「Paper 式反复制补丁」「特性表缺失」四类外部原因；
  但引擎是否与 Mojang 原版的 bug 顺序**逐刻一致**，只能真机跑一次复制机确认。若不一致，
  那是引擎二进制内部的实现差异，需要引擎源码才能改，任何配置或存档搬运都无能为力。
- 0.4.0 未上真机验证；`--world` 的路径解析依据引擎 CLI 帮助与 `--universe` 语义推断。
  若日志显示引擎读的是别的目录，把 `saves/新的世界/` 调整到日志里的实际路径即可，存档内容不用动。
- 每个实例各自复制一份 11.7 MB 预置世界；删除实例会一并删除该实例的世界。

## 六·八、0.4.1：文件管理的压缩 / 解压 / 下载 / 浏览器直接制作压缩包

参考 [MCSManager 文档](https://docs.mcsmanager.com/zh_cn/) 与 [Pterodactyl](https://pterodactyl.top/) 的文件管理交互，把「压缩包」这一环补齐。**手机只做运行环境、零联网、零安装**的定位不变，压缩包全部在面板里制作或解开，不需要电脑上的 7-Zip / WinRAR，也不需要 App 联网下载任何东西。

### 1. 四种能力

| 入口 | 作用 | 实现位置 |
|---|---|---|
| 每行「下载」/「压缩」 | 下载任意文件；把单个文件/文件夹打成 zip | 节点侧 Rust |
| 勾选 +「压缩选中」/「全选」 | 多选打包成一个 zip，生成在当前目录 | 节点侧 Rust |
| 「上传压缩包」 | 把电脑上的 `.zip` 分块上传，完成后询问一键解压 | 面板 + 节点侧解压 |
| 「浏览器制作压缩包」 | **在浏览器里把电脑上选中的文件夹直接打成 zip**，无需任何本地软件；可仅下载，也可上传并解压 | 面板纯 JS |
| zip 文件行「解压」/「预览」 | 预览包内条目、选目标目录、去掉最外层后解压 | 节点侧 Rust |

### 2. 三种典型用法

- **A · 备份手机上的世界 / 服务端**：文件管理 → 勾选 `saves/` 或 `libraries/` → 「压缩选中」→ 起个名字 → 生成 `xxx.zip` → 点该行的「下载」取回电脑。
- **B · 把电脑上的服务端一次性放进来（最推荐）**：电脑上把完整服务端目录压成一个 zip → 面板「上传压缩包」→ 自动弹出解压对话框 → 选「解压到当前目录」并勾「自动去掉最外层文件夹」→ 完成。几百 MB 的 `libraries/` 不用再逐文件上传。
- **C · 不装压缩软件，浏览器直接做包**：点「浏览器制作压缩包」→ 选电脑上那个服务端文件夹 → 面板用纯 JS 当场生成 zip → 选「上传并解压」直接落到实例目录，或「仅下载」保存到本地以后再用。

### 3. 解压对话框

点「解压」会先调 `/archive` 预览包内条目（名称、大小、DEFLATE/存储），再让选：

- 目标位置：**解压到当前目录** / **新建同名文件夹**（去掉 `.zip`）/ **指定目录名**；
- **自动去掉最外层文件夹**：当所有条目共享同一个顶层目录时默认勾选，避免解出 `server/server/...` 双层嵌套（这与电脑压缩工具「把整个文件夹拖进去」的习惯一致）；
- 解压前对每个条目做 `..`、绝对路径、反斜杠、盘符校验，并由 `files::resolve` 再做一次越界判定（zip-slip 防护）。

### 4. 技术实现：为什么没有引入第三方库

`mc-node` 是单文件 `rustc` 交叉编译的零依赖 ELF，既不能引 crate，也不适合在 Android 上 spawn 外部 `unzip`。因此新增 `mc-node/src/zip.rs`，纯 `std` 手写：

- `crc32`；**完整 raw DEFLATE 解码**（STORED / fixed Huffman / dynamic Huffman 三类块 + 长度/距离码表）；
- 简易 **DEFLATE 编码**（fixed Huffman + 32K 窗口 LZ77 哈希链），打包时逐条目尝试真压缩，**压不动就自动回退 ZIP_STORED**，保证已压缩的 `.jar` / `.mca` 不会反而变大；
- `ZipWriter<W>` 流式写盘、`archive_meta` + `extract_from` 逐条目 seek 解压、`Response::file` 分块流式下载 —— 全程内存峰值只有「最大的单个文件」，几百 MB 目录不会 OOM；
- ZIP 文件名统一带 UTF-8 标志（0x0800），中文名不乱码。

顺带修掉一个旧 bug：`http.rs` 请求体上限从 **4 MB 提到 16 MB**，并改为超限时明确返回 413。之前分块上传走 base64（2 MB 原块 ≈ 2.67 MB 请求体），稍大的块会被静默截断导致文件写花。

### 5. 新增 API

| 方法 | 路径 | 说明 |
|---|---|---|
| `GET` | `/api/instances/{id}/download?path=` | 文件流下载（带 `Content-Disposition`，中文名用 RFC 5987） |
| `GET` | `/api/instances/{id}/archive?path=` | 只读中央目录，返回条目清单与 `common_root` |
| `POST` | `/api/instances/{id}/compress` | `{dir, names:[], name}` → 生成 zip |
| `POST` | `/api/instances/{id}/decompress` | `{path, target, strip}` → 解压并写盘 |

上传压缩包复用 0.3.3 的 `POST /upload-chunk`，无需新接口。

### 6. 本机实证（全部通过）

- `rustc --test src/zip.rs`：**8 个单元测试全过**（CRC32 标准向量、DEFLATE round-trip、固定/动态 Huffman、STORED 回退、zip-slip 拒绝、截断包拒绝、流式读写）。
- **Python `zipfile` ↔ Rust 交叉验证**：Python 生成的 DEFLATED / STORED 包（含中文名、多级目录、240 KB 可压缩数据、80 KB 随机数据触发 stored block、空文件、空目录）Rust 逐条目解开且 CRC32 全匹配；反过来 Rust 生成的 zip 被 Python `testzip()` 判为完好、内容全匹配，压缩方法为 `[0, 8]` 混合。
- **浏览器 zip → 节点**：Node 提取面板 JS 生成器实际生成的 zip，被 Python 与 Rust `read_zip` 双重解开，5 个条目（含中文）CRC 全匹配 —— 证明「浏览器制作 → 上传 → 解压」闭环成立。
- **`files.rs` 端到端**：真实目录压缩（4 文件 + 4 目录 / 100 KB 重复数据压到 1.4 KB）→ 预览 → 解压逐字节一致、空目录保留 → `strip` 剥掉外层 → zip-slip 拒绝 → 压缩包自身不打进包，全部通过。
- 面板 `app.js` 通过 `node --check`；HTML 的 106 个 id 与 JS 引用**零缺失**，新增按钮/弹窗 id 全部已绑定。

### 7. 限制

- 只支持 ZIP 的 **STORED(0) / DEFLATE(8)**；不支持 ZIP64（>4 GB 或 >65535 条目）、加密包、7z / rar / tar.gz、BZIP2/LZMA 等压缩方法（会给出明确报错）。
- 非 UTF-8 文件名（例如 Windows 资源管理器压的老式 GBK 中文名）会拒绝并提示改用 7-Zip 以 UTF-8 重新打包。
- 单文件 512 MB、单次压缩总计 2 GB、浏览器制作 512 MB 上限，避免手机 / WebView OOM。
- 0.4.1 未上真机验证；流程与数据格式已按上述方式在 PC 上实证。

## 六·九、0.4.2：应用图标

- 采用用户提供的 `MC-Node.png`（紫色渐变 "MC" 圆角方块）作为启动图标。
- 由源图（513×513 RGBA，裁边后等比居中）生成 5 个密度的 `mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher.png`（48/72/96/144/192 px）与配套 `ic_launcher_round.png`。
- Manifest 增加 `android:icon="@mipmap/ic_launcher"`、`android:roundIcon="@mipmap/ic_launcher_round"`；versionCode 20 / versionName 0.4.2。
- 验证：`aapt2 dump xmltree` 确认 icon/roundIcon 资源引用（`@0x7f010000` / `@0x7f010001`）；APK 内 10 张图标尺寸与取样像素和源图一致；签名、zipalign、resources.arsc 未压缩均通过；引擎/资源/世界与 0.4.1 完全一致。512 px 副本存于 `packaging/app-icon-512.png`。

## 六·十、0.4.3：修复真机「Missing game jar」，并新增手动设置启动文件

### 1. 真机日志暴露的根因

0.4.2 真机日志（Java 25 / Fabric 26.3）：

```
JVM 已创建：java.version=25.0.5.1 Termux
调用 net.fabricmc.loader.impl.launch.server.FabricServerLauncher#main(nogui)
The Minecraft server .JAR is missing (/data/data/com.mcserver.node/files/mcnode/server.jar)!
You can edit its location in fabric-server-launcher.properties.
Caused by: java.lang.RuntimeException: Missing game jar at /data/data/com.mcserver.node/files/mcnode/server.jar
```

注意路径：服务端 jar 在 `.../instances/server-1795860000/fabric-server-launch.jar`，但 launcher 找 game jar 却去了 **mcnode 根目录**。查 `jvm.rs` 发现 `work_dir` 只用于 `-Duser.home` / `TMPDIR`，**从未调用 `set_current_dir`，也没有 `user.dir`** —— 进程 cwd 一直是 App 启动目录。而 Fabric Loader 的 `FabricServerLauncher.getServerJarPath()` 源码明确是：

```java
Path propertiesFile = Paths.get("fabric-server-launcher.properties"); // 相对 cwd
if (!properties.containsKey("serverJar")) properties.put("serverJar", "server.jar");
return (String) properties.get("serverJar");                            // 相对 cwd
```

`setup()` 还会优先读系统属性 `fabric.gameJarPath`（`SystemProperties.GAME_JAR_PATH`），有值就完全跳过配置文件。另有一处次要问题：旧版 `resolve_launch` 只校验 `fabric-server-launch.jar` + `libraries/`，**没检查官方原版 `server.jar`**，于是必然失败地创建了 JVM，白耗掉「一进程只能建一次 JVM」的唯一机会（后续启动全撞 -1 / -5）。

### 2. 三层修复（引擎与服务端文件依旧零改动）

| 层 | 改动 |
|---|---|
| 工作目录 | `jvm.rs` 新增 `CwdGuard`：在 `JNI_CreateJavaVM` 之前把进程 cwd 切到实例目录，并在整个 JVM 生命周期内保持，退出/失败自动恢复。这样 `server.jar`、`fabric-server-launcher.properties`、`eula.txt`、`server.properties`、`world/`、`logs/` 全部按 PC 上同样的相对路径落在各自实例目录里（多实例互不污染）。Horizon 是独立子进程且已有 `.current_dir(&dir)`，不受影响。 |
| game jar | `fabric.rs` 新增 `find_game_jar()`（`mcnode.conf` 的 `game_jar=` > `server.jar` / `minecraft_server.jar` / `server\|game\|.fabric\|vanilla` 子目录 > `versions/*/server.jar`）；`write_launcher_properties()` 把 `serverJar=<绝对路径>` 写进实例目录的 `fabric-server-launcher.properties`，保留玩家其它键。启动前缺文件直接报错并给出放置指引，**不创建 JVM**。 |
| 系统属性 | `LaunchPlan` 新增 `game_jar`，`jvm_options()` 注入 `-Dfabric.gameJarPath=<abs>` 与 `-Dfabric.gameJarPath.server=<abs>`，并加 `-Duser.dir`。即使 cwd 或 properties 有偏差也能命中。 |

`instance_state` 新增 `game_jar` / `game_jar_ready` 字段。

### 3. 手动设置启动文件（新面板入口）

Java 实例卡片新增「**启动文件**」按钮，打开独立抽屉：

- **启动 jar**：下拉列出实例目录里已上传的 `.jar`（自动跳过 `libraries/` `versions/` `mods/` `world/` 等），也可手填文件名；
- **主类**：可留空自动识别，或点「按所选 jar 自动识别」从 MANIFEST 填入；
- **官方原版 server.jar**：下拉选 / 手填子路径（如 `versions/26.3/server.jar`），留空自动定位；
- **附加 classpath / JVM 参数**：可选；
- 「保存并检测」写入实例目录 `mcnode.conf` 并立刻回显 `resolve_launch` 的解析结果（就绪 / 缺什么文件，逐条列出）；「重新检测」随时复查。

对应接口：`GET/POST /api/instances/<id>/launch`。`mcnode.conf` 与在文件管理里直接编辑完全等价，新增键 `game_jar=`（别名 `server_jar=`）。

### 4. 你现在要做的

1. 覆盖安装 0.4.3（versionCode 21，同签名），**从最近任务彻底划掉 App 再重开**（清掉 0.4.2 已消耗的 JVM 名额）。
2. 确认实例目录根下同时有 `fabric-server-launch.jar`、`libraries/`、**官方原版 `server.jar`**（约 50 MB）。之前面板提示没写这一项，容易漏；0.4.3 的文件管理提示已补上。
3. 点实例卡片「启动文件」→ 选/填 → 保存并检测，看到绿色「✓ 启动文件已就绪」再回列表点「启动」。
4. 控制台应出现 `已定位官方 server.jar`、`已写入 fabric-server-launcher.properties`、`JVM 已创建`，随后进入 Fabric / Minecraft 正常启动日志，而不再是 `Missing game jar`。

### 5. 验证

- `rustc --target aarch64-linux-android` 全量编译 0 error；`node --check app.js` 通过；HTML 123 个 id 与 JS 引用零缺失。
- PC 端 host 端到端测试 `work/launch_e2e.rs` 6 组全过：完整布局生成绝对路径 properties、缺 game jar 提前拦下、`versions/*/server.jar` 命中、`game_jar=` 覆盖且保留 properties 其它键、原版 `server.jar` 走 `net.minecraft.server.Main` 且不要求 game jar、系统属性常量正确。
- APK 校验见交付说明。

> **边界**：0.4.3 未再上真机验证；若 `server.jar` 确实没放进实例目录，节点仍会拒绝启动（并明确告诉你缺什么），本 App 不联网、不会替你下载 Mojang 官方文件。JNI 单例限制仍在——一次打开 App 只能启动一次 Java 实例。

## 六·十一、0.5.0：联网自动搭建、独立 JVM 子进程、进程守护与控制台保活

> 本节覆盖 0.4.3 结尾的两个边界：**JNI 单例限制已移除**；**App 重新具备联网能力**，可自动下载 Fabric 服务端。0.3.3 的「零联网、不主动安装」策略按用户新要求反转。

### 1. 0.4.3 真机日志的真实结论

服务端其实已经启动成功（`Done (1.258s)!`、监听 `0.0.0.0:15584`），随后才被下面几件事拖垮：

| 现象 | 根因 | 0.5.0 处理 |
| --- | --- | --- |
| `dlopen failed: library "libc.so.6" / "libm.so.6" / "libdl.so.2" not found` | Mod 自带 native .so 按 glibc 编译，Android bionic 只有 `libc.so` 等 | 随包 5 个 `DT_SONAME` 为 glibc 名字的兼容 stub（`libgcompat_*.so`），`RTLD_GLOBAL` 预加载；并对 `tmp/` 里解压出的 .so 做等长 SONAME 字节补丁 |
| `[EasyAuth]: Couldn't connect to database. Stopping server` | SQLite JDBC 原生库加载失败后 Mod 主动 `System.exit` | 自动隔离 `easyauth` / `authme` / `sqlite-auth` 到 `mods-disabled/`；面板「兼容修复」可隔离 / 还原 / 补丁 / 开关 |
| `the trustAnchors parameter must be non-empty` | 精简 JRE 缺 `lib/security/cacerts` | APK 内置 JDK 25 的 `cacerts`（152,820 B），首启释放到每个 JRE，JVM 注入 `trustStore` 三项参数 |
| 第二次启动报「本进程已经启动过一次 Java 服务器」 | 节点进程内 `JNI_CreateJavaVM`，一个进程只能建一个 VM | 改为 `libmcnode.so run-java` **独立 JVM 子进程**，每次启动都是干净进程 |
| 进程退出后「控制台连接已断开」 | 控制台 fd 与进程内 JVM 绑定 | 控制台改为面板会话：`connected=true` + `process_alive`，环形缓冲与 seq 保留，轮询不中断 |

### 2. 保留进程 / 控制台不断开

- `main.rs` 起 2 秒 watchdog 调 `NodeState::supervise_tick()`；**守护线程自己 `try_wait()`**，不依赖是否有人打开面板，关掉浏览器也会自动拉起。
- 意外退出 → 3 秒冷却后自动重启（重启前再跑一次原生库补丁）；连崩 5 次暂停守护并在控制台给出「兼容修复」指引；稳定运行满 60 秒清零崩溃计数。
- 显式点「停止」会关闭守护，先发 `stop` 走存盘钩子，超时才 `kill()`，不会被自动拉起。
- 控制台 `exited` 阶段前端显示「等待重启」，`setInterval` 继续轮询；自动重启后 `console::attach()` 把 phase 复位为 `running`，缓冲与游标无缝续上。

### 3. 联网与在线搭建

- Rust 节点零依赖、没有 TLS，故 App 层新增 `NetBridge.java`：只监听 `127.0.0.1:18082-18092`，只接受 https + 主机白名单，下载落盘限制在 `getFilesDir()` 内，CA 交给 Android 系统。
- 面板新增「在线搭建」：拉 Fabric Meta 版本列表 → 下载 `libraries/*.jar` → 下载 launcher / installer → 跑 `net.fabricmc.installer.ServerLauncher` → 下载 Mojang 官方 `server.jar` → 写好 `eula.txt` / `server.properties` / `fabric-server-launcher.properties` / `mcnode.conf` → 回到原来的离线启动校验。
- 依赖库下载失败会重试一次，仍失败则整体报错（并记录具体缺哪些 jar），不会留下缺 jar 的半成品；Maven 坐标落盘前走 `safe_dest` 路径校验，与下载桥的 `safeDest` 规则一致。
- 「运行时」页可查看网络 / cacerts / 兼容状态，实例卡片新增「在线搭建」「兼容修复」入口。

### 4. 版本与边界

- 版本 `0.5.0` / `versionCode 22`，同签名可直接覆盖安装；新增 `ACCESS_NETWORK_STATE` 权限。
- **在线搭建只面向 Mojang 官方真实版本**（1.20.x / 1.21.x …），官方不存在「26.3」；26.3 仍走 Rust(Horizon) 或玩家手动放入的完整服务端。两种服务端来源并存。
- 打包脚本新增源码指纹（Rust 源码 + 面板资源任一变化即强制全量重编），杜绝「改了源码却复用缓存 ELF」的假修复。
- **0.5.0 仍需真机验证**：stub 预加载、EasyAuth 隔离后是否正常、`authlib` 服务发现、在线搭建全链路、控制台跨重启连续，都要在手机上实测。

## 六·十二、0.5.1：面板数据与配置文件绑定同步 + 真机截图修复 + 界面重排

### 1. 真机截图暴露的两个致命问题

- **VM 初始化失败**：0.5.0 在 `jvm_options()` 里加了 `-Djava.security.manager=allow`，想压掉旧库的弃用警告。JDK 24 起（JEP 486）SecurityManager 被永久禁用，任何 `allow` / `default` 值都会让 VM 在 initPhase1 直接失败：`Error occurred during initialization of VM / Enabling a Security Manager is not supported`。已删除该选项；不设置该属性时 Java 17/21/25 都能正常启动，缺的只是一条警告。
- **在线搭建下拉出现 26.3**：`FALLBACK_GAME_VERSIONS` 混进了本项目 Rust(Horizon) 的内部版本号，网络抖动走兜底列表时默认选中 26.3，而 Fabric Meta 上并不存在该版本，请求必然 404。已清空 26.x，并在版本列表（`game.retain(|v| v.starts_with("1."))`）与 `setup::start()` 双重过滤 / 拒绝非 1.x；同时按**本次实际选择的版本**重算 Java 大版本（26.3 会固化 25，改选 1.20.1 时必须用 17）。

### 2. 「面板数据 ↔ 配置文件」之前为什么是断的

- 面板「实例设置」只绑定 `pumpkin.toml`，而 Fabric / Horizon 实例的真实配置是 `server.properties`，设置页显示的是 Pumpkin 默认模板，与服务端实际配置完全无关。
- `set_game_port()` 只写 `pumpkin.toml` + `node.json`：Fabric 实例根本没有 pumpkin.toml，改端口必然报「读取 pumpkin.toml 失败」；即便写成功也不会同步 `server-port`，面板显示与服务端实际监听长期不一致。
- 「在线搭建」结束前无条件 `write_server_properties(..., 25565, ...)`，把面板分配的端口和玩家上传的配置全部冲掉；搭建完也不更新 `node.json` 的版本字段，面板卡片仍显示旧版本。
- 创建实例时全量覆盖 `server.properties`（Horizon 尤其会冲掉 `level-name=新的世界`，直接影响 26.3 预置世界与 TNT / 地毯复制机）。

### 3. 0.5.1 的绑定层

新增 `config_sync.rs`，**磁盘配置文件是唯一事实来源**：

| 面板数据 | 配置文件 | 绑定方式 |
| --- | --- | --- |
| 游戏端口 | `server.properties#server-port`（Pumpkin 回退为 `pumpkin.toml#networking.java.address`） | 双向，改任一侧同步另一侧 |
| 实例名称 / 引擎 / 版本 / Java 版本 | `node.json` | 面板实时镜像，外部改动自动回灌 |
| MOTD / 模式 / 难度 / 人数 / 视距 / 白名单等 18 项 | `server.properties` | 面板实时读磁盘，保存时原地 upsert |
| 启动 jar / 主类 / game jar / classpath / JVM 参数 | `mcnode.conf` | 面板「启动文件」页 |
| EULA | `eula.txt` | 启动前按需补齐 |

- `upsert()` 只替换目标键的值行，**保留注释、键顺序、未知键与玩家自定义值**，写前自动备份 `.bak`；`ensure_defaults()` 只补缺失键，绝不整文件覆盖。
- watchdog 每 2 秒比对 `node.json / server.properties / mcnode.conf / eula.txt / pumpkin.toml` 的合并指纹，外部（文件管理上传 / 浏览器手改）编辑后自动把磁盘值回灌面板，并在控制台留痕；同步后重算指纹避免自触发。**不依赖面板是否打开**。
- 新增 `GET/POST /api/instances/<id>/sync`（差异报告 + `from-disk` / `to-disk` 一键同步）；`/config` 与 `/port` 按引擎分派并返回 `disk_port / synced / port_key / file`。面板实例卡片新增「配置同步」弹窗，展示绑定清单与文件状态；设置抽屉的 crumb 改为真实配置文件名。
- 在线搭建改为 `prepare_setup()`（沿用面板端口、不覆盖已有配置）+ `write_setup_result()`（把实际下载的版本写回 `node.json`）。

### 4. 界面重新排版

- 弹窗统一「头部（标题 + 副标题 + 状态徽章）/ 可滚动内容 / 底部固定操作栏」三段式，在线搭建、兼容修复、配置同步三个 wide 弹窗全部对齐；小屏适配。
- **在线搭建界面**重排为：网络状态 → 进度条（步骤文字 + 百分比 + 渐变进度）→ 版本选择分区 → 搭建日志分区；状态徽章随「准备中 / 搭建中 / 已完成 / 失败」变色，搭建期间锁定版本下拉。
- 新建实例表单从 12 项单列长表单改为四个分组网格（基础信息 / 版本与运行时 / 世界与玩法 / 网络与选项），宽屏两列、手机单列；MOTD 默认值改为 `A MC Node Server`。
- 实例卡片十几个按钮按「运行控制 / 管理与文件 / 危险操作」分组，宽屏横向分栏、手机纵向分隔；设置抽屉的配置项在宽屏改为两列。

### 5. 版本与边界

- 版本 `0.5.1` / `versionCode 23`，同签名可直接覆盖安装；0.5.0 的联网自动搭建、独立 JVM 子进程、进程守护与控制台保活全部保留。
- 在线搭建仍只面向 Mojang 官方真实 1.x 版本；26.3 走 Rust(Horizon) 或手动服务端。
- **仍需真机验证**：截图里的 VM 初始化失败、在线搭建下拉、配置同步双向一致性、重排后的布局，都要在手机上实测。

## 六·十三、0.5.2：全版本在线搭建 + 随包 Fabric Installer

真机截图反馈「搭建失败 8%」与「为什么服务器搭建只到 1.21.11」。本机直连
Fabric Meta / Mojang 实测后确认了三个此前判断错误：

1. **`/v2/versions/loader/{game}/{loader}/{installer}/server/json` 已被 Fabric 全线下线**
   —— `1.16.5`、`1.20.1`、`1.21.1`、`26.3` 组合一律 HTTP 404。0.5.1 把它作为
   搭建第一步的硬依赖，因此**任何版本都会在建服 8% 处失败**，与所选版本无关。
   `fabricmc.net/use/server` 现在直接下发 `/server/jar`（实测 200），内容是
   `net.fabricmc.installer.ServerLauncher` 安装器。
2. **26.3 是真实存在的官方稳定版**（Mojang 年份版本制，当前最新），
   `/v2/versions/game` 共 539 个版本，稳定版 48 个，最新依次是
   `26.3 / 26.2 / 26.1.2 / 26.1.1 / 26.1 / 1.21.11 …`。0.5.1 把 26.x 当作
   「本项目内部版本号」过滤掉，属于错误认知；`1.21.11` 反而真实存在。
3. 0.5.1 的「只到 1.21.11」来自四处人为限制：只取 `stable=true`、
   `retain("1.")` 过滤、 `truncate(60)` 截断、离线兜底列表以 1.21.11 开头。

### 改动

- **随包官方 `fabric-installer-1.1.2.jar`**（用户提供的官方 jar，212 KB）放进
  `assets/fabric-installer.jar`；App 首启释放到节点根并用
  `MC_NODE_INSTALLER_JAR` 传给节点。在线搭建**优先直接调用本地 installer**
  生成任意版本服务端，`server/json` 与 `server/jar` 都变成可选/兜底，
  彻底摆脱该端点下线的影响。installer 运行时仍会联网补齐 libraries 与
  Mojang `server.jar`（Java 侧已注入 `cacerts`）。
- `setup.rs::versions()` 返回 Fabric Meta **全量 539 个版本**（对象数组
  `[{version, stable}]`，含快照 / 预发布 / 实验版），不再过滤 26.x、不再截断；
  同时返回 `game_count` / `stable_count` / `online`，loader 与 installer 也全量返回。
- `start()` 放开版本限制：只校验路径注入风险，26.x 与任意官方版本均可搭建；
  URL 段统一 `percent_encode`（支持 `1.14 Pre-Release 5` 这类带空格版本）。
- 前端版本下拉改为 **optgroup 分组（正式版 / 快照与预发布）+ 搜索框**
  （539 项可输入 `26.3`、`1.21`、`snapshot` 即时过滤），标题显示总数与来源。
- 兜底列表按实测数据重排（26.3 等年份版本在前），新增
  `FALLBACK_LOADER_VERSIONS` / `FALLBACK_INSTALLER_VERSIONS`（真实版本，
  避免前端硬编码 `1.1.7` 这种不存在的 installer）。
- 文案修正：`26.3 请用 Rust(Horizon)` 改为「全部官方版本均可在线搭建」；
  Rust(Horizon) 仍保留为预编译 26.3 引擎，不受影响。

### 验证记录（本机直连）

```
/v2/versions/game -> 539 项，stable 48 项，最新 26.3
/v2/versions/installer -> 最新 1.1.2（1.1.7 不存在）
/v2/versions/loader -> 最新 0.20.1
loader/26.3/0.20.1/1.1.2/server/jar -> HTTP 200（FabricInstaller 1.1.2）
loader/{1.16.5,1.20.1,1.21.1,26.3}/.../server/json -> HTTP 404
Mojang version_manifest_v2.json -> 927 项，latest.release=26.3，含 26.4-pre-2
```

## 七、已知限制

- **0.2.2 / 0.2.3 均未在本机编译**：维护机的 Smart App Control 拦截 `rustc`（`os error 4551`），因此 `mc-node` 的 0.2.2 改动（免令牌、文件管理、CORS/局域网探测）与 0.2.3 改动（pumpkin.toml 图形化配置、端口随机与校验）**必须由 GitHub Actions 编出 APK 后才会进产物**。本仓库 `output/` 里现存的 `mc-node-0.2.0.apk` / `mc-node-0.2.1.apk` 仍是旧逻辑（带令牌、面板资源靠等长热补丁），0.2.3 未删除也未覆盖这些既有产物。
- **0.2.4 已在本机编译**：`VerifiedAndReputablePolicyState=0` 关闭 Smart App Control 后 `rustc` 恢复正常，0.2.4（实例控制台 + 明暗主题）改用 `packaging/build_node_apk_local.py` 配合 `MC_NODE_FORCE_REBUILD=1` 强制全量重编，产出 `output/mc-node-0.2.4.apk`（34,853,412 字节），新面板与新逻辑已通过 ELF 字符串实证编入 `libmcnode.so`；云端 Actions 路径依旧保留可用。
- **0.3.0 已在本机编译**：`cargo build -p mc-node --release --target aarch64-linux-android`（NDK 28.2 clang 作 linker）出 1,069,280 字节 ELF，产物 `output/mc-node-0.3.0.apk`（491,479,928 字节，versionCode 14）；已在 `libmcnode.so` 内实证出现 `/whitelist`、`horizon-mods.txt`、`enforce-whitelist` 字符串，`classes.dex` 内实证出现 `setSupportMultipleWindows` / `onCreateWindow`。本次未改面板字节长度约束之外的结构，`packaging/panel-base/` 与 `work/mc-node-android.base` 已同步刷新为 0.3.0。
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

## 六·十四、0.5.3：搭建大文件断点续传 + 资源实时监测 + 自定义实例路径

真机截图反馈「搭建失败 96%：未找到官方原版 server.jar」。排查链路：

1. Mojang 官方 26.3 的 server.jar 实测 **62,294,556 B**（piston-data 直链正常）。
   下载桥 `/fetch` 的远端读超时只有 **120 秒**，手机网络拉 62 MB 极易超时断流；
   预下载失败后把 `-downloadMinecraft` 交给 Installer，而 Installer 子 JVM 的
   TLS 在真机上不稳定（`SSLSocketImpl.decode` 堆栈，exit 1），同样拉不下来。
   结果 launcher 生成成功、server.jar 缺失，96% 校验失败。
2. `server/json` 端点确认已下线（404），但 **`/v2/versions/loader/{game}/{loader}/profile/json`
   实测仍在线（200）**，返回完整 libraries 清单，可让 Installer 基本离线运行。

### 改动

- **NetBridge `/fetch` 支持断点续传**：带 `resume=<offset>` 参数时发 HTTP Range
  请求、追加写；远端读超时 120s → 300s；HTTP 416 视为「本地已完整」。
- **`net::fetch_file_resumable`**：断点续传 + 多轮重试，失败保留已下载字节；
  server.jar 下载期间每 4 MB 向搭建日志报一次进度。
- **server.jar 完整性校验**：按 Mojang 版本 JSON 的 `size` 与 `sha1` 校验；
  内置零依赖流式 SHA-1（abc / 1M×a / 300KB 序列 / 62MB 序列四组向量与
  Python hashlib 全部一致），失败自动删除损坏文件。
- **依赖库预下载换端点**：`profile/json` 取 libraries 清单预下载到 `libraries/`，
  Installer 需要联网的只剩极小部分。
- **新增 `GET /api/metrics`**（`metrics.rs`）：运行内存（/proc/meminfo 的
  MemTotal/MemAvailable）、Swap、loadavg、存储容量（statvfs，节点目录 +
  手机共享存储，同一分区去重）、节点进程与 Java/服务端子进程 RSS。
  面板新增「资源监测」卡片，3 秒轮询、进度条超 85% 变警示色。
- **创建实例可选存放路径**：新建表单新增「存放路径」（默认私有目录 /
  应用外部目录 / 共享存储 /storage/emulated/0/MCNode / 自定义）。
  后端白名单校验（节点根、`MC_NODE_EXTERNAL_DIR`、共享存储），登记在
  节点根 `instance-paths.json`，重启自动重新装载；删除实例同步清登记。
  MainActivity 通过 `MC_NODE_EXTERNAL_DIR` 传入外部私有目录。
- 版本 `0.5.3` / `versionCode 25`。

### 边界

- 未上真机：断点续传、SHA-1 校验、资源监测、自定义路径均需手机实测。
- Installer 子 JVM 的 TLS 失败仍未根治（无法本地复现）；0.5.3 的策略是
  「让 Installer 尽量离线」，server.jar 与 libraries 都由下载桥负责。

## 六·十五、0.5.4：手动备份与回档

需求是「服务器出问题可以手动回档」。核心不是打包，而是**打包时数据必须是一致的**。

### 为什么不能直接 zip

Minecraft 运行时一直在写 `world/region/*.mca`，边跑边打包只会拿到半截 region ——
这种备份恢复回去，地图会出现区块错位、玩家掉出世界。所以：

- 实例在运行时，先走 `manager.stop()`：它通过 stdin 发 `stop` 指令，**同步等到进程真正
  退出**（服务端会在退出流程里存盘），最长等 25 秒，超时才 kill；
- 备份完成后按备份前的状态自动把实例拉起来（可在面板取消）。

### 存储与自描述

备份是实例目录下 `backups/<id>.zip`，标准 ZIP，可以直接下载到电脑。

包内第一个条目是 `mcnode-backup.json`：

```json
{"format":1,"id":"b1795873705123-full","name":"装 mod 前","note":"","created_at":1795873705,
 "mode":"full","engine":"fabric","game_version":"26.3","files":214,"dirs":18,"raw_bytes":89765432}
```

好处是 zip 拷到任何地方都还能自证来历，不依赖 App 的索引文件。

### 备份范围

| 模式 | 内容 |
|---|---|
| `full` | 世界 + 配置 + 模组 |
| `world` | 只世界目录（体积小，最常用） |

- 世界目录：读 `server.properties` 的 `level-name`（默认 `world`），自动带上
  `<level>_nether` / `<level>_the_end`，再兜底 `horizon-world` 等候选；
- 配置：`server.properties`、`eula.txt`、`ops.json`、`whitelist.json`、
  `banned-*.json`、`server-icon.png`、`mcnode.conf`、`pumpkin.toml`、
  `launcher.properties`、`config/`、`defaultconfigs/`；
- 模组：`mods/`、`horizon-mods/`、`horizon-mods.txt`、`plugins/`；
- 永远跳过：`backups/`、`logs/`、`libraries/`、`versions/`、`cache/`、`jre/`、
  `crash-reports/`、`session.lock`、`*.log`、符号链接。

### 回档的三层保护

1. **先保险备份**：回档前自动把当前存档再备份一份（列表里显示「回档前自动备份」），
   回错了还能再回档回去。保险备份失败 → **直接中止回档**，存档保持原样。
2. **先校验后动手**：整个包先过一遍条目检查（越界路径、保留项），确认没问题才删旧数据，
   避免删到一半才发现包坏了。
3. **只覆盖备份里出现的顶层条目**：`node.json`、`backups/`、`logs/` 等保留项一律不碰，
   面板端口、实例元数据不会因为回档被改回旧值。

解包路径两道校验：条目名先过 `zip::safe_name`（拒绝绝对路径与 `..`），落盘前
再逐段拼一次（`join_checked`），堵住 zip-slip。

### 接口

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/instances/:id/backups` | 列表 + 总占用 + 当前任务 |
| POST | `/api/instances/:id/backups` | 创建（`mode` / `name` / `note` / `keep_running`） |
| GET | `/api/instances/:id/backups/status` | 异步任务进度与日志 |
| POST | `/api/instances/:id/backups/:bid/restore` | 回档（`safety_backup` / `keep_running`） |
| DELETE | `/api/instances/:id/backups/:bid` | 删除 |
| GET | `/api/instances/:id/backups/:bid/download` | 下载 ZIP |

备份与回档都在后台线程执行（每个实例同时只允许一个），面板 1.2 秒轮询进度，
不阻塞其它接口。

### 首页资源监测（替代原「引擎」统计卡）

原来首页三格统计卡里的「引擎 Horizon 26.3 (Rust)」占着首屏却没有信息量——引擎类型在
实例卡片和「设置」里都能看到，而手机内存/存储才是真正决定「服务器能不能跑起来」的东西。

因此删掉该统计卡，首屏改由「资源监测」承担，**每 3 秒自动刷新**：

```
CPU 占用（8 核）       37.5%（节点 2.1% · 服务端 45.2%）
运行内存（RAM）        4.1 GB / 7.3 GB（55.6%）
存储空间（节点数据目录） 56.5 GB / 108.5 GB，剩 51.8 GB（52.1%）
节点进程 5.1 MB · Java/服务端进程 734.8 MB（1 个）
```

- RAM/存储进度条正常为品牌色，RAM 超 85%、存储超 90% 转警示色；
- 进程内存是实时读 `/proc/<pid>/status` 的 VmRSS，Java 子进程按 `run-java` 命令行识别；
- 连续 3 次取不到数据才隐藏卡片，避免一次网络抖动就整块消失。

### 边界
- 备份是「全量快照」，没有增量；手机存储紧张时建议用 `world` 模式并及时删旧备份。
- 单文件 > 512 MB / 整包 > 3.5 GB 会直接拒绝（ZIP 32 位与手机内存限制）。
- 未上真机：停服等待、自动重启、回档一致性都需要手机实测。
- 版本 `0.5.4` / `versionCode 26`。

## 六·十六、0.5.5：CPU 占用实时监测

资源监测卡片最上面补了一行 CPU，和数据放在同一个 3 秒轮询里，不额外开接口。

### 怎么算的

`/proc/stat` 给的是**开机以来的累计 jiffies**，不是瞬时占用，所以必须差分：

```
占用率 = (总 jiffies 增量 − 空闲增量) / 总 jiffies 增量 × 100%
空闲   = idle + iowait        （iowait 期间 CPU 实际是闲着的，算进空闲才对）
```

上一轮采样存在进程内的 `Mutex<Option<CpuSample>>` 里，随每次 `GET /api/metrics`
滚动更新。**第一次请求没有上一轮可比，返回 `ready=false`**，面板显示「测量中…」，
第二次（3 秒后）才出真值——这比返回一个假的 0% 诚实。

每核占用同样按 `cpu0..cpuN` 各自差分，接口里以 `per_core` 数组给出（面板暂不展示，
留给以后画每核柱状图）。

进程级读 `/proc/<pid>/stat` 的 `utime + stime`，差分后除以经过时间，得到**占单核的
百分比**（多线程可超过 100%，与 `top` 的口径一致）：

```
进程占用 = jiffies 增量 / USER_HZ(100) / 实际经过秒数 × 100%
```

`/proc/<pid>/stat` 的解析有个坑：`comm` 字段（进程名）可能含空格甚至括号
（Java 进程常是 `(java)`，但也可以是 `(my weird (proc))`），按空格切分会整列错位。
所以先 `rfind(')')` 定位 comm 结尾，再从那里按空格数：state 是第 3 字段，
`utime` 第 14、`stime` 第 15，对应切分后的下标 11 与 12。

### 界面

```
CPU 占用（8 核）        37.5%（节点 2.1% · 服务端 45.2%）
[========------------------]   ← 紫→橙渐变，超 85% 转警示色
```

- 核数取自 `/proc/stat` 里 `cpu0..cpuN` 的行数，不写死；
- 「节点」是面板进程本身，「服务端」是所有 `run-java` / 引擎子进程之和；
- 三个指标条用不同配色（CPU 紫橙 / RAM 品牌蓝 / 存储绿蓝），扫一眼能分清；
- 接口字段：`cpu.ready / percent / cores / node_percent / java_percent / per_core`，
  每个 `process.java[]` 条目也带上自己的 `cpu`。

### 验证

用合成 `/proc` 数据跑过纯函数：全核 `total=1057500 / idle=905000` 与 Python 复算一致，
每核独立计数正确、遇到 `intr`/`ctxt` 正确停止；进程 jiffies 在 `(java)` 与
`(my weird (proc))` 两种命令行下分别解出 220 / 10，无错位；`300 jiffies / 3 秒`
折算 100%（单核跑满），符合预期。

- 版本 `0.5.5` / `versionCode 27`。
- 边界：仍为每 3 秒一个采样点，短于 200 ms 的两次请求不出数（避免抖动与除零）；
  真机未验证。

## 六·十七、0.5.6：内置 natfrp 内网穿透

手机开服最现实的问题不是性能，是**没有公网 IP**。VPS 反代、frp 自建、frps 域名，每一步都在劝退。
这版把 [natfrp（樱花内网穿透）](https://www.natfrp.com/) 的官方 frpc 直接打进 APK，面板里填两个值就能拿到公网地址。

### 为什么是「内置二进制」而不是引导装 App

natfrp 官方有 Android 客户端，但那是**另一个 App**：要单独装、单独登录、还要在后台常驻，和节点各管一套生命周期。
本工程的做法是把官方 **linux arm64 静态构建**的 frpc 当成 `libnatfrp_frpc.so` 随包安装：

- 静态 Go 二进制（`ET_EXEC`，没有 `PT_INTERP`），不依赖 bionic/glibc 任何 `.so`，也不需要 `libgcompat` 那套 stub；
- 以 `lib*.so` 命名放进 `nativeLibraryDir`，由系统解压到**只读、可执行**目录——Android 10+ 下从应用数据目录 `exec` 会被拒绝，这是唯一合规路径，与引擎、`libmcnode.so` 同一套手法；
- 不联网下载、不申请存储权限、不需要 Termux；进程由节点直接 `spawn`，面板统一管生命周期。

| 项目 | 值 |
|---|---|
| 版本 | `0.51.0-sakura-15.1`（natfrp 官方，2026-10-23 构建） |
| 文件 | `frpc_linux_arm64_noupx`（UPX-free，16.6 MiB） |
| SHA-256 | `ca9d98fa75cb138b7f2320175812664cf6c0c6ce758efd060f01a37ec6264bd7` |
| 来源 | `nya.globalslb.net/natfrp/client/frpc/0.51.0-sakura-15.1/` |

仓库 `.gitignore` 排除了这个 17 MB 的二进制（避免仓库被大文件拖垮），构建脚本在缺失时
按上面的官方 CDN 现下，**三条路径（packaging / work 缓存 / 新下载）都过同一个 SHA-256**，
防止半截文件或被替换过的二进制被打进 APK。

### 用法

1. natfrp 控制台建一条 **TCP 隧道**，本地地址 `127.0.0.1`，本地端口填某个实例的游戏端口
   （面板「内网穿透」抽屉里会列出所有实例端口，照着抄）；
2. 面板顶栏「内网穿透」→ 粘贴**访问密钥**（控制台 → 用户信息）与**隧道 ID**（数字；
   多条隧道用英文逗号分隔，如 `123456,234567`）→ 保存；
3. 点「启动」，日志里出现 `使用 >>xxx.natfrp.cloud:端口<< 连接你的隧道` 即成功；
   面板会把 `>>…<<` 里的地址单独提到状态区。勾「随节点自动启动」，之后开机自启。

启动参数就是 natfrp 文档里的 `<访问密钥>:<隧道ID>`，等价于 `frpc -f <token>:<tunnel>`，
**不生成 frpc.ini**，少一份要维护的文件。

### 凭据怎么处理

面板是免鉴权的（同网段谁都能开），所以**访问密钥绝不回传给前端**：

- `GET /api/tunnel` 只返回 `has_token` 与掩码预览（前 4 / 后 4 位），要改就整条重填；
- 保存时 `token` 留空表示「不修改」，另有 `clear_token` 显式清空；
- 落盘 `tunnel.json` 权限 `0600`（应用私有目录本身已隔离，这是第二层）；
- 日志里也只出现掩码。

### 接口

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/tunnel` | 状态 + 隧道 + 实例端口表 + 最近 30 行日志 |
| POST | `/api/tunnel/config` | 保存（`token` / `tunnel` / `autostart` / `clear_token`） |
| POST | `/api/tunnel/start` | 启动 frpc |
| POST | `/api/tunnel/stop` | 停止 |
| GET | `/api/tunnel/log?since=N` | 增量日志（2 秒轮询） |

### 边界

- 只跑**一个** frpc 进程，但 `-f` 支持逗号分隔的多个隧道 ID（`<token>:<id1>,<id2>`），
  因此可以同时映射多个实例端口；更复杂的代理组请自行改用 `frpc.toml` 模式；
- natfrp 需要注册与实名认证，隧道的带宽/线路由服务商决定，客户端只负责连接；
- 进程退出不自动重启：密钥错、隧道被停用这类问题重启也没用，只会在日志里刷屏；
  natfrp 客户端自己带断线重连，网络抖动不需要我们插手；
- frpc 版权归 natfrp / fatedier/frp 项目，此处仅随包分发官方构建；
- 未上真机：frpc 在 Android 上的实际连通性、后台被杀后的恢复行为都需要实测。

## 六·十八、0.5.7：搭建失败真因、CPU 测不出、说明文字占屏

三个问题，两个是「看起来是 A，其实是 B」。

### 1. 在线搭建 96% 失败：不是网络，是我自己的白名单

日志里每一行下载都是同一个错：

```
下载 https://maven.fabricmc.net/... 失败（HTTP 400）：dest 非法或超出应用私有目录
```

实例建在 `/storage/emulated/0/MCNode/server-1795920739`（0.5.3 起的「自定义存放路径」），
而下载桥 `NetBridge.safeDest` 只认 `getFilesDir()` 这一个根——**所有依赖和 server.jar 的落盘
请求全被自己挡在 400**。于是 server.jar 缺失，最后的校验自然报「未找到官方原版 server.jar」，
进度条卡在 96%。

更糟的是连锁反应：预下载失败后交给 Installer 自带的 `-downloadMinecraft`，它会去拉
`launchermeta.mojang.com`，而这个域名在部分网络下 TLS 直接被重置（日志里的
`SSLHandshakeException: Remote host terminated the handshake`），于是必然失败。

修法两条：

- **下载桥放开到三个根**：应用私有目录、应用外部私有目录、`/storage/emulated/0`（与面板里
  创建实例时允许的存放位置完全一致），仍然做 `..` / 反斜杠 / canonical path 校验，不是无脑放开；
- **server.jar 双源**：官方 `piston-data` 优先；失败则换 BMCLAPI 镜像，**下载后仍用 Mojang
  官方清单里的 SHA-1 校验**，哈希对上才落盘，对不上直接删除。拿不到官方哈希时（清单本身
  拉不动）退化为 ZIP 结构 + 体积校验，并在日志里注明「无官方哈希对照」。

预下载成功后不再给 Installer 传 `-downloadMinecraft`，整条链路不碰 Mojang 的 TLS 端点。

### 2. CPU 占用一直「测量中」

原因：`ready` 只在「上一次采样存在且这轮 `/proc/stat` 能读出更大的计数器」时才为真。
如果 `/proc/stat` 读不到（定制 ROM 的 SELinux 常拦这个文件），`cpu_total` 恒为 0，
`ready` 就永远是 `false`，面板永远显示「测量中…」——**一个永远不会好的状态，还不告诉你为什么**。

现在：

- 把文件读取与解析分开，**失败原因写进接口**（`cpu.error`）和界面（「读取失败：Permission denied」）；
- `/proc/stat` 不可用时退化为 **1 分钟负载 / 核数** 的估算，`cpu.source=loadavg`，界面显示
  `≈37.5%（8 核 · 负载估算）`——估算就说估算，不冒充实测；
- 核数在 `/proc/stat` 缺失时从 `/sys/devices/system/cpu/possible` 或并行度读，不写死；
- 两个都读不到时 `source=none`，界面直说读不了，而不是一直转圈。

### 3. 说明文字占屏 + 排版

文件管理那条说明有 500 多字，在手机上直接把列表挤到屏幕外。现在：

- 所有说明类文本走统一入口：**超过 150 字自动折叠**，只留一行「…（点击展开，共 N 字）」，
  静态写死在 HTML 里的两条（文件管理、内网穿透）也改成了 `<details>`；
- 新增 `@media (max-width: 640px)`：顶栏按钮缩小、局域网地址单独占一行、抽屉内边距收紧、
  文件行允许换行、日志区改 `vh` 高度；
- 新增 `@media (max-height: 560px)` 处理横屏：压缩纵向留白，进度条变细。

### 边界

- CPU 为**估算**时（`source=loadavg`）只是趋势参考，不是核心利用率；真机上 `/proc/stat`
  是否可读由 ROM 决定，面板会如实标注；
- 镜像源只作为备用，且必须通过官方 SHA-1；若清单也拉不到，才会降级为结构校验；
- 版本 `0.5.7` / `versionCode 29`；仍未上真机。

## 六·十九、0.5.8：在面板里登录并创建隧道

0.5.6 只做到「填隧道 ID 启动 frpc」——隧道仍得先去 natfrp 网页建。这版把
natfrp 开放 API v4 接进来，**登录（用访问密钥）→ 看隧道 → 现建一条 → 直接启动**全在面板里完成。

### 为什么用访问密钥而不是账号密码

natfrp 的开放 API 本身就是 Bearer 鉴权：

```
Authorization: Bearer <访问密钥>
GET  https://api.natfrp.com/v4/user/info     账号、流量
GET  https://api.natfrp.com/v4/tunnels       隧道列表
GET  https://api.natfrp.com/v4/nodes         节点表（含 flag 位）
POST https://api.natfrp.com/v4/tunnels       新建隧道（表单）
```

访问密钥是官方给程序用的凭据，本来就在「用户信息」页复制给启动器。**不碰账号密码**，
就不用在本机保存第二个更敏感的东西；即使泄露，用户也能在 natfrp 后台一键重置。

### 面板里能做什么

| 操作 | 说明 |
|---|---|
| 读取账号 | 昵称、是否实名、今日流量、剩余流量、隧道数量上限 |
| 隧道列表 | 名称 / ID / 类型 / 本地端口 / 远程地址 / 在线状态，点一下即选用并保存 |
| 新建隧道 | 名称 + 节点下拉 + 本地端口；固定 TCP、本地地址 `127.0.0.1`、远程端口由官方分配 |
| 节点筛选 | 只列 `flag & ALLOW_CREATE` 且非 `OFFLINE` 的节点，标注国内/海外与带宽 |

新建成功后自动把新隧道 ID 写进配置，点「启动」即可，不用再回网页复制 ID。

### 技术上怎么走通的

节点是零依赖 Rust，没有 TLS；App 侧本来就有个本地下载桥。这版给桥加了三个参数：

```
/json?url=<目标>&auth=<访问密钥>&method=POST&body=<已编码的表单>
```

- 仍然只监听 `127.0.0.1`，白名单新增 `natfrp.com`（`api.natfrp.com` 走 suffix 匹配）；
- 令牌只出现在回环请求的查询串里，**不进日志、不写配置文件以外的地方**；
- 隧道名来自远端，前端一律用 `textContent` 渲染，不拼 `innerHTML`。

### 边界

- 只建 **TCP** 隧道。HTTP/HTTPS 隧道要先绑域名解析，流程完全是另一套，本版不做；
- 不支持编辑/删除/迁移隧道——这些在网页上做更稳妥，误删一条隧道会直接断掉公网入口；
- 节点可用性只看 `ALLOW_CREATE` / `OFFLINE` 两个 flag，没有做实时负载排序；
- 账号需要实名认证才能建隧道，面板会显示「未实名」提示；
- 版本 `0.5.8` / `versionCode 30`；仍未上真机。

## 六·二十、0.5.9：应用名改为「MC Node 面板」

桌面图标与系统任务列表里原来的名字是 `MC Node · Rust 服务器`，跟面板里显示的 `MC Node 面板`
不一致，看着像两个东西。这版统一成一个：

| 位置 | 改前 | 改后 |
|---|---|---|
| 桌面图标 / 应用信息 | `MC Node · Rust 服务器`（`@string/app_name`） | `MC Node 面板` |
| 通知渠道名 | `MC Node` | `MC Node 面板` |
| 常驻通知标题 | `MC Node` | `MC Node 面板` |
| 面板网页标题 / 顶栏 | `MC Node 面板` | 不变（本来就是） |

只动了 `android-app/res/values/strings.xml`、两个 Java 里的通知文案，以及清单里的版本号；
`versionName 0.5.9` / `versionCode 31`，与 0.5.8 同签名，可直接覆盖升级（原有实例、存档、
隧道配置都不受影响，包名 `com.mcserver.node` 未变）。

> 名字里带空格和中文按 UTF-8 存进 `resources.arsc`，`aapt2` 编译无障碍；桌面图标下如果被系统
> 截断成「MC Node 面…」，那是启动器的显示宽度限制，不是打包问题。

## 六·二十一、0.6.0：老版本搭建失败的真凶 + 穿透自启 / 自动登录

### 1. 为什么 1.21.8 及以下搭不起来

先把事实摆出来（Mojang 版本 json 实测）：

| 游戏版本 | 依赖库数 | 官方 Java |
|---|---|---|
| 1.21.8 | 113 | 21 |
| 1.21.9 | 115 | 21 |
| 26.3 | 114 | 25 |
| 1.20.1 | 88 | 17 |
| 1.16.5 | 57 | 8 |

而 1.21.8 与 26.3 走的是**同一份安装器、同一套依赖下载流程**（本机对比：两者都只预下载 7 个 Fabric 库，
`fabric-server-launch.jar` 都是 639 字节、清单里 Class-Path 结构完全一致）。唯一的变量是
`java_version_for_game()` 选出来的 JRE：1.21.8 → 21，26.3 → 25。

老实现只检查 `jre_ready()`——`libjvm.so` 与 `libz.so.1` 两个文件在就算"就绪"，**从没验证过 JVM 到底能不能起来**。
JRE 21/17 只要解压不完整、被系统限制执行、或依赖库缺失，`run-java` 子进程会直接死掉，
Installer 拿不到产物，最后统一报"搭建失败"。

### 2. 现在的做法：先自检，再搭建

- **探针**：用随包 installer 的 CLI 主类当探针（不带参数时它只打印
  `Loading Fabric Installer: 1.1.2` 然后退出 0，不联网、不写实例目录），
  但它会完整走一遍 `dlopen libjvm.so → JNI_CreateJavaVM → 调用主类`，
  正是真机会挂的那一段。成功时顺带把真实 `java.version` 记进日志。
- **自动降级**：首选官方要求的版本，起不来就按 `首选 → 25 → 21 → 17` 依次换，
  用第一个真能起来的；换了版本会在日志里明确写"官方推荐 X，本机改用 Y"。
- **全部失败**才报错，并把每个 JRE 的具体失败原因（退出码 / dlopen / JNI 报错）列出来。
- 搭建失败文案也补上了"本次使用的 Java N"，下次一眼能看出是环境问题还是网络问题。

### 3. Java 版本映射按 Mojang 版本 json 修正

| 游戏版本 | 0.5.9 及以前 | 0.6.0 |
|---|---|---|
| 1.17 ~ 1.20.4 | 21 | **17**（1.17 官方 16，随包最接近 17） |
| 1.20.5 ~ 1.21.11 | 21（1.21.9+ 给 25） | **21** |
| 26.x | 25 | 25 |

1.16.5 及以下官方要 Java 8，本工程不随包 8，只能用 17，部分版本仍可能跑不起来——面板会在日志里提示。

### 4. 内网穿透：启动 App 就连接，登录一次以后自动登录

- `autostart` 缺省值改成 **true**（旧配置没写这个字段也会自启），面板勾选框默认勾上，
  文案改成「启动 App 时自动连接（推荐）」。显式取消勾选仍会写 false，不会被强行打开。
- 自启改成后台线程重试：首次立即试，失败后每 12 秒再来一次，共 6 次。
  手机刚开机还没拿到网络时不会再"一次失败就再也不起"。
- 保存访问密钥后自动读取账号（等于登录一次）；之后每次打开「内网穿透」抽屉都用
  已保存的密钥自动带出账号、隧道列表与节点，不用重填。按钮改叫「刷新账号与隧道」。
  密钥仍然只存本机、只回显掩码。

> 版本 `0.6.0` / `versionCode 32`；仍未上真机。如果 1.21.8 还是失败，
> 把搭建日志里 `Java 17/21/25 自检…` 那几行发我，就能直接定位是哪个 JRE 起不来。

## 六·二十二、0.6.1：内网穿透改成官方 App 的三页式（隧道 / 日志 / 设置）

0.5.8 把「登录 + 建隧道」搬进了面板，但界面还是一张长表单。这版按 SakuraFrp 官方 App
的布局重做，抽屉里分成三个标签：

### 隧道

- 顶部是状态条（运行中 / 已连接 / 公网地址 / 上次退出原因），下面是**隧道卡片**：
  名称、备注、节点（含国内/海外）、`远程端口 → 127.0.0.1:本地端口`、协议标签、
  右上角一个开关。开关直接控制这条隧道启停，逻辑与官方 App 一致。
- 卡片数据优先用 natfrp API 返回的真实隧道（名称/备注/端口都由远端给），
  没登录时退化成「隧道 #123456」，仍可开关。
- 「新建 TCP 隧道」折进一行 `<details>`，不再常驻占屏。

**开关怎么生效**：frpc 是 `frpc -f 密钥:隧道ID1,隧道ID2` 一次拉起多条隧道，没有单隧道子进程。
所以关掉一条时，把启用集合重写成新的 ID 列表并**重启 frpc**（其余隧道会重连几秒），
全部关掉则停掉 frpc。启用集合写进 `tunnel.json` 的 `enabled` 字段，
随 App 自启时按它恢复——不会出现「关掉的隧道下次自己又起来」。

### 日志

- 每行 `HH:MM:SS 级别 内容`，级别由内容判定：错误（失败 / error / failed）标红，
  警告标橙，其余灰色；等宽字体、深色底，和官方 App 的日志页一个思路。
- 新增「自动滚动」开关与「清空显示」，最多保留 600 行。

### 设置

| 项 | 行为 |
|---|---|
| 账号卡 | `#ID 昵称` + 实名徽标 + 用户组 / 今日流量 / 剩余流量 / 隧道上限 |
| 访问密钥 / 隧道 ID | 与原来一致，密钥只回显掩码，留空不修改 |
| 退出登录 | 清空本机密钥（`clear_token`），账号卡回到未登录态 |
| 刷新节点列表 | 重新拉账号、隧道、节点 |
| 深色模式 | 复用顶栏那套三态主题（跟随系统 / 浅色 / 深色），右侧显示当前状态 |
| 申请电池优化豁免 | 真跳系统「忽略电池优化」页面，减少后台被冻结 |
| 隧道启动成功通知 | 连接成功后发一条系统通知（含公网地址），可关 |
| 检查更新 | 打开 GitHub Releases 页 |

App 侧为此加了一个**极小的宿主桥** `MCNodeHost`，只暴露三个动作：`notify`（发通知）、
`openUrl`（开链接）、`requestIgnoreBattery`（跳电池优化设置），不碰文件、不碰令牌；
清单新增 `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS` 权限。通知复用常驻通知的渠道，id 用 2，
不会顶掉前台服务那条。

### 接口变化

```
POST /api/tunnel/toggle   {"id":"123456","on":true}   # 单条隧道开关
GET  /api/tunnel          -> 新增 ids[]（全部）与 enabled[]（已启用）
GET  /api/tunnel/log      -> 每行多 ts（Unix 秒）与 level（I/W/E）
POST /api/tunnel/config   -> 可传 enabled: ["123","456"]
```

### 边界

- 仍是**单个 frpc 进程**：关一条隧道会让其余隧道重连（官方 App 是每条隧道一个进程，
  这版没往那个方向改，改动面太大且实测收益有限）；
- 不做每隧道流量统计——`frpc` 命令行不输出这些数字，官方 App 是走它自己的协议拿的；
- 版本 `0.6.1` / `versionCode 33`，仍未上真机验证。

## 六·二十三、0.6.2：隧道卡片加「删除」

0.6.1 的隧道卡片只能开关，删隧道还得回 natfrp 网页。这版把删除做进卡片。

- 卡片右下角 **删除** 按钮（红色描边）。点了先弹二次确认，明确写「会在 natfrp 账号上真正删除，
  隧道 ID 作废、无法恢复」——这一步不可撤销，不敢做成静默操作。
- 执行顺序是 **先远端、后本地**：调用 `POST {API_BASE}/tunnel/delete`（natfrp 开放 API v4，
  表单 `ids=<id>`，最多 10 条），只有返回的 `deleted[]` 里确实有这条 ID，才动本地
  `tunnel.json`；远端没删成功就原样保留，避免面板显示"已删除"、网页上却还在。
- 本地同步：从 `tunnel` 与 `enabled` 两个列表里一起摘掉；如果这条正启用着，按剩余集合重启
  frpc；一条不剩就整体停掉。
- 失败会分清是哪种：`failed[]` 里有它（已标记删除但 frpc 没踢下线，稍后会自己消失）、
  返回里没有它（被锁定 / 已删除 / 不属于该账号）。

顺带按 natfrp 的《公开游戏服务器穿透限制》补了提示：新建隧道时节点名会标出 `· 多线`
（`flag & 2048`），表单下方写明「公开游戏服务器只能选多线节点，否则可能被封号；小群熟人联机不受限」。

接口：`POST /api/tunnel/remote/delete  {"id":"123456"}`。

> 版本 `0.6.2` / `versionCode 34`；仍未上真机验证。

## 六·二十四、0.6.3：取消手填隧道 ID，只用访问密钥登录

照截图那样，「设置」里的**隧道 ID 输入框去掉了**。现在整个账号体系只认访问密钥：

- 保存密钥后立即调 `GET {API_BASE}/tunnels`，把账号下**所有隧道 ID** 写进本地
  `tunnel` 与 `enabled`，用账号真实列表覆盖旧的手填 ID（账号是唯一来源，不再有两处数据打架）。
- 原来的手填配置不会坏：旧配置如果只有密钥、隧道 ID 为空或过期，`GET /api/tunnel/remote`
  时会自动补同步一次。
- 面板「隧道」页的卡片照常列出这些隧道，用开关挑要启用的；「设置」里那一行改成提示
  「已从账号读取 N 条隧道：…」。
- 在面板里新建隧道后，新 ID 会并入启用集合并让 frpc 按新集合重起，也不用再手动填。

保存配置时若读取隧道失败（比如网络断了），密钥仍然会留下，只是给一条明确提示——
下次打开抽屉会自动重试。

> 版本 `0.6.3` / `versionCode 35`；仍未上真机验证。

## 六·二十五、0.6.4：新建隧道时按等级区分节点

照截图把「新建 TCP 隧道」里的节点选择改成官方 App 那种分栏，不再是一长条下拉：

- 顶部是**等级标签页**：普通节点 / 青铜节点 / 白银节点 / 黄金节点 / 铂金节点 / 钻石节点
  （按natfrp 节点接口的 `vip` 字段 0~5 生成，账号里没有的档位不显示，其他值显示 `VIP N 节点`）。
- 右上角 **「只显示使用中的节点」** 开关：勾上以后只列当前账号已有隧道在用的节点，
  方便在固定节点上再加一条；取消勾选显示全部。
- 节点条目显示名称、是否「使用中」、是否「可公开游戏」（`flag & 2048`）、国内/海外、
  带宽、节点说明与 host；点一下选中，创建表单用隐藏字段记住所选 ID。
- 「新建 TCP 隧道」这一块默认展开（`<details open>`），不用再点一下标题。
- 后端在 `GET /api/tunnel/remote` 的节点数据里补了 `vip` / `host` / `description` /
  `in_use` / `public_game` 字段，前端按这些分栏与过滤。

> 版本 `0.6.4` / `versionCode 36`；仍未上真机验证。

## 六·二十六、0.6.5：新建实例支持极限模式

新建实例的「游戏模式」下拉以前只有 survival / creative / adventure / spectator，
缺了极限模式。现在加了 `hardcore（极限模式 · 死亡即旁观）`，四个普通模式也顺手标了中文。

**为什么不能直接写 `gamemode=hardcore`**：Java 版服务端根本没有这个合法值。
极限模式是独立开关，正确写法是：

```properties
gamemode=survival
difficulty=hard
hardcore=true
```

所以加了 `fabric::game_mode_parts()` 做归一化，三处创建链路统一走它：

| 引擎 | 落盘方式 |
|---|---|
| Fabric / Java | `server.properties` 写 `gamemode=survival` + `hardcore=true`，难度强制 hard |
| Pumpkin（Rust） | `pumpkin.toml` 的 `default_gamemode="Survival"` + 顶层 `hardcore=true` |
| Horizon 26.3 | `server.properties` 同上，`pumpkin.toml` 也保留 hardcore 覆盖 |

已有的「设置」页 schema 里本来就有 `hardcore` 布尔项，所以创建后还能在那里单独开关。
面板的实例元数据仍记 `hardcore`，方便识别这是极限模式的实例。

> 版本 `0.6.5` / `versionCode 37`；仍未上真机验证。

## 六·二十七、0.6.6：玩家概览（在线人数 + 在线时长 / 死亡次数）

实例卡片「管理与文件」里多了一个 **玩家** 按钮，打开抽屉看两件事：

### 在线人数

- 从服务端日志里的加入/离开事件重放当前在线名单，显示 `在线 N / 上限 M` 和玩家名，
  每 5 秒自动刷新；实例停止后在线数归零，不会把上次运行的残留状态继续显示成在线。
- 只认典型文案（`joined the game` / `left the game` / `joined the server` / `kicked` 等），
  尽量不把聊天内容误判成上线。
- 还没产生 stats 的新玩家照样出现在在线名单里（单列一栏）。

### 玩家数据

直接读存档里的 `world/stats/<uuid>.json`，不装 Mod、不改服务端：

| 指标 | 来源 |
|---|---|
| 在线时长 | `minecraft:play_time`（tick ÷ 20），自动换算成「X 天 Y 小时」 |
| 死亡次数 | `minecraft:deaths` |
| 击杀生物 / 击杀玩家 | `minecraft:mob_kills` + `minecraft:killed` / `minecraft:player_kills` |
| 挖掘 / 放置 / 合成方块 | `minecraft:mined` / `placed` / `crafted` 分类求和 |
| 行走距离 | `walk_one_cm` + `sprint_one_cm` + `crouch_one_cm` + `swim_one_cm` + `fly_one_cm`，换算 km |
| 跳跃 | `minecraft:jump` |

玩家名从 `usercache.json`、`whitelist.json`、`ops.json`、`banned-players.json` 里按 UUID 匹配，
都没有就显示 UUID 前 8 位。世界目录按 `server.properties` 的 `level-name` 找，找不到再退回 `world`。

**局限**： stats 是服务端写盘才更新的，玩家刚下线时数字可能还差最后一次写盘；
日志只回看尾部 4 MB，单个 stats 文件上限 4 MB，最多展示 200 名玩家。

接口：`GET /api/instances/<id>/players`。

> 版本 `0.6.6` / `versionCode 38`；仍未上真机验证。

## 六·二十八、0.6.7：修「CPU 一直测量中」

真机上这块卡住通常不是算不出来，而是**根本没走到计算那一步**。旧逻辑有两个死结：

1. **第一次请求没有上一轮样本** —— 只能返回 `ready=false`，前端一直显示「测量中…」；
2. **/proc/stat 计数器在几次轮询间不动**（部分定制 ROM / 深睡状态）—— 旧代码要求
   `cpu_total > prev.total` 才算成功，不满足就继续 `ready=false`，同样是永远「测量中」。

现在改了：

- 首次采样（或距上次超过 60 秒）**原地补采一次**，间隔 300ms，首屏就能出真实百分比；
- 计数器没变化时不再卡住：有 `/proc/loadavg` 就按负载估算并标 `source=loadavg` + `≈`，
  连 loadavg 也失败就明确显示 0% 加说明，而不是「测量中」；
- 接口新增 `cpu.note` 与 `cpu.stat_total`，面板把原因直接写在数字后面：
  计数器未变化、采样间隔过短、/proc 被 ROM 拦了，都能一眼看出来；
- 采样间隔门槛从 200ms 降到 150ms，配合 300ms 补采。

**如果还是看不到数字**，请看面板 CPU 那行显示的到底是：
「测量中…」/「读取失败：<原因>」/「≈X%」/「X% · 计数器未变化」——
把那行文字发我，就能定位是 ROM 拦了 `/proc/stat`，还是别的环节。

> 版本 `0.6.7` / `versionCode 39`；仍未上真机验证。

## 六·二十九、0.6.8：CPU 被 ROM 拒读的三条兜底

截图里的真因终于明确了：**`Permission denied (os error 13)`** —— 这台手机的 ROM
把 App 进程读 `/proc/stat` 和 `/proc/loadavg` 都拒了（SELinux），
不是差分算法的问题。0.6.7 的判断没错，但只解决「没样本」和「计数器不动」，
解决不了「文件根本打不开」。

这版加了三条兜底，按可用性自动选择：

1. **Java 层镜像**：App 每 1 秒尝试读 `/proc/stat` 与 `/proc/loadavg`，
   写入节点目录的 `cpu-stat.txt` / `cpu-loadavg.txt`；节点读不到 proc 时改读这两个文件。
   如果 Java 也被拒，会把 `ERROR: …` 原文写进文件，面板能看到具体异常。
2. **进程合计估算**：如果 `/proc/<pid>/stat` 对 App 可见（聚合的 `/proc/stat` 却不可见），
   就把所有可见进程的 jiffies 之和做差分，除以「核数 × 100Hz × 间隔秒数」得到占用率，
   标 `source=procs`、界面显示 `≈X% · 进程合计估算`。
3. **保留负载估算**：`/proc/loadavg` 可用时仍按负载 ÷ 核数估算，标 `source=loadavg`。

接口新增 `cpu.proc_visible`（可见进程数）与更详细的 `cpu.note`。
三种来源都不是「实测聚合计数」，界面一律带 `≈`，不会把估算冒充实测。

如果这版仍显示「读取失败」，说明这台 ROM 连 Java 层和 `/proc/<pid>/stat` 都拦了——
那就是系统层面的限制，面板做不到系统级 CPU 占用，只能显示节点/服务端进程的 CPU
（`node_percent` / `java_percent`，它们走 `/proc/<pid>/stat`）与 RAM、存储。

> 版本 `0.6.8` / `versionCode 40`；仍未上真机验证。

## 六·三十、0.6.9：控制台与玩家提到实例列表

实例卡片原来把「控制台」「玩家」塞在两组按钮里，要往下翻才看得到。现在把这两个
**查看类入口拆出来**，在卡片顶部（实例名/状态/端口下面）单独占一行，两个按钮等宽，
打开实例列表就能直接点。运行控制组只留启动/停止/重启/日志，管理与文件组只留
文件/设置/备份/配置同步/白名单/Mods（Fabric 另有在线搭建、启动文件、兼容修复）。

> 版本 `0.6.9` / `versionCode 41`；仍未上真机验证。

## 七、0.7.0：控制台与玩家内容直接铺在实例列表

0.6.9 只是把两个按钮提到卡片顶部，点开还是抽屉。这版改成**内容直接展开在卡片里**：

- 点「控制台」→ 卡片内展开一块**实时控制台**（2 秒轮询、最多保留 80 行），
  带命令输入框（回车或点「发送」，走 `POST /api/instances/<id>/console` 的 `line` 字段），
  底部还能点「打开完整控制台 ↗」回到原来的独立抽屉。
- 点「玩家」→ 卡片内展开**在线人数 + 每个玩家的紧凑统计行**
  （时长 / 死亡 / 击杀 / 挖掘 / 距离），底部「打开玩家详情页 ↗」进完整抽屉。
- 再点一次同一个按钮就收起；打开另一个实例的面板时会自动收起上一个，避免多个轮询同时跑。

> 版本 `0.7.0` / `versionCode 42`（按 0.6.9 → 0.7.0 的命名规则进位）；仍未上真机验证。

## 七·一、0.7.1：控制台页改成侧边导航排版

参考截图那套布局，点「控制台」不再弹抽屉，而是进入一个独立的**控制台页**：

- **左侧导航**：服务器列表 / 控制台 / 文件管理 / 备份管理 / 玩家管理 / 配置同步 / 白名单 / Mods / 内网穿透。点其它项照常打开对应抽屉，「服务器列表」返回实例页。手机窄屏时侧栏自动变成横向滚动条。
- **信息头卡**：服务器名 + 在线徽标、游戏地址、服务器 ID、引擎与版本，右侧启动 / 重启 / 停止。
- **三张资源卡**：CPU 当前负载、已用内存、已用存储，数据来自 `/api/metrics`；CPU 为估算值时带 `≈`。
- **大控制台**：深色等宽日志区，按时间着色（INFO 蓝 / WARN 橙 / ERROR 红），顶部显示在线人数与「清空」，底部命令输入框（回车发送，走 `line` 字段）。
- 日志 1.2 秒轮询、最多保留 200 行；资源与在线人数每 4 轮刷一次。

原来的控制台抽屉代码保留但不再从这个入口进入；实例卡片里的「打开完整控制台 ↗」现在也进这个页面。

> 版本 `0.7.1` / `versionCode 43`；仍未上真机验证。

## 七·二、0.7.2：控制台与玩家在实例列表常驻铺开

0.7.0 的卡片内面板要点按钮展开、再点收起，0.7.2 改成**全部常驻展示**：

- 每个实例卡片固定铺开两块内容：**控制台·实时**（深色日志 + 命令输入框）与
  **玩家·在线与统计**（在线人数 + 每个玩家的时长/死亡/击杀/挖掘/距离）。
- 顶部的「控制台」「玩家」按钮不再切换显隐，改成**一键滚动定位**到对应区域。
- 所有实例同时轮询（2 秒一轮），日志最多留 80 行；实例列表重绘时用
  `inlineCache` 保住日志游标与已有内容，不会一刷新就清空。
- 每块底部仍保留「打开完整控制台 ↗」「打开玩家详情页 ↗」进独立页面。

> 版本 `0.7.2` / `versionCode 44`；仍未上真机验证。

## 七·三、0.7.3：CPU 兼容更多机型 + 新建实例弹窗 + 控制台页贴近参考图

### 1. CPU 读取被 ROM 拒绝时的更多兜底

你那台机器回的是 `ERROR: java.io.FileNotFoundException: /proc/stat: open failed: EACCES`，
说明 **Rust 与 Java 两层都被 SELinux 拦了**。这版在原有 `/proc/stat`、负载估算、
可见进程合计之外又加了三条不依赖 `/proc/stat` 的来源：

| 来源 | 做法 | 界面标注 |
|---|---|---|
| `system` | Java 反射尝试 `ActivityManager.getProcessCpuTime()` 等系统接口，拿系统累计 CPU 时间差分 | `≈X% · 系统接口` |
| `app` | `android.os.Process.getElapsedCpuTime()`（App 自身 CPU 时间，单核口径） | `≈X% · App 进程` |
| `pressure` | `/proc/pressure/cpu` 的 `some avg10` | `≈X% · CPU 压力`（明确不是占用率） |

Java 每 1 秒把 CPU 时间、核数、压力值镜像到节点目录，节点侧按需读取。
所有非实测来源都带 `≈`，并在 `cpu.note` 里写明口径；全部失败时也只留一句
「该 ROM 禁止 App 读取 CPU 数据」，不再把一长串 Java 异常直接怼到面板上。

### 2. 新建实例

- 入口移到最上面的总览里，和「运行中」并排：`+ 新建实例`
- 创建表单改成**独立弹窗**（宽屏居中、窄屏自适应、可滚动），创建成功后自动关闭

### 3. 控制台页视觉

按你发的参考图补了毛玻璃卡片、渐变背景、绿色「在线」徽标、启动/重启/停止三色按钮，
日志行加了 `[日 志] [警 告] [错 误]` 等级列，头部补上「运行时间」。

> 版本 `0.7.3` / `versionCode 45`；仍未上真机验证。

## 七·四、0.7.4：按钮与卡片同尺寸，日志和玩家不再截断

按截图反馈调整两处：

- **「+ 新建实例」按钮**和「实例总数」「运行中」放在同一排网格里，**宽度、高度保持一致**
  （`width:100%`、`min-height:66px`），不再靠右悬空一小块。
- **完整控制台与玩家数据全部铺开、不再折叠**：
  - 实例卡片内控制台与独立控制台页都把拉取上限从 80 行提到 800 行，并去掉
    「只保留 80 / 200 行」的裁剪和固定高度滚动条，日志有多少显示多少；
  - 后端玩家列表去掉 200 人上限，账号下所有有统计数据的玩家都会显示。

> 版本 `0.7.4` / `versionCode 46`；仍未上真机验证。

## 七·五、0.7.5：CPU 分母按手机识别核数，控制台高度固定

- **CPU 分母**：核数优先用 Java 层 `Runtime.availableProcessors()` 从手机读到的值
  （镜像到 `cpu-cores.txt`），其次才用 `/proc/stat` 里的 cpuN 行数或并行度推测。
  所以 `X% / (核数×100)%` 的分母始终跟这台手机对得上，不会因 ROM 拦截 procfs
  而变成错的核数。
- **控制台大小固定**：日志区恢复固定高度（实例卡片内 220px、控制台页 58vh、
  窄屏 48vh），内容超出时内部滚动。**日志仍然是全量的**（拉取上限 800 行，
  不再裁剪），只是显示区域不再随日志无限拉长。
- **修实例卡片面板停在「连接中…」**：卡片创建后立刻拉一次控制台/玩家数据，
  不再只等 2 秒定时器；暂无日志时改成明确文案「服务端暂无日志输出，等待中…」，
  请求失败直接显示具体错误，不再无限停在「连接中…」。

> 版本 `0.7.5` / `versionCode 47`；仍未上真机验证。

## 七·六、0.7.6：去掉多余入口，界面按屏幕自适应

- 实例卡片顶部的「控制台」「玩家」两个大蓝按钮，以及底部的
  「打开完整控制台 ↗」「打开玩家详情页 ↗」两个链接**都去掉了**——
  内容本来就常驻全部铺开，这些入口纯属多余。
- **响应式适配**：
  - 主内容区由固定 1000px 改成 `width:100% + max-width:1440px + clamp()` 内边距，
    宽屏充分利用空间、窄屏不溢出；
  - 手机上「实例总数 / 运行中 / + 新建实例」**仍然三项并排**
    （三列等宽，缩小 padding 和字号），不再把新建按钮挤到下一行；
  - 卡片内命令框在极窄屏自动换行；
  - 控制台日志区放大：卡片内 420px（窄屏 320px），比之前的 220px 多一倍的可见行数；
  - 日志超过 **60000 字符**自动只保留最新部分（自动覆盖，不会无限增长），
    标题栏加了「清理」按钮，调用 `/console/clear` 手动清空。

> 版本 `0.7.6` / `versionCode 48`；仍未上真机验证。

## 七·七、0.7.7：侧边导航升为全站主导航

截图里那套侧边导航现在不再是「控制台页专属」，而是**全站主导航**：

- 桌面端固定在左侧（168px），主内容区自动右移；窄屏（≤900px）收进抽屉，
  顶栏点「☰ 导航」滑出（224px / 78vw 上限）。
- 导航项：服务器列表 / 控制台 / 文件管理 / 备份管理 / 玩家管理 / 配置同步 /
  白名单 / Mods / 内网穿透。点「服务器列表」回到实例页，点「控制台」进入
  独立控制台页（没选实例时自动取第一个），其余项直接打开对应抽屉。
- 原控制台页里的那份侧栏不再重复显示。

> 版本 `0.7.7` / `versionCode 49`；仍未上真机验证。

## 七·八、0.7.8：侧边栏承载全部入口

- 侧边栏补齐所有常用入口：**服务器列表 / 控制台 / 资源监测 / 新建实例 / 文件管理 /
  备份管理 / 玩家管理 / 配置同步 / 白名单 / Mods / 内网穿透 / 切换主题 / 刷新数据**。
- 「查看哪个点哪个」：侧栏常驻不动，主内容区响应式切换，抽屉覆盖在内容区上，
  不会挤掉侧栏。窄屏（≤900px）侧栏收进抽屉，顶栏「☰ 导航」一键展开。

> 版本 `0.7.8` / `versionCode 50`；仍未上真机验证。

## 八、0.8.0：主界面 / 服务器列表 / 服务器详情三层重排

按截图重新梳理导航层级：

- **侧边栏只留四项**：服务器列表 / 内网穿透 / 切换主题 / 刷新数据。
- **「服务器列表」是首页**：标题栏带「+ 新建服务器」，下面列出所有服务器；
  点某台服务器的标题行进入它的详情页。
- **服务器详情页**：沿用控制台页那套（信息头卡 + 运行控制组 + CPU/内存/存储三卡 +
  大控制台 + 玩家统计），其中**运行控制组**单独成排：启动 / 停止 / 重启 / 日志，
  对应截图里的四个按钮。侧栏常驻不动，点「服务器列表」返回。

> 版本 `0.8.0` / `versionCode 51`；仍未上真机验证。

## 八·一、0.8.1：详情页管理组与内网穿透整页

- **服务器详情页**在大控制台下面补了一排「管理与文件」：
  文件 / 在线搭建 / 启动文件 / 兼容修复 / 设置 / 备份 / 配置同步 / 白名单 / Mods
  （Fabric 实例才有在线搭建、启动文件、兼容修复三项）。
- **侧栏「内网穿透」改成整页**：点它不再弹抽屉覆盖，而是把穿透面板铺在主内容区
  （侧栏仍固定不动），关闭后回到服务器列表。

> 版本 `0.8.1` / `versionCode 52`；仍未上真机验证。

## 八·二、0.8.2：顶栏瘦身，新建服务器进侧栏

- 顶栏只留品牌、局域网地址和窄屏的「☰ 导航」；「内网穿透 / 主题 / 复制地址 / 刷新」
  四个按钮去掉（这些功能侧栏里都有：内网穿透、切换主题、刷新数据）。
- 「+ 新建服务器」从服务器列表标题栏移到**侧栏**，紧跟在「服务器列表」下面。

> 版本 `0.8.2` / `versionCode 53`；仍未上真机验证。

## 八·三、0.8.3：修复手机端侧边导航排版

窄屏下通用的 `.cp-side` 横排规则误伤了全站侧栏，导致手机上导航项横着摊开、
出现大片空白。现在给 `.app-side.cp-side` 单独覆盖：手机端固定为**竖排全高抽屉**
（宽度 `min(78vw,260px)`），每个导航项整行显示，服务器列表与新建服务器上下排列。

> 版本 `0.8.3` / `versionCode 54`；仍未上真机验证。

## 八·四、0.8.4：手机下拉刷新与悬浮刷新键

- **下拉刷新**：在页面顶部（scrollY=0）手指向下拖，顶部出现「下拉刷新 → 松开刷新 → 刷新中…」
  提示，松手超过 70px 阈值就刷新实例列表、网络状态与资源监测；在侧栏、日志区、
  抽屉内部下拉不会误触发。
- 下拉提示**只有文字**（「下拉刷新 / 松开刷新 / 刷新中…」），不再有蓝色胶囊背景，
  文字颜色跟随当前主题；右下角的悬浮圆形刷新键已去掉。

> 版本 `0.8.4` / `versionCode 55`；仍未上真机验证。

## 八·七、0.8.7：快捷指令、Mods 全文件、模组下载

- 移除实例卡片与管理区的「兼容修复」「配置同步」入口（后端自动隔离与磁盘配置事实来源保留）。
- Mods 页列出 `horizon-mods/` 下**所有文件**：`.hmod` 可启停，其余文件可查看 / 删除；上传仍只收 `.hmod`。
- 文件管理的文件夹改为**双击进入**（仍保留「打开」按钮）。
- 新增「快捷指令」：游戏规则（两个版本段）、快捷指令、环境与世界控制、快捷入口、LuckPerms-(Neo)Forge / Fabric 全局玩家权限；命令类弹窗确认后写入实例控制台。
- 侧栏新增「模组下载」：Modrinth 搜索（加载器 / 版本过滤）、版本选择与安装；下载前选目标实例，并可浏览实例目录选择下载位置。CurseForge 需个人 API Key，面板不内置，按钮标记为不可用。
- 产物 `output/mc-node-0.8.7.apk`，512,416,679 字节，SHA-256 `a7ed4a0733a8517c49b5e23202f58d908c8655491118e47e20f38a40faafd380`。

## 九、许可证

`mc-node`、`android-app`、构建脚本为 MIT；Pumpkin 按其仓库许可证。本项目非官方，与 Mojang / Microsoft 无关。
*（内容由AI生成，仅供参考）*
