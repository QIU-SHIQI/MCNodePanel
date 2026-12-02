//! 0.5.6：内置 natfrp（SakuraFrp）frpc —— 把实例端口一键映射到公网。
//!
//! 设计要点：
//!   - frpc 以 `libnatfrp_frpc.so` 随包分发，由系统解压到 nativeLibraryDir
//!     （只读、可执行），和 libmcnode.so 是同一套 W^X 规避手法；不联网下载、
//!     不申请存储权限、不需要 Termux。
//!   - 启动参数就是 natfrp 控制台给出的「访问密钥:隧道ID」，等价于
//!     `frpc -f <token>:<tunnel>`，不生成 frpc.ini，凭据只留在本机 node 目录。
//!   - stdout/stderr 进 400 行环形缓冲，面板增量拉取；natfrp 自己会重连，
//!     进程真的退出才标记停止，不做自动重启（否则密钥填错会无限刷屏重试）。
//!   - 访问密钥**不回传给面板**：GET 只返回掩码预览，前端要改就整条重填。

use crate::json::Json;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// 环形缓冲行数。比实例控制台（800）小，够看一轮连接与报错即可。
const CAPACITY: usize = 400;
/// 随包分发的 frpc 在 nativeLibraryDir 里的文件名。
const FRPC_LIB: &str = "libnatfrp_frpc.so";

/// 版本与来源，面板上直接显示，便于对照 natfrp 官网。
pub const FRPC_VERSION: &str = "0.51.0-sakura-15.1";
pub const FRPC_URL: &str =
    "https://nya.globalslb.net/natfrp/client/frpc/0.51.0-sakura-15.1/frpc_linux_arm64_noupx";
pub const FRPC_SHA256: &str = "ca9d98fa75cb138b7f2320175812664cf6c0c6ce758efd060f01a37ec6264bd7";

/// 隧道配置：`<节点根>/tunnel.json`。
#[derive(Clone, Default)]
pub struct Settings {
    pub token: String,
    pub tunnel: String,
    pub autostart: bool,
    /// 已启用的隧道 ID 子集。`None` = 旧配置没这个字段，按「全部启用」处理；
    /// `Some([])` = 用户把开关全关了（不能再用「空 = 全部」的兜底，否则会自己打开）。
    pub enabled: Option<Vec<String>>,
}

impl Settings {
    pub fn ready(&self) -> bool {
        !self.token.trim().is_empty() && !self.tunnel.trim().is_empty()
    }

    /// 全部隧道 ID（按保存顺序）。
    pub fn all_ids(&self) -> Vec<String> {
        self.tunnel
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// 当前启用（开关打开）的隧道 ID。旧配置没有 enabled 字段时等于全部。
    pub fn active_ids(&self) -> Vec<String> {
        let all = self.all_ids();
        match &self.enabled {
            Some(list) => all
                .into_iter()
                .filter(|id| list.iter().any(|item| item == id))
                .collect(),
            None => all,
        }
    }

    /// 面板展示用：不暴露完整密钥，只给前 4 / 后 4 位。
    fn token_hint(&self) -> String {
        let token = self.token.trim();
        if token.is_empty() {
            return String::new();
        }
        let chars: Vec<char> = token.chars().collect();
        if chars.len() <= 8 {
            return "已保存".to_owned();
        }
        let head: String = chars.iter().take(4).collect();
        let tail: String = chars.iter().skip(chars.len() - 4).collect();
        format!("{head}…{tail}")
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join("tunnel.json")
}

pub fn load(root: &Path) -> Settings {
    let Ok(text) = std::fs::read_to_string(config_path(root)) else {
        return Settings::default();
    };
    let Ok(value) = crate::json::parse(&text) else {
        return Settings::default();
    };
    Settings {
        token: value
            .get("token")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned(),
        tunnel: value
            .get("tunnel")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned(),
        enabled: value.get("enabled").and_then(Json::as_array).map(|items| {
            items
                .iter()
                .filter_map(Json::as_str)
                .map(|id| id.trim().to_owned())
                .filter(|id| !id.is_empty())
                .collect::<Vec<String>>()
        }),
        // 0.6.0：缺省即「随 App 启动」。旧配置没写这个字段时也要能自启，
        // 只有用户在面板里显式取消勾选才会写 false。
        autostart: value
            .get("autostart")
            .and_then(Json::as_bool)
            .unwrap_or(true),
    }
}

/// 把配置写回 `tunnel.json`（0600）。`save` 与「删除隧道」共用。
fn store(root: &Path, settings: &Settings) -> Result<(), String> {
    let body = crate::json! {
        "token" => settings.token.clone(),
        "tunnel" => settings.tunnel.clone(),
        "autostart" => settings.autostart,
        "enabled" => match &settings.enabled {
            Some(list) => Json::Arr(list.iter().cloned().map(Json::Str).collect()),
            None => Json::Null,
        },
        "frpc_version" => FRPC_VERSION,
    };
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    std::fs::write(config_path(root), body.to_string_compact()).map_err(|e| e.to_string())?;
    // 密钥落盘，权限收到 0600（Android 应用私有目录本身已隔离，这是第二层）。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            config_path(root),
            std::fs::Permissions::from_mode(0o600),
        );
    }
    Ok(())
}

/// 保存配置。`token` 传 None 或空串表示「不改动已保存的密钥」——面板不回显密钥，
/// 用户只想改隧道 ID 时不必重新粘贴；`clear_token` 才是显式清空。
pub fn save(
    root: &Path,
    token: Option<&str>,
    tunnel: Option<&str>,
    autostart: Option<bool>,
    clear_token: bool,
    enabled: Option<Vec<String>>,
) -> Result<Settings, String> {
    let mut settings = load(root);
    if clear_token {
        settings.token.clear();
    }
    if let Some(value) = token {
        let value = value.trim();
        if !value.is_empty() {
            if value.contains(|c: char| c.is_whitespace() || c == ':') {
                return Err("访问密钥不能包含空格或冒号，请从 natfrp 控制台重新复制".into());
            }
            settings.token = value.to_owned();
        }
    }
    if let Some(value) = tunnel {
        let value = value.trim();
        if !value.is_empty() {
            // frpc -f 支持 `<token>:<id>[,<id>...]`，这里顺手把空格归一化掉。
            let normalized: String = value
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(",");
            let ok = !normalized.is_empty()
                && normalized
                    .split(',')
                    .all(|part| part.chars().all(|c| c.is_ascii_digit()));
            if !ok {
                return Err(
                    "隧道 ID 只能是数字；多个隧道用英文逗号分隔，例如 123456,234567".into(),
                );
            }
            settings.tunnel = normalized;
        }
    }
    if let Some(value) = autostart {
        settings.autostart = value;
    } else if settings.ready() {
        // 没显式传值时，只要凭据齐了就默认跟着 App 一起起。
        settings.autostart = true;
    }
    // 启用的隧道必须是「已保存的隧道 ID」子集，顺序跟着 tunnel 走。
    // None = 没传 / 旧配置，保持原样（None 本身表示「全部启用」）。
    let all = settings.all_ids();
    let keep_order = |list: &[String]| -> Vec<String> {
        all.iter()
            .filter(|id| list.iter().any(|item| item.trim() == id.as_str()))
            .cloned()
            .collect()
    };
    settings.enabled = match enabled {
        Some(list) => Some(keep_order(&list)),
        None => settings.enabled.as_ref().map(|list| keep_order(list)),
    };
    store(root, &settings)?;
    Ok(settings)
}

/// 找 frpc：环境变量优先（App 从 MainActivity 下发），其次与本 ELF 同目录
/// （nativeLibraryDir），最后退回节点根目录，方便手工调试时放一份。
pub fn resolve_binary(root: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(path) = std::env::var("MC_NODE_FRPC") {
        if !path.trim().is_empty() {
            candidates.push(PathBuf::from(path));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(FRPC_LIB));
            candidates.push(dir.join("frpc"));
        }
    }
    candidates.push(root.join(FRPC_LIB));
    candidates.push(root.join("frpc"));
    candidates
        .into_iter()
        .find(|path| path.is_file() && std::fs::metadata(path).map(|m| m.len() > 1_000_000).unwrap_or(false))
}

/* ---------------- 运行时状态 ---------------- */

/// 一行穿透日志：带时间戳与级别，面板按官方 App 的样式渲染（12:04:04 I Tunnel/xxx ...）。
#[derive(Clone)]
pub struct LogLine {
    pub seq: u64,
    pub ts: u64,
    pub level: &'static str,
    pub text: String,
}

fn level_of(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    if lower.contains("error")
        || lower.contains("failed")
        || text.contains("失败")
        || text.contains("错误")
    {
        "E"
    } else if lower.contains("warn") || text.contains("警告") || text.contains("超时") {
        "W"
    } else {
        "I"
    }
}

struct Shared {
    lines: VecDeque<LogLine>,
    seq: u64,
    address: Option<String>,
    /// 0.9.6：frpc 每条隧道都会打印自己的公网地址，全部收集，供面板同时展示。
    addresses: Vec<String>,
    connected: bool,
}

impl Shared {
    fn new() -> Self {
        Shared {
            lines: VecDeque::new(),
            seq: 0,
            address: None,
            addresses: Vec::new(),
            connected: false,
        }
    }

    fn push(&mut self, text: String) {
        self.seq += 1;
        if let Some(address) = extract_address(&text) {
            self.address = Some(address.clone());
            if !self.addresses.contains(&address) {
                self.addresses.push(address);
                if self.addresses.len() > 32 {
                    self.addresses.remove(0);
                }
            }
        }
        // natfrp 的客户端日志里，隧道建立成功会带这些字样。
        if text.contains("启动成功") || text.contains("start proxy success") || text.contains("proxy success") {
            self.connected = true;
        }
        if text.contains("启动失败") || text.contains("连接失败") || text.contains("login failed") {
            self.connected = false;
        }
        let level = level_of(&text);
        self.lines.push_back(LogLine {
            seq: self.seq,
            ts: now_secs(),
            level,
            text,
        });
        while self.lines.len() > CAPACITY {
            self.lines.pop_front();
        }
    }
}

struct Runtime {
    child: Child,
    started_at: u64,
    pid: u32,
    buffer: Arc<Mutex<Shared>>,
    tunnel: String,
}

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);
/// 保留最近一次会话的日志与地址，进程退出后面板仍能看到失败原因。
static BUFFER: Mutex<Option<Arc<Mutex<Shared>>>> = Mutex::new(None);
/// (时间戳, 退出说明)
static LAST_EXIT: Mutex<Option<(u64, String)>> = Mutex::new(None);

fn buffer() -> Arc<Mutex<Shared>> {
    if let Ok(mut guard) = BUFFER.lock() {
        if let Some(existing) = guard.as_ref() {
            return Arc::clone(existing);
        }
        let fresh = Arc::new(Mutex::new(Shared::new()));
        *guard = Some(Arc::clone(&fresh));
        return fresh;
    }
    Arc::new(Mutex::new(Shared::new()))
}

fn record_exit(text: String) {
    if let Ok(mut guard) = LAST_EXIT.lock() {
        *guard = Some((now_secs(), text));
    }
}

/// 从日志里找公网地址。实测 0.51.0-sakura-15.1 的输出是
/// `xxx 隧道启动成功` + `使用 >>abc.natfrp.cloud:12345<< 连接你的隧道`
/// （`Use >>%s<< to connect`），旧文档里的「远程地址:」也一并兼容。
fn extract_address(line: &str) -> Option<String> {
    // 1) 最可靠：natfrp 用 >>地址<< 括起来
    if let Some(start) = line.find(">>") {
        let rest = &line[start + 2..];
        if let Some(end) = rest.find("<<") {
            let addr = rest[..end].trim();
            if !addr.is_empty() && addr.contains(':') {
                return Some(addr.to_owned());
            }
        }
    }
    // 2) 兼容旧文案
    for key in ["远程地址", "远程端口", "remote address"] {
        if let Some(pos) = line.find(key) {
            let rest = &line[pos + key.len()..];
            let rest = rest.trim_start_matches(|c: char| c == ':' || c == '：' || c.is_whitespace());
            let token = rest.split_whitespace().next().unwrap_or("").trim();
            if !token.is_empty() && token.chars().any(|c| c.is_ascii_digit() || c == '.') {
                return Some(token.trim_end_matches(['.', ',', ';']).to_owned());
            }
        }
    }
    None
}

/// 去掉 ANSI 颜色控制符：进浏览器 `<pre>` 只会变成乱码。
fn strip_ansi(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if let Some(kind) = chars.next() {
                if kind == '[' {
                    for mark in chars.by_ref() {
                        if mark.is_ascii_alphabetic() {
                            break;
                        }
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out.trim_end_matches(['\r', '\n']).to_owned()
}

fn pump<S: Read>(source: S, buffer: Arc<Mutex<Shared>>) {
    let mut reader = BufReader::new(source);
    let mut raw: Vec<u8> = Vec::new();
    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw) {
            Ok(0) => break,
            Ok(_) => {
                let text = strip_ansi(&String::from_utf8_lossy(&raw));
                if text.is_empty() {
                    continue;
                }
                if let Ok(mut shared) = buffer.lock() {
                    shared.push(text);
                }
            }
            Err(_) => break,
        }
    }
}

fn describe(status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("退出码 {code}"),
        None => "被信号终止".to_owned(),
    }
}

/* ---------------- 对外操作 ---------------- */

pub fn start(root: &Path) -> Result<String, String> {
    let settings = load(root);
    if !settings.ready() {
        return Err("还没填访问密钥或隧道 ID，请先在「内网穿透」里保存配置".into());
    }
    let ids = settings.active_ids();
    if ids.is_empty() {
        return Err("没有打开任何隧道开关，先把要用的隧道打开".into());
    }
    let id_list = ids.join(",");
    if let Ok(mut guard) = RUNTIME.lock() {
        if let Some(runtime) = guard.as_mut() {
            if runtime.child.try_wait().ok().flatten().is_none() {
                if runtime.tunnel == id_list {
                    return Ok(format!("frpc 已在运行（pid {}）", runtime.pid));
                }
                // 启用集合变了：先停掉旧进程，按新集合重起。
                let _ = runtime.child.kill();
                let _ = runtime.child.wait();
                *guard = None;
            } else {
                *guard = None;
            }
        }
    }
    let binary = resolve_binary(root)
        .ok_or_else(|| format!("找不到 frpc（{FRPC_LIB}），请重装 App 或检查打包资源"))?;
    let buffer = Arc::new(Mutex::new(Shared::new()));
    if let Ok(mut guard) = BUFFER.lock() {
        *guard = Some(Arc::clone(&buffer));
    }
    if let Ok(mut guard) = LAST_EXIT.lock() {
        *guard = None;
    }
    {
        let mut head = buffer.lock().map_err(|_| "日志缓冲已损坏")?;
        head.push(format!("准备启动 natfrp frpc {FRPC_VERSION}：{}", binary.display()));
        head.push(format!("隧道 ID {}，密钥 {}", id_list, settings.token_hint()));
        head.push("连接中…".to_owned());
    }
    let mut command = Command::new(&binary);
    command
        .arg("-f")
        .arg(format!("{}:{}", settings.token, id_list))
        .env("HOME", root)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("启动 frpc 失败：{error}（{}）", binary.display()))?;
    let pid = child.id();
    if let Some(stdout) = child.stdout.take() {
        let shared = Arc::clone(&buffer);
        std::thread::spawn(move || pump(stdout, shared));
    }
    if let Some(stderr) = child.stderr.take() {
        let shared = Arc::clone(&buffer);
        std::thread::spawn(move || pump(stderr, shared));
    }
    if let Ok(mut guard) = RUNTIME.lock() {
        *guard = Some(Runtime {
            child,
            started_at: now_secs(),
            pid,
            buffer,
            tunnel: settings.tunnel.clone(),
        });
    }
    Ok(format!("frpc 已启动（pid {pid}），隧道 {id_list}"))
}

pub fn stop() -> Result<String, String> {
    let runtime = {
        let mut guard = RUNTIME.lock().map_err(|_| "运行状态已损坏")?;
        guard.take()
    };
    let Some(mut runtime) = runtime else {
        return Err("frpc 没有在运行".into());
    };
    let _ = runtime.child.kill();
    let status = runtime.child.wait().ok();
    let text = match status {
        Some(status) => format!("frpc 已停止（{}）", describe(status)),
        None => "frpc 已停止".to_owned(),
    };
    if let Ok(mut shared) = runtime.buffer.lock() {
        shared.connected = false;
        shared.push(text.clone());
    }
    record_exit(text.clone());
    Ok(text)
}

/// frpc 当前是否还在跑（顺手回收已退出的进程）。
pub fn is_running() -> bool {
    if let Ok(mut guard) = RUNTIME.lock() {
        if let Some(runtime) = guard.as_mut() {
            match runtime.child.try_wait() {
                Ok(Some(status)) => {
                    *guard = None;
                    let text = format!("frpc 已退出（{}）", describe(status));
                    if let Ok(mut shared) = buffer().lock() {
                        shared.connected = false;
                        shared.push(text.clone());
                    }
                    record_exit(text);
                    return false;
                }
                Ok(None) => return true,
                Err(_) => return true,
            }
        }
    }
    false
}

/// 单条隧道的开关：改启用集合后立刻生效。
/// - 打开：写进 enabled；frpc 没跑就启动，在跑就按新集合重启（让这条隧道真正连上）；
/// - 关闭：从 enabled 移除；还剩别的隧道就重启，一条不剩就整体停掉。
pub fn toggle(root: &Path, id: &str, on: bool) -> Result<String, String> {
    let id = id.trim().to_owned();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err("隧道 ID 只能是数字".into());
    }
    let settings = load(root);
    let mut all = settings.all_ids();
    // 0.9.4：账号里已有、但本地还没记录过的隧道，点开关时自动补进已保存列表，
    // 不再直接报「不在已保存的隧道 ID 里」让开关失效。
    if !all.contains(&id) {
        all.push(id.clone());
        save(root, None, Some(&all.join(",")), None, false, None)?;
    }
    let mut list = load(root).active_ids();
    if on {
        if !list.contains(&id) {
            list.push(id.clone());
        }
    } else {
        list.retain(|item| item != &id);
    }
    let note = if on {
        format!("已启用隧道 #{id}")
    } else {
        format!("已停用隧道 #{id}")
    };
    save(root, None, None, None, false, Some(list.clone()))?;

    let was_running = is_running();
    if list.is_empty() {
        if was_running {
            let _ = stop();
        }
        return Ok(format!("{note}；已没有启用的隧道，frpc 已停止"));
    }
    if was_running {
        let _ = stop();
    }
    if on || was_running {
        match start(root) {
            Ok(started) => return Ok(format!("{note}；{started}")),
            // 开关状态已经保存成功，frpc 起不来只是连接问题，不再当成失败把开关弹回去。
            Err(error) => return Ok(format!("{note}；frpc 暂未启动：{error}")),
        }
    }
    Ok(note)
}

/// 只凭访问密钥登录：从 natfrp `/tunnels` 拉回账号下所有隧道，
/// 直接写进本地 `tunnel` / `enabled`，用户不用再手填隧道 ID。
/// 已有本地 ID 也会被账号里的真实列表覆盖（账号是唯一来源）。
pub fn sync_tunnels_from_remote(root: &Path) -> Result<Vec<String>, String> {
    let settings = load(root);
    let token = settings.token.trim().to_owned();
    if token.is_empty() {
        return Err("还没有保存访问密钥，先登录".into());
    }
    let value = crate::net::fetch_json_authed(&format!("{API_BASE}/tunnels"), &token, 30)?;
    let mut ids: Vec<String> = value
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.get("id").and_then(Json::as_u64))
                .filter(|id| *id > 0)
                .map(|id| id.to_string())
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    ids.sort_by_key(|id| id.parse::<u64>().unwrap_or(0));
    ids.dedup();
    let mut next = settings;
    next.tunnel = ids.join(",");
    next.enabled = Some(ids.clone());
    store(root, &next)?;
    Ok(ids)
}

/// 删除一条隧道：先调 natfrp `POST /tunnel/delete`，确认真的删掉了再从本地配置摘除。
///
/// 远端删除是不可恢复的（隧道 ID 会作废），所以顺序是「先远端、后本地」：
/// 远端没删成功就不动本地配置，避免面板显示已删、网页上还在。
pub fn delete_remote(root: &Path, id: &str) -> Result<String, String> {
    let settings = load(root);
    let token = settings.token.trim().to_owned();
    if token.is_empty() {
        return Err("还没有保存访问密钥，先登录再删除".into());
    }
    let id = id.trim().to_owned();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err("隧道 ID 只能是数字".into());
    }
    let value = crate::net::post_form_authed(
        &format!("{API_BASE}/tunnel/delete"),
        &token,
        &[("ids", id.clone())],
        40,
    )?;
    let deleted: Vec<u64> = value
        .get("deleted")
        .and_then(Json::as_array)
        .map(|items| items.iter().filter_map(Json::as_u64).collect())
        .unwrap_or_default();
    if !deleted.iter().any(|item| item.to_string() == id) {
        let failed: Vec<u64> = value
            .get("failed")
            .and_then(Json::as_array)
            .map(|items| items.iter().filter_map(Json::as_u64).collect())
            .unwrap_or_default();
        let hint = if failed.iter().any(|item| item.to_string() == id) {
            "隧道已标记删除但 frpc 侧没踢下线，稍后会自己消失"
        } else {
            "natfrp 返回里没有这条隧道（可能被锁定、已删除或不属于该账号）"
        };
        return Err(hint.to_owned());
    }

    // 本地同步：从 tunnel / enabled 里摘掉这条 ID。
    let rest_all: Vec<String> = settings.all_ids().into_iter().filter(|item| *item != id).collect();
    let rest_active: Vec<String> = settings
        .active_ids()
        .into_iter()
        .filter(|item| *item != id)
        .collect();
    let mut next = settings.clone();
    next.tunnel = rest_all.join(",");
    next.enabled = Some(rest_active.clone());
    store(root, &next)?;

    // 进程同步：刚才那条在跑的话要按新集合重起，一条不剩就停掉。
    let was_running = is_running();
    if was_running {
        let _ = stop();
        if !rest_active.is_empty() && next.ready() {
            let _ = start(root);
        }
    }
    let tail = if rest_active.is_empty() {
        "本地已无其它启用隧道，frpc 已停止"
    } else if was_running {
        "已按剩余隧道重启 frpc"
    } else {
        "本地配置已同步"
    };
    Ok(format!("隧道 #{id} 已删除；{tail}"))
}

/// 节点启动时按配置自动拉起；失败只写 stderr，不阻断面板。
///
/// 0.6.0：手机刚开机时常常还没拿到网络，一次失败就再也不起会很坑。
/// 所以放到后台线程里重试（首次立即试，之后每 12 秒一次，共 6 次），
/// 一旦成功就退出重试。
pub fn autostart(root: &Path) {
    let settings = load(root);
    if !settings.autostart || !settings.ready() || settings.active_ids().is_empty() {
        return;
    }
    let root = root.to_path_buf();
    std::thread::spawn(move || {
        for attempt in 1..=6 {
            match start(&root) {
                Ok(note) => {
                    eprintln!("[mc-node] 内网穿透自动启动成功（第 {attempt} 次）：{note}");
                    return;
                }
                Err(error) => {
                    eprintln!("[mc-node] 内网穿透自动启动失败（第 {attempt}/6 次）：{error}");
                    if let Ok(guard) = BUFFER.lock() {
                        if let Some(buffer) = guard.as_ref() {
                            if let Ok(mut shared) = buffer.lock() {
                                shared.push(format!("自动启动失败（第 {attempt}/6 次）：{error}"));
                            }
                        }
                    }
                }
            }
            if attempt < 6 {
                std::thread::sleep(std::time::Duration::from_secs(12));
            }
        }
    });
}

/* ---------------- 查询 ---------------- */

/// `ports` 是面板上的实例端口提示，形如 [("生存服", 25565)]。
pub fn status(root: &Path, ports: &[(String, u16)]) -> Json {
    let settings = load(root);
    let binary = resolve_binary(root);
    let mut running = false;
    let mut pid: u32 = 0;
    let mut uptime: u64 = 0;
    let mut tunnel = settings.tunnel.clone();
    let mut stale: Option<String> = None;
    if let Ok(mut guard) = RUNTIME.lock() {
        if let Some(runtime) = guard.as_mut() {
            match runtime.child.try_wait() {
                Ok(Some(status)) => {
                    stale = Some(format!("frpc 已退出（{}）", describe(status)));
                    tunnel = runtime.tunnel.clone();
                    *guard = None;
                }
                Ok(None) => {
                    running = true;
                    pid = runtime.pid;
                    uptime = now_secs().saturating_sub(runtime.started_at);
                    tunnel = runtime.tunnel.clone();
                }
                Err(_) => {
                    running = true;
                    pid = runtime.pid;
                    uptime = now_secs().saturating_sub(runtime.started_at);
                }
            }
        }
    }
    if let Some(text) = stale {
        if let Ok(mut shared) = buffer().lock() {
            shared.connected = false;
            shared.push(text.clone());
        }
        record_exit(text);
    }
    let (address, addresses, connected, tail, seq, exit_note) = {
        let shared = buffer();
        let guard = shared.lock().ok();
        let (address, addresses, connected, seq) = guard
            .as_ref()
            .map(|g| (g.address.clone(), g.addresses.clone(), g.connected, g.seq))
            .unwrap_or((None, Vec::new(), false, 0));
        let tail: Vec<Json> = guard
            .as_ref()
            .map(|g| {
                g.lines
                    .iter()
                    .rev()
                    .take(30)
                    .rev()
                    .map(|row| {
                        crate::json! {
                            "seq" => row.seq,
                            "ts" => row.ts,
                            "level" => row.level,
                            "text" => row.text.clone(),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let exit_note = LAST_EXIT
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .map(|(at, text)| {
                crate::json! { "at" => at, "text" => text }
            });
        (address, addresses, connected, tail, seq, exit_note)
    };
    let port_rows: Vec<Json> = ports
        .iter()
        .map(|(name, port)| {
            crate::json! { "name" => name.clone(), "port" => *port as u64 }
        })
        .collect();
    crate::json! {
        "ok" => true,
        "running" => running,
        "connected" => connected,
        "pid" => pid as u64,
        "uptime" => uptime,
        "address" => address.clone().unwrap_or_default(),
        "addresses" => Json::Arr(addresses.iter().map(|a| Json::Str(a.clone())).collect()),
        "tunnel" => tunnel,
        "ids" => Json::Arr(settings.all_ids().into_iter().map(Json::Str).collect()),
        "enabled" => Json::Arr(settings.active_ids().into_iter().map(Json::Str).collect()),
        "autostart" => settings.autostart,
        "has_token" => !settings.token.is_empty(),
        "token_hint" => settings.token_hint(),
        "configured" => settings.ready(),
        "binary" => crate::json! {
            "found" => binary.is_some(),
            "path" => binary.map(|p| p.display().to_string()).unwrap_or_default(),
            "version" => FRPC_VERSION,
            "source" => FRPC_URL,
        },
        "last_exit" => exit_note.unwrap_or(Json::Null),
        "log" => Json::Arr(tail),
        "seq" => seq,
        "ports" => Json::Arr(port_rows),
    }
}

/// 增量日志，`since` 之后的新行。
pub fn log(since: u64) -> Json {
    let shared = buffer();
    let guard = shared.lock();
    let (lines, seq, address, addresses, connected, running) = match guard.as_ref() {
        Ok(g) => (
            g.lines
                .iter()
                .filter(|row| row.seq > since)
                .map(|row| {
                    crate::json! {
                        "seq" => row.seq,
                        "ts" => row.ts,
                        "level" => row.level,
                        "text" => row.text.clone(),
                    }
                })
                .collect::<Vec<Json>>(),
            g.seq,
            g.address.clone().unwrap_or_default(),
            g.addresses.clone(),
            g.connected,
            RUNTIME
                .lock()
                .map(|r| r.is_some())
                .unwrap_or(false),
        ),
        Err(_) => (Vec::new(), 0, String::new(), Vec::new(), false, false),
    };
    crate::json! {
        "ok" => true,
        "lines" => Json::Arr(lines),
        "seq" => seq,
        "address" => address,
        "addresses" => Json::Arr(addresses.iter().map(|a| Json::Str(a.clone())).collect()),
        "connected" => connected,
        "running" => running,
    }
}

/* ---------------- natfrp 开放 API v4（登录后建隧道） ---------------- */
//
// 契约：https://api.natfrp.com/docs/openapi.yaml（API 4.1.0）
//   鉴权 Authorization: Bearer <访问密钥>
//   GET  /user/info   账号与流量
//   GET  /tunnels     隧道列表
//   GET  /nodes       节点表 {nodeId: {name, band, flag, ...}}
//   POST /tunnels     新建隧道（表单）
// 这里只用访问密钥，不接受账号密码——密钥本来就是 natfrp 给程序用的凭据。

const API_BASE: &str = "https://api.natfrp.com/v4";
/// /nodes 的 flag 位。
const NODE_ALLOW_CREATE: u64 = 1 << 2;
const NODE_MAINLAND: u64 = 1 << 3;
const NODE_OFFLINE: u64 = 1 << 9;

/// 读取账号、隧道列表、可创建节点。任何一项失败都不整体失败，各自带 error。
pub fn remote(root: &Path) -> Json {
    let settings = load(root);
    let token = settings.token.trim().to_owned();
    if token.is_empty() {
        return crate::json! {
            "ok" => false,
            "error" => "还没有保存访问密钥，先在上面填写并保存",
        };
    }
    let mut errors: Vec<String> = Vec::new();

    let user = match crate::net::fetch_json_authed(&format!("{API_BASE}/user/info"), &token, 20) {
        Ok(value) => value,
        Err(error) => {
            errors.push(format!("账号信息：{error}"));
            Json::Null
        }
    };

    let tunnels: Vec<Json> = match crate::net::fetch_json_authed(&format!("{API_BASE}/tunnels"), &token, 20) {
        Ok(value) => value
            .as_array()
            .map(|items| items.to_vec())
            .unwrap_or_default()
            .into_iter()
            .map(|item| {
                let online = item.get("online").and_then(Json::as_bool).unwrap_or(false)
                    || item.get("status").and_then(Json::as_u64).map(|s| s == 1).unwrap_or(false);
                crate::json! {
                    "id" => item.get("id").and_then(Json::as_u64).unwrap_or(0) as u64,
                    "name" => item.get("name").and_then(Json::as_str).unwrap_or_default(),
                    "type" => item.get("type").and_then(Json::as_str).unwrap_or_default(),
                    "node" => item.get("node").and_then(Json::as_u64).unwrap_or(0) as u64,
                    "online" => online,
                    "local_ip" => item.get("local_ip").and_then(Json::as_str).unwrap_or("127.0.0.1"),
                    "local_port" => item.get("local_port").and_then(Json::as_u64).unwrap_or(0) as u64,
                    "remote" => item.get("remote").and_then(Json::as_str).unwrap_or_default(),
                    "note" => item.get("note").and_then(Json::as_str).unwrap_or_default(),
                }
            })
            .collect(),
        Err(error) => {
            errors.push(format!("隧道列表：{error}"));
            Vec::new()
        }
    };

    let mut nodes: Vec<Json> = Vec::new();
    match crate::net::fetch_json_authed(&format!("{API_BASE}/nodes"), &token, 20) {
        Ok(Json::Obj(map)) => {
            for (id, node) in map.iter() {
                let flag = node.get("flag").and_then(Json::as_u64).unwrap_or(0);
                let offline = flag & NODE_OFFLINE != 0;
                let allow = flag & NODE_ALLOW_CREATE != 0 && !offline;
                let used = tunnels
                    .iter()
                    .any(|tunnel| tunnel.get("node").and_then(Json::as_u64).unwrap_or(0)
                        == id.parse::<u64>().unwrap_or(0));
                nodes.push(crate::json! {
                    "id" => id.parse::<u64>().unwrap_or(0) as u64,
                    "name" => node.get("name").and_then(Json::as_str).unwrap_or(id),
                    "host" => node.get("host").and_then(Json::as_str).unwrap_or_default(),
                    "description" => node.get("description").and_then(Json::as_str).unwrap_or_default(),
                    "vip" => node.get("vip").and_then(Json::as_u64).unwrap_or(0) as u64,
                    "band" => node.get("band").and_then(Json::as_u64).unwrap_or(0) as u64,
                    "flag" => flag,
                    "allow_create" => allow,
                    "offline" => offline,
                    "mainland" => flag & NODE_MAINLAND != 0,
                    // 2048 = 允许穿透公开游戏（natfrp 规定：公开游戏服务器必须用这类节点）
                    "public_game" => flag & 2048 != 0,
                    "in_use" => used,
                });
            }
            // 能建隧道的排前面，其余按 id 稳定排序
            nodes.sort_by(|a, b| {
                let a_ok = a.get("allow_create").and_then(Json::as_bool).unwrap_or(false);
                let b_ok = b.get("allow_create").and_then(Json::as_bool).unwrap_or(false);
                b_ok.cmp(&a_ok).then_with(|| {
                    let a_id = a.get("id").and_then(Json::as_u64).unwrap_or(0);
                    let b_id = b.get("id").and_then(Json::as_u64).unwrap_or(0);
                    a_id.cmp(&b_id)
                })
            });
        }
        Ok(_) => errors.push("节点列表：返回格式不是对象".to_owned()),
        Err(error) => errors.push(format!("节点列表：{error}")),
    }

    crate::json! {
        "ok" => errors.is_empty(),
        "error" => errors.join("；"),
        "user" => crate::json! {
            "id" => user.get("id").and_then(Json::as_u64).unwrap_or(0) as u64,
            "name" => user.get("name").and_then(Json::as_str).unwrap_or_default(),
            "realname" => user.get("realname").and_then(Json::as_bool).unwrap_or(false),
            "group" => user.get("group").and_then(Json::as_str).unwrap_or_default(),
            "tunnel_quota" => user.get("tunnels").and_then(Json::as_u64).unwrap_or(0) as u64,
            "traffic_today" => user.get("traffic").and_then(Json::as_array).and_then(|t| t.first()).and_then(Json::as_u64).unwrap_or(0),
            "traffic_left" => user.get("traffic").and_then(Json::as_array).and_then(|t| t.get(1)).and_then(Json::as_u64).unwrap_or(0),
        },
        "tunnels" => Json::Arr(tunnels),
        "nodes" => Json::Arr(nodes),
        // 0.9.4：补上启用状态，面板/手机的隧道开关才能正确回显（之前漏了这个字段，
        // 拨动开关后刷新又全部变回关闭，看起来像开关失效）。
        "enabled" => Json::Arr(settings.active_ids().into_iter().map(Json::Str).collect()),
    }
}

/// 读取账号可用的访问域名（子域绑定），并给一个可直接用的建议值。
/// 用于「新建隧道」里的访问域名自动填充。
pub fn domain_info(root: &Path) -> Result<Json, String> {
    let settings = load(root);
    let token = settings.token.trim().to_owned();
    if token.is_empty() {
        return Err("还没有保存访问密钥".into());
    }
    let value = crate::net::fetch_json_authed(&format!("{API_BASE}/domain/get"), &token, 20)?;
    let domain = value
        .get("domain")
        .and_then(Json::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let words: Vec<Json> = value
        .get("words")
        .and_then(Json::as_array)
        .map(|items| items.to_vec())
        .unwrap_or_default();
    let first_word = words
        .iter()
        .filter_map(Json::as_str)
        .next()
        .unwrap_or("@");
    let suggested = if domain.is_empty() {
        String::new()
    } else if first_word == "@" {
        domain.clone()
    } else {
        format!("{first_word}.{domain}")
    };
    Ok(crate::json! {
        "ok" => true,
        "domain" => domain,
        "suggested" => suggested,
        "words" => Json::Arr(words),
    })
}

/// 新建隧道，返回新隧道 ID（数字字符串）。
///
/// 0.9.3：支持指定本地地址（可填局域网 IP，穿透别的设备上的服务），
/// 隧道类型只保留 tcp / udp（自动 HTTPS 已移除）。
#[allow(clippy::too_many_arguments)]
pub fn create_remote(
    root: &Path,
    name: &str,
    node: &str,
    local_ip: &str,
    port: u16,
    kind: &str,
    remote: &str,
    note: &str,
    password: &str,
) -> Result<String, String> {
    let settings = load(root);
    let token = settings.token.trim().to_owned();
    if token.is_empty() {
        return Err("还没有保存访问密钥".into());
    }
    let name = name.trim();
    if name.is_empty() {
        return Err("隧道名称不能为空".into());
    }
    if name.chars().count() > 32 {
        return Err("隧道名称最多 32 个字符".into());
    }
    let node = node.trim();
    if node.is_empty() || !node.chars().all(|c| c.is_ascii_digit()) {
        return Err("请选择节点".into());
    }
    if port < 1 {
        return Err("本地端口无效".into());
    }
    let kind = match kind.trim().to_ascii_lowercase().as_str() {
        "udp" => "udp",
        "" | "tcp" => "tcp",
        other => return Err(format!("不支持的隧道类型：{other}")),
    };
    // 本地地址允许 127.0.0.1、局域网 IPv4 与主机名；不允许空、空格与路径字符。
    let local_ip = {
        let value = local_ip.trim();
        if value.is_empty() {
            "127.0.0.1"
        } else {
            value
        }
    };
    if !local_ip
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
    {
        return Err("本地地址只能填 IP 或主机名".into());
    }
    let remote = remote.trim();
    if !remote.is_empty()
        && !remote
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err("域名格式不正确".into());
    }
    let note = if !note.trim().is_empty() {
        note.trim().to_owned()
    } else {
        format!("MC Node 自动创建 · 本地 {local_ip}:{port}")
    };
    let mut params: Vec<(&str, String)> = vec![
        ("name", name.to_owned()),
        ("type", kind.to_owned()),
        ("node", node.to_owned()),
        ("local_ip", local_ip.to_owned()),
        ("local_port", port.to_string()),
        ("note", note),
    ];
    if !remote.is_empty() {
        params.push(("remote", remote.to_owned()));
    }
    if !password.trim().is_empty() {
        params.push(("password", password.trim().to_owned()));
    }
    let result = crate::net::post_form_authed(
        &format!("{API_BASE}/tunnels"),
        &token,
        &params,
        30,
    )?;
    let id = result
        .get("id")
        .and_then(Json::as_u64)
        .map(|value| value.to_string())
        .ok_or_else(|| "接口没有返回隧道 ID（可能创建失败）".to_owned())?;
    Ok(id)
}
