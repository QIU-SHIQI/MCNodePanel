//! QQ 机器人「面板桥接」：浏览器写命令，App 内的机器人引擎轮询执行并回写状态。
//!
//! 机器人引擎跑在 App 进程里，而面板由本节点 HTTP 服务提供。两边通过节点数据目录下
//! 的两个小 JSON 文件通信，因此局域网 / 公网隧道里的任意浏览器都能直接操作机器人。
//! 命令只允许白名单动作（启动 / 停止 / 保存配置 / 清日志），不允许执行任意代码。

use crate::json::{self, Json};
use crate::config::now_secs;
use std::path::{Path, PathBuf};

fn bridge_dir(root: &Path) -> PathBuf {
    root.join(".qqbot")
}

fn command_path(root: &Path) -> PathBuf {
    bridge_dir(root).join("command.json")
}

fn status_path(root: &Path) -> PathBuf {
    bridge_dir(root).join("status.json")
}

fn read_json(path: &Path) -> Json {
    match std::fs::read_to_string(path) {
        Ok(text) => json::parse(&text).unwrap_or(Json::Null),
        Err(_) => Json::Null,
    }
}

fn write_json(path: &Path, value: &Json) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, value.to_string_compact()).map_err(|e| e.to_string())
}

fn text(json: &Json, key: &str) -> String {
    json.get(key).and_then(Json::as_str).unwrap_or("").to_string()
}

fn number(json: &Json, key: &str) -> u64 {
    json.get(key).and_then(Json::as_f64).unwrap_or(0.0) as u64
}

/// 当前待执行命令。没有命令时 action 为空串。
pub fn get_command(root: &Path) -> Json {
    let value = read_json(&command_path(root));
    if value.get("seq").is_none() {
        crate::json! { "action" => "", "seq" => 0, "payload" => Json::Null }
    } else {
        value
    }
}

/// 浏览器下发命令：递增 seq，避免 App 重复执行同一条。
pub fn set_command(root: &Path, body: &Json) -> Result<Json, String> {
    let action = text(body, "action");
    let allowed = [
        "start", "stop", "save_credentials", "save_llm", "save_config",
        "clear_logs", "query", "test_llm", "bind_create", "bind_cancel", "unlock_bot",
        "save_acl", "add_admin",
    ];
    if !allowed.contains(&action.as_str()) {
        return Err(format!("不支持的操作：{action}"));
    }
    let seq = number(&get_command(root), "seq") + 1;
    let command = crate::json! {
        "action" => action.as_str(),
        "seq" => seq,
        "payload" => body.get("payload").cloned().unwrap_or(Json::Null),
        "ts" => now_secs(),
    };
    write_json(&command_path(root), &command)?;
    Ok(command)
}

/// App 执行完命令后确认；seq 已变说明有新命令，不能清掉新的。
pub fn ack_command(root: &Path, seq: u64) -> Json {
    let current = get_command(root);
    if number(&current, "seq") != seq {
        return crate::json! { "ok" => false };
    }
    let cleared = crate::json! { "action" => "", "seq" => seq, "payload" => Json::Null };
    match write_json(&command_path(root), &cleared) {
        Ok(()) => crate::json! { "ok" => true },
        Err(e) => crate::json! { "ok" => false, "error" => e.as_str() },
    }
}

/// App 回写的机器人运行状态，供面板展示。
pub fn get_status(root: &Path) -> Json {
    let value = read_json(&status_path(root));
    if value.get("state").is_none() {
        crate::json! {
            "state" => "未启动",
            "detail" => "App 内机器人引擎尚未回写状态",
            "received" => 0,
            "replied" => 0,
            "errors" => 0,
            "logs" => Json::Arr(Vec::new()),
            "ts" => 0,
        }
    } else {
        value
    }
}

pub fn set_status(root: &Path, body: &Json) -> Result<Json, String> {
    let mut status = body.clone();
    status.set("ts", Json::Num(now_secs() as f64));
    write_json(&status_path(root), &status)?;
    Ok(status)
}
