//! 0.3.0：白名单管理（Horizon / Fabric 通用）。
//!
//! 根因说明：旧版面板把「白名单」开关写进 pumpkin.toml，而 Horizon 引擎只读
//! 实例目录下的 server.properties（white-list / enforce-whitelist）与 whitelist.json，
//! 且 Horizon 的属性默认值 white-list=true、名单为空时一律拒绝登录，
//! 于是出现「面板里开了白名单、进服仍提示 You are not white-listed」。
//!
//! 本模块统一按原版规则读写这两处文件，因此对 Horizon 与 Fabric 同时生效：
//! - server.properties：white-list / enforce-whitelist
//! - whitelist.json：[{"uuid":"...","name":"..."}]
//! 修改后需重启实例才生效（原版服务端只在启动时加载）。

use crate::json::Json;
use std::fs;
use std::path::{Path, PathBuf};

const PROPERTIES: &str = "server.properties";
const WHITELIST: &str = "whitelist.json";

/// 白名单条目。
#[derive(Clone, Debug)]
pub struct Entry {
    pub uuid: String,
    pub name: String,
}

pub fn properties_path(dir: &Path) -> PathBuf {
    dir.join(PROPERTIES)
}

pub fn whitelist_path(dir: &Path) -> PathBuf {
    dir.join(WHITELIST)
}

/// 读 server.properties 里的单个键（取最后一次出现，兼容注释与空格）。
pub fn read_property(dir: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(properties_path(dir)).ok()?;
    let mut found = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() == key {
            found = Some(value.trim().to_owned());
        }
    }
    found
}

/// 写 server.properties：存在则原地替换，不存在则追加。
/// 返回 true 表示文件已改动。找不到该文件时按空模板新建（避免误建其它实例文件）。
pub fn set_property(dir: &Path, key: &str, value: &str) -> Result<bool, String> {
    let path = properties_path(dir);
    let original = fs::read_to_string(&path).unwrap_or_else(|_| {
        "# 由 MC Node 生成\nmotd=MC Node · Horizon 26.3\nonline-mode=false\nlevel-name=world\n"
            .to_owned()
    });
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in original.lines() {
        let trimmed = line.trim();
        let is_target = !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && !trimmed.starts_with('!')
            && trimmed
                .split_once('=')
                .map(|(name, _)| name.trim() == key)
                .unwrap_or(false);
        if is_target {
            if !replaced {
                lines.push(format!("{key}={value}"));
                replaced = true;
            }
            // 重复键只保留第一处，其余丢弃（原版按最后一条生效，这里主动收敛）
            continue;
        }
        lines.push(line.to_owned());
    }
    if !replaced {
        lines.push(format!("{key}={value}"));
    }
    let mut content = lines.join("\n");
    content.push('\n');
    if content == original {
        return Ok(false);
    }
    fs::write(&path, content).map_err(|error| format!("写入 server.properties 失败: {error}"))?;
    Ok(true)
}

/// white-list 开关；文件缺失时按 false 处理（MC Node 生成时即写 false）。
pub fn enabled(dir: &Path) -> bool {
    read_property(dir, "white-list")
        .map(|value| value.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

pub fn enforce(dir: &Path) -> bool {
    read_property(dir, "enforce-whitelist")
        .map(|value| value.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// 读取 whitelist.json；文件不存在或损坏时返回空名单（不报错，面板照常可用）。
pub fn load(dir: &Path) -> Vec<Entry> {
    let Ok(text) = fs::read_to_string(whitelist_path(dir)) else {
        return Vec::new();
    };
    let Ok(value) = crate::json::parse(&text) else {
        return Vec::new();
    };
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for item in items {
        let uuid = item
            .get("uuid")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        let name = item
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        if uuid.is_empty() && name.is_empty() {
            continue;
        }
        entries.push(Entry {
            uuid: uuid.clone(),
            name: if name.is_empty() {
                uuid.clone()
            } else {
                name
            },
        });
    }
    entries.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
    entries
}

fn save(dir: &Path, entries: &[Entry]) -> Result<(), String> {
    let mut array: Vec<Json> = Vec::new();
    for entry in entries {
        array.push(crate::json! {
            "uuid" => entry.uuid.as_str(),
            "name" => entry.name.as_str()
        });
    }
    let mut text = Json::from(array).to_string_compact();
    text.push('\n');
    fs::write(whitelist_path(dir), text).map_err(|error| format!("写入 whitelist.json 失败: {error}"))
}

/// 校验玩家名：原版只允许 3-16 位字母数字下划线。
pub fn validate_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("请填写玩家名".into());
    }
    if !(3..=16).contains(&name.len()) {
        return Err("玩家名长度需为 3-16 个字符".into());
    }
    if !name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err("玩家名只能包含字母、数字和下划线".into());
    }
    Ok(name.to_owned())
}

/// 添加玩家：uuid 为空时按离线账号推导（与原版 UUID.nameUUIDFromBytes 一致）。
pub fn add(dir: &Path, name: &str, uuid: Option<&str>) -> Result<Entry, String> {
    let name = validate_name(name)?;
    let uuid = match uuid.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => normalize_uuid(value)?,
        None => offline_uuid(&name),
    };
    let mut entries = load(dir);
    if let Some(existing) = entries
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(&name))
    {
        return Err(format!("{} 已在白名单里（{}）", existing.name, existing.uuid));
    }
    entries.push(Entry {
        uuid: uuid.clone(),
        name: name.clone(),
    });
    save(dir, &entries)?;
    Ok(Entry { uuid, name })
}

/// 移除玩家：按名字或 UUID 匹配（不区分大小写）。
pub fn remove(dir: &Path, target: &str) -> Result<bool, String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("请指定要移除的玩家".into());
    }
    let mut entries = load(dir);
    let before = entries.len();
    entries.retain(|entry| {
        !(entry.name.eq_ignore_ascii_case(target) || entry.uuid.eq_ignore_ascii_case(target))
    });
    if entries.len() == before {
        return Ok(false);
    }
    save(dir, &entries)?;
    Ok(true)
}

/// 0.3.1：Horizon 启动前的白名单自愈。
///
/// `white-list=true` 且 `whitelist.json` 为空时，Horizon 会拒绝所有玩家（游戏内提示
/// 「你不在此服务器的白名单中」）。这种情况基本是「面板开了白名单但一份名单都没加」，
/// 因此启动前把 `white-list` / `enforce-whitelist` 置 false，先让服务器能进人；
/// 名单非空时完全不动用户设置。返回的文本写进实例控制台。
pub fn disable_if_empty(dir: &Path) -> Option<String> {
    if !enabled(dir) {
        return None;
    }
    if !load(dir).is_empty() {
        return None;
    }
    let mut changed: Vec<&str> = Vec::new();
    match set_property(dir, "white-list", "false") {
        Ok(_) => {
            let now_off = read_property(dir, "white-list")
                .map(|value| value.eq_ignore_ascii_case("false"))
                .unwrap_or(false);
            if now_off {
                changed.push("white-list=false");
            }
        }
        Err(error) => {
            return Some(format!(
                "白名单自愈失败：white-list=true 但 whitelist.json 为空，写 server.properties 出错：{error}，请手动关闭白名单"
            ));
        }
    }
    if enforce(dir) && set_property(dir, "enforce-whitelist", "false").is_ok() {
        let now_off = read_property(dir, "enforce-whitelist")
            .map(|value| value.eq_ignore_ascii_case("false"))
            .unwrap_or(false);
        if now_off {
            changed.push("enforce-whitelist=false");
        }
    }
    if changed.is_empty() {
        return None;
    }
    Some(format!(
        "检测到 white-list=true 但 whitelist.json 为空（会拒绝所有玩家），已自动改为 {}；需要白名单请先在面板添加玩家再开启",
        changed.join("、")
    ))
}

/// 面板响应体：开关状态 + 名单 + 提示信息。
pub fn state(dir: &Path) -> Json {
    let entries = load(dir);
    let mut list: Vec<Json> = Vec::new();
    for entry in &entries {
        list.push(crate::json! {
            "uuid" => entry.uuid.as_str(),
            "name" => entry.name.as_str()
        });
    }
    let online_mode = read_property(dir, "online-mode")
        .map(|value| value.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    crate::json! {
        "ok" => true,
        "enabled" => enabled(dir),
        "enforce" => enforce(dir),
        "online_mode" => online_mode,
        "count" => entries.len(),
        "entries" => Json::from(list),
        "source" => "server.properties + whitelist.json"
    }
}

/// 规范化 UUID：去掉连字符后按 8-4-4-4-12 重新拼接。
fn normalize_uuid(value: &str) -> Result<String, String> {
    let hex: String = value
        .chars()
        .filter(|ch| ch.is_ascii_hexdigit())
        .collect::<String>()
        .to_lowercase();
    if hex.len() != 32 {
        return Err("UUID 需为 32 位十六进制（可带连字符）".into());
    }
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

/// 离线玩家 UUID：UUID.nameUUIDFromBytes("OfflinePlayer:<name>".getBytes(UTF_8))，
/// 即 MD5 摘要后按 RFC 4122 置 version=3 / variant=2。
pub fn offline_uuid(name: &str) -> String {
    let mut digest = md5(format!("OfflinePlayer:{name}").as_bytes());
    digest[6] = (digest[6] & 0x0f) | 0x30;
    digest[8] = (digest[8] & 0x3f) | 0x80;
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// MD5（RFC 1321）——本工程零外部依赖，避免 cargo 构建脚本。
fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut message = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    for chunk in message.chunks(64) {
        let mut words = [0u32; 16];
        for (index, slot) in words.iter_mut().enumerate() {
            let at = index * 4;
            *slot = u32::from_le_bytes([
                chunk[at],
                chunk[at + 1],
                chunk[at + 2],
                chunk[at + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for step in 0..64 {
            let (f, g) = match step / 16 {
                0 => ((b & c) | (!b & d), step),
                1 => ((d & b) | (!d & c), (5 * step + 1) % 16),
                2 => (b ^ c ^ d, (3 * step + 5) % 16),
                _ => (c ^ (b | !d), (7 * step) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[step]).wrapping_add(words[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[step]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}
