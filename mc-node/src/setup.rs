//! 0.5.0：Fabric 服务端在线自动搭建。
//!
//! 与 0.3.3「不联网、不安装」的旧策略相反，本版本按用户要求恢复联网：
//! 通过 Android 下载桥（系统 CA）从 meta.fabricmc.net / Mojang 拉取
//!   - Fabric server launcher / installer jar
//!   - launcher 依赖的 libraries/*.jar
//!   - Mojang 官方原版 server.jar
//! 再写好 mcnode.conf / eula.txt / server.properties / launcher.properties，
//! 之后走完全离线的 resolve_launch 启动流程。
//!
//! 0.5.2：Mojang 已改用年份版本制，26.3 / 26.2 / 26.1 都是真实的官方
//! 稳定版（26.3 为最新），Fabric Meta 与 Mojang 清单里都能查到，因此在线
//! 搭建对全部官方版本开放（正式版 + 快照 + 预发布 + 实验版本）。
//! 服务端由随包官方 Fabric Installer 1.1.2 在本地生成，不依赖已下线的
//! /server/json 端点；仍保留 /server/jar 直链作为随包文件缺失时的兜底。

use crate::json::Json;
use crate::{fabric, jvm, net};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const INSTALLER_MAIN: &str = "net.fabricmc.installer.ServerLauncher";

/// 0.5.2：随包官方「完整」fabric-installer-1.1.2.jar 不含 install.properties，
/// 直接调 ServerLauncher 会抛 "Jar does not contain unattended
/// install.properties file"；但它提供 CLI 入口 net.fabricmc.installer.Main，
/// 本机实测 `server -mcversion 1.20.1 -loader 0.16.9` 能正确生成
/// fabric-server-launch.jar 并自动补齐 libraries。官网 server/jar 版自带
/// install.properties，仍走 ServerLauncher。
pub const INSTALLER_CLI_MAIN: &str = "net.fabricmc.installer.Main";

pub struct Task {
    pub id: String,
    pub dir: PathBuf,
    pub state: &'static str,
    pub step: String,
    pub progress: u8,
    pub logs: Vec<String>,
    pub error: String,
    pub started_at: u64,
}

fn registry() -> &'static Mutex<BTreeMap<String, Arc<Mutex<Task>>>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<String, Arc<Mutex<Task>>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn push(task: &Arc<Mutex<Task>>, line: impl Into<String>) {
    if let Ok(mut guard) = task.lock() {
        let text = line.into();
        println!("[mc-node/setup] {text}");
        guard.logs.push(text);
        if guard.logs.len() > 400 {
            let drop = guard.logs.len() - 400;
            guard.logs.drain(0..drop);
        }
    }
}

fn step(task: &Arc<Mutex<Task>>, progress: u8, text: impl Into<String>) {
    if let Ok(mut guard) = task.lock() {
        guard.progress = progress;
        guard.step = text.into();
    }
}

/// 查询版本列表：优先联网拉 meta API（全量：正式版 + 快照 + 实验版），
/// 失败回退内置兜底列表。
/// 0.5.2：与 fabricmc.net/use/server 对齐——不再只取 stable、不再过滤
/// 26.x（年份版本制下 26.3 是真实官方稳定版）、不再截断前 60 个。
pub fn versions() -> Json {
    let mut game: Vec<(String, bool)> = Vec::new();
    let mut loader: Vec<String> = Vec::new();
    let mut installer: Vec<String> = Vec::new();
    let mut online = false;
    if let Ok(Json::Arr(rows)) = net::fetch_json(fabric::game_versions_url(), 15) {
        for row in rows.iter() {
            if let Some(value) = row.get("version").and_then(Json::as_str) {
                let stable = row.get("stable").and_then(Json::as_bool).unwrap_or(false);
                game.push((value.to_owned(), stable));
            }
        }
        online = true;
    }
    if let Ok(Json::Arr(rows)) = net::fetch_json(fabric::loader_versions_url(), 15) {
        for row in rows.iter() {
            if let Some(value) = row.get("version").and_then(Json::as_str) {
                loader.push(value.to_owned());
            }
        }
    }
    if let Ok(Json::Arr(rows)) = net::fetch_json(fabric::installer_versions_url(), 15) {
        for row in rows.iter() {
            if let Some(value) = row.get("version").and_then(Json::as_str) {
                installer.push(value.to_owned());
            }
        }
    }
    if game.is_empty() {
        game = fabric::FALLBACK_GAME_VERSIONS
            .iter()
            .map(|s| ((*s).to_owned(), true))
            .collect();
    }
    if loader.is_empty() {
        loader = fabric::FALLBACK_LOADER_VERSIONS
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
    }
    if installer.is_empty() {
        installer = fabric::FALLBACK_INSTALLER_VERSIONS
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
    }
    let stable_count = game.iter().filter(|(_, stable)| *stable).count();
    let game_total = game.len();
    let default_game = game
        .iter()
        .find(|(_, stable)| *stable)
        .map(|(value, _)| value.clone())
        .unwrap_or_else(|| "26.4".to_owned());
    let default_loader = loader
        .first()
        .cloned()
        .unwrap_or_else(|| fabric::DEFAULT_LOADER.to_owned());
    let default_installer = installer
        .first()
        .cloned()
        .unwrap_or_else(|| fabric::DEFAULT_INSTALLER.to_owned());
    crate::json! {
        "online" => online,
        // 对象数组：[{version, stable}]，前端按 stable 分「正式版 / 快照与预发布」两组。
        "game" => Json::Arr(game
            .into_iter()
            .map(|(version, stable)| crate::json! {
                "version" => version,
                "stable" => stable,
            })
            .collect()),
        "loader" => Json::Arr(loader.into_iter().map(Json::Str).collect()),
        "installer" => Json::Arr(installer.into_iter().map(Json::Str).collect()),
        "default_game" => default_game,
        "default_loader" => default_loader,
        "default_installer" => default_installer,
        "game_count" => game_total,
        "stable_count" => stable_count,
        "note" => "全部版本来自 Fabric 官方（正式版 + 快照）。搭建走 fabricmc.net/use/server 同款直链；26.4 / 26.3 等年份版本同样支持。",
    }
}

pub fn status(id: &str) -> Option<Json> {
    let registry = registry().lock().ok()?;
    let task = registry.get(id)?.clone();
    drop(registry);
    let guard = task.lock().ok()?;
    Some(crate::json! {
        "id" => guard.id.as_str(),
        "dir" => guard.dir.display().to_string(),
        "state" => guard.state,
        "step" => guard.step.as_str(),
        "progress" => guard.progress as u64,
        "error" => guard.error.as_str(),
        "logs" => Json::Arr(guard.logs.iter().cloned().map(Json::Str).collect()),
        "started_at" => guard.started_at,
    })
}

fn busy_for(dir: &Path) -> bool {
    if let Ok(registry) = registry().lock() {
        return registry.values().any(|task| {
            task.lock()
                .map(|guard| guard.state == "running" && guard.dir == dir)
                .unwrap_or(false)
        });
    }
    false
}

/// 0.9.0：Paper / Purpur / Vanilla 等纯 jar 核心的在线搭建。
/// 只下载官方发布的服务端 jar，写 eula 与 mcnode.conf，启动仍走 start_fabric 的
/// 通用 JVM 路径（resolve_launch 会从 MANIFEST 读取 Main-Class）。
pub fn start_core(dir: PathBuf, core: String, game: String, root: PathBuf) -> Result<String, String> {
    let core = core.trim().to_ascii_lowercase();
    if !crate::fabric::is_pure_jar_core(&core) {
        return Err(format!("暂不支持的服务端核心：{core}"));
    }
    let game = game.trim().to_owned();
    if game.is_empty() {
        return Err("游戏版本不能为空".to_owned());
    }
    if game.contains('/') || game.contains('\\') || game.contains("..") || game.contains('%') {
        return Err(format!("游戏版本「{game}」包含非法字符"));
    }
    if busy_for(&dir) {
        return Err("该实例已有进行中的搭建任务，请等待完成".to_owned());
    }
    if fabric::jre_available_versions(&root).is_empty() {
        return Err("随包 Java 运行时还没解压完成，请稍后再试".to_owned());
    }
    let id = format!("setup-{}", now());
    let task = Arc::new(Mutex::new(Task {
        id: id.clone(),
        dir: dir.clone(),
        state: "running",
        step: "准备中".to_owned(),
        progress: 0,
        logs: Vec::new(),
        error: String::new(),
        started_at: now(),
    }));
    if let Ok(mut registry) = registry().lock() {
        while registry.len() >= 8 {
            if let Some(key) = registry.keys().next().cloned() {
                registry.remove(&key);
            } else {
                break;
            }
        }
        registry.insert(id.clone(), Arc::clone(&task));
    }
    let thread_task = Arc::clone(&task);
    std::thread::spawn(move || {
        // 0.9.8：搭建全程持有唤醒锁，息屏也不冻结下载；结束必定释放（含失败路径）。
        net::wake_on();
        let result = run_core_setup(&thread_task, &dir, &core, &game);
        net::wake_off();
        if let Ok(mut guard) = thread_task.lock() {
            match result {
                Ok(()) => {
                    guard.state = "done";
                    guard.progress = 100;
                    guard.step = "搭建完成".to_owned();
                }
                Err(error) => {
                    guard.state = "error";
                    guard.error = error.clone();
                    guard.step = "搭建失败".to_owned();
                }
            }
        }
    });
    Ok(id)
}

fn run_core_setup(task: &Arc<Mutex<Task>>, dir: &Path, core: &str, game: &str) -> Result<(), String> {
    let bedrock = crate::fabric::is_bedrock(core);
    let label = match core {
        "paper" => "Paper",
        "purpur" => "Purpur",
        "vanilla" => "原版 Vanilla",
        "spigot" => "Spigot",
        "nukkit" => "Nukkit（基岩版）",
        "powernukkit" => "PowerNukkit（基岩版）",
        _ => core,
    };
    push(task, format!("开始在线搭建 {label} 服务端：Minecraft {game}"));
    step(task, 5, "检查网络与下载桥");
    let probe = net::probe();
    if probe.get("ok").and_then(Json::as_bool) != Some(true) {
        return Err(format!(
            "无法连接下载桥：{}。请确认 App 在前台运行、已授予联网权限。",
            probe.get("error").and_then(Json::as_str).unwrap_or("未知错误")
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("创建实例目录失败：{e}"))?;
    let dest = dir.join("server.jar");
    let _ = std::fs::remove_file(&dest);

    let size = match core {
        "vanilla" => download_vanilla_server(task, dir, game)?,
        "paper" => download_paper(task, dir, game)?,
        "purpur" => download_purpur(task, dir, game)?,
        "nukkit" | "powernukkit" => download_bedrock(task, dir, core)?,
        "spigot" => {
            return Err("Spigot 没有官方直链，需要 BuildTools 现场编译；请改用 Paper/Purpur，或自行上传 Spigot jar".to_owned())
        }
        other => return Err(format!("暂不支持的核心：{other}")),
    };
    push(task, format!("服务端 jar 已就绪：{}（{} MB）", dest.display(), size / (1024 * 1024)));

    step(task, 88, "写入 eula 与启动配置");
    std::fs::write(dir.join("eula.txt"), "# 由 MC Node 在线搭建生成\neula=true\n")
        .map_err(|e| format!("写入 eula.txt 失败：{e}"))?;
    std::fs::write(
        dir.join("mcnode.conf"),
        format!("# 由 MC Node 生成：{label} 服务端\njar=server.jar\n"),
    )
    .map_err(|e| format!("写入 mcnode.conf 失败：{e}"))?;
    if bedrock {
        // 基岩版（Nukkit）用 nukkit.yml，不是 eula 流程；生成最小可用配置。
        let _ = std::fs::write(
            dir.join("nukkit.yml"),
            "server:\n  port: 19132\n  name: MC Node Bedrock Server\n  max-players: 20\n  gamemode: survival\n  difficulty: 1\n",
        );
    }
    step(task, 100, "搭建完成");
    if bedrock {
        push(task, "搭建完成。基岩客户端用 UDP 19132 连接；首次启动会生成完整 nukkit.yml / server.properties，可在文件管理里修改。");
    } else {
        push(task, "搭建完成，可以点「启动」开服了。");
    }
    Ok(())
}

fn download_paper(task: &Arc<Mutex<Task>>, dir: &Path, game: &str) -> Result<u64, String> {
    let encoded = net::percent_encode(game);
    let versions_url = format!("https://api.papermc.io/v2/projects/paper/versions/{encoded}");
    push(task, format!("读取 Paper 版本列表：{versions_url}"));
    let meta = net::fetch_json(&versions_url, 30)?;
    let builds = meta
        .get("builds")
        .and_then(Json::as_array)
        .ok_or_else(|| format!("Paper 没有 {game} 的构建（可能是尚未支持的新版本）"))?;
    let build = builds
        .last()
        .and_then(Json::as_u64)
        .ok_or_else(|| "Paper 构建列表为空".to_owned())?;
    step(task, 25, format!("读取 Paper 构建 {build}"));
    let build_url = format!("{versions_url}/builds/{build}");
    let detail = net::fetch_json(&build_url, 30)?;
    let name = detail
        .get("downloads")
        .and_then(|value| value.get("application"))
        .and_then(|value| value.get("name"))
        .and_then(Json::as_str)
        .ok_or_else(|| "Paper 构建缺少下载文件名".to_owned())?;
    let url = format!("{build_url}/downloads/{name}");
    push(task, format!("下载 Paper：{url}"));
    step(task, 40, "下载 Paper 服务端 jar");
    let size = net::fetch_file(&url, &dir.join("server.jar"), 300)?;
    if size < 1024 {
        let _ = std::fs::remove_file(dir.join("server.jar"));
        return Err("Paper 下载内容异常（文件过小）".to_owned());
    }
    Ok(size)
}

fn download_purpur(task: &Arc<Mutex<Task>>, dir: &Path, game: &str) -> Result<u64, String> {
    let url = format!(
        "https://api.purpurmc.org/v2/purpur/{}/latest/download",
        net::percent_encode(game)
    );
    push(task, format!("下载 Purpur：{url}"));
    step(task, 40, "下载 Purpur 服务端 jar");
    let size = net::fetch_file(&url, &dir.join("server.jar"), 300)?;
    if size < 1024 {
        let _ = std::fs::remove_file(dir.join("server.jar"));
        return Err("Purpur 下载内容异常（文件过小）".to_owned());
    }
    Ok(size)
}

/// 1.1.2：基岩版服务端（Java 实现，兼容基岩客户端协议）。
/// 官方 BDS 是 Linux x86_64 二进制，arm64 手机无法原生运行；
/// Nukkit / PowerNukkit 是 Java 写的，可直接用随包 JRE 启动。
/// 用 GitHub Releases 的官方构建 jar（powernukkit / NukkitX）。
fn download_bedrock(task: &Arc<Mutex<Task>>, dir: &Path, core: &str) -> Result<u64, String> {
    let (label, url) = if core.eq_ignore_ascii_case("powernukkit") {
        (
            "PowerNukkit",
            "https://github.com/PowerNukkit/PowerNukkit/releases/latest/download/PowerNukkit.jar".to_owned(),
        )
    } else {
        (
            "Nukkit",
            "https://github.com/NukkitX/Nukkit/releases/latest/download/Nukkit.jar".to_owned(),
        )
    };
    push(task, format!("基岩版服务端（{label}）下载地址：{url}"));
    push(task, "说明：官方 BDS 是 x86_64 二进制，arm64 手机跑不了；Nukkit/PowerNukkit 是 Java 实现，可在本机 JVM 运行。");
    step(task, 40, format!("下载 {label} 服务端 jar"));
    let dest = dir.join("server.jar");
    let size = net::fetch_file(&url, &dest, 300)?;
    if size < 1024 {
        let _ = std::fs::remove_file(&dest);
        return Err(format!("{label} 下载内容异常（文件过小）；可手动下载 jar 放进实例目录并重命名为 server.jar"));
    }
    // 基岩版默认端口 19132（UDP），面板游戏端口仅是展示，这里写进配置提示。
    let _ = std::fs::write(
        dir.join("bedrock.conf"),
        "# MC Node 基岩版服务端\n# Nukkit/PowerNukkit 默认监听 UDP 19132；请在 server.properties 中确认 server-port。\nprotocol=bedrock\n",
    );
    Ok(size)
}

/// 启动一次在线搭建（后台线程），立即返回任务 id。
#[allow(clippy::too_many_arguments)]
pub fn start(
    dir: PathBuf,
    game: String,
    loader: String,
    installer: String,
    _java_version: u32,
    root: PathBuf,
    xmx_mb: u32,
) -> Result<String, String> {
    let game = game.trim().to_owned();
    let loader = loader.trim().to_owned();
    let installer = installer.trim().to_owned();
    if game.is_empty() || loader.is_empty() || installer.is_empty() {
        return Err("游戏版本 / Loader / Installer 都不能为空".to_owned());
    }
    if game.contains('/') || loader.contains('/') || installer.contains('/') {
        return Err("版本号不能包含路径分隔符".to_owned());
    }
    for value in [&game, &loader, &installer] {
        if value.contains('\\') || value.contains("..") || value.contains('%') {
            return Err(format!("版本号「{value}」包含非法字符"));
        }
    }
    // 0.5.2：放开版本限制。Mojang 已改用年份版本制，26.3 / 26.2 是真实的
    // 官方稳定版（Fabric Meta 实测确认），快照 / 预发布 / 实验版本同样允许，
    // 与 fabricmc.net/use/server 保持一致；URL 段已统一 percent_encode，
    // `1.14 Pre-Release 5` 这类带空格的版本也能正确请求。
    // 0.5.1：按用户实际选择的版本重算 Java 大版本。实例创建时若填了旧版本，
    // meta.java_version 会固化；在线搭建选低版本时必须改用对应 JRE。
    let java_version = fabric::java_version_for_game(&game);
    if busy_for(&dir) {
        return Err("该实例已有进行中的搭建任务，请等待完成".to_owned());
    }
    let ready = fabric::jre_available_versions(&root);
    if ready.is_empty() {
        return Err(
            "随包 Java 运行时（17 / 21 / 25）都还没解压完成，请先在面板「运行时」确认 JRE 已就绪"
                .to_owned(),
        );
    }
    let native_lib_dir = std::env::var("MC_NODE_NATIVE_LIB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/data/local/tmp"));

    let id = format!("setup-{}", now());
    let task = Arc::new(Mutex::new(Task {
        id: id.clone(),
        dir: dir.clone(),
        state: "running",
        step: "准备中".to_owned(),
        progress: 0,
        logs: Vec::new(),
        error: String::new(),
        started_at: now(),
    }));
    if let Ok(mut registry) = registry().lock() {
        // 只保留最近 8 个任务，避免长期运行堆积。
        while registry.len() >= 8 {
            let oldest = registry.keys().next().cloned();
            if let Some(key) = oldest {
                registry.remove(&key);
            } else {
                break;
            }
        }
        registry.insert(id.clone(), Arc::clone(&task));
    }

    let thread_task = Arc::clone(&task);
    std::thread::spawn(move || {
        // 0.9.8：搭建全程持有唤醒锁，息屏也不冻结下载；结束必定释放（含失败路径）。
        net::wake_on();
        let result = run_setup(
            &thread_task,
            &dir,
            &game,
            &loader,
            &installer,
            java_version,
            &root,
            &native_lib_dir,
            xmx_mb,
        );
        net::wake_off();
        if let Ok(mut guard) = thread_task.lock() {
            match result {
                Ok(()) => {
                    guard.state = "done";
                    guard.progress = 100;
                    guard.step = "搭建完成".to_owned();
                }
                Err(error) => {
                    guard.state = "error";
                    guard.error = error.clone();
                    guard.step = "搭建失败".to_owned();
                }
            }
        }
    });
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
fn run_setup(
    task: &Arc<Mutex<Task>>,
    dir: &Path,
    game: &str,
    loader: &str,
    installer: &str,
    java_version: u32,
    root: &Path,
    native_lib_dir: &Path,
    xmx_mb: u32,
) -> Result<(), String> {
    push(task, format!("开始在线搭建 Fabric 服务端：Minecraft {game} / Loader {loader} / Installer {installer}"));
    step(task, 3, "检查网络与下载桥");
    let probe = net::probe();
    if probe.get("ok").and_then(Json::as_bool) != Some(true) {
        return Err(format!(
            "无法连接下载桥：{}。请确认 App 在前台运行、已授予联网权限，且手机能访问互联网。",
            probe.get("error").and_then(Json::as_str).unwrap_or("未知错误")
        ));
    }
    if probe.get("online").and_then(Json::as_bool) != Some(true) {
        push(task, "提示：外网探测未通过，仍继续尝试下载（部分网络会拦截探测请求）。");
    }
    std::fs::create_dir_all(dir.join("libraries")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir.join("tmp")).map_err(|e| e.to_string())?;

    // ---- 1. 准备 Fabric Installer（随包优先，联网兜底） ----
    // 0.5.2：用户提供的官方 fabric-installer-1.1.2.jar 已随 APK 内置，
    // App 首启释放并通过 MC_NODE_INSTALLER_JAR 传入绝对路径。在线搭建
    // 直接用它生成任意版本的 Fabric 服务端，完全不依赖 meta 的
    // /server/json（已下线）与 /server/jar 下载；仅当随包文件缺失时才回退联网。
    step(task, 8, "准备 Fabric Installer");
    let installer_jar = dir.join("fabric-installer.jar");
    let bundled = bundled_installer(root);
    let size = if bundled.is_file() {
        push(task, format!("使用随包官方 Fabric Installer 1.1.2：{}", bundled.display()));
        push(task, "支持任意官方游戏版本（含 26.x 年份版与快照），无需下载安装器。");
        std::fs::copy(&bundled, &installer_jar)
            .map_err(|e| format!("复制随包 installer 失败：{e}"))?;
        std::fs::metadata(&installer_jar).map(|m| m.len()).unwrap_or(0)
    } else {
        push(task, format!("随包 installer 不可用（{}），回退下载官网 use/server 同款直链。", bundled.display()));
        let jar_url = fabric::launcher_url(game, loader, installer);
        net::fetch_file(&jar_url, &installer_jar, 120)?
    };
    let bytes = std::fs::read(&installer_jar).map_err(|e| e.to_string())?;
    if bytes.len() < 4 || &bytes[0..2] != b"PK" {
        return Err("下载到的启动器不是有效 jar（可能返回了 HTML 错误页）".to_owned());
    }
    let has_installer = find_bytes(&bytes, b"net/fabricmc/installer/ServerLauncher");
    let has_launcher = find_bytes(&bytes, b"net/fabricmc/loader/impl/launch/server/FabricServerLauncher");
    let has_properties = find_bytes(&bytes, b"install.properties");
    let installer_main = if has_properties {
        INSTALLER_MAIN
    } else {
        INSTALLER_CLI_MAIN
    };
    push(task, format!("已准备安装器 {size} B（installer={has_installer}, launcher={has_launcher}）"));
    push(task, format!("安装器无人值守入口：{installer_main}"));
    let mut main_class = fabric::OFFLINE_MAIN_CLASS.to_owned();

    // ---- 1.5 Java 运行时自检（0.6.0）----
    // 旧版本（1.21.8 及以下）走 JRE 17 / 21，26.x 走 JRE 25。真机上出现过
    // 「26.3 能搭、1.21.x 搭不了」：同一个 installer、同一份依赖，唯一变量就是
    // JRE。所以这里先用 installer 的 CLI 主类当探针，把每个随包 JRE 真跑一遍，
    // 只采用「JVM 能起来」的那个，并把每个版本的结果写进日志。
    step(task, 12, "Java 运行时自检");
    let java_version = pick_java_version(
        task,
        dir,
        root,
        native_lib_dir,
        java_version,
        &installer_jar,
        xmx_mb,
    )?;

    // ---- 2. 拉取 Fabric 依赖库清单并预下载（0.5.3：profile/json 端点）----
    // 0.5.2 用的 /server/json 已被 Fabric 下线（全版本 404）；
    // 0.5.3 改用仍在线的 /v2/versions/loader/{game}/{loader}/profile/json。
    // 注意：profile 的 mainClass 是 KnotClient（客户端入口），服务端仍用
    // FabricServerLauncher，所以这里只取 libraries，不覆盖主类。
    step(task, 16, "获取 Fabric 依赖库清单并预下载");
    let profile_url = fabric::profile_url(game, loader);
    let libraries: Vec<Json> = match net::fetch_json(&profile_url, 25) {
        Ok(value) => {
            let items = value
                .get("libraries")
                .and_then(Json::as_array)
                .map(|items| items.to_vec())
                .unwrap_or_default();
            push(task, format!("依赖清单可用：{0} 个库将预下载到 libraries/", items.len()));
            items
        }
        Err(error) => {
            push(task, format!("依赖清单获取失败（不阻断）：{error}"));
            push(task, "缺失的依赖会在 Installer 运行时自动补齐。");
            Vec::new()
        }
    };
    let total = libraries.len().max(1);
    for (index, library) in libraries.iter().enumerate() {
        let name = match library.get("name").and_then(Json::as_str) {
            Some(value) => value,
            None => continue,
        };
        let Some(rel) = maven_path(name) else {
            push(task, format!("跳过无法解析的依赖名：{name}"));
            continue;
        };
        // 官方 meta 里的 Maven 坐标也可能被污染，落盘前统一走路径校验，
        // 与 Android 下载桥的 safeDest 规则保持一致。
        let target = net::safe_dest(&dir.join("libraries"), &rel)
            .map_err(|e| format!("依赖路径非法：{name}（{e}）"))?;
        if target.is_file() && std::fs::metadata(&target).map(|m| m.len() > 0).unwrap_or(false) {
            continue;
        }
        let base = library
            .get("url")
            .and_then(Json::as_str)
            .unwrap_or("https://maven.fabricmc.net/");
        let url = format!("{}{}", base.trim_end_matches('/').to_owned() + "/", rel);
        step(task, (16 + 22 * index / total) as u8, format!("下载依赖 {}/{}", index + 1, total));
        // 0.5.3：断点续传重试；仍失败只警告——安装器运行时会自动补齐缺失库。
        let result = net::fetch_file_resumable(&url, &target, None, 90, 3, |_| {});
        match result {
            Ok(size) => push(task, format!("  {rel} ({size} B)")),
            Err(error) => push(task, format!("  {rel} 预下载失败（安装器会自动补齐）：{error}")),
        }
    }

    // ---- 4. 下载 Mojang 官方原版 server.jar ----
    // 0.5.2：预下载成功就不再给 installer 传 -downloadMinecraft，避免手机
    // 重复下载同一份 40+ MB 的 server.jar；预下载失败才交给 installer 自补。
    step(task, 55, "下载 Mojang 官方原版 server.jar");
    let mut vanilla_error = String::new();
    let vanilla_ready = match download_vanilla_server(task, dir, game) {
        Ok(size) => {
            push(task, format!("官方 server.jar 已就位：{size} B"));
            true
        }
        Err(error) => {
            vanilla_error = error.clone();
            push(task, format!("官方 server.jar 预下载失败：{error}（交给 Installer 自行补齐）"));
            false
        }
    };

    // ---- 5. 视 jar 类型生成 fabric-server-launch.jar ----
    let launch_jar = dir.join(fabric::OFFLINE_LAUNCH_JAR);
    // 0.9.2：上次已经生成过启动器、只是 server.jar 没下完时，重试不必再跑
    // 一遍 Installer（它联网慢且容易失败），直接进第 5.5 步补 jar。
    let reuse_launcher = launch_jar.is_file() && !vanilla_ready;
    if reuse_launcher {
        step(task, 72, "复用已有启动器");
        push(task, "检测到 fabric-server-launch.jar 已存在，本次跳过 Installer，只补下载缺失文件。");
    } else if has_launcher && !has_installer {
        step(task, 72, "安装启动器");
        std::fs::copy(&installer_jar, &launch_jar).map_err(|e| e.to_string())?;
        push(task, "服务端 jar 本身就是 launcher，直接落盘为 fabric-server-launch.jar".to_owned());
    } else {
        step(task, 65, "运行 Fabric Installer 生成启动器");
        let plan = jvm::LaunchPlan {
            jre_dir: fabric::jre_dir(root, java_version),
            work_dir: dir.to_path_buf(),
            jar: installer_jar.clone(),
            game_jar: None,
            class_path: installer_jar.display().to_string(),
            main_class: installer_main.to_owned(),
            main_args: {
                let mut args = vec![
                    "server".to_owned(),
                    "-mcversion".to_owned(),
                    game.to_owned(),
                    "-loader".to_owned(),
                    loader.to_owned(),
                ];
                if !vanilla_ready {
                    args.push("-downloadMinecraft".to_owned());
                }
                args
            },
            native_lib_dir: native_lib_dir.to_path_buf(),
            xmx_mb,
            extra_options: Vec::new(),
            compat_dir: fabric::compat_dir(root),
            cacerts: fabric::jre_dir(root, java_version).join("lib/security/cacerts"),
        };
        match jvm::spawn_child(&plan, None) {
            Ok(child) => {
                let outcome = collect_child(task, child, Duration::from_secs(480));
                push(task, format!("Installer 退出码：{outcome}"));
            }
            Err(error) => push(task, format!("无法启动 Installer 子进程：{error}")),
        }
        if !launch_jar.is_file() {
            // 兜底：installer 产物可能被命名为别的名字，扫描实例目录找 launcher。
            if let Some(found) = find_launcher_jar(dir) {
                std::fs::copy(&found, &launch_jar).map_err(|e| e.to_string())?;
                push(task, format!("已把 {} 落盘为 {}", found.display(), launch_jar.display()));
            }
        }
        if !launch_jar.is_file() {
            // 最后兜底：把 installer jar 当 launcher 用（若它内含 launcher 类）。
            if has_launcher {
                std::fs::copy(&installer_jar, &launch_jar).map_err(|e| e.to_string())?;
                push(task, "Installer 未生成 launcher，改用同包内的 FabricServerLauncher".to_owned());
            } else {
                return Err(
                    format!(
                        "Installer 未能生成 fabric-server-launch.jar（本次使用的 Java {java_version}）。\n\
                         可能原因：手机网络无法访问 Mojang / Fabric Maven，该版本组合在 Fabric 侧不存在，\n\
                         或该 JRE 与 Minecraft {game} 不兼容（可换 Loader 版本或换个游戏版本再试）。\n\
                         你仍可用「文件」页的「上传服务器目录」，把电脑上装好的完整服务端传进来。"
                    )
                );
            }
        }
    }
    if main_class.is_empty() {
        main_class = fabric::OFFLINE_MAIN_CLASS.to_owned();
    }

    // ---- 5.5 兜底：Installer 联网失败时，server.jar 可能仍缺失 ----
    // 0.9.2：手机上安装器常因 Java HttpClient 的 TLS/代理问题退出 1，
    // 即使它成功生成了 fabric-server-launch.jar，也不会带回 game jar。
    // 这里删掉可能残留的空文件，再用多源续传补一次。
    if fabric::find_game_jar(dir, None).is_none() {
        let candidate = dir.join("server.jar");
        if candidate.is_file() {
            let len = std::fs::metadata(&candidate).map(|m| m.len()).unwrap_or(0);
            if len < 1024 {
                let _ = std::fs::remove_file(&candidate);
            }
        }
        step(task, 80, "补下载官方 server.jar");
        push(task, "Installer 未带回 game jar，改为由节点直接下载（支持断点续传）。");
        match download_vanilla_server(task, dir, game) {
            Ok(size) => {
                push(task, format!("官方 server.jar 补下载成功：{size} B"));
                vanilla_error.clear();
            }
            Err(error) => {
                vanilla_error = error.clone();
                push(task, format!("官方 server.jar 补下载仍失败：{error}"));
            }
        }
    }

    // ---- 6. 写启动配置（0.5.1：与面板数据双向绑定，绝不覆盖已有配置）----
    // 旧实现无条件 write_server_properties(..., 25565, ...)，会把面板分配的
    // 端口和玩家手改的 server.properties 全部冲掉，是「面板与配置不同步」的
    // 最大来源之一。现在只在文件缺失时生成，端口沿用 node.json 的绑定值。
    step(task, 88, "写入启动配置并同步面板数据");
    for note in crate::config_sync::prepare_setup(dir).unwrap_or_default() {
        push(task, note);
    }
    for note in crate::config_sync::write_setup_result(dir, game, loader, installer, java_version)
        .unwrap_or_default()
    {
        push(task, format!("面板数据同步：{note}"));
    }
    if let Some(vanilla) = fabric::find_game_jar(dir, None) {
        if let Ok(absolute) = fabric::write_launcher_properties(dir, &vanilla) {
            push(task, format!("已写入 launcher.properties：serverJar={absolute}"));
        }
    }
    let conf = format!(
        "# MC Node 0.5.1 在线搭建生成（可在面板「启动文件」里修改）\n\
         jar={}\n\
         main={}\n\
         game_jar=server.jar\n",
        fabric::OFFLINE_LAUNCH_JAR, main_class
    );
    std::fs::write(dir.join(fabric::LAUNCH_CONF), conf).map_err(|e| e.to_string())?;

    // ---- 7. 校验 ----
    step(task, 96, "校验服务端完整性");
    match fabric::resolve_launch(dir) {
        Ok(layout) => {
            push(task, format!("校验通过：jar={}, 主类={}", layout.jar.display(), layout.main_class));
        }
        Err(error) => {
            let mut message = format!("搭建完成但启动校验未通过：{error}");
            if !vanilla_error.is_empty() {
                message.push_str(&format!(
                    "\n官方 server.jar 下载失败原因：{vanilla_error}\n                     再点一次「开始搭建」即可只补下载缺失文件（已下载部分会从断点续传，不会重装 Fabric）。"
                ));
            }
            return Err(message);
        }
    }
    push(task, "搭建完成！回到实例卡片点「启动」即可开服（此后全程离线，不再需要联网）。".to_owned());
    Ok(())
}

/// 从 Mojang version manifest 找到对应版本的官方 server.jar 并下载。
/// 0.5.2：随包官方 Fabric Installer 的绝对路径。
/// App 首启释放到私有目录后通过环境变量传入；环境变量缺失时回退到节点根。
fn bundled_installer(root: &Path) -> PathBuf {
    std::env::var("MC_NODE_INSTALLER_JAR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("fabric-installer.jar"))
}

/// 从 Mojang 官方清单取 server.jar 的地址 / SHA-1 / 大小。
fn vanilla_meta(game: &str) -> Result<(String, Option<String>, Option<u64>), String> {
    let manifest = net::fetch_json(net::MOJANG_MANIFEST, 30)?;
    let versions = manifest
        .get("versions")
        .and_then(Json::as_array)
        .ok_or_else(|| "版本清单缺少 versions".to_owned())?;
    let mut version_url: Option<String> = None;
    for row in versions {
        if row.get("id").and_then(Json::as_str) == Some(game) {
            version_url = row.get("url").and_then(Json::as_str).map(str::to_owned);
            break;
        }
    }
    let url = version_url.ok_or_else(|| format!("Mojang 官方版本清单里没有 {game}"))?;
    let detail = net::fetch_json(&url, 30)?;
    let server = detail
        .get("downloads")
        .and_then(|d| d.get("server"))
        .ok_or_else(|| format!("{game} 没有官方 server.jar 下载地址"))?;
    let server_url = server
        .get("url")
        .and_then(Json::as_str)
        .ok_or_else(|| format!("{game} 没有官方 server.jar 下载地址"))?
        .to_owned();
    let expected = server.get("size").and_then(Json::as_u64);
    let sha1 = server
        .get("sha1")
        .and_then(Json::as_str)
        .map(str::to_owned)
        .filter(|value| value.len() == 40);
    Ok((server_url, sha1, expected))
}

/// 0.5.7：部分网络下 piston-data / launchermeta 的 TLS 会被重置，官方直链
/// 完全拉不动。BMCLAPI 是国内常用的 Minecraft 资源镜像，这里作为备用源，
/// **下载后仍按 Mojang 官方清单里的 SHA-1 校验**，来源可验证。
fn mirror_server_url(game: &str) -> String {
    format!(
        "https://bmclapi2.bangbang93.com/version/{}/server",
        crate::net::percent_encode(game)
    )
}

/// 下一个 candidate 到目标文件（断点续传 + 进度日志），返回实际字节数。
fn fetch_server_jar(
    task: &Arc<Mutex<Task>>,
    dest: &Path,
    url: &str,
    expected: Option<u64>,
) -> Result<u64, String> {
    let task_for_progress = Arc::clone(task);
    let mut last_reported = 0_u64;
    let size = net::fetch_file_resumable(url, dest, expected, 1800, 10, move |have| {
        // 大文件下载期间每 4 MB 向搭建日志报一次进度，面板能实时看到。
        if have >= last_reported + 4 * 1024 * 1024 {
            last_reported = have;
            push(&task_for_progress, format!(
                "server.jar 下载中：{} / {} MB",
                have / (1024 * 1024),
                expected.map(|total| total / (1024 * 1024)).unwrap_or(0)
            ));
        }
    })?;
    if let Some(total) = expected {
        if total > 0 && size != total {
            return Err(format!(
                "server.jar 大小不符：本地 {size} B ≠ 官方 {total} B，请重试在线搭建（支持断点续传）"
            ));
        }
    }
    Ok(size)
}

fn download_vanilla_server(task: &Arc<Mutex<Task>>, dir: &Path, game: &str) -> Result<u64, String> {
    let dest = dir.join("server.jar");
    let mut sources: Vec<(String, Option<String>, Option<u64>)> = Vec::new();
    match vanilla_meta(game) {
        Ok((url, sha1, size)) => {
            push(task, format!(
                "官方 server.jar 地址：{url}（约 {} MB）",
                size.unwrap_or(0) / (1024 * 1024)
            ));
            sources.push((url, sha1.clone(), size));
            // 0.9.2：piston-data 在部分网络下 TLS 会被重置，旧 CDN
            // launcher.mojang.com 走同一份对象存储，成功率更高。
            if let Some(hash) = sha1.clone() {
                sources.push((
                    format!("https://launcher.mojang.com/v1/objects/{hash}/server.jar"),
                    Some(hash.clone()),
                    size,
                ));
            }
            // 官方源失败时换镜像，但哈希仍用官方清单里的那一份。
            sources.push((mirror_server_url(game), sha1, size));
        }
        Err(error) => {
            push(task, format!("读取 Mojang 版本清单失败：{error}"));
            push(
                task,
                "改为从 BMCLAPI 镜像下载（拿不到官方 SHA-1，只能校验 ZIP 结构，请自行确认来源）"
                    .to_owned(),
            );
            sources.push((mirror_server_url(game), None, None));
        }
    }
    let total_sources = sources.len();
    let mut failures: Vec<String> = Vec::new();
    for (index, (url, sha1, size)) in sources.into_iter().enumerate() {
        if index > 0 {
            push(task, format!("切换备用源（{}/{}）：{url}", index + 1, total_sources));
            // 换源必须重下：不同源的字节流不保证能拼在一起。
            let _ = std::fs::remove_file(&dest);
        }
        match fetch_server_jar(task, &dest, &url, size) {
            Ok(bytes) => {
                match sha1.as_deref() {
                    Some(expected) => {
                        let actual = file_sha1(&dest)?;
                        if !actual.eq_ignore_ascii_case(expected) {
                            let _ = std::fs::remove_file(&dest);
                            failures.push(format!("SHA-1 不符（{actual}）"));
                            push(task, format!("  校验失败：SHA-1 {actual} ≠ 官方 {expected}，已删除"));
                            continue;
                        }
                        push(task, "server.jar SHA-1 校验通过".to_owned());
                    }
                    None => {
                        if !looks_like_jar(&dest) {
                            let _ = std::fs::remove_file(&dest);
                            failures.push("下载内容不是 ZIP/JAR".to_owned());
                            push(task, "  校验失败：内容不是 ZIP/JAR，已删除".to_owned());
                            continue;
                        }
                        push(task, "server.jar 结构校验通过（无官方哈希对照）".to_owned());
                    }
                }
                return Ok(bytes);
            }
            Err(error) => {
                failures.push(error.clone());
                push(task, format!("  下载失败：{error}"));
            }
        }
    }
    Err(format!(
        "server.jar 所有来源都失败：{}",
        if failures.is_empty() {
            "未知原因".to_owned()
        } else {
            failures.join("；")
        }
    ))
}

/// 没有官方 SHA-1 时的最低限度校验：ZIP 本地文件头魔数 + 合理体积。
fn looks_like_jar(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0_u8; 4];
    if file.read_exact(&mut magic).is_err() {
        return false;
    }
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    &magic == b"PK\x03\x04" && size > 5 * 1024 * 1024
}

/// 流式 SHA-1（零依赖实现），用于校验 60 MB 的官方 server.jar。
fn file_sha1(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xEFCDAB89;
    let mut h2: u32 = 0x98BADCFE;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xC3D2E1F0;
    let mut total: u64 = 0;
    let mut buffer = [0_u8; 4096];
    let mut pending: [u8; 64] = [0; 64];
    let mut pending_len: usize = 0;
    loop {
        let read = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        total += read as u64;
        let mut offset = 0;
        while offset < read {
            let take = (64 - pending_len).min(read - offset);
            pending[pending_len..pending_len + take].copy_from_slice(&buffer[offset..offset + take]);
            pending_len += take;
            offset += take;
            if pending_len == 64 {
                sha1_block(&pending, &mut h0, &mut h1, &mut h2, &mut h3, &mut h4);
                pending_len = 0;
            }
        }
    }
    let bit_len = total.wrapping_mul(8);
    let mut tail = Vec::with_capacity(72);
    tail.push(0x80_u8);
    while (pending_len + tail.len()) % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&bit_len.to_be_bytes());
    // 0.5.3 修复：最后一块必须以「pending 里未消费的残字节」开头，
    // 再接 0x80 填充与 8 字节比特长度；直接对 tail 切块会把残字节丢掉。
    let mut final_data = Vec::with_capacity(pending_len + tail.len());
    final_data.extend_from_slice(&pending[..pending_len]);
    final_data.extend_from_slice(&tail);
    for chunk in final_data.chunks(64) {
        let mut block = [0_u8; 64];
        block[..chunk.len()].copy_from_slice(chunk);
        sha1_block(&block, &mut h0, &mut h1, &mut h2, &mut h3, &mut h4);
    }
    Ok(format!("{h0:08x}{h1:08x}{h2:08x}{h3:08x}{h4:08x}"))
}

fn sha1_block(block: &[u8; 64], h0: &mut u32, h1: &mut u32, h2: &mut u32, h3: &mut u32, h4: &mut u32) {
    let mut w = [0_u32; 80];
    for (index, word) in w.iter_mut().take(16).enumerate() {
        *word = u32::from_be_bytes([
            block[index * 4],
            block[index * 4 + 1],
            block[index * 4 + 2],
            block[index * 4 + 3],
        ]);
    }
    for index in 16..80 {
        let value = w[index - 3] ^ w[index - 8] ^ w[index - 14] ^ w[index - 16];
        w[index] = value.rotate_left(1);
    }
    let (mut a, mut b, mut c, mut d, mut e) = (*h0, *h1, *h2, *h3, *h4);
    for (index, word) in w.iter().enumerate() {
        let (f, k) = match index {
            0..=19 => ((b & c) | ((!b) & d), 0x5A827999_u32),
            20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
            40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
            _ => (b ^ c ^ d, 0xCA62C1D6),
        };
        let temp = a
            .rotate_left(5)
            .wrapping_add(f)
            .wrapping_add(e)
            .wrapping_add(k)
            .wrapping_add(*word);
        e = d;
        d = c;
        c = b.rotate_left(30);
        b = a;
        a = temp;
    }
    *h0 = h0.wrapping_add(a);
    *h1 = h1.wrapping_add(b);
    *h2 = h2.wrapping_add(c);
    *h3 = h3.wrapping_add(d);
    *h4 = h4.wrapping_add(e);
}

/// `group:artifact:version[:classifier]` -> `group/artifact/version/artifact-version[-classifier].jar`
fn maven_path(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts.get(3).copied().unwrap_or("");
    let file = if classifier.is_empty() {
        format!("{artifact}-{version}.jar")
    } else {
        format!("{artifact}-{version}-{classifier}.jar")
    };
    Some(format!("{group}/{artifact}/{version}/{file}"))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn find_launcher_jar(dir: &Path) -> Option<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.to_ascii_lowercase().ends_with(".jar") || name == "fabric-installer.jar" {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&path) {
            if find_bytes(&bytes, b"net/fabricmc/loader/impl/launch/server/FabricServerLauncher") {
                return Some(path);
            }
        }
    }
    None
}

/// 采集子进程输出到任务日志，带超时保护。
fn collect_child(task: &Arc<Mutex<Task>>, mut child: Child, timeout: Duration) -> i32 {
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_task = Arc::clone(task);
    let out_thread = stdout.map(|stream| {
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().flatten() {
                push(&out_task, format!("[installer] {line}"));
            }
        })
    });
    let err_task = Arc::clone(task);
    let err_thread = stderr.map(|stream| {
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().flatten() {
                push(&err_task, format!("[installer:err] {line}"));
            }
        })
    });
    let deadline = Instant::now() + timeout;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) => {
                if Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    push(task, "Installer 超时（480 秒），已强制结束".to_owned());
                    break -1;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(_) => break -1,
        }
    };
    if let Some(handle) = out_thread {
        let _ = handle.join();
    }
    if let Some(handle) = err_thread {
        let _ = handle.join();
    }
    code
}

/// 让 setup 模块能被 api.rs 直接查询桥状态。
pub fn network_status() -> Json {
    net::probe()
}

// ===== 0.6.0：Java 运行时自检与自动选择 =====

/// 采集子进程输出（不进搭建日志），返回 (退出码, 全部行)。
fn collect_child_quiet(mut child: Child, timeout: Duration) -> (i32, Vec<String>) {
    let sink = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut handles = Vec::new();
    macro_rules! drain {
        ($stream:expr) => {
            if let Some(stream) = $stream {
                let sink = Arc::clone(&sink);
                handles.push(std::thread::spawn(move || {
                    for line in BufReader::new(stream).lines().flatten() {
                        if let Ok(mut guard) = sink.lock() {
                            if guard.len() < 400 {
                                guard.push(line);
                            }
                        }
                    }
                }));
            }
        };
    }
    drain!(child.stdout.take());
    drain!(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) => {
                if Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break -1;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(_) => break -1,
        }
    };
    for handle in handles {
        let _ = handle.join();
    }
    let lines = sink.lock().map(|guard| guard.clone()).unwrap_or_default();
    (code, lines)
}

/// 用一个真实 JVM 启动来验证某个随包 Java 运行时是否可用。
///
/// 探针就是随包 installer 的 CLI 主类：不带参数时它只打印一行
/// `Loading Fabric Installer: 1.1.2` 然后退出 0，不联网、不写实例目录，
/// 却完整走过 dlopen libjvm.so → JNI_CreateJavaVM → 主类调用这条链路，
/// 正是真机上会挂的那一段。成功时返回真实 java.version。
fn probe_java(
    dir: &Path,
    root: &Path,
    native_lib_dir: &Path,
    java_version: u32,
    installer_jar: &Path,
    xmx_mb: u32,
) -> Result<String, String> {
    if !fabric::jre_ready(root, java_version) {
        return Err("JRE 未解压完成".to_owned());
    }
    if !installer_jar.is_file() {
        return Err("探针 jar（fabric-installer.jar）缺失".to_owned());
    }
    let plan = jvm::LaunchPlan {
        jre_dir: fabric::jre_dir(root, java_version),
        work_dir: dir.to_path_buf(),
        jar: installer_jar.to_path_buf(),
        game_jar: None,
        class_path: installer_jar.display().to_string(),
        main_class: INSTALLER_CLI_MAIN.to_owned(),
        main_args: Vec::new(),
        native_lib_dir: native_lib_dir.to_path_buf(),
        xmx_mb: xmx_mb.clamp(512, 1024),
        extra_options: Vec::new(),
        compat_dir: fabric::compat_dir(root),
        cacerts: fabric::jre_dir(root, java_version).join("lib/security/cacerts"),
    };
    let child = jvm::spawn_child(&plan, None)?;
    let (code, lines) = collect_child_quiet(child, Duration::from_secs(150));
    let joined = lines.join("\n");
    let version = lines
        .iter()
        .find_map(|line| line.split("java.version=").nth(1))
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if code == 0 && joined.contains("JVM 已创建") && joined.contains("Loading Fabric Installer") {
        return Ok(version.unwrap_or_else(|| format!("Java {java_version}")));
    }
    let mut picked: Vec<String> = lines
        .iter()
        .filter(|line| {
            line.contains("失败")
                || line.contains("dlopen")
                || line.contains("JNI")
                || line.contains("Exception")
                || line.contains("Error")
                || line.contains("error")
                || line.contains("Unsupported")
                || line.contains("not supported")
        })
        .cloned()
        .collect();
    picked.dedup();
    if picked.len() > 5 {
        picked.truncate(5);
    }
    let detail = if picked.is_empty() {
        "没有任何输出（JVM 可能被系统直接杀掉）".to_owned()
    } else {
        picked.join("；")
    };
    if code == -1 {
        return Err(format!("超时 150 秒未完成；{detail}"));
    }
    Err(format!("退出码 {code}；{detail}"))
}

/// 在随包 JRE 里挑一个「真能起来」的：首选 → 25 → 21 → 17。
/// 首选优先，保证 26.3 这类版本仍用官方要求的 25；首选起不来才降级。
fn pick_java_version(
    task: &Arc<Mutex<Task>>,
    dir: &Path,
    root: &Path,
    native_lib_dir: &Path,
    preferred: u32,
    installer_jar: &Path,
    xmx_mb: u32,
) -> Result<u32, String> {
    let mut order: Vec<u32> = Vec::new();
    for version in [preferred, fabric::DEFAULT_JAVA_VERSION, 21, 17] {
        if !order.contains(&version) {
            order.push(version);
        }
    }
    let mut failures: Vec<String> = Vec::new();
    for version in order {
        if !fabric::jre_ready(root, version) {
            push(task, format!("Java {version}：未解压完成，跳过"));
            failures.push(format!("Java {version} 未解压"));
            continue;
        }
        push(task, format!("Java {version} 自检中（首次启动 JVM 约 3~10 秒）…"));
        match probe_java(dir, root, native_lib_dir, version, installer_jar, xmx_mb) {
            Ok(text) => {
                if version != preferred {
                    push(
                        task,
                        format!(
                            "注意：Minecraft 该版本官方推荐 Java {preferred}，但本机自检没通过，改用 Java {version}（可能导致启动告警）。"
                        ),
                    );
                }
                push(task, format!("Java {version} 自检通过：java.version={text}"));
                return Ok(version);
            }
            Err(error) => {
                push(task, format!("Java {version} 自检失败：{error}"));
                failures.push(format!("Java {version}：{error}"));
            }
        }
    }
    Err(format!(
        "这台手机上一个可用的 Java 运行时都没有（{}）。\n\
         说明随包 JRE 解压不完整或被系统限制执行，请卸载重装 App 后再试；\n\
         也可在面板「运行时」查看各版本是否 ready。",
        failures.join("；")
    ))
}
