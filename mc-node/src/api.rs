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
    // 1.0.3：API Key 只约束「外部脚本 / AI 调用」，本机面板与 App 免密钥。
    // 面板 JS 带 X-MCNode-UI 头、下载走 ?ui=1，浏览器同源请求带 mcn_ui Cookie，
    // 三者任一命中即视为可信 UI，跳过密钥校验。外部 curl / Python 不带这些标识，仍需密钥。
    let ui = is_ui_request(request);
    let need_auth = request.path.starts_with("/api/") && !auth_exempt(request) && !ui;
    let response = if need_auth {
        let configured = match lock_state(shared) {
            Ok(state) => state.config.api_key.clone(),
            Err(response) => return with_cors(response),
        };
        if !configured.is_empty() && !crate::api_key::matches(request, &configured) {
            Response::error(
                401,
                "API Key 无效或缺失：请用 Authorization: Bearer <key>、X-API-Key 头或 ?api_key= 参数；本机面板无需密钥。",
            )
        } else {
            dispatch(shared, request)
        }
    } else {
        dispatch(shared, request)
    };
    let mut response = with_cors(response);
    // 浏览器首次打开面板时种下会话 Cookie，之后同源请求（含文件下载）自动免鉴权。
    if request.method == "GET"
        && (request.path == "/" || request.path == "/index.html")
        && response.status == 200
    {
        response.headers.push((
            "Set-Cookie".into(),
            "mcn_ui=1; Path=/; SameSite=Lax; Max-Age=2592000".into(),
        ));
    }
    response
}

/// 密钥管理端点与预检请求不走全局校验，但改密钥时仍会单独校验旧密钥。
fn auth_exempt(request: &Request) -> bool {
    request.method == "OPTIONS"
        || (request.method == "GET" && request.path == "/api/auth/status")
        || (request.method == "POST" && request.path == "/api/auth/key")
        || (request.method == "POST" && request.path == "/api/auth/key/regenerate")
        || (request.method == "DELETE" && request.path == "/api/auth/key")
}

/// 判断是否来自本机面板 / App（可信 UI），这类请求不需要 API Key。
fn is_ui_request(request: &Request) -> bool {
    if request
        .header("x-mcnode-ui")
        .map(|value| value.trim() == "1")
        .unwrap_or(false)
    {
        return true;
    }
    if request.param("ui").as_deref() == Some("1") {
        return true;
    }
    if let Some(cookie) = request.header("cookie") {
        if cookie
            .split(';')
            .any(|part| part.trim().starts_with("mcn_ui=1"))
        {
            return true;
        }
    }
    false
}

fn with_cors(mut response: Response) -> Response {
    response
        .headers
        .push(("Access-Control-Allow-Origin".into(), "*".into()));
    response.headers.push((
        "Access-Control-Allow-Headers".into(),
        "Authorization, Content-Type, X-API-Key, X-MCNode-UI".into(),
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
        body_file: None,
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
        // 1.0.1：API Key 状态查询（不回显完整密钥，便于面板判断是否已启用）。
        ["api", "auth", "status"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let configured = !state.config.api_key.is_empty();
            let hint = crate::api_key::hint(&state.config.api_key);
            Response::json(
                200,
                &crate::json! {
                    "configured" => configured,
                    "hint" => hint.as_str(),
                    "version" => crate::VERSION,
                },
            )
        }

        // 1.0.1：设置 / 更换 API Key。body 可带 {"key": "..."}；留空则自动生成。
        // 已配置密钥时，必须带当前密钥才能改动。
        ["api", "auth", "key"] if request.method == "POST" => {
            let parsed = json::parse(&request.body).unwrap_or(Json::Null);
            let requested = field(&parsed, "key").unwrap_or_default();
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let current = state.config.api_key.clone();
            if !current.is_empty() && !crate::api_key::matches(request, &current) {
                return Response::error(401, "修改 API Key 需要先提供当前密钥");
            }
            let key = if requested.trim().is_empty() {
                crate::api_key::generate()
            } else {
                requested.trim().to_owned()
            };
            if !crate::api_key::valid_format(&key) {
                return Response::error(400, "密钥需 12-256 字符且不含控制字符");
            }
            state.config.api_key = key.clone();
            if let Err(error) = state.save_config() {
                return Response::error(500, &format!("保存配置失败: {error}"));
            }
            let hint = crate::api_key::hint(&key);
            Response::json(
                200,
                &crate::json! {
                    "ok" => true,
                    "key" => key.as_str(),
                    "hint" => hint.as_str(),
                },
            )
        }

        // 1.0.1：重新生成 API Key（必须带当前密钥）。
        ["api", "auth", "key", "regenerate"] if request.method == "POST" => {
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let current = state.config.api_key.clone();
            if !current.is_empty() && !crate::api_key::matches(request, &current) {
                return Response::error(401, "重新生成 API Key 需要先提供当前密钥");
            }
            let key = crate::api_key::generate();
            state.config.api_key = key.clone();
            if let Err(error) = state.save_config() {
                return Response::error(500, &format!("保存配置失败: {error}"));
            }
            let hint = crate::api_key::hint(&key);
            Response::json(
                200,
                &crate::json! {
                    "ok" => true,
                    "key" => key.as_str(),
                    "hint" => hint.as_str(),
                },
            )
        }

        // 1.0.1：清除 API Key，恢复免鉴权（必须带当前密钥）。
        ["api", "auth", "key"] if request.method == "DELETE" => {
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let current = state.config.api_key.clone();
            if !current.is_empty() && !crate::api_key::matches(request, &current) {
                return Response::error(401, "清除 API Key 需要先提供当前密钥");
            }
            state.config.api_key.clear();
            if let Err(error) = state.save_config() {
                return Response::error(500, &format!("保存配置失败: {error}"));
            }
            Response::json(200, &crate::json! { "ok" => true, "configured" => false })
        }

        ["api", "status"] if request.method == "GET" => {
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            Response::json(200, &crate::status(&mut state))
        }

        // 1.0.7：QQ 机器人面板桥接。浏览器下发命令，App 内引擎轮询执行并回写状态。
        ["api", "qqbot", "command"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            Response::json(200, &crate::qqbot_bridge::get_command(&state.root))
        }

        ["api", "qqbot", "command"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match crate::qqbot_bridge::set_command(&state.root, &body) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "qqbot", "command", "ack"] if request.method == "POST" => {
            let body = json::parse(&request.body).unwrap_or(Json::Null);
            let seq = body.get("seq").and_then(Json::as_f64).unwrap_or(0.0) as u64;
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            Response::json(200, &crate::qqbot_bridge::ack_command(&state.root, seq))
        }

        ["api", "qqbot", "status"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            Response::json(200, &crate::qqbot_bridge::get_status(&state.root))
        }

        ["api", "qqbot", "status"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(_) => return Response::error(400, "请求格式错误"),
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match crate::qqbot_bridge::set_status(&state.root, &body) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(500, &error),
            }
        }

        // 1.1.7：设备控制桥接。浏览器下发白名单命令，App 回写手机状态。
        ["api", "device", "command"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            Response::json(200, &crate::device_bridge::get_command(&state.root))
        }
        ["api", "device", "command"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match crate::device_bridge::set_command(&state.root, &body) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(400, &error),
            }
        }
        ["api", "device", "command", "ack"] if request.method == "POST" => {
            let body = json::parse(&request.body).unwrap_or(Json::Null);
            let seq = body.get("seq").and_then(Json::as_f64).unwrap_or(0.0) as u64;
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            Response::json(200, &crate::device_bridge::ack_command(&state.root, seq))
        }
        ["api", "device", "status"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            Response::json(200, &crate::device_bridge::get_status(&state.root))
        }
        ["api", "device", "status"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(_) => return Response::error(400, "请求格式错误"),
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match crate::device_bridge::set_status(&state.root, &body) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(500, &error),
            }
        }

        // 0.2.8：引擎清单与 JRE 运行时状态（Fabric 面板用）。
        ["api", "engines"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            crate::fabric_api::engines(&state)
        }

        ["api", "runtime"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            crate::fabric_api::runtime(&state)
        }

        // 0.5.3：手机资源实时监测（运行内存 / 存储空间 / 节点与 Java 进程内存）。
        ["api", "metrics"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            Response::json(200, &crate::metrics::snapshot(&state.root))
        }

        // 0.5.6：内网穿透（内置 natfrp frpc）。全局一个进程，不跟实例绑定。
        ["api", "tunnel"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            // 把实例端口一并带出去，用户照着填 natfrp 隧道的「本地端口」。
            let mut ports: Vec<(String, u16)> = state
                .instances
                .values()
                .map(|instance| (instance.meta.name.clone(), instance.meta.game_port))
                .collect();
            ports.sort_by(|a, b| a.1.cmp(&b.1));
            Response::json(200, &crate::tunnel::status(&state.root, &ports))
        }

        ["api", "tunnel", "log"] if request.method == "GET" => {
            let since = request
                .param("since")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
            Response::json(200, &crate::tunnel::log(since))
        }

        // 0.5.8：用访问密钥拉 natfrp 账号 / 隧道 / 节点，面板里直接建隧道。
        ["api", "tunnel", "remote"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            // 旧配置：只存了密钥、隧道 ID 还是手填的旧值/空值 → 按账号真实列表补齐一次。
            let settings = crate::tunnel::load(&state.root);
            if !settings.token.trim().is_empty() && settings.all_ids().is_empty() {
                let _ = crate::tunnel::sync_tunnels_from_remote(&state.root);
            }
            Response::json(200, &crate::tunnel::remote(&state.root))
        }

        ["api", "tunnel", "domain"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match crate::tunnel::domain_info(&state.root) {
                Ok(value) => Response::json(200, &value),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "tunnel", "remote", "create"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let name = body.get("name").and_then(Json::as_str).unwrap_or("MC Node 隧道");
            let node = body.get("node").and_then(Json::as_str).unwrap_or("");
            let port = body.get("port").and_then(Json::as_u64).unwrap_or(0);
            if port == 0 || port > 65535 {
                return Response::error(400, "本地端口必须在 1-65535 之间");
            }
            let local_ip = body
                .get("local_ip")
                .and_then(Json::as_str)
                .unwrap_or("127.0.0.1");
            let kind = body.get("type").and_then(Json::as_str).unwrap_or("tcp");
            let remote = body.get("remote").and_then(Json::as_str).unwrap_or("");
            let note = body.get("note").and_then(Json::as_str).unwrap_or("");
            let password = body.get("password").and_then(Json::as_str).unwrap_or("");
            match crate::tunnel::create_remote(
                &state.root,
                name,
                node,
                local_ip,
                port as u16,
                kind,
                remote,
                note,
                password,
            ) {
                Ok(id) => Response::json(
                    201,
                    &crate::json! { "ok" => true, "id" => id },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        // 0.6.2：删除隧道（远端 + 本地配置一起清）。
        ["api", "tunnel", "remote", "delete"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let id = body.get("id").and_then(Json::as_str).unwrap_or("");
            match crate::tunnel::delete_remote(&state.root, id) {
                Ok(note) => Response::json(200, &crate::json! { "ok" => true, "note" => note }),
                Err(error) => Response::error(409, &error),
            }
        }

        ["api", "tunnel", "config"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let token = body.get("token").and_then(Json::as_str);
            let tunnel = body.get("tunnel").and_then(Json::as_str);
            let autostart = body.get("autostart").and_then(Json::as_bool);
            let clear_token = body
                .get("clear_token")
                .and_then(Json::as_bool)
                .unwrap_or(false);
            // 0.6.1：隧道开关集合，数组里是隧道 ID 字符串。
            let enabled = body.get("enabled").and_then(Json::as_array).map(|items| {
                items
                    .iter()
                    .filter_map(Json::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<String>>()
            });
            match crate::tunnel::save(&state.root, token, tunnel, autostart, clear_token, enabled)
            {
                Ok(settings) => {
                    // 0.6.3：只需密钥登录。保存后立刻按账号真实隧道列表覆盖本地 ID。
                    let mut sync_error = String::new();
                    if !settings.token.is_empty() {
                        if let Err(error) = crate::tunnel::sync_tunnels_from_remote(&state.root) {
                            sync_error = error;
                        }
                    }
                    let fresh = crate::tunnel::load(&state.root);
                    Response::json(
                        200,
                        &crate::json! {
                            "ok" => true,
                            "configured" => fresh.ready(),
                            "autostart" => fresh.autostart,
                            "has_token" => !fresh.token.is_empty(),
                            "tunnel" => fresh.tunnel.clone(),
                            "ids" => Json::Arr(fresh.all_ids().into_iter().map(Json::Str).collect()),
                            "enabled" => Json::Arr(fresh.active_ids().into_iter().map(Json::Str).collect()),
                            "sync_error" => sync_error.as_str(),
                        },
                    )
                }
                Err(error) => Response::error(400, &error),
            }
        }

        // 0.6.1：单条隧道开关（对应官方 App 隧道列表里的那个 switch）。
        ["api", "tunnel", "toggle"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let id = body.get("id").and_then(Json::as_str).unwrap_or("");
            let on = body.get("on").and_then(Json::as_bool).unwrap_or(false);
            match crate::tunnel::toggle(&state.root, id, on) {
                Ok(note) => Response::json(200, &crate::json! { "ok" => true, "note" => note }),
                Err(error) => Response::error(409, &error),
            }
        }

        ["api", "tunnel", "start"] if request.method == "POST" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            match crate::tunnel::start(&state.root) {
                Ok(note) => Response::json(200, &crate::json! { "ok" => true, "note" => note }),
                Err(error) => Response::error(409, &error),
            }
        }

        ["api", "tunnel", "stop"] if request.method == "POST" => {
            match crate::tunnel::stop() {
                Ok(note) => Response::json(200, &crate::json! { "ok" => true, "note" => note }),
                Err(error) => Response::error(409, &error),
            }
        }

        // 0.8.7：模组下载（Modrinth 搜索 / 版本 / 安装到选定目录）。
        ["api", "mod-download", "search"] if request.method == "GET" => {
            return crate::mod_download::search(request);
        }

        ["api", "mod-download", "versions"] if request.method == "GET" => {
            return crate::mod_download::versions(request);
        }

        ["api", "mod-download", "targets"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            return crate::mod_download::targets(&state);
        }

        ["api", "mod-download", "install"] if request.method == "POST" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            return crate::mod_download::install(&state, request);
        }

        // 0.5.3：创建实例时可选的存放位置清单。
        ["api", "storage-roots"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let data_dir = crate::config::resolve_path(&state.root, &state.config.data_dir);
            Response::json(
                200,
                &crate::json! {
                    "root" => state.root.display().to_string(),
                    "data_dir" => data_dir.display().to_string(),
                    "external" => std::env::var("MC_NODE_EXTERNAL_DIR").unwrap_or_default(),
                    "shared" => "/storage/emulated/0",
                    "shared_ready" => std::path::Path::new("/storage/emulated/0").is_dir(),
                },
            )
        }

        ["api", "instances", id, "fabric"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            crate::fabric_api::instance_state(&state, id)
        }

        ["api", "instances", id, "fabric", "jar"] if request.method == "POST" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            crate::fabric_api::upload_jar(&state, id, &request.body)
        }

        // 0.4.3：手动设置启动文件（jar / 主类 / game jar / classpath / JVM 参数）。
        ["api", "instances", id, "launch"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            crate::fabric_api::launch_get(&state, id)
        }

        ["api", "instances", id, "launch"] if request.method == "POST" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            crate::fabric_api::launch_set(&state, id, &request.body)
        }

        ["api", "net"] if request.method == "GET" => net_info(shared),

        // ---- 0.5.0：联网状态 / Fabric 在线搭建 / Android 兼容修复 ----
        ["api", "net", "probe"] if request.method == "GET" => {
            Response::json(200, &crate::setup::network_status())
        }

        ["api", "setup", "versions"] if request.method == "GET" => {
            Response::json(200, &crate::setup::versions())
        }

        ["api", "setup", "status"] if request.method == "GET" => {
            let id = request.param("task").unwrap_or_default();
            match crate::setup::status(&id) {
                Some(value) => Response::json(200, &value),
                None => Response::error(404, "搭建任务不存在或已被清理"),
            }
        }

        ["api", "instances", id, "setup"] if request.method == "POST" => {
            start_setup(shared, id, &request.body)
        }

        ["api", "instances", id, "compat"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            Response::json(200, &crate::compat::status(&state.instance_dir(id)))
        }

        ["api", "instances", id, "compat"] if request.method == "POST" => {
            compat_action(shared, id, &request.body)
        }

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

        // 0.5.1：面板配置绑定到实例真实的配置文件。Fabric / Horizon 用
        // server.properties，Pumpkin 回退实例用 pumpkin.toml；schema 与当前值
        // 每次都实时读磁盘，面板不再缓存一份会漂移的数据。
        ["api", "instances", id, "config"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let Some(instance) = state.instances.get(*id) else {
                return Response::error(404, "实例不存在");
            };
            let dir = state.instance_dir(id);
            let file = crate::config_sync::config_file(&dir);
            let disk_port = crate::config_sync::disk_game_port(&dir);
            Response::json(
                200,
                &crate::json! {
                    "id" => *id,
                    "file" => file,
                    "port_key" => crate::config_sync::port_key(&dir),
                    "synced" => disk_port
                        .map(|port| port == instance.meta.game_port)
                        .unwrap_or(true),
                    "disk_port" => Json::Num(
                        disk_port.unwrap_or(instance.meta.game_port) as f64
                    ),
                    "panel_port" => Json::Num(instance.meta.game_port as f64),
                    "schema" => crate::config_sync::describe(&dir),
                },
            )
        }

        ["api", "instances", id, "config"] if request.method == "PUT" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let Some(updates) = body.get("updates").and_then(Json::as_object) else {
                return Response::error(400, "缺少 updates 字段");
            };
            let updates = updates.clone();
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let dir = state.instance_dir(id);
            let Some(instance) = state.instances.get_mut(*id) else {
                return Response::error(404, "实例不存在");
            };
            match crate::config_sync::apply_updates(&dir, &mut instance.meta, &updates) {
                Ok(result) => {
                    instance.config_fingerprint = crate::config_sync::fingerprint(&dir);
                    Response::json(200, &result)
                }
                Err(error) => Response::error(400, &error),
            }
        }

        // 0.5.1：面板数据 ↔ 配置文件绑定同步（差异报告 + 双向一键同步）。
        ["api", "instances", id, "sync"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let Some(instance) = state.instances.get(*id) else {
                return Response::error(404, "实例不存在");
            };
            let dir = state.instance_dir(id);
            Response::json(
                200,
                &crate::config_sync::sync_status(&dir, &instance.meta),
            )
        }

        ["api", "instances", id, "sync"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let direction = body
                .get("direction")
                .and_then(Json::as_str)
                .unwrap_or("from-disk")
                .to_owned();
            let mut state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let dir = state.instance_dir(id);
            let outcome: Result<Vec<String>, String> = {
                let Some(instance) = state.instances.get_mut(*id) else {
                    return Response::error(404, "实例不存在");
                };
                if direction == "to-disk" {
                    crate::config_sync::sync_to_disk(&dir, &instance.meta)
                } else {
                    Ok(crate::config_sync::sync_from_disk(
                        &dir,
                        &mut instance.meta,
                    ))
                }
            };
            match outcome {
                Ok(changes) => {
                    if let Some(instance) = state.instances.get_mut(*id) {
                        instance.config_fingerprint = crate::config_sync::fingerprint(&dir);
                    }
                    let status = state
                        .instances
                        .get(*id)
                        .map(|instance| {
                            crate::config_sync::sync_status(&dir, &instance.meta)
                        })
                        .unwrap_or_else(Json::obj);
                    Response::json(
                        200,
                        &crate::json! {
                            "ok" => true,
                            "direction" => direction.as_str(),
                            "changes" => Json::Arr(
                                changes.into_iter().map(Json::Str).collect()
                            ),
                            "status" => status,
                        },
                    )
                }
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
            let dir = state.instance_dir(id);
            let disk_port = crate::config_sync::disk_game_port(&dir);
            Response::json(
                200,
                &crate::json! {
                    "game_port" => instance.meta.game_port,
                    "query_port" => instance.meta.query_port,
                    "management_port" => instance.meta.management_port,
                    "bedrock_port" => instance.meta.bedrock_port,
                    "panel_port" => instance.meta.panel_port,
                    "running" => instance.child.is_some(),
                    "file" => crate::config_sync::config_file(&dir),
                    "port_key" => crate::config_sync::port_key(&dir),
                    "disk_port" => Json::Num(
                        disk_port.unwrap_or(instance.meta.game_port) as f64
                    ),
                    "synced" => disk_port
                        .map(|port| port == instance.meta.game_port)
                        .unwrap_or(true),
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

        // 0.3.3：分块上传。玩家把电脑上装好的整份服务端目录传进实例目录。
        // 单请求 base64 装不下上百 MB 的 libraries/，按 offset 顺序追加写盘。
        ["api", "instances", id, "upload-chunk"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let relative = field(&body, "path").unwrap_or_default();
            let offset = body.get("offset").and_then(Json::as_u64).unwrap_or(0);
            let data = field(&body, "data").unwrap_or_default();
            if relative.trim().is_empty() {
                return Response::error(400, "缺少上传文件路径");
            }
            let bytes = match files::base64_decode(&data) {
                Ok(bytes) => bytes,
                Err(error) => return Response::error(400, &error),
            };
            // 单个分块限制 8 MB（base64 后约 10.7 MB），防止 OOM 与 HTTP 解析超时。
            if bytes.len() > 8 * 1024 * 1024 {
                return Response::error(400, "分块超过 8 MB，请调小后重试");
            }
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::append_chunk(&root, &relative, offset, &bytes) {
                Ok(size) => Response::json(
                    200,
                    &crate::json! {
                        "ok" => true,
                        "path" => relative.as_str(),
                        "size" => size,
                    },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        // ---- 0.4.1：文件管理 · 压缩 / 解压 / 下载 / 压缩包预览 ----
        // 对齐 MCSManager / Pterodactyl：整套流程都能在浏览器面板里完成，
        // 压缩包用纯 Rust ZIP/DEFLATE 在节点侧生成或解开，不依赖外部命令与联网。
        /* ---------------- 0.5.4 手动备份与回档 ---------------- */

        ["api", "instances", id, "backups"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let dir = state.instance_dir(id);
            let mut listing = crate::backup::list(&dir);
            // 顺手带上当前任务，前端一次请求就能渲染进度。
            if let Some(job) = crate::backup::job_status(id) {
                listing.set("job", job);
            }
            Response::json(200, &listing)
        }

        ["api", "instances", id, "backups"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            {
                let state = match lock_state(shared) {
                    Ok(state) => state,
                    Err(response) => return response,
                };
                if !state.instances.contains_key(*id) {
                    return Response::error(404, "实例不存在");
                }
            }
            let mode = field(&body, "mode").unwrap_or_else(|| "full".to_owned());
            let name = field(&body, "name").unwrap_or_default();
            let note = field(&body, "note").unwrap_or_default();
            let keep_running = body
                .get("keep_running")
                .and_then(Json::as_bool)
                .unwrap_or(true);
            match crate::backup::start_backup(
                Arc::clone(shared),
                (*id).to_owned(),
                mode,
                name,
                note,
                keep_running,
            ) {
                Ok(job) => Response::json(200, &crate::json! { "ok" => true, "job" => job }),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "backups", "status"] if request.method == "GET" => {
            let job = crate::backup::job_status(id).unwrap_or(Json::Null);
            Response::json(200, &crate::json! { "ok" => true, "job" => job })
        }

        ["api", "instances", id, "backups", bid, "restore"] if request.method == "POST" => {
            let body = json::parse(&request.body).unwrap_or(Json::Null);
            {
                let state = match lock_state(shared) {
                    Ok(state) => state,
                    Err(response) => return response,
                };
                if !state.instances.contains_key(*id) {
                    return Response::error(404, "实例不存在");
                }
            }
            let safety = body
                .get("safety_backup")
                .and_then(Json::as_bool)
                .unwrap_or(true);
            let keep_running = body
                .get("keep_running")
                .and_then(Json::as_bool)
                .unwrap_or(true);
            match crate::backup::start_restore(
                Arc::clone(shared),
                (*id).to_owned(),
                (*bid).to_owned(),
                safety,
                keep_running,
            ) {
                Ok(job) => Response::json(200, &crate::json! { "ok" => true, "job" => job }),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "backups", bid] if request.method == "DELETE" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let dir = state.instance_dir(id);
            match crate::backup::remove(&dir, bid) {
                Ok(()) => Response::json(200, &crate::json! { "ok" => true }),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "backups", bid, "download"] if request.method == "GET" => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let dir = state.instance_dir(id);
            match crate::backup::path_for(&dir, bid) {
                Ok((path, filename)) => Response::file(200, "application/zip", path, &filename),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "download"] if request.method == "GET" => {
            let relative = request.param("path").unwrap_or_default();
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::download_path(&root, &relative) {
                Ok((path, name, _)) => {
                    let mime = if name.to_ascii_lowercase().ends_with(".zip") {
                        "application/zip"
                    } else {
                        "application/octet-stream"
                    };
                    Response::file(200, mime, path, &name)
                }
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "archive"] if request.method == "GET" => {
            let relative = request.param("path").unwrap_or_default();
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::archive_list(&root, &relative) {
                Ok(metas) => {
                    let mut items = Vec::with_capacity(metas.len());
                    let mut total = 0u64;
                    for meta in &metas {
                        total += meta.size as u64;
                        items.push(crate::json! {
                            "name" => meta.name.as_str(),
                            "size" => meta.size as u64,
                            "dir" => meta.name.ends_with('/'),
                            "method" => meta.method as u64,
                        });
                    }
                    let common = files::common_first_segment(&metas).unwrap_or_default();
                    Response::json(
                        200,
                        &crate::json! {
                            "ok" => true,
                            "path" => relative.as_str(),
                            "count" => metas.len(),
                            "total_size" => total,
                            "items" => Json::Arr(items),
                            "common_root" => common.as_str(),
                        },
                    )
                }
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "compress"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let dir = field(&body, "dir").unwrap_or_default();
            let name = field(&body, "name").unwrap_or_default();
            let names: Vec<String> = body
                .get("names")
                .and_then(Json::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(Json::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::compress(&root, &dir, &names, &name) {
                Ok((size, file_count, dir_count, path)) => Response::json(
                    200,
                    &crate::json! {
                        "ok" => true,
                        "path" => path.as_str(),
                        "size" => size,
                        "files" => file_count,
                        "dirs" => dir_count,
                    },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        ["api", "instances", id, "decompress"] if request.method == "POST" => {
            let body = match json::parse(&request.body) {
                Ok(value) => value,
                Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
            };
            let path = field(&body, "path").unwrap_or_default();
            let target = field(&body, "target").unwrap_or_default();
            let strip = body
                .get("strip")
                .and_then(Json::as_bool)
                .unwrap_or(false);
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let root = state.instance_dir(id);
            match files::decompress(&root, &path, &target, strip) {
                Ok((file_count, dir_count, written, target_path, stripped)) => Response::json(
                    200,
                    &crate::json! {
                        "ok" => true,
                        "path" => path.as_str(),
                        "target" => target_path.as_str(),
                        "files" => file_count,
                        "dirs" => dir_count,
                        "bytes" => written,
                        "stripped" => stripped,
                    },
                ),
                Err(error) => Response::error(400, &error),
            }
        }

        // ---- 0.3.0：白名单（Horizon / Fabric 通用）----
        // 读写实例目录下的 server.properties（white-list / enforce-whitelist）
        // 与 whitelist.json，修掉「面板开了白名单但 Horizon 不读 pumpkin.toml」的旧问题。
        ["api", "instances", id, "whitelist"] => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let dir = state.instance_dir(id);
            match request.method.as_str() {
                "GET" => Response::json(200, &crate::whitelist::state(&dir)),
                "POST" => {
                    let body = match json::parse(&request.body) {
                        Ok(value) => value,
                        Err(error) => {
                            return Response::error(400, &format!("请求格式错误: {error}"))
                        }
                    };
                    let name = field(&body, "name").unwrap_or_default();
                    let uuid = field(&body, "uuid");
                    match crate::whitelist::add(&dir, &name, uuid.as_deref()) {
                        Ok(entry) => Response::json(
                            200,
                            &crate::json! {
                                "ok" => true,
                                "uuid" => entry.uuid.as_str(),
                                "name" => entry.name.as_str(),
                                "restart_required" => true,
                                "whitelist" => crate::whitelist::state(&dir)
                            },
                        ),
                        Err(error) => Response::error(400, &error),
                    }
                }
                "PUT" => {
                    let body = match json::parse(&request.body) {
                        Ok(value) => value,
                        Err(error) => {
                            return Response::error(400, &format!("请求格式错误: {error}"))
                        }
                    };
                    let mut changed = false;
                    if let Some(enabled) = body.get("enabled").and_then(Json::as_bool) {
                        match crate::whitelist::set_property(
                            &dir,
                            "white-list",
                            if enabled { "true" } else { "false" },
                        ) {
                            Ok(dirty) => changed |= dirty,
                            Err(error) => return Response::error(400, &error),
                        }
                    }
                    if let Some(enforce) = body.get("enforce").and_then(Json::as_bool) {
                        match crate::whitelist::set_property(
                            &dir,
                            "enforce-whitelist",
                            if enforce { "true" } else { "false" },
                        ) {
                            Ok(dirty) => changed |= dirty,
                            Err(error) => return Response::error(400, &error),
                        }
                    }
                    Response::json(
                        200,
                        &crate::json! {
                            "ok" => true,
                            "changed" => changed,
                            "restart_required" => changed,
                            "whitelist" => crate::whitelist::state(&dir)
                        },
                    )
                }
                "DELETE" => {
                    let body = match json::parse(&request.body) {
                        Ok(value) => value,
                        Err(error) => {
                            return Response::error(400, &format!("请求格式错误: {error}"))
                        }
                    };
                    let target = field(&body, "name")
                        .or_else(|| field(&body, "uuid"))
                        .unwrap_or_default();
                    match crate::whitelist::remove(&dir, &target) {
                        Ok(true) => Response::json(
                            200,
                            &crate::json! {
                                "ok" => true,
                                "removed" => target.as_str(),
                                "restart_required" => true,
                                "whitelist" => crate::whitelist::state(&dir)
                            },
                        ),
                        Ok(false) => Response::error(404, "白名单里没有这个玩家"),
                        Err(error) => Response::error(400, &error),
                    }
                }
                _ => Response::error(405, "method not allowed"),
            }
        }

        // ---- 0.6.6：玩家概览（在线人数 + stats 数据）----
        ["api", "instances", id, "players"]
            if request.method == "GET" =>
        {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            let Some(instance) = state.instances.get(*id) else {
                return Response::error(404, "实例不存在");
            };
            let dir = state.instance_dir(id);
            let running = instance.child.is_some();
            Response::json(200, &crate::players::snapshot(&dir, running))
        }

        // ---- 0.3.0：Horizon 服务端 mod（.hmod）管理 ----
        ["api", "instances", id, "mods"] => {
            let state = match lock_state(shared) {
                Ok(state) => state,
                Err(response) => return response,
            };
            if !state.instances.contains_key(*id) {
                return Response::error(404, "实例不存在");
            }
            let dir = state.instance_dir(id);
            // 只有 Horizon 引擎会加载 .hmod，其它引擎直接给出明确提示。
            let horizon = state
                .instances
                .get(*id)
                .map(|instance| instance.meta.engine == "horizon")
                .unwrap_or(false);
            match request.method.as_str() {
                "GET" => Response::json(200, &crate::mods::list(&dir)),
                "POST" => {
                    if !horizon {
                        return Response::error(400, "只有 Horizon 引擎加载 .hmod 服务端 mod");
                    }
                    let body = match json::parse(&request.body) {
                        Ok(value) => value,
                        Err(error) => {
                            return Response::error(400, &format!("请求格式错误: {error}"))
                        }
                    };
                    let name = field(&body, "name").unwrap_or_default();
                    let data = field(&body, "data").unwrap_or_default();
                    let bytes = match files::base64_decode(&data) {
                        Ok(bytes) => bytes,
                        Err(error) => return Response::error(400, &error),
                    };
                    let enabled = body
                        .get("enabled")
                        .and_then(Json::as_bool)
                        .unwrap_or(true);
                    match crate::mods::install(&dir, &name, &bytes, enabled) {
                        Ok(result) => Response::json(201, &result),
                        Err(error) => Response::error(400, &error),
                    }
                }
                "PUT" => {
                    if !horizon {
                        return Response::error(400, "只有 Horizon 引擎加载 .hmod 服务端 mod");
                    }
                    let body = match json::parse(&request.body) {
                        Ok(value) => value,
                        Err(error) => {
                            return Response::error(400, &format!("请求格式错误: {error}"))
                        }
                    };
                    let file = field(&body, "file").unwrap_or_default();
                    let enabled = body.get("enabled").and_then(Json::as_bool).unwrap_or(true);
                    match crate::mods::set_enabled(&dir, &file, enabled) {
                        Ok(result) => Response::json(200, &result),
                        Err(error) => Response::error(400, &error),
                    }
                }
                "DELETE" => {
                    let body = match json::parse(&request.body) {
                        Ok(value) => value,
                        Err(error) => {
                            return Response::error(400, &format!("请求格式错误: {error}"))
                        }
                    };
                    let file = field(&body, "file").unwrap_or_default();
                    match crate::mods::remove(&dir, &file) {
                        Ok(result) => Response::json(200, &result),
                        Err(error) => Response::error(400, &error),
                    }
                }
                _ => Response::error(405, "method not allowed"),
            }
        }

        _ => Response::error(404, "not found"),
    }
}

fn field(value: &Json, key: &str) -> Option<String> {
    value.get(key).and_then(Json::as_str).map(str::to_owned)
}

/// 0.5.0：POST /api/instances/<id>/setup —— 启动在线搭建后台任务。
fn start_setup(shared: &Arc<Mutex<NodeState>>, id: &str, body: &str) -> Response {
    let parsed = match json::parse(body) {
        Ok(value) => value,
        Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
    };
    let state = match lock_state(shared) {
        Ok(state) => state,
        Err(response) => return response,
    };
    let Some(instance) = state.instances.get(id) else {
        return Response::error(404, "实例不存在");
    };
    if !crate::fabric::is_fabric(&instance.meta.engine) {
        return Response::error(400, "在线搭建只适用于 Java 版（Fabric / Paper / Purpur / Vanilla）实例");
    }
    if instance.child.is_some() {
        return Response::error(409, "请先停止实例再执行在线搭建");
    }
    let dir = state.instance_dir(id);
    let root = state.root.clone();
    let xmx = state.config.jvm_xmx_mb();
    let engine = instance.meta.engine.clone();
    let game = field(&parsed, "game")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| instance.meta.game_version.clone());
    // 0.9.0：Paper / Purpur / Vanilla 直接下官方 jar；Fabric 仍走 Installer。
    if crate::fabric::is_pure_jar_core(&engine) {
        return match crate::setup::start_core(dir, engine, game, root) {
            Ok(task) => Response::json(200, &crate::json! { "ok" => true, "task" => task }),
            Err(error) => Response::error(409, &error),
        };
    }
    // 0.5.1：按本次实际选择的版本算 Java 大版本，而不是沿用实例创建时
    // 固化的 meta.java_version（26.3 会固化 25，改选 1.20.1 时必须用 17）。
    let java_version = crate::fabric::java_version_for_game(&game);
    let loader = field(&parsed, "loader")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| crate::fabric::DEFAULT_LOADER.to_owned());
    let installer = field(&parsed, "installer")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| crate::fabric::DEFAULT_INSTALLER.to_owned());
    match crate::setup::start(dir, game, loader, installer, java_version, root, xmx) {
        Ok(task) => Response::json(200, &crate::json! { "ok" => true, "task" => task }),
        Err(error) => Response::error(409, &error),
    }
}

/// 0.5.0：POST /api/instances/<id>/compat —— 隔离 / 还原问题 Mod、开关自动隔离。
fn compat_action(shared: &Arc<Mutex<NodeState>>, id: &str, body: &str) -> Response {
    let parsed = json::parse(body).unwrap_or(Json::Null);
    let action = field(&parsed, "action").unwrap_or_default();
    let state = match lock_state(shared) {
        Ok(state) => state,
        Err(response) => return response,
    };
    if !state.instances.contains_key(id) {
        return Response::error(404, "实例不存在");
    }
    let dir = state.instance_dir(id);
    let mut info = crate::json! { "ok" => true, "action" => action.as_str() };
    let result: Result<(), String> = match action.as_str() {
        "isolate" => {
            let moved = crate::compat::isolate_fatal_mods(&dir);
            info.set("moved", Json::Arr(moved.into_iter().map(Json::Str).collect()));
            Ok(())
        }
        "restore" => {
            let restored = crate::compat::restore_mods(&dir);
            info.set(
                "restored",
                Json::Arr(restored.into_iter().map(Json::Str).collect()),
            );
            Ok(())
        }
        "auto" => {
            let enabled = parsed
                .get("enabled")
                .and_then(Json::as_bool)
                .unwrap_or(true);
            match crate::compat::set_auto_isolate(&dir, enabled) {
                Ok(value) => {
                    info.set("auto_isolate", Json::Bool(value));
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
        "patch" => {
            let count = crate::compat::patch_instance(&dir);
            info.set("patched", Json::Num(count as f64));
            Ok(())
        }
        other => Err(format!("未知操作 {other}（可用 isolate / restore / auto / patch）")),
    };
    if let Err(error) = result {
        return Response::error(400, &error);
    }
    if let Json::Obj(ref mut target) = info {
        if let Json::Obj(current) = crate::compat::status(&dir) {
            target.insert("compat".to_owned(), Json::Obj(current));
        }
    }
    Response::json(200, &info)
}

/// 图形化配置保存：body = {"updates": {"networking.java.max_players": 100, ...}}。
/// 逐项按 schema 校验类型与范围，全部通过才写回；写前自动备份 pumpkin.toml.bak。
// 0.5.1 起配置保存统一走 config_sync::apply_updates（按引擎绑定真实配置文件，
// 并同步 node.json 的交叉字段）。旧的 pumpkin.toml 专用 save_config 已删除，
// 避免面板显示的服务端配置与磁盘文件再次漂移。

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
