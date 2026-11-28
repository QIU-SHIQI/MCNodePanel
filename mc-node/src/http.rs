//! 极简 HTTP/1.1 服务与客户端，只依赖标准库。

use crate::json::Json;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl Request {
    pub fn param(&self, key: &str) -> Option<String> {
        for pair in self.query.split('&') {
            let mut parts = pair.splitn(2, '=');
            if parts.next() == Some(key) {
                return Some(percent_decode(parts.next().unwrap_or("")));
            }
        }
        None
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    // 0.2.2 起不再提供 authorised()：面板已取消令牌鉴权。
    // 如需恢复，按 README「重新启用鉴权」重新加回 Bearer / ?token= 校验。
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = &input[i + 1..i + 3];
                if let Ok(value) = u8::from_str_radix(hex, 16) {
                    out.push(value);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    /// 0.4.1：可选的文件流响应体。设置后 `write_to` 直接从文件分块写出，
    /// 下载几百 MB 的压缩包也不会把内容读进内存。
    pub body_file: Option<PathBuf>,
    pub headers: Vec<(String, String)>,
}

impl Response {
    pub fn text(status: u16, content_type: &'static str, body: impl Into<String>) -> Self {
        Self {
            status,
            content_type,
            body: body.into().into_bytes(),
            body_file: None,
            headers: Vec::new(),
        }
    }

    pub fn html(body: impl Into<String>) -> Self {
        Self::text(200, "text/html; charset=utf-8", body)
    }

    pub fn css(body: impl Into<String>) -> Self {
        Self::text(200, "text/css; charset=utf-8", body)
    }

    pub fn js(body: impl Into<String>) -> Self {
        Self::text(200, "text/javascript; charset=utf-8", body)
    }

    pub fn json(status: u16, value: &Json) -> Self {
        Self::text(
            status,
            "application/json; charset=utf-8",
            value.to_string_compact(),
        )
    }

    pub fn error(status: u16, message: &str) -> Self {
        Self::json(status, &crate::json! { "error" => message })
    }

    /// 0.4.1：把实例目录里的文件作为附件流式回传（下载 zip / 任意文件）。
    pub fn file(status: u16, content_type: &'static str, path: PathBuf, filename: &str) -> Self {
        Self {
            status,
            content_type,
            body: Vec::new(),
            body_file: Some(path),
            headers: vec![(
                "Content-Disposition".into(),
                format!(
                    "attachment; filename=\"{}\"; filename*=UTF-8''{}",
                    ascii_filename(filename),
                    rfc5987(filename)
                ),
            )],
        }
    }

    fn status_text(status: u16) -> &'static str {
        match status {
            200 => "OK",
            201 => "Created",
            302 => "Found",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            409 => "Conflict",
            413 => "Payload Too Large",
            500 => "Internal Server Error",
            _ => "Unknown",
        }
    }

    fn write_to(&self, stream: &mut TcpStream) {
        let length = match &self.body_file {
            Some(path) => std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0),
            None => self.body.len() as u64,
        };
        let mut head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n",
            self.status,
            Self::status_text(self.status),
            self.content_type,
            length
        );
        for (name, value) in &self.headers {
            head.push_str(&format!("{}: {}\r\n", name, value));
        }
        head.push_str("Connection: close\r\n\r\n");
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        if let Some(path) = &self.body_file {
            match std::fs::File::open(path) {
                Ok(mut file) => {
                    let mut buffer = [0u8; 64 * 1024];
                    loop {
                        let read = match file.read(&mut buffer) {
                            Ok(count) => count,
                            Err(_) => 0,
                        };
                        if read == 0 || stream.write_all(&buffer[..read]).is_err() {
                            break;
                        }
                    }
                }
                Err(error) => eprintln!("[mc-node] 下载文件打开失败: {error}"),
            }
        } else {
            let _ = stream.write_all(&self.body);
        }
        let _ = stream.flush();
    }
}

/// Content-Disposition 的 ASCII 回退名。
fn ascii_filename(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii() && !matches!(c, '"' | '\\' | '\r' | '\n') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// RFC 5987 百分号编码，供 `filename*=` 携带中文文件名。
fn rfc5987(value: &str) -> String {
    let mut out = String::new();
    for &byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub type Handler = Arc<dyn Fn(&Request) -> Response + Send + Sync>;

pub fn serve(addr: SocketAddr, handler: Handler) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr)?;
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let handler = Arc::clone(&handler);
                thread::spawn(move || {
                    let _ = handle_client(stream, handler.as_ref());
                });
            }
            Err(error) => eprintln!("[mc-node] accept: {error}"),
        }
    }
    Ok(())
}

fn handle_client(
    mut stream: TcpStream,
    handler: &dyn Fn(&Request) -> Response,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
    let mut parts = line.trim_end().split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("/").to_owned();
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_owned(), query.to_owned()),
        None => (target, String::new()),
    };

    let mut headers = HashMap::new();
    loop {
        let mut header_line = String::new();
        if reader.read_line(&mut header_line)? == 0 || header_line == "\r\n" {
            break;
        }
        if let Some((name, value)) = header_line.trim_end().split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }

    let length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    // 0.4.1：分块上传走 base64，2 MB 原块 -> 约 2.7 MB 请求体，旧 4 MB 上限会
    // 把稍大的块静默截断导致文件写花。放宽到 16 MB，超限则明确报错而不是截断。
    const MAX_BODY: usize = 16 * 1024 * 1024;
    if length > MAX_BODY {
        Response::text(
            413,
            "application/json; charset=utf-8",
            "{\"error\":\"请求体超过 16 MB，请调小上传分块后重试\"}",
        )
        .write_to(&mut stream);
        return Ok(());
    }
    let mut body = vec![0u8; length];
    if !body.is_empty() {
        reader.read_exact(&mut body)?;
    }

    let request = Request {
        method,
        path,
        query,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    };
    handler(&request).write_to(&mut stream);
    Ok(())
}

pub fn api_call(
    address: SocketAddr,
    token: &str,
    method: &str,
    path: &str,
    body: Option<&Json>,
    timeout: Duration,
) -> Result<Json, String> {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(3))
        .map_err(|e| format!("连接控制 API 失败: {e}"))?;
    stream.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
    let payload = body.map(Json::to_string_compact).unwrap_or_default();
    let request = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method,
        path,
        address,
        token,
        payload.len(),
        payload
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("写入控制 API 失败: {e}"))?;
    let mut text = String::new();
    stream
        .read_to_string(&mut text)
        .map_err(|e| format!("读取控制 API 失败: {e}"))?;
    let body_start = text
        .find("\r\n\r\n")
        .map(|index| index + 4)
        .ok_or_else(|| "控制 API 返回了不完整的响应".to_owned())?;
    let status_line = text.lines().next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(0);
    let value = crate::json::parse(text[body_start..].trim()).unwrap_or(Json::Null);
    if (200..300).contains(&status) {
        Ok(value)
    } else {
        Err(value
            .get("error")
            .and_then(Json::as_str)
            .unwrap_or(status_line)
            .to_owned())
    }
}
