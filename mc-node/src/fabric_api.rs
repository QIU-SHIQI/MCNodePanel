//! 0.5.0：Java 版引擎的面板接口。
//!
//! 服务端文件既可以玩家手动上传，也可以在面板里点「在线搭建」由节点联网
//! 从 Fabric Meta / Mojang 自动下载安装。安装完的启动流程仍然是纯离线的。
//! JVM 运行在独立子进程里，因此不再有「一进程只能建一次 VM」的限制。

use crate::fabric;
use crate::http::Response;
use crate::json::Json;
use crate::manager::NodeState;
use std::fs;
use std::path::Path;

/// 引擎清单：Fabric 全版本可选、Horizon 锁死 26.3。前端据此渲染下拉框。
pub fn engines(state: &NodeState) -> Response {
    let mut fabric_engine = Json::obj();
    fabric_engine.set("engine", Json::Str(fabric::FABRIC_ENGINE.to_owned()));
    fabric_engine.set(
        "label",
        Json::Str("Java 版（Fabric，可在线搭建或手动放入服务端）".to_owned()),
    );
    // 0.5.0：恢复联网能力，面板「在线搭建」直接用这些地址。
    fabric_engine.set("no_install", Json::Bool(false));
    fabric_engine.set("online_setup", Json::Bool(true));
    fabric_engine.set("fixed_version", Json::Bool(false));
    fabric_engine.set("default_loader", Json::Str(fabric::DEFAULT_LOADER.to_owned()));
    fabric_engine.set(
        "default_installer",
        Json::Str(fabric::DEFAULT_INSTALLER.to_owned()),
    );
    fabric_engine.set("main_class", Json::Str(fabric::FABRIC_MAIN_CLASS.to_owned()));
    fabric_engine.set("game_versions_url", Json::Str(fabric::game_versions_url().to_owned()));
    fabric_engine.set("loader_versions_url", Json::Str(fabric::loader_versions_url().to_owned()));
    fabric_engine.set(
        "installer_versions_url",
        Json::Str(fabric::installer_versions_url().to_owned()),
    );
    fabric_engine.set(
        "launcher_url_template",
        Json::Str(format!(
            "{}/v2/versions/loader/{{game}}/{{loader}}/{{installer}}/server/jar",
            crate::net::FABRIC_META
        )),
    );
    fabric_engine.set(
        "note",
        Json::Str("0.5.3：全部官方版本（含 26.x 年份版与快照）均可在线搭建；server.jar 改为断点续传 + SHA-1 校验，依赖库预下载走 profile/json，大文件弱网也能装完。".to_owned()),
    );
    fabric_engine.set(
        "fallback_game_versions",
        Json::Arr(
            fabric::FALLBACK_GAME_VERSIONS
                .iter()
                .map(|version| Json::Str((*version).to_owned()))
                .collect(),
        ),
    );
    // 0.2.9：随包 Java 17/21/25，面板按游戏版本选择；默认版本见 DEFAULT_JAVA_VERSION。
    let ready_versions = fabric::jre_available_versions(&state.root);
    fabric_engine.set(
        "jre_ready",
        Json::Bool(!ready_versions.is_empty()),
    );
    fabric_engine.set(
        "java_versions",
        Json::Arr(
            fabric::BUNDLED_JAVA_VERSIONS
                .iter()
                .map(|version| Json::Num(*version as f64))
                .collect(),
        ),
    );
    fabric_engine.set(
        "java_ready_versions",
        Json::Arr(ready_versions.iter().map(|v| Json::Num(*v as f64)).collect()),
    );
    fabric_engine.set(
        "default_java_version",
        Json::Num(fabric::DEFAULT_JAVA_VERSION as f64),
    );
    fabric_engine.set(
        "min_java",
        Json::Str("随包 Java 17 / 21 / 25（按游戏版本自动匹配）".to_owned()),
    );

    let mut horizon_engine = Json::obj();
    horizon_engine.set("engine", Json::Str(fabric::HORIZON_ENGINE.to_owned()));
    horizon_engine.set("label", Json::Str("Rust（Horizon）".to_owned()));
    horizon_engine.set("fixed_version", Json::Bool(true));
    horizon_engine.set(
        "game_versions",
        Json::Arr(vec![Json::Str(fabric::HORIZON_VERSION.to_owned())]),
    );
    horizon_engine.set("default_version", Json::Str(fabric::HORIZON_VERSION.to_owned()));

    let mut root = Json::obj();
    root.set(
        "engines",
        Json::Arr(vec![fabric_engine, horizon_engine]),
    );
    root.set("default_engine", Json::Str(fabric::FABRIC_ENGINE.to_owned()));
    root.set("version", Json::Str(crate::VERSION.to_owned()));
    Response::json(200, &root)
}

/// JRE 运行时状态：是否解压完成、路径、体积、随包 libz 是否就位。
pub fn runtime(state: &NodeState) -> Response {
    let root = &state.root;
    // 以默认版本（25）为主视图，同时列出全部随包版本的就绪状态。
    let jre = fabric::jre_dir(root, fabric::DEFAULT_JAVA_VERSION);
    let libjvm = fabric::libjvm_path(&jre);
    let libz = fabric::bundled_libz(root, fabric::DEFAULT_JAVA_VERSION);
    let marker = fabric::jre_marker(root, fabric::DEFAULT_JAVA_VERSION);
    let size = if jre.exists() {
        fabric::dir_size(&jre)
    } else {
        0
    };
    let mut info = Json::obj();
    info.set("jre_dir", Json::Str(jre.display().to_string()));
    info.set("libjvm", Json::Str(libjvm.display().to_string()));
    info.set("libjvm_ready", Json::Bool(libjvm.exists()));
    info.set("libz", Json::Str(libz.display().to_string()));
    info.set("libz_ready", Json::Bool(libz.exists()));
    info.set("marker", Json::Str(marker.display().to_string()));
    info.set(
        "marker_value",
        match fabric::jre_marker_value(root, fabric::DEFAULT_JAVA_VERSION) {
            Some(text) => Json::Str(text),
            None => Json::Null,
        },
    );
    info.set(
        "ready",
        Json::Bool(fabric::jre_ready(root, fabric::DEFAULT_JAVA_VERSION)),
    );
    info.set(
        "versions",
        Json::Arr(
            fabric::BUNDLED_JAVA_VERSIONS
                .iter()
                .map(|version| {
                    let dir = fabric::jre_dir(root, *version);
                    let mut item = Json::obj();
                    item.set("version", Json::Num(*version as f64));
                    item.set("dir", Json::Str(dir.display().to_string()));
                    item.set(
                        "ready",
                        Json::Bool(fabric::jre_ready(root, *version)),
                    );
                    item.set(
                        "size_bytes",
                        Json::Num(if dir.exists() { fabric::dir_size(&dir) } else { 0 } as f64),
                    );
                    item
                })
                .collect(),
        ),
    );
    info.set(
        "active_jre_dir",
        match crate::jvm::active_jre_dir() {
            Some(text) => Json::Str(text),
            None => Json::Null,
        },
    );
    // 0.5.0：JVM 已改为独立子进程，进程内单例限制不复存在。
    info.set(
        "jvm_slot_consumed",
        Json::Bool(crate::jvm::jvm_slot_consumed()),
    );
    info.set("jvm_mode", Json::Str("独立子进程（可无限次启停）".to_owned()));
    info.set("network", crate::setup::network_status());
    info.set("cacerts_ready", Json::Bool(
        jre.join("lib/security/cacerts").is_file(),
    ));
    info.set("compat_dir", Json::Str(fabric::compat_dir(root).display().to_string()));
    info.set("size_bytes", Json::Num(size as f64));
    info.set("arch", Json::Str("aarch64".to_owned()));
    Response::json(200, &info)
}

/// 单个 Java 实例的服务端就绪状态（0.5.0：本地文件 + 可在线搭建）。
pub fn instance_state(state: &NodeState, id: &str) -> Response {
    let instance = match state.instances.get(id) {
        Some(instance) => instance,
        None => return Response::error(404, "实例不存在"),
    };
    let meta = &instance.meta;
    let dir = state.instance_dir(id);
    let launch = fabric::resolve_launch(&dir);
    let jar = match &launch {
        Ok(value) => value.jar.clone(),
        Err(_) => fabric::launcher_jar(&dir),
    };
    let main_class = if jar.exists() {
        fabric::detect_main_class(&jar)
    } else {
        None
    };
    let mut info = Json::obj();
    info.set("id", Json::Str(meta.id.clone()));
    info.set("engine", Json::Str(meta.engine.clone()));
    info.set("game_version", Json::Str(meta.game_version.clone()));
    info.set("loader_version", Json::Str(meta.loader_version.clone()));
    info.set("installer_version", Json::Str(meta.installer_version.clone()));
    // 0.2.9：实例级 Java 版本（0 表示旧数据，按游戏版本推导）。
    let java_version = if meta.java_version > 0 {
        meta.java_version
    } else {
        fabric::java_version_for_game(&meta.game_version)
    };
    info.set("java_version", Json::Num(java_version as f64));
    info.set("jar", Json::Str(jar.display().to_string()));
    info.set("jar_ready", Json::Bool(jar.exists()));
    info.set(
        "jar_size",
        Json::Num(if jar.exists() {
            fs::metadata(&jar).map(|m| m.len() as f64).unwrap_or(0.0)
        } else {
            0.0
        }),
    );
    info.set(
        "main_class",
        match main_class {
            Some(value) => Json::Str(value),
            None => Json::Str(fabric::FABRIC_MAIN_CLASS.to_owned()),
        },
    );
    // 0.5.0：恢复真实下载地址，面板「在线搭建」会用它。
    info.set(
        "launcher_url",
        Json::Str(fabric::launcher_url(
            &meta.game_version,
            &meta.loader_version,
            &meta.installer_version,
        )),
    );
    info.set("no_install", Json::Bool(false));
    info.set("online_setup", Json::Bool(true));
    info.set(
        "eula_ready",
        Json::Bool(dir.join("eula.txt").exists()),
    );
    info.set(
        "properties_ready",
        Json::Bool(dir.join("server.properties").exists()),
    );
    // 0.5.1：面板数据与配置文件的绑定状态，供「配置同步」页与运行时诊断使用。
    info.set(
        "config_file",
        Json::Str(crate::config_sync::config_file(&dir).to_owned()),
    );
    info.set(
        "config_synced",
        Json::Bool(
            crate::config_sync::disk_game_port(&dir)
                .map(|port| port == meta.game_port)
                .unwrap_or(true),
        ),
    );
    info.set(
        "jre_ready",
        Json::Bool(fabric::jre_ready(&state.root, java_version)),
    );
    // 0.3.3：只有「已放入现成服务端」与「还没放文件」两种状态，不再有在线安装器。
    let launch = fabric::resolve_launch(&dir);
    info.set(
        "launch_mode",
        Json::Str(if launch.is_ok() { "ready" } else { "missing" }.to_owned()),
    );
    info.set("offline_ready", Json::Bool(launch.is_ok()));
    // 0.4.3：官方原版 server.jar（game jar）是否定位成功 —— 真机日志里
    // "Missing game jar at .../mcnode/server.jar" 就是缺它 / 工作目录不对。
    info.set(
        "game_jar",
        Json::Str(
            launch
                .as_ref()
                .ok()
                .and_then(|value| value.game_jar.as_ref())
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
        ),
    );
    info.set(
        "game_jar_ready",
        Json::Bool(
            launch
                .as_ref()
                .ok()
                .and_then(|value| value.game_jar.as_ref())
                .is_some(),
        ),
    );
    info.set(
        "ready",
        Json::Bool(launch.is_ok()),
    );
    info.set(
        "launch_error",
        Json::Str(launch.err().unwrap_or_default()),
    );
    info.set(
        "libraries_ready",
        Json::Bool(dir.join("libraries").is_dir()),
    );
    info.set("dir", Json::Str(dir.display().to_string()));
    info.set("compat", crate::compat::status(&dir));
    Response::json(200, &info)
}

/// 0.3.3：玩家上传自己准备好的现成服务端 jar。body = {"name":"server.jar","base64":"..."}。
/// 更大的目录请用 /upload-chunk 分块上传；这里绝不代替玩家下载任何东西。
pub fn upload_jar(state: &NodeState, id: &str, body: &str) -> Response {
    let dir = match state.instances.get(id) {
        Some(_) => state.instance_dir(id),
        None => return Response::error(404, "实例不存在"),
    };
    let parsed = match crate::json::parse(body) {
        Ok(value) => value,
        Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
    };
    let encoded = match parsed.get("base64").and_then(Json::as_str) {
        Some(text) => text,
        None => return Response::error(400, "缺少 base64 字段"),
    };
    // 0.3.3：玩家上传的是自己准备好的现成服务端 jar，落盘名由 name 指定，
    // 默认 server.jar；不再命名为 fabric-server.jar（那是被禁止的在线安装器）。
    let name = parsed
        .get("name")
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("server.jar")
        .to_owned();
    if name.contains('/') || name.contains('\\') || !name.to_ascii_lowercase().ends_with(".jar") {
        return Response::error(400, "name 只能是实例目录下的 .jar 文件名");
    }
    // 单请求上传给到 64MB；更大的服务端请走「上传服务器目录」的分块接口。
    if encoded.len() > 64 * 1024 * 1024 * 4 / 3 + 8 {
        return Response::error(400, "单文件超过 64MB，请改用「上传服务器目录」分块上传");
    }
    let bytes = match crate::files::base64_decode(encoded) {
        Ok(bytes) => bytes,
        Err(error) => return Response::error(400, &format!("base64 解码失败: {error}")),
    };
    // jar 以 PK\x03\x04 开头，先做一次魔数校验，防止把 HTML 错误页写成 jar。
    if bytes.len() < 4 || &bytes[0..2] != b"PK" {
        return Response::error(400, "不是有效的 jar/zip（缺少 PK 头）");
    }
    let target = dir.join(&name);
    if let Some(parent) = target.parent() {
        if let Err(error) = fs::create_dir_all(parent) {
            return Response::error(500, &format!("创建目录失败: {error}"));
        }
    }
    if let Err(error) = fs::write(&target, &bytes) {
        return Response::error(500, &format!("写入 jar 失败: {error}"));
    }
    let _ = fabric::write_eula(&dir);
    Response::json(
        200,
        &crate::json! {
            "ok" => true,
            "bytes" => bytes.len() as f64,
            "jar" => target.display().to_string()
        },
    )
}

// ===== 0.4.3：手动设置启动文件（面板「启动文件」抽屉） =====
//
// 服务端文件全部由玩家放入，这里让玩家在面板里直接指定：
//   jar       启动 jar（实例目录内的文件名）
//   main      主类（留空 = 自动从 MANIFEST / 类名识别）
//   game_jar  Fabric 官方原版 server.jar（留空 = 自动定位）
//   classpath 追加到 -Djava.class.path 的条目
//   jvm_args  追加给 JVM 的参数
// 保存结果落到实例目录的 mcnode.conf，与文件管理里手改完全等价。

const CONF_KEYS: [&str; 5] = ["jar", "main", "game_jar", "classpath", "jvm_args"];

struct ConfData {
    values: std::collections::BTreeMap<String, String>,
    /// 玩家自己加的其它键，保存时原样保留。
    extra_lines: Vec<String>,
}

fn read_conf(dir: &Path) -> ConfData {
    let mut data = ConfData {
        values: std::collections::BTreeMap::new(),
        extra_lines: Vec::new(),
    };
    let Ok(text) = fs::read_to_string(dir.join(fabric::LAUNCH_CONF)) else {
        return data;
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((key, raw)) = trimmed.split_once('=') else {
            data.extra_lines.push(line.to_owned());
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let normalized = match key.as_str() {
            "main_class" | "mainclass" => "main",
            "server_jar" | "gamejar" => "game_jar",
            "class_path" => "classpath",
            "jvm" | "args" => "jvm_args",
            other => other,
        };
        let value = raw.trim().trim_matches('"').trim_matches('\'').trim();
        if CONF_KEYS.contains(&normalized) {
            data.values.insert(normalized.to_owned(), value.to_owned());
        } else {
            data.extra_lines.push(line.to_owned());
        }
    }
    data
}

fn write_conf(dir: &Path, values: &std::collections::BTreeMap<String, String>, extra: &[String]) -> Result<(), String> {
    let mut lines = vec![
        "# MC Node 启动配置（面板「启动文件」生成，也可在文件管理里直接编辑）".to_owned(),
        "# 留空 = 交给节点自动识别；jar 只能填实例目录内的文件名。".to_owned(),
    ];
    for line in extra {
        lines.push(line.clone());
    }
    for key in CONF_KEYS {
        if let Some(value) = values.get(key) {
            if !value.trim().is_empty() {
                lines.push(format!("{key}={value}"));
            }
        }
    }
    fs::write(
        dir.join(fabric::LAUNCH_CONF),
        format!("{}\n", lines.join("\n")),
    )
    .map_err(|error| format!("写入 {} 失败：{error}", fabric::LAUNCH_CONF))
}

fn conf_to_json(conf: &ConfData) -> Json {
    let mut obj = Json::obj();
    for key in CONF_KEYS {
        obj.set(
            key,
            Json::Str(conf.values.get(key).cloned().unwrap_or_default()),
        );
    }
    obj
}

/// 扫描实例目录里可作为启动 jar 的候选（跳过依赖库/世界/日志等目录）。
fn scan_jars(dir: &Path) -> Vec<Json> {
    const SKIP: [&str; 9] = [
        "libraries", "versions", "mods", "world", "logs", "tmp", "cache", ".fabric", "plugins",
    ];
    fn walk(root: &Path, current: &Path, depth: usize, out: &mut Vec<Json>) {
        if depth > 3 || out.len() >= 200 {
            return;
        }
        let Ok(entries) = fs::read_dir(current) else {
            return;
        };
        let mut list: Vec<_> = entries.flatten().collect();
        list.sort_by_key(|entry| entry.file_name());
        for entry in list {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name.starts_with('.') || SKIP.contains(&name.as_str()) {
                    continue;
                }
                walk(root, &path, depth + 1, out);
            } else if name.to_ascii_lowercase().ends_with(".jar") && out.len() < 200 {
                let relative = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let mut item = Json::obj();
                item.set("path", Json::Str(relative));
                item.set(
                    "size",
                    Json::Num(fs::metadata(&path).map(|m| m.len() as f64).unwrap_or(0.0)),
                );
                item.set(
                    "main",
                    Json::Str(fabric::detect_main_class(&path).unwrap_or_default()),
                );
                out.push(item);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, 0, &mut out);
    // versions/<版本>/server.jar 是常见 game jar 位置，单独补进候选（不递归整个 versions）。
    if let Ok(entries) = fs::read_dir(dir.join("versions")) {
        for entry in entries.flatten() {
            let path = entry.path().join("server.jar");
            if path.is_file() && out.len() < 200 {
                let relative = path
                    .strip_prefix(dir)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let mut item = Json::obj();
                item.set("path", Json::Str(relative));
                item.set(
                    "size",
                    Json::Num(fs::metadata(&path).map(|m| m.len() as f64).unwrap_or(0.0)),
                );
                item.set("main", Json::Str(String::new()));
                out.push(item);
            }
        }
    }
    out
}

/// 把 resolve_launch 的结果摊平成面板可直接显示的对象。
fn resolved_info(dir: &Path) -> Json {
    let mut obj = Json::obj();
    match fabric::resolve_launch(dir) {
        Ok(layout) => {
            obj.set("ok", Json::Bool(true));
            obj.set("jar", Json::Str(layout.jar.display().to_string()));
            obj.set("main_class", Json::Str(layout.main_class.clone()));
            obj.set(
                "game_jar",
                Json::Str(
                    layout
                        .game_jar
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                ),
            );
            obj.set(
                "notes",
                Json::Arr(layout.notes.iter().cloned().map(Json::Str).collect()),
            );
            obj.set("error", Json::Str(String::new()));
        }
        Err(error) => {
            obj.set("ok", Json::Bool(false));
            obj.set("jar", Json::Str(String::new()));
            obj.set("main_class", Json::Str(String::new()));
            obj.set("game_jar", Json::Str(String::new()));
            obj.set("notes", Json::Arr(Vec::new()));
            obj.set("error", Json::Str(error));
        }
    }
    obj
}

fn launch_payload(id: &str, dir: &Path) -> Response {
    let conf = read_conf(dir);
    let mut info = Json::obj();
    info.set("id", Json::Str(id.to_owned()));
    info.set("dir", Json::Str(dir.display().to_string()));
    info.set("conf_name", Json::Str(fabric::LAUNCH_CONF.to_owned()));
    info.set("conf", conf_to_json(&conf));
    info.set("jars", Json::Arr(scan_jars(dir)));
    info.set("resolved", resolved_info(dir));
    info.set(
        "game_jar_hint",
        Json::Str(format!(
            "Fabric 完整服务端需同时有 {}、libraries/、官方 server.jar（约 50 MB）。",
            fabric::OFFLINE_LAUNCH_JAR
        )),
    );
    Response::json(200, &info)
}

/// GET /api/instances/<id>/launch
pub fn launch_get(state: &NodeState, id: &str) -> Response {
    if !state.instances.contains_key(id) {
        return Response::error(404, "实例不存在");
    }
    let dir = state.instance_dir(id);
    launch_payload(id, &dir)
}

/// POST /api/instances/<id>/launch  body = {jar, main, game_jar, classpath, jvm_args}
pub fn launch_set(state: &NodeState, id: &str, body: &str) -> Response {
    if !state.instances.contains_key(id) {
        return Response::error(404, "实例不存在");
    }
    let parsed = match crate::json::parse(body) {
        Ok(value) => value,
        Err(error) => return Response::error(400, &format!("请求格式错误: {error}")),
    };
    let conf = read_conf(&state.instance_dir(id));
    let mut values = conf.values.clone();
    for key in CONF_KEYS {
        let value = parsed
            .get(key)
            .and_then(Json::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if key == "jar" && (value.contains('/') || value.contains('\\')) {
            return Response::error(400, "启动 jar 只能填实例目录内的文件名（不含路径）");
        }
        if key == "game_jar" && value.contains("..") {
            return Response::error(400, "game_jar 不能包含 .. 越界路径");
        }
        values.insert(key.to_owned(), value);
    }
    let dir = state.instance_dir(id);
    if let Err(error) = write_conf(&dir, &values, &conf.extra_lines) {
        return Response::error(500, &error);
    }
    launch_payload(id, &dir)
}
