//! Android 入口：用 Rust 的 NativeActivity 承载 MC Node（多实例面板）。
//!
//! 这个 crate 不包含 MC 协议实现。真正的服务端是 Starling/Horizon 的 Rust 引擎：
//!   - libmc_node.so       节点面板与进程管理（本工程 mc-node）
//!   - libhorizon_server.so 每个实例的 supervisor / 控制 API / 面板 / 备份
//!   - libhorizon_engine.so headless 游戏引擎
//! 本文件负责：建目录、写 node.toml、拉起节点、按需启动 frpc、处理生命周期结束。

use android_activity::{AndroidApp, MainEvent, PollEvent};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const NODE_LIB: &str = "libmc_node.so";
const ENGINE_LIB: &str = "libhorizon_engine.so";
const FRPC_LIB: &str = "libnatfrp_frpc.so";
const DEFAULT_NODE_TOML: &str = include_str!("default_node.toml");
const FRPC_CONFIG: &str = "/sdcard/mcserver/frpc.txt";

#[no_mangle]
pub extern "C" fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("RustMCServer"),
    );

    let data_dir: PathBuf = app
        .internal_data_path()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|_| PathBuf::from("/data/local/tmp/mcserver"));
    let node_dir = data_dir.join("node");
    if let Err(e) = std::fs::create_dir_all(&node_dir) {
        log::error!("创建节点目录失败: {e}");
        return;
    }

    let lib_dir = native_library_dir();
    let engine_bin = lib_dir.join(ENGINE_LIB);

    let config = node_dir.join("node.toml");
    if !config.exists() {
        let token = random_token();
        let text = DEFAULT_NODE_TOML
            .replacen("token = \"change-me\"", &format!("token = \"{token}\""), 1)
            .replacen(
                "engine_bin = \"\"",
                &format!("engine_bin = \"{}\"", engine_bin.display()),
                1,
            );
        if let Err(e) = std::fs::write(&config, text) {
            log::error!("写入 node.toml 失败: {e}");
            return;
        }
        log::info!("面板令牌: {token}（也在 node.toml 中）");
    }

    let node_bin = lib_dir.join(NODE_LIB);
    if !node_bin.exists() {
        log::error!("找不到节点程序: {}", node_bin.display());
        return;
    }

    let log_path = node_dir.join("node.log");
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();
    let mut command = Command::new(&node_bin);
    command
        .arg("serve")
        .arg("--dir")
        .arg(&node_dir)
        .env("RUST_BACKTRACE", "1")
        .stdin(Stdio::null());
    if let Some(log) = log.try_clone().ok() {
        command.stdout(log);
    }
    if let Some(log) = log {
        command.stderr(log);
    }
    let mut node: Child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            log::error!("启动 MC Node 失败: {e}");
            return;
        }
    };
    log::info!(
        "MC Node 已启动；面板 http://手机IP:8081/ ，日志 {}",
        log_path.display()
    );

    // natfrp / SakuraFrp：文件内容就是 frpc 的启动参数 `<访问密钥>:<隧道ID>`。
    let mut frpc: Option<Child> = None;
    if let Ok(param) = std::fs::read_to_string(FRPC_CONFIG) {
        let param = param.trim();
        if !param.is_empty() {
            let frpc_bin = lib_dir.join(FRPC_LIB);
            match Command::new(&frpc_bin)
                .arg("-f")
                .arg(param)
                .env("HOME", &data_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(child) => {
                    log::info!("natfrp frpc 已启动");
                    frpc = Some(child);
                }
                Err(e) => log::error!("启动 frpc 失败: {e}"),
            }
        }
    } else {
        log::warn!("未找到 {FRPC_CONFIG}，面板仅局域网可用；如需公网请写入 '访问密钥:隧道ID'");
    }

    loop {
        let mut terminate = false;
        match app.poll_events(Some(Duration::from_millis(200)), |event| {
            if matches!(event, MainEvent::Terminate { .. }) {
                terminate = true;
            }
        }) {
            PollEvent::Main(_) | PollEvent::Wake(_) | PollEvent::Timeout => {}
            _ => {}
        }

        if terminate {
            if let Some(child) = frpc.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = node.kill();
            let _ = node.wait();
            log::info!("收到终止事件，节点已停止");
            return;
        }

        match node.try_wait() {
            Ok(Some(status)) => {
                log::warn!("MC Node 退出: {status}；查看 {}", log_path.display());
                if let Some(child) = frpc.as_mut() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                return;
            }
            Ok(None) => {}
            Err(e) => {
                log::error!("检查节点状态失败: {e}");
                return;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn random_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("mc{:032x}", nanos as u64 ^ (nanos >> 64) as u64)
}

/// APK 的 nativeLibraryDir 没有稳定的 Rust API；扫描 /data/app 下本包的 lib 目录。
fn native_library_dir() -> PathBuf {
    let package = "io.github.juanluci.mcserver";
    if let Ok(entries) = std::fs::read_dir("/data/app") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.contains(package) {
                let candidate = entry.path().join("lib/arm64");
                if candidate.exists() {
                    return candidate;
                }
            }
        }
    }
    PathBuf::from("/data/local/tmp")
}
