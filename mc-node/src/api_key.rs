//! 1.0.1：面板 / 控制 API 的可选 API Key。
//!
//! 设计原则：
//! - 未设置密钥时保持 0.2.2 以来的免鉴权行为，老用户升级后不会被锁在门外。
//! - 一旦设置密钥，所有 /api/* 请求都必须带有效密钥（静态页面与 /health 不受影响）。
//! - 支持三种传递方式，便于浏览器面板、手机 App 与 AI 工具调用：
//!   `Authorization: Bearer <key>`、`X-API-Key: <key>`、`?api_key=<key>`。
//! - 零外部依赖：随机源取系统时间 + 进程内计数 + 栈地址，经 FNV-1a 混合后输出 32 位十六进制。

use crate::http::Request;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn entropy() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stack_marker = 0u8;
    let pointer = &stack_marker as *const u8 as usize as u64;
    let mut hasher = DefaultHasher::new();
    (nanos, counter, pointer, std::process::id() as u64).hash(&mut hasher);
    hasher.finish()
}

/// 生成 `mcn_` + 32 位十六进制的 API Key。
pub fn generate() -> String {
    let mut out = String::from("mcn_");
    for _ in 0..4 {
        let value = entropy();
        out.push_str(&format!("{value:016x}"));
    }
    out.truncate(36);
    out
}

/// 校验用户提供的密钥格式。允许自定义，但至少 12 字符，避免误设空口令。
pub fn valid_format(key: &str) -> bool {
    let key = key.trim();
    key.len() >= 12 && key.len() <= 256 && key.chars().all(|c| !c.is_control())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (left, right) in a.bytes().zip(b.bytes()) {
        diff |= left ^ right;
    }
    diff == 0
}

/// 从请求中取出候选密钥：优先 Authorization Bearer，其次 X-API-Key，最后查询参数。
pub fn supplied(request: &Request) -> Option<&str> {
    if let Some(header) = request.header("authorization") {
        let trimmed = header.trim();
        if let Some(token) = trimmed.strip_prefix("Bearer ") {
            let token = token.trim();
            if !token.is_empty() {
                return Some(token);
            }
        }
        if let Some(token) = trimmed.strip_prefix("bearer ") {
            let token = token.trim();
            if !token.is_empty() {
                return Some(token);
            }
        }
    }
    if let Some(header) = request.header("x-api-key") {
        let header = header.trim();
        if !header.is_empty() {
            return Some(header);
        }
    }
    // 查询参数 api_key 由 matches() 单独处理（param 返回临时 String，无法在这里返回 &str）。
    None
}

/// 校验请求是否携带有效密钥。查询参数单独比较，避免临时 String 的生命周期问题。
pub fn matches(request: &Request, configured: &str) -> bool {
    if configured.is_empty() {
        return true;
    }
    if let Some(value) = supplied(request) {
        if constant_time_eq(value, configured) {
            return true;
        }
    }
    match request.param("api_key") {
        Some(value) => constant_time_eq(&value, configured),
        None => false,
    }
}

/// 给面板展示用的脱敏摘要：保留前 8 位与后 4 位。
pub fn hint(key: &str) -> String {
    if key.len() <= 12 {
        return "****".to_owned();
    }
    let chars: Vec<char> = key.chars().collect();
    let prefix: String = chars.iter().take(8).collect();
    let suffix: String = chars.iter().skip(chars.len() - 4).collect();
    format!("{prefix}…{suffix}")
}
