//! 0.2.8：Fabric（Java 版）引擎的服务端准备逻辑。
//!
//! Fabric 官方只提供 launcher jar（`/v2/versions/loader/{game}/{loader}/{installer}/server/jar`），
//! 它自带安装器，首次运行才会下载原版 server jar 与 libraries。因此这里只负责：
//! 版本常量、下载地址、jar 落盘位置、eula.txt / server.properties 生成，以及主类探测。

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// 最新稳定版 Loader / Installer（meta API 上的当前值，可被创建请求覆盖）。
pub const DEFAULT_LOADER: &str = "0.20.1";
pub const DEFAULT_INSTALLER: &str = "1.1.2";

/// 0.5.2：离线兜底的 loader / installer 真实版本（按 Fabric Meta 实测数据）。
pub const FALLBACK_LOADER_VERSIONS: &[&str] = &[
    "0.20.1", "0.20.0", "0.19.5", "0.19.4", "0.19.3", "0.19.2", "0.19.1", "0.19.0",
    "0.18.3", "0.18.2", "0.18.1", "0.17.2", "0.17.1", "0.17.0", "0.16.9", "0.16.8",
];
pub const FALLBACK_INSTALLER_VERSIONS: &[&str] = &[
    "1.1.2", "1.1.1", "1.1.0", "1.0.3", "1.0.2", "1.0.1", "1.0.0",
];
/// Rust（Horizon）引擎唯一可用版本。
pub const HORIZON_VERSION: &str = "26.3";
pub const HORIZON_ENGINE: &str = "horizon";
pub const FABRIC_ENGINE: &str = "fabric";
/// Fabric launcher jar 的默认主类（jar 内 MANIFEST 不可解析时的兜底）。
pub const FABRIC_MAIN_CLASS: &str = "net.fabricmc.loader.impl.launch.server.FabricServerLauncher";
pub const FABRIC_LAUNCHER_CLASS_ENTRY: &str =
    "net/fabricmc/loader/impl/launch/server/FabricServerLauncher.class";
/// Fabric 官方 server/jar 实际是 installer，首次运行才安装原版 server 与 libraries。
pub const INSTALLER_SERVER_LAUNCHER: &str = "net.fabricmc.installer.ServerLauncher";

/// 内置兜底版本列表：面板与设备都连不上 meta API 时用它，避免下拉框空白。
/// 0.5.2：兜底列表按 Fabric Meta 实测数据重排。Mojang 已改用年份版本制，
/// 26.4 / 26.3 / 26.2 / 26.1 … 是真实的官方稳定版（26.4 为当前最新），必须排在
/// 1.21.x 前面；此前把 26.x 误当作本项目内部版本号过滤掉，属于错误认知。
/// 离线兜底只放稳定版（快照需要联网拿 Mojang 清单才能装）。
pub const FALLBACK_GAME_VERSIONS: &[&str] = &[
    "26.4", "26.3", "26.2", "26.1.2", "26.1.1", "26.1",
    "1.21.11", "1.21.10", "1.21.9", "1.21.8", "1.21.7", "1.21.6", "1.21.5",
    "1.21.4", "1.21.3", "1.21.2", "1.21.1", "1.21", "1.20.6", "1.20.5", "1.20.4", "1.20.3",
    "1.20.2", "1.20.1", "1.20", "1.19.4", "1.19.3", "1.19.2", "1.19.1", "1.19", "1.18.2",
    "1.18.1", "1.18", "1.17.1", "1.17", "1.16.5", "1.16.4", "1.16.3", "1.16.2", "1.16.1",
    "1.15.2", "1.15.1", "1.15", "1.14.4", "1.14.3", "1.14.2", "1.14.1", "1.14", "1.13.2",
    "1.13.1", "1.13", "1.12.2", "1.12.1", "1.12", "1.11.2", "1.11", "1.10.2", "1.10", "1.9.4",
    "1.9.2", "1.9", "1.8.9", "1.8.8", "1.8", "1.7.10", "1.7.2", "1.6.4", "1.6.2", "1.6.1", "1.5.2",
    "1.5.1", "1.4.7", "1.4.6", "1.4.5", "1.4.4", "1.4.2", "1.3.2", "1.3.1", "1.2.5", "1.2.4",
    "1.2.3", "1.2.2", "1.2.1", "1.1", "1.0",
];

/// Java 服务端核心统一走 JVM + jar 启动流程。
/// fabric / paper / purpur / vanilla / spigot / quilt 都只需一个可执行 jar，
/// 由 resolve_launch 读 MANIFEST 的 Main-Class 后启动。
/// 1.1.2：nukkit / powernukkit 是 Java 实现的基岩版服务端（兼容基岩客户端协议），
/// 同样只需一个 jar，可直接在手机 JVM 上运行——这是 arm64 手机上唯一能跑的基岩服方案。
pub const JAVA_CORE_ENGINES: [&str; 8] = [
    "fabric", "paper", "purpur", "vanilla", "spigot", "quilt", "nukkit", "powernukkit",
];

/// 官方 BDS 只有 Linux x86_64 二进制，arm64 手机无法原生运行。
/// 仅用于面板标注与提示；不进入 JVM 启动流程。
pub const BEDROCK_BDS_ENGINES: [&str; 2] = ["bedrock", "bds"];

pub fn is_fabric(engine: &str) -> bool {
    JAVA_CORE_ENGINES
        .iter()
        .any(|value| engine.eq_ignore_ascii_case(value))
}

pub fn is_pure_jar_core(engine: &str) -> bool {
    ["paper", "purpur", "vanilla", "spigot", "quilt", "nukkit", "powernukkit"]
        .iter()
        .any(|value| engine.eq_ignore_ascii_case(value))
}

pub fn is_bedrock(engine: &str) -> bool {
    is_pure_jar_core(engine)
        && ["nukkit", "powernukkit"].iter().any(|v| engine.eq_ignore_ascii_case(v))
}

/// Fabric 官方 launcher jar 下载地址（fabricmc.net/use/server 页面同款直链）。
/// 版本号必须 URL 编码：官方存在 `1.14 Pre-Release 5`、`1.14_combat-212796`
/// 这类带空格/下划线的版本号（README 明确要求 url encode）。
pub fn launcher_url(game: &str, loader: &str, installer: &str) -> String {
    format!(
        "https://meta.fabricmc.net/v2/versions/loader/{}/{}/{}/server/jar",
        crate::net::percent_encode(game),
        crate::net::percent_encode(loader),
        crate::net::percent_encode(installer),
    )
}

/// launcher 元数据端点（libraries 清单）。0.5.2：该端点已被 Fabric 下线，
/// 全版本 404，只作为可选数据源使用，失败不阻断搭建。
pub fn server_json_url(game: &str, loader: &str, installer: &str) -> String {
    format!(
        "https://meta.fabricmc.net/v2/versions/loader/{}/{}/{}/server/json",
        crate::net::percent_encode(game),
        crate::net::percent_encode(loader),
        crate::net::percent_encode(installer),
    )
}

/// 0.5.3：loader profile 端点（实测仍在线，200）。
/// 返回完整的 libraries 清单（Maven 坐标 + 仓库地址），用它把 Fabric 依赖
/// 预下载到实例 libraries/，让 Installer 基本离线运行——真机上 Installer
/// 子 JVM 的 TLS 极不稳定（0.5.2 真机日志：SSLSocketImpl.decode 堆栈），
/// 预下载后它就不再需要联网。
pub fn profile_url(game: &str, loader: &str) -> String {
    format!(
        "https://meta.fabricmc.net/v2/versions/loader/{}/{}/profile/json",
        crate::net::percent_encode(game),
        crate::net::percent_encode(loader),
    )
}

pub fn game_versions_url() -> &'static str {
    "https://meta.fabricmc.net/v2/versions/game"
}

pub fn loader_versions_url() -> &'static str {
    "https://meta.fabricmc.net/v2/versions/loader"
}

pub fn installer_versions_url() -> &'static str {
    "https://meta.fabricmc.net/v2/versions/installer"
}

/// launcher jar 落盘位置：实例根目录下的 fabric-server.jar。
pub fn launcher_jar(dir: &Path) -> PathBuf {
    dir.join("fabric-server.jar")
}

/// 关闭 eula 门槛；缺它服务端会直接拒启。
pub fn write_eula(dir: &Path) -> std::io::Result<()> {
    fs::write(dir.join("eula.txt"), "# 由 MC Node 自动生成\neula=true\n")
}

/// 极限模式不是合法的 `gamemode` 值：Java 版要写
/// `gamemode=survival` + `hardcore=true`，难度由服务端强制为 hard。
pub fn game_mode_parts(mode: &str) -> (&'static str, bool) {
    if mode.trim().eq_ignore_ascii_case("hardcore") {
        return ("survival", true);
    }
    match mode.trim().to_ascii_lowercase().as_str() {
        "creative" => ("creative", false),
        "adventure" => ("adventure", false),
        "spectator" => ("spectator", false),
        _ => ("survival", false),
    }
}

/// Java 版服务端配置（与 pumpkin.toml 完全不同的键）。
pub fn write_server_properties(
    dir: &Path,
    motd: &str,
    game_port: u16,
    game_mode: &str,
    difficulty: &str,
    max_players: u32,
    view_distance: u32,
    online_mode: bool,
) -> std::io::Result<()> {
    let (gamemode, hardcore) = game_mode_parts(game_mode);
    let difficulty = if hardcore { "hard" } else { difficulty.trim() };
    let content = format!(
        "# 由 MC Node 生成（Fabric / Java 版）\nserver-port={game_port}\nmotd={motd}\ngamemode={gamemode}\ndifficulty={difficulty}\nhardcore={}\nmax-players={max_players}\nview-distance={view_distance}\nonline-mode={}\nlevel-name=world\nallow-nether=true\nspawn-protection=0\nsync-chunk-writes=false\nwhite-list=false\nenforce-whitelist=false\n",
        if hardcore { "true" } else { "false" },
        if online_mode { "true" } else { "false" }
    );
    fs::write(dir.join("server.properties"), content)
}

/// 读 jar 中央目录，判断主类：先信 MANIFEST 的 Main-Class
/// （Fabric 官方 launcher jar 实为 installer，主类是 net.fabricmc.installer.ServerLauncher），
/// 再按已知入口类兜底。
pub fn detect_main_class(jar: &Path) -> Option<String> {
    if let Some(main) = manifest_main_class(jar) {
        if !main.trim().is_empty() {
            return Some(main.trim().to_owned());
        }
    }
    let entries = list_zip_entries(jar)?;
    if entries.iter().any(|name| name == FABRIC_LAUNCHER_CLASS_ENTRY) {
        return Some(FABRIC_MAIN_CLASS.to_owned());
    }
    if entries
        .iter()
        .any(|name| name == "net/fabricmc/installer/ServerLauncher.class")
    {
        return Some(INSTALLER_SERVER_LAUNCHER.to_owned());
    }
    None
}

/// 列出 zip 中央目录里的条目名（文件名不压缩，可直接读）。
fn list_zip_entries(path: &Path) -> Option<Vec<String>> {
    let mut file = fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size < 22 {
        return None;
    }
    let tail_len = size.min(66_000) as usize;
    let mut tail = vec![0u8; tail_len];
    file.seek(SeekFrom::End(-(tail_len as i64))).ok()?;
    file.read_exact(&mut tail).ok()?;
    let eocd = (0..tail.len().saturating_sub(3))
        .rev()
        .find(|index| tail[*index..*index + 4] == [0x50, 0x4b, 0x05, 0x06])?;
    let read_u32 = |data: &[u8], at: usize| -> Option<u32> {
        data.get(at..at + 4).map(|slice| {
            u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
        })
    };
    let read_u16 = |data: &[u8], at: usize| -> Option<u16> {
        data.get(at..at + 2)
            .map(|slice| u16::from_le_bytes([slice[0], slice[1]]))
    };
    let count = read_u16(&tail, eocd + 10)? as usize;
    let mut offset = read_u32(&tail, eocd + 16)? as u64;
    let mut names = Vec::with_capacity(count.min(4096));
    let mut header = [0u8; 46];
    for _ in 0..count {
        file.seek(SeekFrom::Start(offset)).ok()?;
        file.read_exact(&mut header).ok()?;
        if header[0..4] != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        let name_len = u16::from_le_bytes([header[28], header[29]]) as usize;
        let extra_len = u16::from_le_bytes([header[30], header[31]]) as usize;
        let comment_len = u16::from_le_bytes([header[32], header[33]]) as usize;
        let mut name = vec![0u8; name_len];
        file.read_exact(&mut name).ok()?;
        names.push(String::from_utf8_lossy(&name).into_owned());
        offset += 46 + name_len as u64 + extra_len as u64 + comment_len as u64;
    }
    Some(names)
}

/// 从 META-INF/MANIFEST.MF 取 Main-Class（仅支持 STORED，deflate 时返回 None）。
fn manifest_main_class(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size < 22 {
        return None;
    }
    let tail_len = size.min(66_000) as usize;
    let mut tail = vec![0u8; tail_len];
    file.seek(SeekFrom::End(-(tail_len as i64))).ok()?;
    file.read_exact(&mut tail).ok()?;
    let eocd = (0..tail.len().saturating_sub(3))
        .rev()
        .find(|index| tail[*index..*index + 4] == [0x50, 0x4b, 0x05, 0x06])?;
    let count = u16::from_le_bytes([tail[eocd + 10], tail[eocd + 11]]) as usize;
    let mut offset = u32::from_le_bytes([
        tail[eocd + 16],
        tail[eocd + 17],
        tail[eocd + 18],
        tail[eocd + 19],
    ]) as u64;
    let mut header = [0u8; 46];
    for _ in 0..count {
        file.seek(SeekFrom::Start(offset)).ok()?;
        file.read_exact(&mut header).ok()?;
        if header[0..4] != [0x50, 0x4b, 0x01, 0x02] {
            return None;
        }
        let method = u16::from_le_bytes([header[10], header[11]]);
        let compressed = u32::from_le_bytes([header[20], header[21], header[22], header[23]]) as u64;
        let name_len = u16::from_le_bytes([header[28], header[29]]) as usize;
        let extra_len = u16::from_le_bytes([header[30], header[31]]) as usize;
        let comment_len = u16::from_le_bytes([header[32], header[33]]) as usize;
        let local_offset = u32::from_le_bytes([header[42], header[43], header[44], header[45]]) as u64;
        let mut name = vec![0u8; name_len];
        file.read_exact(&mut name).ok()?;
        let name = String::from_utf8_lossy(&name).into_owned();
        if name.eq_ignore_ascii_case("META-INF/MANIFEST.MF") && method == 0 {
            let mut local = [0u8; 30];
            file.seek(SeekFrom::Start(local_offset)).ok()?;
            file.read_exact(&mut local).ok()?;
            let local_name = u16::from_le_bytes([local[26], local[27]]) as u64;
            let local_extra = u16::from_le_bytes([local[28], local[29]]) as u64;
            file.seek(SeekFrom::Start(local_offset + 30 + local_name + local_extra))
                .ok()?;
            let mut data = vec![0u8; compressed as usize];
            file.read_exact(&mut data).ok()?;
            let text = String::from_utf8_lossy(&data).into_owned();
            for line in text.lines() {
                let line = line.trim_end_matches('\r');
                if let Some(value) = line.strip_prefix("Main-Class:") {
                    let value = value.trim();
                    if !value.is_empty() {
                        return Some(value.to_owned());
                    }
                }
            }
            return None;
        }
        offset += 46 + name_len as u64 + extra_len as u64 + comment_len as u64;
    }
    None
}

// ===== 随包 JRE 的目录约定（0.2.8 / 0.5.0）=====
//
// APK 内 assets/jre.zip 由 App 首启解压到 <节点根>/jre，结构为
//   jre/bin/java、jre/lib/*.so（含随包的 libz.so.1）、jre/lib/server/libjvm.so
// 解压完成后 App 写 jre/.mcnode-jre-ready（内容为版本+时间），节点据此判断可启动。
// 0.5.0 起 App 还会把随包 cacerts 释放到 jre/lib/security/cacerts，
// 并释放 bionic/glibc SONAME 兼容 stub 到 <节点根>/compat。

/// 0.5.0：glibc SONAME 兼容 stub 目录（App 首启从 assets/compat 释放）。
pub fn compat_dir(root: &Path) -> PathBuf {
    if let Ok(dir) = std::env::var("MC_NODE_COMPAT_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    root.join("compat")
}

/// 解压后的 JRE 根目录；MC_NODE_JRE_DIR 可覆盖（调试时指向 Termux 的现成 JRE）。
pub fn jre_dir(root: &Path, java_version: u32) -> PathBuf {
    if let Ok(dir) = std::env::var("MC_NODE_JRE_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    // 0.2.9：多 Java 版本随包，每个版本一个独立目录 <节点根>/jre/<版本>。
    root.join("jre").join(java_version.to_string())
}

/// 随包的 Java 版本清单（与 assets/jre{17,21,25}.zip 对应）。
pub const BUNDLED_JAVA_VERSIONS: [u32; 3] = [17, 21, 25];

/// 默认 Java 版本（旧版 node.json 无 java_version 时按此处理）。
pub const DEFAULT_JAVA_VERSION: u32 = 25;

/// 按游戏版本推导 Java 版本（对齐 Mojang 版本 json 里的 `javaVersion.majorVersion`）：
/// - 1.17 ~ 1.20.4：官方 17（1.17 官方是 16，随包里最接近的是 17）；
/// - 1.20.5 ~ 1.21.11：官方 21；
/// - 26.x：官方 25。
/// 1.16.5 及以下官方要 Java 8，本工程不随包 8，只能用 17（部分版本可能跑不起来）。
/// 真正的兜底在 `setup::pick_java_version`：这里给的只是「首选」，跑不起来会自动换。
pub fn java_version_for_game(game_version: &str) -> u32 {
    let mut parts = game_version
        .trim()
        .split('.')
        .filter_map(|part| part.parse::<u32>().ok());
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    if major >= 26 {
        return 25;
    }
    if major == 1 {
        if minor < 20 {
            // 1.17 及以下按 17 走；1.18 / 1.19 官方也是 17。
            return 17;
        }
        if minor == 20 {
            // 1.20.5 起官方把服务端抬到 Java 21。
            return if patch >= 5 { 21 } else { 17 };
        }
        // 1.21.x：官方要求 21；1.21.9 起官方仍是 21，26.x 才跳到 25。
        return 21;
    }
    DEFAULT_JAVA_VERSION
}

/// 该 Java 版本对应的 jar 内资源名（与 App 侧解压逻辑保持一致）。
pub fn jre_asset_name(java_version: u32) -> String {
    format!("jre{java_version}.zip")
}

/// 已解压就绪的 Java 版本列表（面板展示用）。
pub fn jre_available_versions(root: &Path) -> Vec<u32> {
    BUNDLED_JAVA_VERSIONS
        .iter()
        .copied()
        .filter(|version| jre_ready(root, *version))
        .collect()
}

/// JRE 的 lib 目录（LD_LIBRARY_PATH 与 libz.so.1 所在处）。
pub fn jre_lib_dir(root: &Path, java_version: u32) -> PathBuf {
    jre_dir(root, java_version).join("lib")
}

/// 首启解压完成的标记文件。
pub fn jre_marker(root: &Path, java_version: u32) -> PathBuf {
    jre_dir(root, java_version).join(".mcnode-jre-ready")
}

/// 标记文件内容（App 写入，如 "jdk25 / 2026-11-28T10:00:00"），未解压时为空。
pub fn jre_marker_value(root: &Path, java_version: u32) -> Option<String> {
    fs::read_to_string(jre_marker(root, java_version))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// 定位 libjvm.so：Termux 的 JDK25 在 lib/server/ 下，其他打包方式可能在 lib/ 或 lib/aarch64/。
pub fn libjvm_path(jre: &Path) -> PathBuf {
    let candidates = [
        jre.join("lib").join("server").join("libjvm.so"),
        jre.join("lib").join("aarch64").join("server").join("libjvm.so"),
        jre.join("lib").join("aarch64").join("libjvm.so"),
        jre.join("lib").join("libjvm.so"),
    ];
    for candidate in candidates.iter() {
        if candidate.exists() {
            return candidate.clone();
        }
    }
    jre.join("lib").join("server").join("libjvm.so")
}

/// 随包的 libz.so.1 是否就位（Termux 的 libjvm.so 通过 NEEDED 依赖它）。
pub fn bundled_libz(root: &Path, java_version: u32) -> PathBuf {
    jre_lib_dir(root, java_version).join("libz.so.1")
}

/// JRE 是否可用：libjvm.so 与随包 libz.so.1 都在才算就绪。
pub fn jre_ready(root: &Path, java_version: u32) -> bool {
    let jre = jre_dir(root, java_version);
    libjvm_path(&jre).exists() && bundled_libz(root, java_version).exists()
}

/// JRE 体积（字节，用于面板展示）。
pub fn dir_size(path: &Path) -> u64 {
    let mut total = 0_u64;
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if meta.is_dir() {
            total += dir_size(&entry.path());
        } else {
            total += meta.len();
        }
    }
    total
}

// ===== 0.5.0：两种服务端来源 =====
//
// 1) 玩家把电脑上装好的完整服务端目录上传进来（旧方式，仍然支持）；
// 2) 面板点「在线搭建」，由 Android 下载桥从 Fabric Meta / Mojang 拉取
//    launcher + libraries + 官方 server.jar，自动写好启动配置。
//
// 无论哪种来源，最终都落到同一套**离线**启动流程：
// 校验本地 jar / libraries / game jar → 写绝对路径 → 独立 JVM 子进程启动。
// 在线安装器（fabric-server.jar / fabric-installer.jar）不作为启动 jar：
// 它会在运行时联网下载，交给 setup.rs 单独在子进程里执行。

/// PC 上 `java -jar fabric-installer.jar server` 生成的 launcher jar。
pub const OFFLINE_LAUNCH_JAR: &str = "fabric-server-launch.jar";
/// 该 launcher 的主类（等价于 `java -jar fabric-server-launch.jar nogui`）。
pub const OFFLINE_MAIN_CLASS: &str =
    "net.fabricmc.loader.impl.launch.server.FabricServerLauncher";

/// 0.4.3：Fabric Loader 的 `FabricServerLauncher.getServerJarPath()`：
///   1) 先读系统属性 `fabric.gameJarPath`（有值则完全跳过配置文件）；
///   2) 否则读 **当前工作目录** 下的 `fabric-server-launcher.properties` 的 `serverJar` 键，
///      默认 `server.jar`（同样是相对 cwd 的路径）。
/// 因此除 chdir 到实例目录外，还要把 serverJar 写成绝对路径并加上系统属性双保险。
pub const LAUNCHER_PROPERTIES: &str = "fabric-server-launcher.properties";
pub const GAME_JAR_PROPERTY: &str = "fabric.gameJarPath";

/// 在实例目录里定位官方原版 server.jar（Mojang game jar）。
/// 优先级：mcnode.conf 的 game_jar= > 常见固定名 > versions/<版本>/server.jar。
pub fn find_game_jar(dir: &Path, specified: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = specified {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        // 相对路径允许子目录，但禁止 .. 越界；绝对路径原样使用。
        if !raw.contains("..") {
            let path = PathBuf::from(raw);
            let full = if path.is_absolute() {
                path
            } else {
                dir.join(path)
            };
            if full.is_file() {
                return Some(full);
            }
        }
        return None;
    }
    const CANDIDATES: [&str; 6] = [
        "server.jar",
        "minecraft_server.jar",
        "server/server.jar",
        "game/server.jar",
        ".fabric/server.jar",
        "vanilla/server.jar",
    ];
    for name in CANDIDATES {
        let path = dir.join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    // 部分 installer 把原版 jar 放在 versions/<版本>/ 下。
    if let Ok(entries) = fs::read_dir(dir.join("versions")) {
        for entry in entries.flatten() {
            let path = entry.path().join("server.jar");
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// 生成 / 更新实例目录下的 fabric-server-launcher.properties。
/// 保留玩家已有的其它键，只把 serverJar 改写成绝对路径（避免任何 cwd 歧义）。
pub fn write_launcher_properties(dir: &Path, game_jar: &Path) -> Result<String, String> {
    let path = dir.join(LAUNCHER_PROPERTIES);
    // dir 本身是绝对路径，直接用它拼出的路径即可；不做 canonicalize，
    // 避免某些平台产生带反斜杠的长路径前缀（Java Properties 会把 \ 当转义符）。
    let absolute = game_jar.to_path_buf();
    let mut lines: Vec<String> = Vec::new();
    if let Ok(text) = fs::read_to_string(&path) {
        for line in text.lines() {
            let trimmed = line.trim();
            // 丢弃旧的 serverJar 行与 Java Properties 自动写入的时间戳注释。
            if trimmed.starts_with("serverJar")
                || (trimmed.starts_with('#') && !trimmed.contains("MC Node"))
            {
                continue;
            }
            lines.push(line.to_owned());
        }
    }
    lines.insert(0, "# MC Node 0.4.3：绝对路径，避免 JVM 工作目录差异".to_owned());
    lines.push(format!("serverJar={}", absolute.display()));
    fs::write(&path, format!("{}\n", lines.join("\n")))
        .map_err(|error| format!("写入 {} 失败：{error}", path.display()))?;
    Ok(absolute.display().to_string())
}

pub struct LaunchLayout {
    pub jar: PathBuf,
    pub main_class: String,
    /// 0.3.3 起恒为 true：只启动玩家放入的本地文件，绝不联网安装。
    pub offline: bool,
    /// 启动前要写进实例控制台的说明。
    pub notes: Vec<String>,
    /// 0.4.3：FabricServerLauncher 需要的官方原版 server.jar 绝对路径。
    /// 非 Fabric launcher（原版 / Paper 等）为 None。
    pub game_jar: Option<PathBuf>,
    /// mcnode.conf 的 classpath= 条目（相对实例目录或绝对路径）。
    pub class_path: Vec<String>,
    /// mcnode.conf 的 jvm_args= 拆分结果。
    pub extra_options: Vec<String>,
}

/// 玩家可选放入的启动描述文件（实例目录下）。每行 key=value，支持 # / ; 注释：
///   jar=fabric-server-launch.jar
///   main=net.fabricmc.loader.impl.launch.server.FabricServerLauncher
///   classpath=extra.jar:libs/*
///   jvm_args=-XX:+UseSerialGC -Dsome.key=value
pub const LAUNCH_CONF: &str = "mcnode.conf";

struct LaunchConf {
    jar: Option<String>,
    main: Option<String>,
    class_path: Vec<String>,
    jvm_args: Vec<String>,
    /// 0.4.3：FabricServerLauncher 需要的官方原版 server.jar（game jar）。
    game_jar: Option<String>,
}

fn read_launch_conf(dir: &Path) -> LaunchConf {
    let mut conf = LaunchConf {
        jar: None,
        main: None,
        class_path: Vec::new(),
        jvm_args: Vec::new(),
        game_jar: None,
    };
    let Ok(text) = fs::read_to_string(dir.join(LAUNCH_CONF)) else {
        return conf;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let value = raw.trim().trim_matches('"').trim_matches('\'').trim();
        if value.is_empty() {
            continue;
        }
        match key.trim().to_ascii_lowercase().as_str() {
            "jar" => conf.jar = Some(value.to_owned()),
            "main" | "main_class" | "mainclass" => conf.main = Some(value.to_owned()),
            // 0.4.3：官方原版 server.jar 的位置（可填实例目录下的相对子路径）。
            "game_jar" | "server_jar" | "gamejar" => conf.game_jar = Some(value.to_owned()),
            "classpath" | "class_path" => {
                conf.class_path = value
                    .split(':')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            "jvm_args" | "jvm" | "args" => {
                conf.jvm_args = value.split_whitespace().map(str::to_owned).collect();
            }
            _ => {}
        }
    }
    conf
}

/// 只认玩家放进实例目录的现成 jar；绝不使用 / 下载在线安装器。
fn select_jar(dir: &Path, specified: Option<&str>) -> Result<PathBuf, String> {
    if let Some(name) = specified {
        let name = name.trim();
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return Err(format!("{LAUNCH_CONF} 的 jar= 只能填实例目录下的文件名"));
        }
        let path = dir.join(name);
        if !path.is_file() {
            return Err(format!(
                "{LAUNCH_CONF} 指定的 {} 不存在，请把服务端 jar 放进实例目录 {}",
                path.display(),
                dir.display()
            ));
        }
        return Ok(path);
    }
    const PREFERRED: [&str; 6] = [
        "fabric-server-launch.jar",
        "server.jar",
        "paper.jar",
        "spigot.jar",
        "craftbukkit.jar",
        "minecraft_server.jar",
    ];
    for name in PREFERRED {
        let path = dir.join(name);
        if path.is_file() {
            return Ok(path);
        }
    }
    // 兜底：实例根目录里其余 .jar（排除在线安装器 fabric-server.jar）。
    let mut others: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("fabric-server.jar")
                || !name.to_ascii_lowercase().ends_with(".jar")
            {
                continue;
            }
            others.push(path);
        }
    }
    others.sort();
    if let Some(path) = others.first() {
        return Ok(path.clone());
    }
    if launcher_jar(dir).is_file() {
        return Err(format!(
            "实例目录里只有 fabric-server.jar（Fabric 在线安装器）。\n\
             请在实例卡片点「在线搭建」自动完成安装，或在电脑上装好后把 fabric-server-launch.jar 连同 libraries/、server.jar 上传到 {}。",
            dir.display()
        ));
    }
    Err(format!(
        "实例目录里还没有服务端文件：{}\n\
         两种方式任选其一：\n\
         · 点实例卡片的「在线搭建」，从网络下载 Fabric 服务端自动装好；\n\
         · 通过面板「文件」页的「上传服务器目录」，把电脑上准备好的整份服务端（fabric-server-launch.jar + libraries/ + server.jar）放进来。",
        dir.display()
    ))
}

/// 已知主类：jar 内 class 条目 -> 主类全名（仅当 MANIFEST 没写 Main-Class 时用）。
const KNOWN_MAIN_CLASSES: [(&str, &str); 4] = [
    (
        "net/fabricmc/loader/impl/launch/server/FabricServerLauncher.class",
        FABRIC_MAIN_CLASS,
    ),
    ("net/minecraft/server/Main.class", "net.minecraft.server.Main"),
    ("io/papermc/paper/Main.class", "io.papermc.paper.Main"),
    (
        "org/bukkit/craftbukkit/Main.class",
        "org.bukkit.craftbukkit.Main",
    ),
];

fn installer_reject(jar: &Path) -> String {
    format!(
        "{} 是 Fabric 在线安装器（net.fabricmc.installer.ServerLauncher），不能直接当服务端启动。\n\
         请在实例卡片点「在线搭建」让节点自动安装，或在「文件」页把装好的 fabric-server-launch.jar 放进来。",
        jar.display()
    )
}

/// 主类来源优先级：mcnode.conf 指定 > Fabric launcher 固定值 > jar 的 MANIFEST > 已知入口猜测。
/// 无论哪条路径，都拒绝在线安装器，避免把唯一一次 JVM 机会浪费在必然失败的联网下载上。
fn resolve_main_class(jar: &Path, specified: Option<&str>) -> Result<String, String> {
    if let Some(main) = specified {
        let main = main.trim();
        if !main.is_empty() {
            if main == INSTALLER_SERVER_LAUNCHER {
                return Err(installer_reject(jar));
            }
            return Ok(main.to_owned());
        }
    }
    let name = jar
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if name.eq_ignore_ascii_case(OFFLINE_LAUNCH_JAR) {
        return Ok(OFFLINE_MAIN_CLASS.to_owned());
    }
    if let Some(main) = manifest_main_class(jar) {
        let main = main.trim();
        if !main.is_empty() {
            if main == INSTALLER_SERVER_LAUNCHER {
                return Err(installer_reject(jar));
            }
            return Ok(main.to_owned());
        }
    }
    // 原版服务端 jar 的 MANIFEST 可能被 deflate 压缩（本工程无 zip 解压依赖），
    // 这时按文件名兜底；玩家也可以用 mcnode.conf 的 main= 显式指定任意主类。
    let lower = name.to_ascii_lowercase();
    if lower == "server.jar" || lower.starts_with("minecraft_server") {
        return Ok("net.minecraft.server.Main".to_owned());
    }
    let entries = list_zip_entries(jar).unwrap_or_default();
    for (entry, class) in KNOWN_MAIN_CLASSES {
        if entries.iter().any(|item| item == entry) {
            return Ok(class.to_owned());
        }
    }
    if entries
        .iter()
        .any(|item| item == "net/fabricmc/installer/ServerLauncher.class")
    {
        return Err(installer_reject(jar));
    }
    Err(format!(
        "无法从 {} 自动识别主类（MANIFEST 没有 Main-Class，也没匹配到已知服务端入口）。\n\
         请在实例目录新建 {}，写入 main=你的主类全名（例如 {}），保存后再启动。",
        jar.display(),
        LAUNCH_CONF,
        FABRIC_MAIN_CLASS
    ))
}

/// 0.3.3：判定实例目录里玩家放入的现成服务端，纯离线，绝不联网安装。
/// 校验全部在创建 JVM 之前完成，避免浪费「一个进程只能创建一个 JVM」的唯一机会。
pub fn resolve_launch(dir: &Path) -> Result<LaunchLayout, String> {
    let conf = read_launch_conf(dir);
    let jar = select_jar(dir, conf.jar.as_deref())?;
    let main_class = resolve_main_class(&jar, conf.main.as_deref())?;

    let mut notes = vec![
        "启动模式：本地离线启动（服务端文件已就位，开服过程不联网）。".to_owned(),
        format!("服务端 jar：{}", jar.display()),
        format!("主类：{main_class}"),
    ];

    // 0.4.3：FabricServerLauncher 还额外需要官方原版 server.jar（game jar）。
    // 旧版只校验 launcher + libraries/，而且 JVM 的 cwd 停在 App 根目录，
    // launcher 按相对路径去 /data/data/.../mcnode/server.jar 找文件 →
    // "Missing game jar at ..." → 白耗掉「一进程只能创建一次 JVM」的唯一机会。
    // 这里在 JVM 创建之前把 game jar 找齐、写成绝对路径并注入系统属性。
    let game_jar = if main_class == OFFLINE_MAIN_CLASS {
        let found = find_game_jar(dir, conf.game_jar.as_deref()).ok_or_else(|| {
            format!(
                "未找到官方原版 server.jar（Fabric 的 game jar）。\n\
                 Fabric 完整服务端必须同时包含：{OFFLINE_LAUNCH_JAR}、libraries/、server.jar（Mojang 官方原版服务端，约 50 MB）。\n\
                 请把 PC 上同目录里的 server.jar 放进实例目录：{}\n\
                 若文件名或在子目录里不同，可在 mcnode.conf 写 game_jar=<相对路径>。\n\
                 可点实例卡片的「在线搭建」自动下载安装，或手动上传完整服务端。",
                dir.display()
            )
        })?;
        let absolute = write_launcher_properties(dir, &found)?;
        notes.push(format!("已定位官方 server.jar：{absolute}"));
        notes.push(format!(
            "已写入 {}/{}：serverJar=<绝对路径>，并注入 -D{GAME_JAR_PROPERTY} 双保险。",
            dir.display(),
            LAUNCHER_PROPERTIES
        ));
        Some(PathBuf::from(absolute))
    } else {
        None
    };
    let file_name = jar
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if file_name.eq_ignore_ascii_case(OFFLINE_LAUNCH_JAR) {
        if !dir.join("libraries").is_dir() {
            return Err(format!(
                "检测到 {}，但缺少 libraries/ 目录。\nFabric 完整服务端必须连同 libraries/ 一起放入 {}。\n可点「在线搭建」自动装齐，或整目录上传。",
                jar.display(),
                dir.display()
            ));
        }
        notes.push(
            "已检测到 libraries/，FabricServerLauncher 直接从本地库加载，全程零联网。".to_owned(),
        );
        if !dir.join("versions").is_dir() {
            notes.push(
                "提示：未看到 versions/ 目录；部分 Fabric 版本需要它，若启动报类缺失请把 versions/ 一并放入。"
                    .to_owned(),
            );
        }
    } else if !dir.join("libraries").is_dir() {
        notes.push(
            "提示：没有 libraries/ 目录；如果这是原版 / Fabric 服务端，请把对应的 libraries/ 一起放入。"
                .to_owned(),
        );
    }
    if !conf.class_path.is_empty() {
        notes.push(format!(
            "mcnode.conf 追加 classpath：{} 项",
            conf.class_path.len()
        ));
    }
    if !conf.jvm_args.is_empty() {
        notes.push(format!(
            "mcnode.conf 追加 JVM 参数：{} 项",
            conf.jvm_args.len()
        ));
    }

    Ok(LaunchLayout {
        jar,
        main_class,
        offline: true,
        notes,
        game_jar,
        class_path: conf.class_path,
        extra_options: conf.jvm_args,
    })
}
