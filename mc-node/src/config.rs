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
    /// 0.2.6 起可选服务端引擎："horizon"（默认）或 "pumpkin"（回退开关）。
    /// 这是节点级默认值，0.2.8 起实例自带 engine 字段，创建后不再受它影响。
    pub engine: String,
    pub autostart: bool,
    /// 0.2.8：Fabric（Java 版）实例的 -Xmx 上限，单位 MB。
    pub jvm_xmx_mb: u32,
    /// 1.0.1：可选 API Key。空 = 免鉴权（保持旧行为）；非空时 /api/* 必须带密钥。
    pub api_key: String,
}

impl Default for NodeConfig {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0:8081".into(),
            data_dir: "instances".into(),
            server_bin: String::new(),
            engine_bin: String::new(),
            resources_dir: String::new(),
            engine: "horizon".into(),
            autostart: true,
            jvm_xmx_mb: 1536,
            api_key: String::new(),
        }
    }
}

impl NodeConfig {
    /// 是否使用 Horizon 引擎。缺省（旧 node.toml 没写 engine）也走 Horizon。
    pub fn horizon(&self) -> bool {
        !self.engine.eq_ignore_ascii_case("pumpkin")
    }

    /// 0.2.8：Fabric 实例的 -Xmx 上限（MB），默认 1536MB。
    pub fn jvm_xmx_mb(&self) -> u32 {
        self.jvm_xmx_mb.clamp(512, 8192)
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
        if let Some(value) = table.get("engine").and_then(Value::as_str) {
            if !value.trim().is_empty() {
                config.engine = value.trim().to_owned();
            }
        }
        if let Some(value) = table.get("autostart").and_then(Value::as_bool) {
            config.autostart = value;
        }
        if let Some(value) = table.get("jvm_xmx_mb").and_then(Value::as_i64) {
            if value >= 512 {
                config.jvm_xmx_mb = value as u32;
            }
        }
        // 1.0.1：旧 node.toml 没有 api_key，保持免鉴权。
        if let Some(value) = table.get("api_key").and_then(Value::as_str) {
            config.api_key = value.trim().to_owned();
        }
        config
    }

    pub fn to_toml(&self) -> String {
        format!(
            "# MC Node 配置（api_key 为空 = 免鉴权；设置后 /api/* 需带密钥）\n\
             bind = \"{}\"\n\
             data_dir = \"{}\"\n\
             server_bin = \"{}\"\n\
             engine_bin = \"{}\"\n\
             resources_dir = \"{}\"\n\
             engine = \"{}\"\n\
             autostart = {}\n\
             jvm_xmx_mb = {}\n\
             api_key = \"{}\"\n",
            escape(&self.bind),
            escape(&self.data_dir),
            escape(&self.server_bin),
            escape(&self.engine_bin),
            escape(&self.resources_dir),
            escape(&self.engine),
            self.autostart,
            self.jvm_xmx_mb,
            escape(&self.api_key),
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
    /// 0.2.8 起区分引擎：fabric（Java 版）/ horizon（Rust 版）。
    pub engine: String,
    /// 引擎对应的游戏版本：Fabric 取用户所选，Horizon 固定 26.3。
    pub game_version: String,
    /// Fabric Loader 版本，随实例固化下来，重启后不随 meta 最新版漂移。
    pub loader_version: String,
    /// Fabric Installer 版本，同上。
    pub installer_version: String,
    /// 0.2.9 起记录实例使用的 Java 大版本（17/21/25），决定用哪个随包 JRE。
    pub java_version: u32,
    /// 0.5.3：实例存放位置的父目录（空 = 默认 instances 目录）。
    /// 相对路径按节点根解析；绝对路径必须落在允许的存储根内。
    pub storage_dir: String,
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
            "engine" => self.engine.as_str(),
            "game_version" => self.game_version.as_str(),
            "loader_version" => self.loader_version.as_str(),
            "installer_version" => self.installer_version.as_str(),
            "java_version" => self.java_version,
            "storage_dir" => self.storage_dir.as_str(),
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
            // 0.2.7 及更早的 node.json 没有这两个字段，一律按 Rust(Horizon) 26.3 处理。
            engine: value
                .get("engine")
                .and_then(|v| v.as_str())
                .unwrap_or(crate::fabric::HORIZON_ENGINE)
                .to_owned(),
            game_version: value
                .get("game_version")
                .and_then(|v| v.as_str())
                .unwrap_or(crate::fabric::HORIZON_VERSION)
                .to_owned(),
            loader_version: value
                .get("loader_version")
                .and_then(|v| v.as_str())
                .unwrap_or(crate::fabric::DEFAULT_LOADER)
                .to_owned(),
            installer_version: value
                .get("installer_version")
                .and_then(|v| v.as_str())
                .unwrap_or(crate::fabric::DEFAULT_INSTALLER)
                .to_owned(),
            // 0.2.8 及更早的 node.json 没有该字段，读回 0 后按 game_version 推导。
            java_version: number("java_version").unwrap_or(0) as u32,
            // 0.5.3 及更早的 node.json 没有该字段，空串 = 默认 instances 目录。
            storage_dir: value
                .get("storage_dir")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned(),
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
    /// 0.2.8 起引擎可选：fabric / horizon。
    pub engine: String,
    /// Fabric 为用户选定的游戏版本；Horizon 忽略该值，固定 26.3。
    pub game_version: String,
    /// Fabric Loader 版本，空串表示取默认最新稳定版。
    pub loader_version: String,
    /// Fabric Installer 版本，空串表示取默认最新稳定版。
    pub installer_version: String,
    /// 实例使用的 Java 大版本（17/21/25）；0 表示按 game_version 自动推导。
    pub java_version: u32,
    /// 0.5.3：实例存放位置的父目录。空 = 默认（节点根/data_dir）。
    /// 允许相对节点根的子路径（如 `servers`），或应用私有/共享存储内的绝对路径。
    pub storage_dir: String,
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
            engine: crate::fabric::HORIZON_ENGINE.to_owned(),
            game_version: crate::fabric::HORIZON_VERSION.to_owned(),
            loader_version: crate::fabric::DEFAULT_LOADER.to_owned(),
            installer_version: crate::fabric::DEFAULT_INSTALLER.to_owned(),
            java_version: 0,
            storage_dir: String::new(),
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
        if let Some(v) = value.get("engine").and_then(|v| v.as_str()) {
            let trimmed = v.trim();
            if trimmed.eq_ignore_ascii_case(crate::fabric::FABRIC_ENGINE) {
                request.engine = crate::fabric::FABRIC_ENGINE.to_owned();
            } else if trimmed.eq_ignore_ascii_case(crate::fabric::HORIZON_ENGINE) {
                request.engine = crate::fabric::HORIZON_ENGINE.to_owned();
            }
        }
        if let Some(v) = value.get("game_version").and_then(|v| v.as_str()) {
            if !v.trim().is_empty() {
                request.game_version = v.trim().to_owned();
            }
        }
        if let Some(v) = value.get("java_version").and_then(|v| v.as_u64()) {
            request.java_version = v as u32;
        }
        if let Some(v) = value.get("loader_version").and_then(|v| v.as_str()) {
            if !v.trim().is_empty() {
                request.loader_version = v.trim().to_owned();
            }
        }
        if let Some(v) = value.get("installer_version").and_then(|v| v.as_str()) {
            if !v.trim().is_empty() {
                request.installer_version = v.trim().to_owned();
            }
        }
        if let Some(v) = value.get("storage_dir").and_then(|v| v.as_str()) {
            request.storage_dir = v.trim().to_owned();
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
