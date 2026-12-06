//! MC Node：MCSManager / Pterodactyl 式的节点面板，管理 Rust 写的 Pumpkin 26.3 服务端。
//! 单进程、零外部依赖、无异步运行时，可用 rustc 直接交叉编译到 Android。

mod api;
mod api_key;
mod backup;
mod compat;
mod config;
mod config_sync;
mod console;
mod fabric;
mod fabric_api;
mod files;
mod http;
mod json;
mod jvm;
mod manager;
mod metrics;
mod mod_download;
mod mods;
mod net;
mod panel;
mod players;
mod ports;
mod pumpkin;
mod setup;
mod toml;
mod tunnel;
mod whitelist;
mod zip;

use config::CreateRequest;
use http::{Request, Response};
use json::Json;
use manager::NodeState;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const VERSION: &str = "1.0.5";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // 0.5.0：独立 JVM 子进程入口。必须在 NodeState::load 之前分派，
    // 子进程不碰 node.toml、不监听面板端口，只按 plan 建 VM 跑主类。
    if args.first().map(String::as_str) == Some("run-java") {
        let code = jvm::run_java_entry(&args[1..]);
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let _ = std::io::Write::flush(&mut std::io::stderr());
        std::process::exit(code);
    }

    let mut command = "serve".to_owned();
    let mut directory: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" => {
                directory = args.get(i + 1).cloned();
                i += 2;
            }
            "serve" | "status" => {
                command = args[i].clone();
                i += 1;
            }
            "--help" | "-h" => {
                println!("mc-node [serve|status] [--dir <目录>]");
                return;
            }
            other => {
                eprintln!("忽略未知参数: {other}");
                i += 1;
            }
        }
    }
    let root = directory
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var("MC_NODE_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("node"))
        });

    let state = match NodeState::load(&root) {
        Ok(state) => state,
        Err(error) => {
            eprintln!("[mc-node] 初始化失败: {error}");
            std::process::exit(1);
        }
    };

    if command == "status" {
        let guard = Arc::new(Mutex::new(state));
        let value = status(&mut *guard.lock().unwrap());
        println!("{}", value.to_string_compact());
        return;
    }

    let bind: SocketAddr = state
        .config
        .bind
        .parse()
        .unwrap_or_else(|_| "0.0.0.0:8081".parse().unwrap());
    // 0.5.6：内网穿透随节点自启（配置里勾了才有动作，失败只写 stderr）。
    let tunnel_root = state.root.clone();
    let auth_note = if state.config.api_key.is_empty() {
        "免鉴权（可在设置里启用 API Key）"
    } else {
        "API Key 已启用"
    };
    let shared = Arc::new(Mutex::new(state));
    println!("[mc-node] 面板已启动: http://{bind}/  （{auth_note}）");
    tunnel::autostart(&tunnel_root);

    // 0.5.0：进程守护。默认情况下实例被 mod 的 System.exit 停掉后自动拉起，
    // 节点本身常驻，控制台缓冲与轮询不中断。用户显式点「停止」才会关闭守护。
    let watchdog_state = Arc::clone(&shared);
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        if let Ok(mut guard) = watchdog_state.lock() {
            guard.supervise_tick();
        }
    });

    let handler: http::Handler = Arc::new(move |request| api::handle(&shared, request));
    if let Err(error) = http::serve(bind, handler) {
        eprintln!("[mc-node] 面板服务失败: {error}");
        std::process::exit(1);
    }
}

pub fn status(state: &mut NodeState) -> Json {
    let ids: Vec<String> = state.instances.keys().cloned().collect();
    let mut instances = Vec::new();
    for id in ids {
        instances.push(state.status(&id));
    }
    let running = instances
        .iter()
        .filter(|value| value.get("phase").and_then(Json::as_str) == Some("running"))
        .count();
    let engine = if state.config.horizon() {
        "Horizon 26.3 (Rust)"
    } else {
        "Pumpkin 26.3 (Rust)"
    };
    crate::json! {
        "version" => VERSION,
        "engine" => engine,
        "total" => instances.len(),
        "running" => running,
        "instances" => Json::Arr(instances),
    }
}

// 旧路由保留作为回退参考（0.2.2 起由 api::handle 统一处理，含文件管理与 CORS）。
#[allow(dead_code)]
fn route_legacy(shared: &Arc<Mutex<NodeState>>, request: &Request) -> Response {
    match request.path.as_str() {
        "/" | "/index.html" => return Response::html(panel::INDEX),
        "/app.css" => return Response::css(panel::CSS),
        "/app.js" => return Response::js(panel::JS),
        _ => {}
    }

    if !request.path.starts_with("/api/") {
        return Response::error(404, "not found");
    }

    // 0.2.2 起不再做令牌校验（旧路由仅作回退参考）。
    let parts: Vec<&str> = request.path.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        ["api", "status"] if request.method == "GET" => {
            let mut guard = match shared.lock() {
                Ok(guard) => guard,
                Err(_) => return Response::error(500, "状态锁已损坏"),
            };
            Response::json(200, &status(&mut guard))
        }

        ["api", "instances"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let create = CreateRequest::from_json(&body);
            let mut guard = match shared.lock() {
                Ok(guard) => guard,
                Err(_) => return Response::error(500, "状态锁已损坏"),
            };
            match guard.create(&create) {
                Ok(meta) => Response::json(201, &crate::json! { "ok" => true, "instance" => meta.to_json() }),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, action] if request.method == "POST" => {
            let mut guard = match shared.lock() {
                Ok(guard) => guard,
                Err(_) => return Response::error(500, "状态锁已损坏"),
            };
            let detail: Json = match *action {
                "start" => match guard.start(id) {
                    Ok(()) => Json::Null,
                    Err(error) => return Response::error(409, &error),
                },
                "stop" => match guard.stop(id) {
                    Ok(()) => Json::Null,
                    Err(error) => return Response::error(409, &error),
                },
                "restart" => match guard.restart(id) {
                    Ok(()) => Json::Null,
                    Err(error) => return Response::error(409, &error),
                },
                "command" => match command(&mut guard, id, &request.body) {
                    Ok(value) => value,
                    Err(error) => return Response::error(409, &error),
                },
                _ => return Response::error(404, "未知操作"),
            };
            Response::json(200, &crate::json! { "ok" => true, "detail" => detail })
        }

        ["api", "instances", id] if request.method == "DELETE" => {
            let mut guard = match shared.lock() {
                Ok(guard) => guard,
                Err(_) => return Response::error(500, "状态锁已损坏"),
            };
            match guard.delete(id) {
                Ok(()) => Response::json(200, &crate::json! { "ok" => true }),
                Err(error) => Response::error(409, &error),
            }
        }

        ["api", "instances", id, "logs"] if request.method == "GET" => {
            let guard = match shared.lock() {
                Ok(guard) => guard,
                Err(_) => return Response::error(500, "状态锁已损坏"),
            };
            let limit = request
                .param("limit")
                .and_then(|value| value.parse().ok())
                .unwrap_or(300);
            let log_text = guard.logs(id, limit);
            let lines: Vec<Json> = log_text.lines().map(Json::from).collect();
            Response::json(200, &crate::json! { "lines" => Json::Arr(lines) })
        }

        ["api", "instances", id, "files"] if request.method == "GET" => {
            let guard = match shared.lock() {
                Ok(guard) => guard,
                Err(_) => return Response::error(500, "状态锁已损坏"),
            };
            let path = request.param("path").unwrap_or_default();
            match guard.list_files(id, &path) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "file"] if request.method == "GET" => {
            let guard = match shared.lock() {
                Ok(guard) => guard,
                Err(_) => return Response::error(500, "状态锁已损坏"),
            };
            let path = request.param("path").unwrap_or_else(|| "pumpkin.toml".into());
            match guard.read_file(id, &path) {
                Ok(content) => Response::json(
                    200,
                    &crate::json! { "path" => path.as_str(), "content" => content.as_str() },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "file"] if request.method == "PUT" => {
            let guard = match shared.lock() {
                Ok(guard) => guard,
                Err(_) => return Response::error(500, "状态锁已损坏"),
            };
            let path = request.param("path").unwrap_or_else(|| "pumpkin.toml".into());
            match guard.write_file(id, &path, &request.body) {
                Ok(()) => Response::json(200, &crate::json! { "ok" => true }),
                Err(error) => Response::error(400, &error),
            }
        }

        _ => Response::error(404, "not found"),
    }
}

fn command(state: &mut NodeState, id: &str, body: &str) -> Result<Json, String> {
    let request = json::parse(body).map_err(|e| format!("请求格式错误: {e}"))?;
    let line = request
        .get("line")
        .and_then(Json::as_str)
        .ok_or_else(|| "缺少 line 字段".to_owned())?;
    if line.is_empty() || line.len() > 4096 {
        return Err("命令长度非法".into());
    }
    state.api(
        id,
        "POST",
        "/api/v1/command",
        Some(&crate::json! { "line" => line }),
    )
}
