//! 0.6.6：玩家概览 —— 在线人数 + 存档里的统计数据。
//!
//! 不侵入服务端、不装 Mod，只读两类现有文件：
//!   1. `<实例>/logs/node-supervisor.log`（或 logs/latest.log）里的加入/离开事件；
//!   2. `<实例>/<世界>/stats/<uuid>.json`（原版与 Fabric 都会写；Pumpkin 兼容格式也写）。
//!
//! 死亡次数、在线时长这类数字只在 stats JSON 里，服务端不提供查询接口，
//! 所以这里直接读盘。读不到就如实标注来源，不拿假数字糊弄。

use crate::json::Json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// 单个 stats 文件最多读 4 MB，防止玩家塞进大文件把面板卡死。
const MAX_STATS_BYTES: u64 = 4 * 1024 * 1024;
/// 日志最多回看尾部 4 MB（约几万行），足够覆盖一次开服周期。
const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;
/// 最多展示 200 名玩家，避免长列表把手机拖慢。
const MAX_PLAYERS: usize = 200;

#[derive(Default, Clone)]
struct Player {
    uuid: String,
    name: String,
    play_secs: u64,
    deaths: u64,
    kills: u64,
    mob_kills: u64,
    mined: u64,
    placed: u64,
    crafted: u64,
    distance_cm: u64,
    jumps: u64,
}

fn prop(dir: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("server.properties")).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some((left, right)) = line.split_once('=') {
            if left.trim().eq_ignore_ascii_case(key) {
                return Some(right.trim().to_owned());
            }
        }
    }
    None
}

fn find_stats_dir(dir: &Path) -> Option<PathBuf> {
    let level = prop(dir, "level-name").filter(|v| !v.is_empty()).unwrap_or_else(|| "world".to_owned());
    let mut candidates = vec![dir.join(&level).join("stats"), dir.join("world").join("stats")];
    // 玩家可能把世界改名成任意目录，再扫一层作为兜底。
    if let Ok(rows) = std::fs::read_dir(dir) {
        for row in rows.flatten() {
            let path = row.path();
            if path.is_dir() {
                candidates.push(path.join("stats"));
            }
        }
    }
    candidates
        .into_iter()
        .find(|path| path.is_dir())
}

fn plain_uuid(uuid: &str) -> String {
    uuid.trim().replace('-', "").to_ascii_lowercase()
}

/// 名字来源：usercache.json → whitelist/ops/banned-players → UUID 前 8 位。
fn load_names(dir: &Path) -> BTreeMap<String, String> {
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for file in ["usercache.json", "whitelist.json", "ops.json", "banned-players.json"] {
        let Ok(text) = std::fs::read_to_string(dir.join(file)) else { continue };
        let Ok(Json::Arr(rows)) = crate::json::parse(&text) else { continue };
        for row in rows {
            let Some(uuid) = row.get("uuid").and_then(Json::as_str) else { continue };
            let Some(name) = row.get("name").and_then(Json::as_str) else { continue };
            if name.is_empty() {
                continue;
            }
            names.entry(plain_uuid(uuid)).or_insert_with(|| name.to_owned());
        }
    }
    names
}

fn sum_object(value: Option<&Json>) -> u64 {
    value
        .and_then(Json::as_object)
        .map(|map| map.values().filter_map(Json::as_u64).sum())
        .unwrap_or(0)
}

fn number_at(value: Option<&Json>, key: &str) -> u64 {
    value
        .and_then(|v| v.get(key))
        .and_then(Json::as_u64)
        .unwrap_or(0)
}

fn read_player(uuid: &str, path: &Path, names: &BTreeMap<String, String>) -> Option<Player> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_STATS_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let value = crate::json::parse(&text).ok()?;
    let stats = value.get("stats")?;
    let custom = stats.get("minecraft:custom");
    let ticks = number_at(custom, "minecraft:play_time");
    let walk = number_at(custom, "minecraft:walk_one_cm");
    let sprint = number_at(custom, "minecraft:sprint_one_cm");
    let crouch = number_at(custom, "minecraft:crouch_one_cm");
    let swim = number_at(custom, "minecraft:swim_one_cm");
    let fly = number_at(custom, "minecraft:fly_one_cm");
    let key = plain_uuid(uuid);
    let short: String = key.chars().take(8).collect();
    Some(Player {
        uuid: uuid.trim_end_matches(".json").to_owned(),
        name: names.get(&key).cloned().unwrap_or_else(|| format!("玩家 {short}")),
        play_secs: ticks / 20,
        deaths: number_at(custom, "minecraft:deaths"),
        kills: number_at(custom, "minecraft:player_kills"),
        mob_kills: number_at(custom, "minecraft:mob_kills")
            + sum_object(stats.get("minecraft:killed")),
        mined: sum_object(stats.get("minecraft:mined")),
        placed: sum_object(stats.get("minecraft:placed")),
        crafted: sum_object(stats.get("minecraft:crafted")),
        distance_cm: walk + sprint + crouch + swim + fly,
        jumps: number_at(custom, "minecraft:jump"),
    })
}

/// 从日志尾部重放加入/离开事件，得到当前在线名单。
/// 只认典型文案，避免把聊天内容误判成上线。
fn online_from_log(dir: &Path) -> (BTreeSet<String>, &'static str) {
    let mut paths = vec![dir.join("logs").join("node-supervisor.log"), dir.join("logs").join("latest.log")];
    paths.sort();
    let mut online: BTreeSet<String> = BTreeSet::new();
    let mut used = "none";
    for path in paths {
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if meta.len() == 0 {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let start = text.len().saturating_sub(MAX_LOG_BYTES as usize);
        let tail = &text[start..];
        used = if path.file_name().map(|n| n == "latest.log").unwrap_or(false) {
            "latest.log"
        } else {
            "node-supervisor.log"
        };
        for line in tail.lines() {
            let lower = line.to_ascii_lowercase();
            let joins = [
                "joined the game",
                "joined the server",
                "logged in with entity id",
            ];
            let leaves = [
                "left the game",
                "left the server",
                " disconnected",
                " was kicked",
                "kicked from the game",
                "lost connection",
            ];
            let mut hit: Option<(usize, bool)> = None;
            for key in joins.iter() {
                if let Some(pos) = lower.find(key) {
                    hit = Some((pos, true));
                    break;
                }
            }
            if hit.is_none() {
                for key in leaves.iter() {
                    if let Some(pos) = lower.find(key) {
                        hit = Some((pos, false));
                        break;
                    }
                }
            }
            let Some((pos, joined)) = hit else { continue };
            let before = &line[..pos];
            // 去掉 `[hh:mm:ss INFO]: ` 一类前缀，取最后一个名字。
            let after_bracket = before
                .rfind("]: ")
                .or_else(|| before.rfind("] "))
                .map(|idx| &before[idx + 2..])
                .unwrap_or(before);
            let name = after_bracket
                .trim()
                .split_whitespace()
                .last()
                .unwrap_or("")
                .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            if name.is_empty() || name.len() > 16 {
                continue;
            }
            if joined {
                online.insert(name.to_owned());
            } else {
                online.remove(name);
            }
        }
    }
    (online, used)
}

fn duration_text(secs: u64) -> String {
    if secs == 0 {
        return "—".to_owned();
    }
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let minutes = (secs % 3600) / 60;
    if days > 0 {
        format!("{days} 天 {hours} 小时")
    } else if hours > 0 {
        format!("{hours} 小时 {minutes} 分")
    } else {
        format!("{minutes} 分")
    }
}

/// 面板 GET /api/instances/<id>/players 的数据。
pub fn snapshot(dir: &Path, running: bool) -> Json {
    let names = load_names(dir);
    let stats_dir = find_stats_dir(dir);
    let mut players: Vec<Player> = Vec::new();
    if let Some(stats) = &stats_dir {
        if let Ok(rows) = std::fs::read_dir(stats) {
            for row in rows.flatten() {
                let name = row.file_name().to_string_lossy().into_owned();
                if !name.ends_with(".json") {
                    continue;
                }
                if let Some(player) = read_player(&name, &row.path(), &names) {
                    players.push(player);
                }
            }
        }
    }
    players.sort_by(|a, b| b.play_secs.cmp(&a.play_secs));
    players.truncate(MAX_PLAYERS);

    let (online_set, log_source) = online_from_log(dir);
    // 服务端已经停了就别把上次运行残留的在线名单继续显示成在线。
    let online: Vec<String> = if running {
        online_set.into_iter().collect()
    } else {
        Vec::new()
    };
    let max_players = prop(dir, "max-players")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);

    let rows: Vec<Json> = players
        .iter()
        .map(|p| {
            let km = p.distance_cm as f64 / 100_000.0;
            crate::json! {
                "uuid" => p.uuid.as_str(),
                "name" => p.name.as_str(),
                "play_secs" => p.play_secs,
                "play_text" => duration_text(p.play_secs),
                "deaths" => p.deaths,
                "kills" => p.kills,
                "mob_kills" => p.mob_kills,
                "mined" => p.mined,
                "placed" => p.placed,
                "crafted" => p.crafted,
                "distance_km" => (km * 10.0).round() / 10.0,
                "jumps" => p.jumps,
                "online" => online.iter().any(|n| n == &p.name),
            }
        })
        .collect();

    // 在线名单里可能有还没产生 stats 的新玩家，单独列出来。
    let known: BTreeSet<&str> = players.iter().map(|p| p.name.as_str()).collect();
    let extras: Vec<Json> = online
        .iter()
        .filter(|name| !known.contains(name.as_str()))
        .map(|name| crate::json! { "name" => name.as_str() })
        .collect();

    crate::json! {
        "ok" => true,
        "online_count" => online.len() as u64,
        "max_players" => max_players as u64,
        "online" => Json::Arr(online.iter().map(|n| Json::Str(n.clone())).collect()),
        "online_extras" => Json::Arr(extras),
        "online_source" => log_source,
        "players" => Json::Arr(rows),
        "stats_dir" => stats_dir
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        "note" => "在线人数来自服务端日志的加入/离开事件（实例停止后归零）；在线时长、死亡次数等来自 world/stats/<uuid>.json，服务端写盘后才会更新。",
    }
}
