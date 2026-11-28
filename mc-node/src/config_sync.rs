//! 0.5.1：面板数据 ↔ 实例配置文件「绑定同步」。
//!
//! 设计原则：**磁盘配置文件是唯一事实来源**，面板不再另存一份会漂移的数据。
//!
//! 绑定关系：
//!   node.json#game_port  <->  server.properties#server-port
//!                            （Pumpkin 回退引擎则是 pumpkin.toml#networking.java.address）
//!   node.json#name / engine / *_version  <->  面板实例卡片（只读镜像）
//!   mcnode.conf          <->  面板「启动文件」页
//!   eula.txt             <->  面板启动校验
//!   server.properties 其余键  <->  面板「实例设置」页（每次实时读磁盘）
//!
//! 双向：面板保存写回磁盘并同步交叉字段；外部（文件管理上传 / 手动编辑）改了
//! 配置文件后，watchdog 通过 fingerprint 感知并自动把磁盘值回灌 node.json。
//!
//! 关键约束：upsert 只替换目标键的值行，保留注释、键顺序、未知键与玩家自定义值；
//! 启动/创建时只补缺失键，绝不整文件覆盖玩家上传的 server.properties。

use crate::config::InstanceMeta;
use crate::json::Json;
use crate::{fabric, pumpkin};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

pub const PROPERTIES: &str = "server.properties";
pub const PUMPKIN_TOML: &str = "pumpkin.toml";
pub const LAUNCH_CONF: &str = "mcnode.conf";
pub const META_JSON: &str = "node.json";
pub const EULA: &str = "eula.txt";
pub const BACKUP_SUFFIX: &str = ".bak";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Bool,
    Int,
    Enum(&'static [&'static str]),
    Text,
}

struct Field {
    key: &'static str,
    label: &'static str,
    help: &'static str,
    kind: Kind,
    default: &'static str,
    min: f64,
    max: f64,
    /// 关联的面板字段（node.json 里的键），None 表示只存在于配置文件中。
    meta_key: Option<&'static str>,
}

struct Section {
    path: &'static str,
    label: &'static str,
    help: &'static str,
    fields: &'static [Field],
}

const fn field(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    kind: Kind,
    default: &'static str,
    min: f64,
    max: f64,
    meta_key: Option<&'static str>,
) -> Field {
    Field {
        key,
        label,
        help,
        kind,
        default,
        min,
        max,
        meta_key,
    }
}

const GAMEMODES: &[&str] = &["survival", "creative", "adventure", "spectator"];
const DIFFICULTIES: &[&str] = &["peaceful", "easy", "normal", "hard"];

static SECTIONS: &[Section] = &[
    Section {
        path: "network",
        label: "网络与访问",
        help: "server-port 与面板「游戏端口」双向绑定；改任一侧都会同步另一侧。",
        fields: &[
            field(
                "server-port",
                "游戏端口",
                "绑定到面板实例卡片的端口。1-65535，修改后重启实例生效。",
                Kind::Int,
                "25565",
                1.0,
                65535.0,
                Some("game_port"),
            ),
            field(
                "motd",
                "服务器描述",
                "多人游戏列表里显示的文字。",
                Kind::Text,
                "A MC Node Server",
                0.0,
                0.0,
                None,
            ),
            field(
                "online-mode",
                "正版验证",
                "开启后需要 Mojang 账号；离线局域网环境建议关闭。",
                Kind::Bool,
                "false",
                0.0,
                0.0,
                None,
            ),
            field(
                "max-players",
                "最大玩家数",
                "同时在线人数上限。",
                Kind::Int,
                "20",
                1.0,
                1000.0,
                None,
            ),
            field(
                "view-distance",
                "视距",
                "区块加载半径，手机端建议不超过 10。",
                Kind::Int,
                "10",
                2.0,
                32.0,
                None,
            ),
            field(
                "simulation-distance",
                "模拟距离",
                "实体/红石生效半径。",
                Kind::Int,
                "10",
                2.0,
                32.0,
                None,
            ),
        ],
    },
    Section {
        path: "gameplay",
        label: "世界与玩法",
        help: "这些键直接对应官方 server.properties，面板实时读取磁盘值。",
        fields: &[
            field(
                "level-name",
                "世界名称",
                "存档目录名。Horizon 专用服固定使用预置世界「新的世界」，请勿修改。",
                Kind::Text,
                "world",
                0.0,
                0.0,
                None,
            ),
            field(
                "gamemode",
                "默认游戏模式",
                "新玩家进入时的模式。",
                Kind::Enum(GAMEMODES),
                "survival",
                0.0,
                0.0,
                None,
            ),
            field(
                "difficulty",
                "难度",
                "世界难度。",
                Kind::Enum(DIFFICULTIES),
                "easy",
                0.0,
                0.0,
                None,
            ),
            field(
                "pvp",
                "玩家对战",
                "是否允许玩家互相攻击。",
                Kind::Bool,
                "true",
                0.0,
                0.0,
                None,
            ),
            field(
                "hardcore",
                "极限模式",
                "死亡后无法复活。",
                Kind::Bool,
                "false",
                0.0,
                0.0,
                None,
            ),
            field(
                "allow-nether",
                "允许下界",
                "关闭后下界传送门不可用。",
                Kind::Bool,
                "true",
                0.0,
                0.0,
                None,
            ),
            field(
                "allow-flight",
                "允许飞行",
                "允许安装飞行 Mod 的玩家飞行。",
                Kind::Bool,
                "false",
                0.0,
                0.0,
                None,
            ),
            field(
                "generate-structures",
                "生成结构",
                "是否生成村庄、要塞等结构。",
                Kind::Bool,
                "true",
                0.0,
                0.0,
                None,
            ),
            field(
                "spawn-protection",
                "出生点保护",
                "出生点方圆多少格内非 OP 无法破坏。",
                Kind::Int,
                "0",
                0.0,
                64.0,
                None,
            ),
        ],
    },
    Section {
        path: "security",
        label: "白名单与安全",
        help: "白名单开关与面板「白名单」页共用同一份 server.properties。",
        fields: &[
            field(
                "white-list",
                "启用白名单",
                "与面板白名单页联动；文件里不存在时按 false 处理。",
                Kind::Bool,
                "false",
                0.0,
                0.0,
                None,
            ),
            field(
                "enforce-whitelist",
                "强制白名单",
                "开启后踢出不在名单里的在线玩家。",
                Kind::Bool,
                "false",
                0.0,
                0.0,
                None,
            ),
            field(
                "sync-chunk-writes",
                "同步区块写入",
                "Android 上建议关闭以提升 IO 表现。",
                Kind::Bool,
                "false",
                0.0,
                0.0,
                None,
            ),
        ],
    },
];

fn all_fields() -> Vec<&'static Field> {
    SECTIONS.iter().flat_map(|section| section.fields.iter()).collect()
}

fn find_field(key: &str) -> Option<&'static Field> {
    all_fields().into_iter().find(|field| field.key == key)
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Bool => "bool",
        Kind::Int => "int",
        Kind::Enum(_) => "enum",
        Kind::Text => "text",
    }
}

/* ---------------- properties 文件读写（保留注释 / 顺序 / 未知键） ---------------- */

fn parse_line(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
        return None;
    }
    // Java properties 允许 '=' 或 ':' 作为分隔符，取最先出现的那个。
    let eq = trimmed.find('=');
    let colon = trimmed.find(':');
    let split = match (eq, colon) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }?;
    let key = trimmed[..split].trim().to_owned();
    if key.is_empty() {
        return None;
    }
    let value = trimmed[split + 1..].trim().to_owned();
    Some((key, value))
}

pub fn parse_props(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        if let Some((key, value)) = parse_line(line) {
            map.insert(key, value);
        }
    }
    map
}

pub fn read_props(dir: &Path) -> BTreeMap<String, String> {
    let text = fs::read_to_string(dir.join(PROPERTIES)).unwrap_or_default();
    parse_props(&text)
}

/// 原地替换目标键；已存在的键只改值、保留行位置与前缀空白；缺失键追加到末尾。
/// 注释行、空行、未知键一律原样保留。
pub fn upsert(text: &str, updates: &BTreeMap<String, String>) -> String {
    let mut remaining: BTreeMap<String, String> = updates.clone();
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let parsed = parse_line(line);
        if let Some((key, _)) = &parsed {
            if let Some(value) = remaining.remove(key.as_str()) {
                let indent_len = line.len() - line.trim_start().len();
                let indent = &line[..indent_len];
                out.push(format!("{indent}{key}={value}"));
                continue;
            }
        }
        out.push(line.to_owned());
    }
    if !remaining.is_empty() {
        if !out.is_empty() && !out.last().map(|s| s.trim().is_empty()).unwrap_or(true) {
            out.push(String::new());
        }
        out.push("# MC Node 自动补齐（面板与配置文件绑定同步）".to_owned());
        for (key, value) in &remaining {
            out.push(format!("{key}={value}"));
        }
    }
    let mut result = out.join("\n");
    result.push('\n');
    result
}

fn to_json(field: &Field, raw: &str) -> Json {
    match field.kind {
        Kind::Bool => Json::Bool(raw.eq_ignore_ascii_case("true") || raw == "1"),
        Kind::Int => Json::Num(raw.parse::<f64>().unwrap_or_else(|_| {
            field.default.parse::<f64>().unwrap_or(0.0)
        })),
        Kind::Enum(_) | Kind::Text => Json::Str(raw.to_owned()),
    }
}

fn literal(field: &Field, value: &Json) -> Result<String, String> {
    match field.kind {
        Kind::Bool => value
            .as_bool()
            .map(|flag| if flag { "true" } else { "false" }.to_owned())
            .ok_or_else(|| "需要布尔值".to_owned()),
        Kind::Int => {
            let number = value.as_f64().ok_or_else(|| "需要整数".to_owned())?;
            if number.fract() != 0.0 {
                return Err("需要整数".to_owned());
            }
            if field.max > field.min && (number < field.min || number > field.max) {
                return Err(format!("必须在 {}-{} 之间", field.min, field.max));
            }
            Ok(format!("{}", number as i64))
        }
        Kind::Enum(items) => {
            let text = value.as_str().ok_or_else(|| "需要字符串".to_owned())?;
            if !items.contains(&text) {
                return Err(format!("只能是 {} 之一", items.join(" / ")));
            }
            Ok(text.to_owned())
        }
        Kind::Text => {
            let text = value.as_str().ok_or_else(|| "需要字符串".to_owned())?;
            // properties 是行式格式，裸换行会写成新键，统一转义成 \n。
            Ok(text.replace('\r', "\\r").replace('\n', "\\n"))
        }
    }
}

/* ---------------- 引擎判定 ---------------- */

/// 只有「存在 pumpkin.toml 且没有 server.properties」时才认为是 Pumpkin 回退引擎。
/// Fabric / Horizon 都以 server.properties 为准。
pub fn use_pumpkin(dir: &Path) -> bool {
    dir.join(PUMPKIN_TOML).is_file() && !dir.join(PROPERTIES).is_file()
}

pub fn config_file(dir: &Path) -> &'static str {
    if use_pumpkin(dir) {
        PUMPKIN_TOML
    } else {
        PROPERTIES
    }
}

pub fn port_key(dir: &Path) -> &'static str {
    if use_pumpkin(dir) {
        "networking.java.address"
    } else {
        "server-port"
    }
}

fn read_text(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap_or_default()
}

pub fn write_meta(dir: &Path, meta: &InstanceMeta) -> Result<(), String> {
    fs::write(dir.join(META_JSON), meta.to_json().to_string_compact())
        .map_err(|error| format!("写入 {META_JSON} 失败: {error}"))
}

pub fn read_meta(dir: &Path) -> Result<InstanceMeta, String> {
    let text = fs::read_to_string(dir.join(META_JSON)).map_err(|e| e.to_string())?;
    let value = crate::json::parse(&text)?;
    InstanceMeta::from_json(&value)
}

/* ---------------- 读取磁盘值 ---------------- */

pub fn disk_game_port(dir: &Path) -> Option<u16> {
    if use_pumpkin(dir) {
        let text = read_text(dir, PUMPKIN_TOML);
        let address = pumpkin::current_value(&text, "networking.java.address")?
            .as_str()?
            .to_owned();
        return address
            .rsplit(':')
            .next()
            .and_then(|part| part.trim().parse::<u16>().ok());
    }
    read_props(dir)
        .get("server-port")
        .and_then(|value| value.trim().parse::<u16>().ok())
}

/* ---------------- 面板下拉/设置用的 schema ---------------- */

/// 结构与 pumpkin::describe 完全一致，前端 renderSections / renderField 可直接复用。
pub fn describe(dir: &Path) -> Json {
    if use_pumpkin(dir) {
        let text = read_text(dir, PUMPKIN_TOML);
        let template = pumpkin::default_template("Pumpkin 26.3 默认配置");
        return pumpkin::describe(if text.trim().is_empty() { &template } else { &text });
    }
    let props = read_props(dir);
    let mut known: BTreeSet<&'static str> = BTreeSet::new();
    let mut sections_json: Vec<Json> = Vec::new();
    let mut total = 0usize;
    for section in SECTIONS {
        let mut fields_json: Vec<Json> = Vec::new();
        for field in section.fields {
            known.insert(field.key);
            let present = props.contains_key(field.key);
            let raw = props
                .get(field.key)
                .map(String::as_str)
                .unwrap_or(field.default);
            let options: Vec<Json> = match field.kind {
                Kind::Enum(items) => items
                    .iter()
                    .map(|item| Json::Str((*item).to_owned()))
                    .collect(),
                _ => Vec::new(),
            };
            fields_json.push(crate::json! {
                "key" => field.key,
                "label" => field.label,
                "help" => field.help,
                "type" => kind_name(field.kind),
                "present" => present,
                "value" => to_json(field, raw),
                "default" => to_json(field, field.default),
                "options" => Json::Arr(options),
                "min" => Json::Num(field.min),
                "max" => Json::Num(field.max),
                "step" => Json::Num(1.0),
                "meta_key" => field.meta_key.unwrap_or(""),
            });
            total += 1;
        }
        sections_json.push(crate::json! {
            "path" => section.path,
            "label" => section.label,
            "help" => section.help,
            "fields" => Json::Arr(fields_json),
        });
    }
    let mut unknown: Vec<Json> = Vec::new();
    for (key, value) in &props {
        if known.contains(key.as_str()) {
            continue;
        }
        unknown.push(crate::json! {
            "section" => "",
            "key" => key.as_str(),
            "text" => value.as_str(),
        });
    }
    crate::json! {
        "sections" => Json::Arr(sections_json),
        "unknown" => Json::Arr(unknown),
        "total" => total,
        "file_keys" => props.len(),
        "file" => PROPERTIES,
        "port_key" => "server-port",
    }
}

/* ---------------- 写回磁盘 + 同步面板 meta ---------------- */

fn backup_and_write(path: &Path, content: &str) -> Result<bool, String> {
    let had = path.exists();
    if had {
        let backup = path.with_extension(format!(
            "{}{}",
            path.extension().and_then(|s| s.to_str()).unwrap_or(""),
            BACKUP_SUFFIX
        ));
        let _ = fs::copy(path, &backup);
    }
    fs::write(path, content).map_err(|error| format!("写入 {} 失败: {error}", path.display()))?;
    Ok(had)
}

/// 面板「保存」：写配置文件，并把交叉字段（server-port）回灌 node.json。
pub fn apply_updates(
    dir: &Path,
    meta: &mut InstanceMeta,
    updates: &BTreeMap<String, Json>,
) -> Result<Json, String> {
    if updates.is_empty() {
        return Ok(crate::json! {
            "ok" => true, "changed" => false, "count" => 0usize,
            "file" => config_file(dir), "synced" => Json::Arr(vec![]),
        });
    }
    if use_pumpkin(dir) {
        return apply_pumpkin(dir, meta, updates);
    }
    let mut literals: BTreeMap<String, String> = BTreeMap::new();
    for (key, value) in updates {
        let field = find_field(key).ok_or_else(|| format!("未知配置项 {key}"))?;
        literals.insert(
            key.clone(),
            literal(field, value).map_err(|reason| format!("{key}: {reason}"))?,
        );
    }
    let path = dir.join(PROPERTIES);
    let original = read_text(dir, PROPERTIES);
    let updated = upsert(&original, &literals);
    if updated == original {
        return Ok(crate::json! {
            "ok" => true, "changed" => false, "count" => literals.len(),
            "file" => PROPERTIES, "synced" => Json::Arr(vec![]),
        });
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let had = backup_and_write(&path, &updated)?;
    let mut synced: Vec<Json> = Vec::new();
    if let Some(value) = literals.get("server-port") {
        if let Ok(port) = value.parse::<u16>() {
            if meta.game_port != port {
                meta.game_port = port;
                write_meta(dir, meta)?;
                synced.push(Json::Str("node.json#game_port".to_owned()));
            }
        }
    }
    Ok(crate::json! {
        "ok" => true,
        "changed" => true,
        "count" => literals.len(),
        "file" => PROPERTIES,
        "backup" => if had { format!("{PROPERTIES}{BACKUP_SUFFIX}") } else { String::new() },
        "synced" => Json::Arr(synced),
    })
}

fn apply_pumpkin(
    dir: &Path,
    meta: &mut InstanceMeta,
    updates: &BTreeMap<String, Json>,
) -> Result<Json, String> {
    let mut literals: Vec<(String, String)> = Vec::new();
    for (full, value) in updates {
        let target = pumpkin::find_field(full)
            .map(|(_, field)| field)
            .ok_or_else(|| format!("未知配置项 {full}"))?;
        let text = pumpkin::literal(target.kind, value)
            .map_err(|reason| format!("{full}: {reason}"))?;
        pumpkin::check_range(target, value).map_err(|reason| format!("{full}: {reason}"))?;
        literals.push((full.clone(), text));
    }
    let path = dir.join(PUMPKIN_TOML);
    let original = read_text(dir, PUMPKIN_TOML);
    let updated = pumpkin::apply(&original, &literals)?;
    pumpkin::validate(&updated)?;
    if updated == original {
        return Ok(crate::json! {
            "ok" => true, "changed" => false, "count" => literals.len(),
            "file" => PUMPKIN_TOML, "synced" => Json::Arr(vec![]),
        });
    }
    let had = backup_and_write(&path, &updated)?;
    let mut synced: Vec<Json> = Vec::new();
    if let Some(port) = disk_game_port(dir) {
        if meta.game_port != port {
            meta.game_port = port;
            write_meta(dir, meta)?;
            synced.push(Json::Str("node.json#game_port".to_owned()));
        }
    }
    Ok(crate::json! {
        "ok" => true,
        "changed" => true,
        "count" => literals.len(),
        "file" => PUMPKIN_TOML,
        "backup" => if had { format!("{PUMPKIN_TOML}{BACKUP_SUFFIX}") } else { String::new() },
        "synced" => Json::Arr(synced),
    })
}

/// 面板改端口：一次写齐「配置文件 + node.json」，不再只改其中一边。
pub fn write_game_port(dir: &Path, meta: &mut InstanceMeta, port: u16) -> Result<Json, String> {
    let file = config_file(dir);
    let changed = if use_pumpkin(dir) {
        let path = dir.join(PUMPKIN_TOML);
        let original = read_text(dir, PUMPKIN_TOML);
        let address = pumpkin::current_value(&original, "networking.java.address")
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| "0.0.0.0:25565".to_owned());
        let host = address.rsplit_once(':').map(|(h, _)| h).unwrap_or("0.0.0.0");
        let next = pumpkin::quote(&format!("{host}:{port}"));
        let updated = pumpkin::apply(
            &original,
            &[("networking.java.address".to_owned(), next.clone())],
        )?;
        pumpkin::validate(&updated)?;
        if updated != original {
            backup_and_write(&path, &updated)?;
        }
        updated != original
    } else {
        let path = dir.join(PROPERTIES);
        let original = read_text(dir, PROPERTIES);
        let mut literals = BTreeMap::new();
        literals.insert("server-port".to_owned(), port.to_string());
        let updated = upsert(&original, &literals);
        if updated != original {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            backup_and_write(&path, &updated)?;
        }
        updated != original
    };
    let meta_changed = meta.game_port != port;
    meta.game_port = port;
    write_meta(dir, meta)?;
    Ok(crate::json! {
        "game_port" => port,
        "file" => file,
        "port_key" => port_key(dir),
        "changed" => changed || meta_changed,
        "synced" => true,
        "disk_port" => disk_game_port(dir).unwrap_or(port),
    })
}

/* ---------------- 双向同步 ---------------- */

/// 磁盘 → 面板：node.json 是面板数据的持久化形态，外部编辑 / 在线搭建写回后
/// 内存 meta 以文件为准；服务端配置里的端口优先级最高（那是真正监听的值）。
/// 返回变更说明列表，空表示已经一致。
pub fn sync_from_disk(dir: &Path, meta: &mut InstanceMeta) -> Vec<String> {
    let mut changes = Vec::new();
    if let Ok(fresh) = read_meta(dir) {
        if fresh.name != meta.name {
            changes.push(format!("实例名称：{} → {}", meta.name, fresh.name));
        }
        if fresh.game_version != meta.game_version {
            changes.push(format!(
                "游戏版本：{} → {}",
                meta.game_version, fresh.game_version
            ));
        }
        if fresh.java_version != meta.java_version {
            changes.push(format!(
                "Java 版本：{} → {}",
                meta.java_version, fresh.java_version
            ));
        }
        *meta = fresh;
    }
    let Some(port) = disk_game_port(dir) else {
        return changes;
    };
    if port == 0 {
        return changes;
    }
    if meta.game_port != port {
        changes.push(format!(
            "游戏端口：面板 {} → 磁盘 {}（{}#{}）",
            meta.game_port,
            port,
            config_file(dir),
            port_key(dir)
        ));
        meta.game_port = port;
        let _ = write_meta(dir, meta);
    }
    changes
}

/// 面板 → 磁盘：把内存 meta 完整写回 node.json，并把游戏端口写进服务端配置。
pub fn sync_to_disk(dir: &Path, meta: &InstanceMeta) -> Result<Vec<String>, String> {
    let mut changes = Vec::new();
    let before = read_text(dir, META_JSON);
    let after = meta.to_json().to_string_compact();
    if before.trim() != after.trim() {
        fs::write(dir.join(META_JSON), &after)
            .map_err(|error| format!("写入 {META_JSON} 失败: {error}"))?;
        changes.push(format!("{META_JSON} 已按面板数据写回"));
    }
    let disk = disk_game_port(dir);
    if disk != Some(meta.game_port) {
        let mut copy = meta.clone();
        write_game_port(dir, &mut copy, meta.game_port)?;
        changes.push(format!(
            "{}#{} → {}",
            config_file(dir),
            port_key(dir),
            meta.game_port
        ));
    }
    Ok(changes)
}

/// 在线搭建完成后调用：把实际下载的版本写回 node.json，面板卡片随即同步。
pub fn write_setup_result(
    dir: &Path,
    game: &str,
    loader: &str,
    installer: &str,
    java_version: u32,
) -> Result<Vec<String>, String> {
    let mut meta = read_meta(dir)?;
    let mut changes = Vec::new();
    if meta.game_version != game {
        changes.push(format!("game_version：{} → {game}", meta.game_version));
        meta.game_version = game.to_owned();
    }
    if meta.loader_version != loader {
        changes.push(format!("loader_version：{} → {loader}", meta.loader_version));
        meta.loader_version = loader.to_owned();
    }
    if meta.installer_version != installer {
        changes.push(format!(
            "installer_version：{} → {installer}",
            meta.installer_version
        ));
        meta.installer_version = installer.to_owned();
    }
    if meta.java_version != java_version {
        changes.push(format!("java_version：{} → {java_version}", meta.java_version));
        meta.java_version = java_version;
    }
    if !changes.is_empty() {
        write_meta(dir, &meta)?;
    }
    Ok(changes)
}

/// 面板「配置同步」抽屉的数据源：所有绑定文件状态 + 关键字段的面板/磁盘对照。
pub fn sync_status(dir: &Path, meta: &InstanceMeta) -> Json {
    let props = read_props(dir);
    let disk_port = disk_game_port(dir);
    let port_synced = disk_port == Some(meta.game_port) || disk_port.is_none();
    let mut files: Vec<Json> = Vec::new();
    for (name, role) in [
        (META_JSON, "面板实例数据（id / 名称 / 端口 / 版本）"),
        (config_file(dir), "服务端主配置（面板「实例设置」直接编辑）"),
        (LAUNCH_CONF, "启动文件（面板「启动文件」直接编辑）"),
        (EULA, "EULA 同意状态"),
        (PUMPKIN_TOML, "Pumpkin 回退引擎配置（仅旧实例）"),
    ] {
        let path = dir.join(name);
        let metadata = fs::metadata(&path).ok();
        let mtime = metadata
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        files.push(crate::json! {
            "name" => name,
            "role" => role,
            "exists" => path.is_file(),
            "size" => Json::Num(metadata.map(|m| m.len() as f64).unwrap_or(0.0)),
            "mtime" => Json::Num(mtime as f64),
        });
    }
    let mut bindings: Vec<Json> = Vec::new();
    bindings.push(crate::json! {
        "key" => port_key(dir),
        "label" => "游戏端口",
        "panel" => Json::Num(meta.game_port as f64),
        "disk" => match disk_port {
            Some(port) => Json::Num(port as f64),
            None => Json::Str("（文件中缺省）".to_owned()),
        },
        "synced" => port_synced,
        "note" => "node.json ↔ 配置文件，双向绑定",
    });
    bindings.push(crate::json! {
        "key" => "name",
        "label" => "实例名称",
        "panel" => meta.name.as_str(),
        "disk" => meta.name.as_str(),
        "synced" => true,
        "note" => "node.json（面板唯一来源）",
    });
    for (key, label) in [
        ("motd", "服务器描述"),
        ("gamemode", "游戏模式"),
        ("difficulty", "难度"),
        ("max-players", "最大玩家数"),
        ("view-distance", "视距"),
        ("online-mode", "正版验证"),
        ("white-list", "白名单"),
    ] {
        let value = props.get(key).cloned().unwrap_or_else(|| "（文件中缺省）".to_owned());
        bindings.push(crate::json! {
            "key" => key,
            "label" => label,
            "panel" => value.as_str(),
            "disk" => value.as_str(),
            "synced" => true,
            "note" => "面板每次实时读取磁盘，不缓存",
        });
    }
    let eula = read_text(dir, EULA);
    bindings.push(crate::json! {
        "key" => "eula",
        "label" => "EULA 同意",
        "panel" => if eula.contains("eula=true") { "true" } else { "false" },
        "disk" => if eula.contains("eula=true") { "true" } else { "false" },
        "synced" => eula.contains("eula=true"),
        "note" => "eula.txt（启动前自动补齐）",
    });
    let all_synced = bindings
        .iter()
        .all(|item| item.get("synced").and_then(Json::as_bool).unwrap_or(true));
    crate::json! {
        "id" => meta.id.as_str(),
        "engine" => meta.engine.as_str(),
        "file" => config_file(dir),
        "port_key" => port_key(dir),
        "synced" => all_synced,
        "fingerprint" => Json::Num(fingerprint(dir) as f64),
        "files" => Json::Arr(files),
        "bindings" => Json::Arr(bindings),
    }
}

/// 所有绑定文件的合并指纹：watchdog 据此感知外部编辑。
pub fn fingerprint(dir: &Path) -> u64 {
    let mut value: u64 = 0xcbf29ce484222325;
    for name in [META_JSON, PROPERTIES, PUMPKIN_TOML, LAUNCH_CONF, EULA] {
        let path = dir.join(name);
        let stamp = match fs::metadata(&path) {
            Ok(meta) => {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                meta.len().wrapping_add(mtime)
            }
            Err(_) => 0x9e3779b9,
        };
        value = (value ^ stamp).wrapping_mul(0x100000001b3);
    }
    value
}

/* ---------------- 创建 / 启动时的自愈（只补缺失，绝不覆盖） ---------------- */

/// 创建 Fabric 实例时的配置初始化：
/// - 玩家已上传完整服务端（server.properties 已存在）→ 保持原文件，把其中端口回灌面板；
/// - 否则按创建表单生成；
/// - eula.txt 只在缺失或未同意时补齐。
pub fn prepare_created(
    dir: &Path,
    meta: &mut InstanceMeta,
    motd: &str,
    game_mode: &str,
    difficulty: &str,
    max_players: u32,
    view_distance: u32,
    online_mode: bool,
) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    let props_path = dir.join(PROPERTIES);
    if !props_path.is_file() {
        fabric::write_server_properties(
            dir,
            motd,
            meta.game_port,
            game_mode,
            difficulty,
            max_players,
            view_distance,
            online_mode,
        )
        .map_err(|e| e.to_string())?;
        notes.push(format!("生成 {PROPERTIES}（按创建表单）"));
    } else {
        let changes = sync_from_disk(dir, meta);
        if !changes.is_empty() {
            notes.push(format!("沿用已上传的 {PROPERTIES}，面板端口已对齐"));
        } else {
            notes.push(format!("沿用已上传的 {PROPERTIES}，未覆盖玩家配置"));
        }
    }
    ensure_eula(dir, &mut notes)?;
    Ok(notes)
}

/// 在线搭建结束时使用：只在 server.properties 缺失时生成，端口沿用面板
/// 已绑定的 node.json#game_port；文件已存在则只补缺失键，绝不覆盖玩家上传值。
pub fn prepare_setup(dir: &Path) -> Result<Vec<String>, String> {
    let meta = read_meta(dir)?;
    let mut notes = Vec::new();
    if !dir.join(PROPERTIES).is_file() {
        fabric::write_server_properties(
            dir,
            "A MC Node Server",
            meta.game_port,
            "survival",
            "easy",
            20,
            10,
            false,
        )
        .map_err(|e| e.to_string())?;
        notes.push(format!(
            "生成 {PROPERTIES}（server-port 沿用面板 {}）",
            meta.game_port
        ));
    } else {
        notes.push(format!("沿用已有 {PROPERTIES}，未覆盖玩家配置"));
    }
    notes.extend(ensure_defaults(dir, &meta)?);
    Ok(notes)
}

/// 启动前补齐缺失的标准键；已存在的键一律不动，避免覆盖玩家手改的值。
pub fn ensure_defaults(dir: &Path, meta: &InstanceMeta) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    if use_pumpkin(dir) {
        return Ok(notes);
    }
    let path = dir.join(PROPERTIES);
    let original = read_text(dir, PROPERTIES);
    let props = parse_props(&original);
    let mut missing: BTreeMap<String, String> = BTreeMap::new();
    if !props.contains_key("server-port") {
        missing.insert("server-port".to_owned(), meta.game_port.to_string());
    }
    for field in all_fields() {
        if field.key == "server-port" || props.contains_key(field.key) {
            continue;
        }
        missing.insert(field.key.to_owned(), field.default.to_owned());
    }
    if !missing.is_empty() {
        let updated = upsert(&original, &missing);
        if updated != original {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            fs::write(&path, &updated).map_err(|e| e.to_string())?;
            notes.push(format!("{PROPERTIES} 补齐 {} 个缺失键", missing.len()));
        }
    }
    ensure_eula(dir, &mut notes)?;
    Ok(notes)
}

fn ensure_eula(dir: &Path, notes: &mut Vec<String>) -> Result<(), String> {
    let path = dir.join(EULA);
    let text = read_text(dir, EULA);
    if !path.is_file() || !text.contains("eula=true") {
        fabric::write_eula(dir).map_err(|e| e.to_string())?;
        notes.push(format!("补齐 {EULA}"));
    }
    Ok(())
}
