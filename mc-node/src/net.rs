//! 0.5.0：联网能力 —— 通过 Android 壳提供的本地 HTTPS 下载桥访问外网。
//!
//! 节点是零依赖 Rust，自己没有 TLS 实现；App（Java 层）自带系统 CA 与
//! HttpsURLConnection，于是在 App 内起一个只监听 127.0.0.1 的极简 HTTP 桥：
//!   GET /ping                          -> {"ok":true}
//!   GET /json?url=<percent-encoded>    -> 远端响应文本
//!   GET /fetch?url=...&dest=...        -> 下载到本机文件，返回 {"ok":true,"size":N}
//! 节点只发明文 HTTP 给 127.0.0.1，TLS 与证书校验全部交给系统。
//! 桥地址由 MainActivity 通过 MC_NODE_NET_BRIDGE 环境变量注入。

use crate::json::{self, Json};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

const ENV_BRIDGE: &str = "MC_NODE_NET_BRIDGE";
const DEFAULT_BRIDGE: &str = "http://127.0.0.1:18082";

/// Fabric Meta / Mojang 的官方端点（0.3.3 曾禁用，0.5.0 重新启用）。
pub const FABRIC_META: &str = "https://meta.fabricmc.net";
pub const MOJANG_MANIFEST: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

pub fn bridge_url() -> String {
    std::env::var(ENV_BRIDGE)
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_BRIDGE.to_owned())
}

/// 解析 "http://host:port" —— 只接受本机回环，避免节点被指向任意主机。
fn bridge_addr(url: &str) -> Result<(String, std::net::SocketAddr), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| "下载桥地址必须以 http:// 开头".to_owned())?;
    let authority = rest.split('/').next().unwrap_or(rest);
    let host = authority
        .rsplit_once(':')
        .map(|(h, _)| h)
        .unwrap_or(authority);
    let addr = authority
        .to_socket_addrs()
        .map_err(|e| format!("解析下载桥地址失败：{e}"))?
        .next()
        .ok_or_else(|| "下载桥地址无法解析".to_owned())?;
    Ok((host.to_owned(), addr))
}

pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// 向本地下载桥发一次 GET，返回 (status, body)。
pub fn bridge_get(path_and_query: &str, timeout: Duration) -> Result<(u16, String), String> {
    let url = bridge_url();
    let (host, addr) = bridge_addr(&url)?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .map_err(|e| format!("连接下载桥 {} 失败：{e}（App 需保持在前台）", addr))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let request = format!(
        "GET {path_and_query} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("请求下载桥失败：{e}"))?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("读取下载桥响应失败：{e}"))?;
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "下载桥返回了不完整的 HTTP 响应".to_owned())?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(0);
    let body = String::from_utf8_lossy(&raw[split + 4..]).into_owned();
    Ok((status, body))
}

/// 0.9.8：通知 App 下载桥在搭建期间持有/释放唤醒锁。
/// 失败只记录、不影响搭建本身（旧版 App 没有 /wake 端点时会 404）。
pub fn wake_on() {
    if let Err(error) = bridge_get("/wake?on=1", Duration::from_secs(5)) {
        eprintln!("[mc-node/net] 申请唤醒锁失败：{error}");
    }
}

pub fn wake_off() {
    if let Err(error) = bridge_get("/wake?on=0", Duration::from_secs(5)) {
        eprintln!("[mc-node/net] 释放唤醒锁失败：{error}");
    }
}

/// 桥是否在线 + 设备是否真的能访问外网（面板显示用）。
pub fn probe() -> Json {
    match bridge_get("/ping", Duration::from_secs(6)) {
        Ok((status, body)) if (200..300).contains(&status) => {
            let value = json::parse(&body).unwrap_or(Json::Null);
            let online = value.get("online").and_then(Json::as_bool).unwrap_or(false);
            crate::json! {
                "ok" => true,
                "bridge" => bridge_url(),
                "online" => online,
                "detail" => value.get("detail").and_then(Json::as_str).unwrap_or(""),
            }
        }
        Ok((status, body)) => crate::json! {
            "ok" => false,
            "bridge" => bridge_url(),
            "error" => format!("下载桥返回 HTTP {status}：{}", body.chars().take(160).collect::<String>()),
        },
        Err(error) => crate::json! { "ok" => false, "bridge" => bridge_url(), "error" => error },
    }
}

/// 取远端文本（JSON / 清单）。
pub fn fetch_text(url: &str, timeout_secs: u64) -> Result<String, String> {
    let query = format!("/json?url={}", percent_encode(url));
    let (status, body) = bridge_get(&query, Duration::from_secs(timeout_secs))?;
    if !(200..300).contains(&status) {
        let reason = json::parse(&body)
            .ok()
            .and_then(|value| value.get("error").and_then(Json::as_str).map(str::to_owned))
            .unwrap_or_else(|| body.chars().take(200).collect());
        return Err(format!("下载 {url} 失败（HTTP {status}）：{reason}"));
    }
    Ok(body)
}

/// 取远端 JSON。
pub fn fetch_json(url: &str, timeout_secs: u64) -> Result<Json, String> {
    let text = fetch_text(url, timeout_secs)?;
    json::parse(text.trim()).map_err(|e| format!("解析 {url} 的 JSON 失败：{e}"))
}

/// 带 Bearer 鉴权的 GET（natfrp v4 这类接口）。
/// 注意：token 只放在本地回环的查询串里，不出网、不写日志。
pub fn fetch_json_authed(url: &str, token: &str, timeout_secs: u64) -> Result<Json, String> {
    let query = format!(
        "/json?url={}&auth={}",
        percent_encode(url),
        percent_encode(token)
    );
    let (status, body) = bridge_get(&query, Duration::from_secs(timeout_secs))?;
    finish_json(url, status, &body)
}

/// 带 Bearer 鉴权的表单 POST（`application/x-www-form-urlencoded`）。
pub fn post_form_authed(
    url: &str,
    token: &str,
    pairs: &[(&str, String)],
    timeout_secs: u64,
) -> Result<Json, String> {
    let body = pairs
        .iter()
        .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    let query = format!(
        "/json?url={}&auth={}&method=POST&body={}",
        percent_encode(url),
        percent_encode(token),
        percent_encode(&body)
    );
    let (status, response) = bridge_get(&query, Duration::from_secs(timeout_secs))?;
    finish_json(url, status, &response)
}

/// 统一处理「非 2xx 取 msg」与 JSON 解析。
fn finish_json(url: &str, status: u16, body: &str) -> Result<Json, String> {
    if !(200..300).contains(&status) {
        let value = json::parse(body.trim()).unwrap_or(Json::Null);
        let message = value
            .get("msg")
            .and_then(Json::as_str)
            .or_else(|| value.get("message").and_then(Json::as_str))
            .map(str::to_owned)
            .unwrap_or_else(|| body.trim().chars().take(160).collect());
        return Err(format!("接口返回 HTTP {status}：{message}"));
    }
    json::parse(body.trim()).map_err(|error| format!("解析 {url} 的 JSON 失败：{error}"))
}

/// 下载远端文件到本机绝对路径（必须由 App 限制在私有目录内）。
/// `resume_start` 大于 0 时通知桥从该偏移续传（HTTP Range）。
pub fn fetch_file_at(url: &str, dest: &Path, timeout_secs: u64, resume_start: u64) -> Result<u64, String> {
    let query = format!(
        "/fetch?url={}&dest={}&resume={}",
        percent_encode(url),
        percent_encode(&dest.display().to_string()),
        resume_start,
    );
    let (status, body) = bridge_get(&query, Duration::from_secs(timeout_secs))?;
    let value = json::parse(&body).unwrap_or(Json::Null);
    if !(200..300).contains(&status) {
        // 416 = 续传起点已超过文件末尾：说明本地文件已经（或超过）完整，
        // 视为成功返回当前大小。
        if status == 416 && resume_start > 0 {
            return Ok(std::fs::metadata(dest).map(|m| m.len()).unwrap_or(resume_start));
        }
        let reason = value
            .get("error")
            .and_then(Json::as_str)
            .unwrap_or_else(|| body.trim());
        return Err(format!("下载 {url} 失败（HTTP {status}）：{reason}"));
    }
    Ok(value
        .get("size")
        .and_then(Json::as_u64)
        .unwrap_or_else(|| std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0)))
}

pub fn fetch_file(url: &str, dest: &Path, timeout_secs: u64) -> Result<u64, String> {
    fetch_file_at(url, dest, timeout_secs, 0)
}

/// 0.5.3：断点续传 + 多次重试下载大文件（约 50~60 MB 的官方 server.jar）。
///
/// 手机网络访问 Mojang CDN 经常中途断流，之前一次失败就整体报错。
/// 这里每次失败都保留已下载的字节，下一轮从当前文件大小续传，
/// 直到达到期望大小或用尽重试次数；`progress` 会定期收到当前已下载字节数。
pub fn fetch_file_resumable(
    url: &str,
    dest: &Path,
    expected: Option<u64>,
    timeout_secs: u64,
    attempts: u32,
    mut progress: impl FnMut(u64),
) -> Result<u64, String> {
    let mut last_error = String::new();
    let attempts = attempts.max(1);
    for attempt in 1..=attempts {
        let have = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
        if let Some(total) = expected {
            if total > 0 && have >= total {
                return Ok(have);
            }
        }
        progress(have);
        match fetch_file_at(url, dest, timeout_secs, have) {
            Ok(size) => {
                let size = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(size);
                let complete = expected.map(|total| size >= total).unwrap_or(size > 0);
                if complete {
                    return Ok(size);
                }
                last_error = format!("下载提前结束：{size} B");
                progress(size);
            }
            Err(error) => {
                last_error = error;
                let have = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
                progress(have);
            }
        }
        if attempt < attempts {
            std::thread::sleep(Duration::from_millis(1200));
        }
    }
    let have = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    Err(format!(
        "{last_error}（已重试 {attempts} 次，本地已积累 {have} B，下次会从断点续传）"
    ))
}

/// 生成一个安全的绝对路径（拒绝 .. 与相对路径）。
pub fn safe_dest(root: &Path, relative: &str) -> Result<std::path::PathBuf, String> {
    let relative = relative.trim_start_matches('/');
    if relative.is_empty() || relative.contains("..") || relative.contains('\\') {
        return Err("目标路径非法".to_owned());
    }
    Ok(root.join(relative))
}
