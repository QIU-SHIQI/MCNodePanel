//! 面板路由：静态资源、实例控制、日志、文件管理、局域网地址探测。
//! 同一套接口同时服务 App 内 WebView 与局域网浏览器，因此统一带 CORS 头。

use crate::config::CreateRequest;
use crate::files;
use crate::http::{Request, Response};
use crate::json::{self, Json};
use crate::manager::NodeState;
use crate::panel;
use std::sync::{Arc, Mutex, MutexGuard};

pub fn handle(shared: &Arc<Mutex<NodeState>>, request: &Request) -> Response {
    with_cors(dispatch(shared, request))
}

fn with_cors(mut response: Response) -> Response {
    response
        .headers
        .push(("Access-Control-Allow-Origin".into(), "*".into()));
    response.headers.push((
        "Access-Control-Allow-Headers".into(),
        "Authorization, Content-Type".into(),
    ));
    response.headers.push((
        "Access-Control-Allow-Methods".into(),
        "GET, POST, PUT, DELETE, OPTIONS".into(),
    ));
    response
        .headers
        .push(("Cache-Control".into(), "no-store".into()));
    response
}

fn empty(status: u16) -> Response {
    Response {
        status,
        content_type: "text/plain; charset=utf-8",
        body: Vec::new(),
        headers: Vec::new(),
    }
}

fn lock_state<'a>(
    shared: &'a Arc<Mutex<NodeState>>,
) -> Result<MutexGuard<'a, NodeState>, Response> {
    shared
        .lock()
        .map_err(|_| Response::error(500, "状态锁已损坏"))
}

fn dispatch(shared: &Arc<Mutex<NodeState>>, request: &Request) -> Response {
    match request.path.as_str() {
        "/" | "/index.html" => return Response::html(panel::INDEX),
        "/app.css" => return Response::css(panel::CSS),
        "/app.js" => return Response::js(panel::JS),
        "/favicon.ico" => return empty(204),
        "/health" => {
            return Response::json(
                200,
                &crate::json! { "ok" => true, "version" => crate::VERSION },
            )
        }
        _ => {}
    }

    if request.method == "OPTIONS" {
        return empty(204);
    }

    if !request.path.starts_with("/api/") {
        return Response::error(404, "not found");
    }

    // 0.2.2 起面板不做令牌鉴权：打开即用，所有 /api/* 直接放行。
    // 如需恢复鉴权，在此处插入 token 校验（详见 README「重新启用鉴权」）。
    let parts: Vec<&str> = request
        .path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();

    match parts.as_slice() {
        ["api", "status"] if request.method == "GET" => {
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            Response::json(200, &crate::status(&mut state))
        }

        ["api", "net"] if request.method == "GET" => net_info(shared),

        ["api", "instances"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let create = CreateRequest::from_json(&body);
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match state.create(&create) {
                Ok(meta) => Response::json(
                    201,
                    &crate::json! { "ok" => true, "instance" => meta.to_json() },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id] if request.method == "DELETE" => {
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            // 运行中的实例由 delete 内部先停机，避免前端点了没反应。
            match state.delete(id) {
                Ok(()) => Response::json(200, &crate::json! { "ok" => true, "id" => *id }),
                Err(error) => Response::error(409, &error),
            }
        }

        ["api", "instances", id] if request.method == "GET" => {
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            Response::json(200, &state.status(id))
        }

        ["api", "instances", id, "start"] if request.method == "POST" => {
            control(shared, id, "start")
        }
        ["api", "instances", id, "stop"] if request.method == "POST" => control(shared, id, "stop"),
        ["api", "instances", id, "restart"] if request.method == "POST" => {
            control(shared, id, "restart")
        }

        // 0.2.3：pumpkin.toml 全量图形化配置（schema + 当前值 + 未知键）。
        ["api", "instances", id, "config"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let dir = state.instance_dir(id);
            let text = match std::fs::read_to_string(dir.join("pumpkin.toml")) {
                Ok(text) => text,
                Err(_) => crate::pumpkin::default_template("Pumpkin 26.3 默认配置"),
            };
            Response::json(
                200,
                &crate::json! {
                    "id" => *id,
                    "file" => "pumpkin.toml",
                    "schema" => crate::pumpkin::describe(&text),
                },
            )
        }

        ["api", "instances", id, "config"] if request.method == "PUT" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            match save_config(&state.instance_dir(id), &body) {
                Ok(result) => Response::json(200, &result),
                Err(error) => Response::error(400, &error),
            }
        }

        // 0.2.3：端口随机 / 校验 / 修改。
        ["api", "instances", id, "port"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let Some(instance) = state.instances.get(*id) else {
                return Response::error(404, "实例不存在");
            };
            Response::json(
                200,
                &crate::json! {
                    "game_port" => instance.meta.game_port,
                    "query_port" => instance.meta.query_port,
                    "management_port" => instance.meta.management_port,
                    "bedrock_port" => instance.meta.bedrock_port,
                    "panel_port" => instance.meta.panel_port,
                    "running" => instance.child.is_some(),
                },
            )
        }

        ["api", "instances", id, "port"] if request.method == "PUT" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let port = body
                .get("port")
                .and_then(|value| value.as_u64())
                .unwrap_or(0);
            if port == 0 || port > 65535 {
                return Response::error(400, "端口必须在 1-65535 之间");
            }
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match state.set_game_port(*id, port as u16) {
                Ok(result) => Response::json(200, &result),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "port", "check"] if request.method == "GET" => {
            let port = request
                .param("port")
                .and_then(|value| value.parse::<u16>().ok())
                .unwrap_or(0);
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            match state.check_port(Some(*id), port) {
                Ok(()) => Response::json(
                    200,
                    &crate::json! { "port" => port, "ok" => true, "reason" => "" },
                ),
                Err(reason) => Response::json(
                    200,
                    &crate::json! { "port" => port, "ok" => false, "reason" => reason.as_str() },
                ),
            }
        }

        ["api", "instances", id, "port", "random"] if request.method == "POST" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            match state.random_game_port(id) {
                Ok(port) => Response::json(
                    200,
                    &crate::json! { "port" => port, "ok" => true },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        // 0.2.3：新建实例表单用的节点级端口探测（此时实例还不存在）。
        ["api", "ports", "random"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match state.random_free_port() {
                Ok(port) => Response::json(200, &crate::json! { "port" => port, "ok" => true }),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "ports", "check"] if request.method == "GET" => {
            let port = request
                .param("port")
                .and_then(|value| value.parse::<u16>().ok())
                .unwrap_or(0);
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match state.check_port(None, port) {
                Ok(()) => Response::json(
                    200,
                    &crate::json! { "port" => port, "ok" => true, "reason" => "" },
                ),
                Err(reason) => Response::json(
                    200,
                    &crate::json! { "port" => port, "ok" => false, "reason" => reason.as_str() },
                ),
            }
        }

        ["api", "instances", id, "logs"] if request.method == "GET" => {
            let limit = request
                .param("limit")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(300);
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let text = state.logs(id, limit);
            Response::json(200, &crate::json! { "id" => *id, "text" => text.as_str() })
        }

        // 0.2.4：实例控制台。GET 走 since 增量拉取，POST 把一行命令写进进程 stdin。
        ["api", "instances", id, "console"] if request.method == "GET" => {
            let since = request
                .param("since")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
            let limit = request
                .param("limit")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match state.console_snapshot(id, since, limit) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(404, &error),
            }
        }

        ["api", "instances", id, "console"] if request.method == "POST" => {
            let body = json::parse(&request.body).unwrap_or(Json::Null);
            let line = body
                .get("line")
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned();
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match state.console_command(id, &line) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(409, &error),
            }
        }

        ["api", "instances", id, "console", "clear"] if request.method == "POST" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match state.console_clear(id) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(404, &error),
            }
        }

        ["api", "instances", id, "files"] if request.method == "GET" => {
            let relative = request.param("path").unwrap_or_default();
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::list(&root, &relative) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "file"] if request.method == "GET" => {
            let relative = request.param("path").unwrap_or_default();
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::read_text(&root, &relative) {
                Ok((content, size)) => Response::json(
                    200,
                    &crate::json! {
                        "path" => relative.as_str(),
                        "content" => content.as_str(),
                        "size" => size,
                    },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "file"] if request.method == "PUT" => {
            let relative = request.param("path").unwrap_or_default();
            let content = extract_content(request);
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::write_text(&root, &relative, &content) {
                Ok(size) => Response::json(
                    200,
                    &crate::json! { "ok" => true, "path" => relative.as_str(), "size" => size },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "file"] if request.method == "DELETE" => {
            let relative = request.param("path").unwrap_or_default();
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::remove(&root, &relative) {
                Ok(()) => Response::json(200, &crate::json! { "ok" => true, "path" => relative.as_str() }),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "mkdir"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let directory = field(&body, "path")
                .or_else(|| request.param("path"))
                .unwrap_or_default();
            let name = field(&body, "name").unwrap_or_default();
            let relative = if name.is_empty() {
                directory
            } else {
                format!("{}/{}", directory.trim_end_matches('/'), name)
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::mkdir(&root, &relative) {
                Ok(()) => Response::json(200, &crate::json! { "ok" => true, "path" => relative.as_str() }),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "rename"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let target = field(&body, "path").unwrap_or_default();
            let name = field(&body, "name").unwrap_or_default();
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::rename(&root, &target, &name) {
                Ok(path) => Response::json(200, &crate::json! { "ok" => true, "path" => path.as_str() }),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "upload"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let directory = field(&body, "dir").unwrap_or_default();
            let name = field(&body, "name").unwrap_or_default();
            let data = field(&body, "data").unwrap_or_default();
            if name.is_empty() {
                return Response::error(400, "缺少上传文件名");
            }
            let bytes = match files::base64_decode(&data) {
                Ok(bytes) => bytes,
                Err(error) => return Response::error(400, &error),
            };
            let relative = if directory.is_empty() {
                name
            } else {
                format!("{}/{}", directory.trim_end_matches('/'), name)
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::write_bytes(&root, &relative, &bytes) {
                Ok(size) => Response::json(
                    200,
                    &crate::json! { "ok" => true, "path" => relative.as_str(), "size" => size },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        _ => Response::error(404, "not found"),
    }
}

fn field(value: &Json, key: &str) -> Option<String> {
    value.get(key).and_then(Json::as_str).map(str::to_owned)
}

/// 图形化配置保存：body = {"updates": {"networking.java.max_players": 100, ...}}。
/// 逐项按 schema 校验类型与范围，全部通过才写回；写前自动备份 pumpkin.toml.bak。
fn save_config(dir: &std::path::Path, body: &Json) -> Result<Json, String> {
    let Some(updates_object) = body.get("updates").and_then(|value| value.as_object()) else {
        return Err("缺少 updates 字段".into());
    };
    let path = dir.join("pumpkin.toml");
    let original = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| crate::pumpkin::default_template("Pumpkin 26.3 默认配置"));
    let mut updates: Vec<(String, String)> = Vec::new();
    for (full, value) in updates_object {
        let Some((_, target)) = crate::pumpkin::find_field(full) else {
            return Err(format!("未知配置项 {full}"));
        };
        let literal = crate::pumpkin::literal(target.kind, value)
            .map_err(|reason| format!("{full}: {reason}"))?;
        crate::pumpkin::check_range(target, value)
            .map_err(|reason| format!("{full}: {reason}"))?;
        updates.push((full.clone(), literal));
    }
    if updates.is_empty() {
        return Ok(crate::json! { "ok" => true, "changed" => false, "count" => 0usize });
    }
    let updated = crate::pumpkin::apply(&original, &updates)?;
    crate::pumpkin::validate(&updated)?;
    if updated == original {
        return Ok(crate::json! { "ok" => true, "changed" => false, "count" => updates.len() });
    }
    let had_original = path.exists();
    if had_original {
        std::fs::copy(&path, dir.join("pumpkin.toml.bak"))
            .map_err(|error| format!("备份 pumpkin.toml 失败: {error}"))?;
    }
    std::fs::write(&path, &updated).map_err(|error| format!("写入 pumpkin.toml 失败: {error}"))?;
    Ok(crate::json! {
        "ok" => true,
        "changed" => true,
        "count" => updates.len(),
        "backup" => if had_original { "pumpkin.toml.bak" } else { "" },
    })
}

/// 兼容两种写入方式：JSON `{"content": "..."}` 或原始文本 body。
fn extract_content(request: &Request) -> String {
    let trimmed = request.body.trim_start();
    if trimmed.starts_with('{') {
        if let Ok(value) = json::parse(&request.body) {
            if let Some(content) = value.get("content").and_then(Json::as_str) {
                return content.to_owned();
            }
        }
    }
    request.body.clone()
}

fn control(shared: &Arc<Mutex<NodeState>>, id: &str, action: &str) -> Response {
    let mut state = match lock_state(shared) {
        Ok(state) => state,
        Err(response) => return response,
    };
    let result = match action {
        "start" => state.start(id),
        "stop" => state.stop(id),
        "restart" => state.restart(id),
        _ => return Response::error(404, "未知操作"),
    };
    match result {
        Ok(()) => {
            Response::json(200, &crate::json! { "ok" => true, "id" => id, "action" => action })
        }
        Err(error) => Response::error(409, &error),
    }
}

/// 返回本机在局域网中的可访问地址，供手机浏览器 / 电脑浏览器直接打开面板。
fn net_info(shared: &Arc<Mutex<NodeState>>) -> Response {
    let bind = match lock_state(shared) {
        Ok(guard) => guard.config.bind.clone(),
        Err(response) => return response,
    };
    let port = bind
        .rsplit(':')
        .next()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .unwrap_or(8081);
    let mut urls: Vec<Json> = Vec::new();
    if let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") {
        // UDP connect 不会真的发包，只用于让系统选出默认出口网卡的地址。
        if socket.connect("8.8.8.8:80").is_ok() {
            if let Ok(address) = socket.local_addr() {
                let ip = address.ip().to_string();
                if !ip.starts_with("127.") && ip != "0.0.0.0" {
                    urls.push(Json::Str(format!("http://{ip}:{port}/")));
                }
            }
        }
    }
    Response::json(
        200,
        &crate::json! {
            "bind" => bind.as_str(),
            "port" => port,
            "urls" => Json::Arr(urls),
        },
    )
}
