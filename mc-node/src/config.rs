//! 节点与实例的配置结构。零依赖版本：手写 TOML 读写，避免 cargo 构建脚本。

use crate::toml::{Table, Value};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug)]
pub struct NodeConfig {
    pub bind: String,
    pub data_dir: String,
    pub server_bin: String,
    pub engine_bin: String,
    pub resources_dir: String,
    pub autostart: bool,
}

impl Default for NodeConfig {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0:8081".into(),
            data_dir: "instances".into(),
            server_bin: String::new(),
            engine_bin: String::new(),
            resources_dir: String::new(),
            autostart: true,
        }
    }
}

impl NodeConfig {
    pub fn from_table(table: &Table) -> Self {
        let mut config = Self::default();
        if let Some(value) = table.get("bind").and_then(Value::as_str) {
            config.bind = value.to_owned();
        }
        // 旧版 node.toml 可能残留 token 字段：直接忽略，不读取也不会导致启动失败。
        if let Some(value) = table.get("data_dir").and_then(Value::as_str) {
            config.data_dir = value.to_owned();
        }
        if let Some(value) = table.get("server_bin").and_then(Value::as_str) {
            config.server_bin = value.to_owned();
        }
        if let Some(value) = table.get("engine_bin").and_then(Value::as_str) {
            config.engine_bin = value.to_owned();
        }
        if let Some(value) = table.get("resources_dir").and_then(Value::as_str) {
            config.resources_dir = value.to_owned();
        }
        if let Some(value) = table.get("autostart").and_then(Value::as_bool) {
            config.autostart = value;
        }
        config
    }

    pub fn to_toml(&self) -> String {
        // 0.2.2 起不再写出 token 字段（面板免鉴权）。
        // 如需恢复鉴权，在 NodeConfig 中加回 token 字段并在此写出。
        format!(
            "# MC Node 配置（0.2.2 起面板免令牌）\n\
             bind = \"{}\"\n\
             data_dir = \"{}\"\n\
             server_bin = \"{}\"\n\
             engine_bin = \"{}\"\n\
             resources_dir = \"{}\"\n\
             autostart = {}\n",
            escape(&self.bind),
            escape(&self.data_dir),
            escape(&self.server_bin),
            escape(&self.engine_bin),
            escape(&self.resources_dir),
            self.autostart,
        )
    }
}

#[derive(Clone, Debug)]
pub struct InstanceMeta {
    pub id: String,
    pub name: String,
    pub game_port: u16,
    pub panel_port: u16,
    pub api_port: u16,
    /// 0.2.3 起记录关联端口，保证同一实例的 Java / Query / 管理 / Bedrock 端口互不撞车。
    pub query_port: u16,
    pub management_port: u16,
    pub bedrock_port: u16,
    pub autostart: bool,
    pub created: u64,
}

impl InstanceMeta {
    pub fn to_json(&self) -> crate::json::Json {
        crate::json! {
            "id" => self.id.as_str(),
            "name" => self.name.as_str(),
            "game_port" => self.game_port,
            "panel_port" => self.panel_port,
            "api_port" => self.api_port,
            "query_port" => self.query_port,
            "management_port" => self.management_port,
            "bedrock_port" => self.bedrock_port,
            "autostart" => self.autostart,
            "created" => self.created,
        }
    }

    pub fn from_json(value: &crate::json::Json) -> Result<Self, String> {
        let text = |key: &str| {
            value
                .get(key)
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("node.json 缺少 {key}"))
                .map(str::to_owned)
        };
        let number = |key: &str| {
            value
                .get(key)
                .and_then(|v| v.as_u64())
                .ok_or_else(|| format!("node.json 的 {key} 不是数字"))
        };
        Ok(Self {
            id: text("id")?,
            name: text("name")?,
            game_port: number("game_port")? as u16,
            panel_port: number("panel_port")? as u16,
            api_port: number("api_port")? as u16,
            // 旧版 node.json 没有这三个字段，读回 0 后由 manager 按 game_port 推导补全。
            query_port: number("query_port").unwrap_or(0) as u16,
            management_port: number("management_port").unwrap_or(0) as u16,
            bedrock_port: number("bedrock_port").unwrap_or(0) as u16,
            autostart: value
                .get("autostart")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            created: number("created").unwrap_or(0),
        })
    }
}

#[derive(Clone, Debug)]
pub struct CreateRequest {
    pub name: String,
    pub motd: String,
    pub game_mode: String,
    pub difficulty: String,
    pub max_players: u32,
    pub view_distance: u32,
    pub online_mode: bool,
    pub autostart: bool,
    /// 0.2.3 起可由用户指定；0 表示让节点随机分配一个未占用端口。
    pub game_port: u16,
}

impl Default for CreateRequest {
    fn default() -> Self {
        Self {
            name: String::new(),
            motd: "Rust Minecraft 26.3".into(),
            game_mode: "survival".into(),
            difficulty: "easy".into(),
            max_players: 10,
            view_distance: 6,
            online_mode: false,
            autostart: true,
            game_port: 0,
        }
    }
}

impl CreateRequest {
    pub fn from_json(value: &crate::json::Json) -> Self {
        let mut request = Self::default();
        if let Some(v) = value.get("name").and_then(|v| v.as_str()) {
            request.name = v.to_owned();
        }
        if let Some(v) = value.get("motd").and_then(|v| v.as_str()) {
            request.motd = v.to_owned();
        }
        if let Some(v) = value.get("game_mode").and_then(|v| v.as_str()) {
            request.game_mode = v.to_owned();
        }
        if let Some(v) = value.get("difficulty").and_then(|v| v.as_str()) {
            request.difficulty = v.to_owned();
        }
        if let Some(v) = value.get("max_players").and_then(|v| v.as_u64()) {
            request.max_players = v as u32;
        }
        if let Some(v) = value.get("view_distance").and_then(|v| v.as_u64()) {
            request.view_distance = v as u32;
        }
        if let Some(v) = value.get("online_mode").and_then(|v| v.as_bool()) {
            request.online_mode = v;
        }
        if let Some(v) = value.get("autostart").and_then(|v| v.as_bool()) {
            request.autostart = v;
        }
        if let Some(v) = value.get("game_port").and_then(|v| v.as_u64()) {
            request.game_port = v as u16;
        }
        request
    }
}

pub fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// 把面板下拉里的 survival / creative 之类转成 Pumpkin 认的 Survival / Creative。
pub fn pascal(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
        None => String::new(),
    }
}

pub fn resolve_path(root: &std::path::Path, value: &str) -> PathBuf {
    let path = std::path::PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        root.join(path)
    }
}
