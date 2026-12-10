//! 1.1.7：设备控制「面板桥接」。
//!
//! 浏览器写命令，App 内的 DeviceBridge 轮询执行并回写手机状态。
//! 系统设置属于高权限操作，命令只允许白名单动作，不提供任意代码执行。

use crate::config::now_secs;
use crate::json::{self, Json};
use std::path::{Path, PathBuf};

fn bridge_dir(root: &Path) -> PathBuf {
    root.join(".device")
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
        "set_brightness",
        "brightness_auto",
        "set_volume",
        "open_write_settings",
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

/// App 回写的设备状态，供浏览器面板展示。
pub fn get_status(root: &Path) -> Json {
    let value = read_json(&status_path(root));
    if value.get("brightness").is_none() {
        crate::json! {
            "brightness" => 50,
            "brightnessAuto" => true,
            "writeSettingsGranted" => false,
            "volume" => 50,
            "volumeMax" => 100,
            "online" => false,
            "wifiConnected" => false,
            "ssid" => "",
            "ip" => "",
            "battery" => 0,
            "charging" => false,
            "message" => "App 内设备桥接尚未回写状态",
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
