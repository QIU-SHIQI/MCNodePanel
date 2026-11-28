//! 0.5.4：手动备份与回档。
//!
//! 定位：服务器（尤其是被 Mod 写坏世界、或误删 region 文件）出问题时，
//! 用户能自己回到之前的存档，不依赖电脑。
//!
//! 设计要点：
//!   * 备份就是实例目录下 `backups/<id>.zip`，包内第一个条目是
//!     `mcnode-backup.json` 自描述元数据，所以把 zip 拖到电脑、或者换个
//!     App 版本打开，都还能知道它是谁、什么时候、什么版本、什么模式。
//!   * 一致性优先：Minecraft 运行时世界文件一直在写，边跑边打包必然拿到
//!     半截 region。因此实例在运行时先走 manager 的同步 `stop()`（它会发
//!     `stop` 指令并等进程真正退出，触发服务端存盘钩子），备份结束后再按
//!     原状态拉起来。
//!   * 回档前默认再自动备份一次当前存档（pre-restore），这样「回档回错
//!     了」还能再回档回去，不需要用户先手动备份。
//!   * 只覆盖备份里真实出现的顶层条目，`backups/`、`logs/`、`libraries/`、
//!     `node.json` 这些保留项一律不碰——面板端口等元数据不会因为回档被改回旧值。
//!   * 解包路径两道校验：zip 条目名先过 `zip::safe_name`（拒绝绝对路径与 `..`），
//!     落盘前再逐段拼一次，彻底堵住 zip-slip。

use crate::json::Json;
use crate::manager::NodeState;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// 包内元数据条目名。
const META_ENTRY: &str = "mcnode-backup.json";
/// 元数据格式版本，将来改结构时用它做兼容判断。
const FORMAT: u64 = 1;

pub const MODE_FULL: &str = "full";
pub const MODE_WORLD: &str = "world";

/// 单个文件上限：与文件管理器的压缩逻辑保持一致，超过就是手机内存不够了。
const MAX_SINGLE_BYTES: u64 = 512 * 1024 * 1024;
/// 整包上限：ZIP(32 位) 本身 4 GB 封顶，留一点余量。
const MAX_TOTAL_BYTES: u64 = 3_500 * 1024 * 1024;

/// full 模式额外打包的配置项（相对实例根）。
const CONFIG_ITEMS: &[&str] = &[
    "server.properties",
    "eula.txt",
    "ops.json",
    "whitelist.json",
    "banned-players.json",
    "banned-ips.json",
    "server-icon.png",
    "mcnode.conf",
    "pumpkin.toml",
    "launcher.properties",
    "config",
    "defaultconfigs",
];

/// 模组/插件目录。
const MOD_ITEMS: &[&str] = &["mods", "horizon-mods", "horizon-mods.txt", "plugins"];

/// 世界目录候选。真实名字优先从 server.properties 的 level-name 读，
/// 这里只是兜底（Fabric/Vanilla 默认值 + Horizon 自带的世界目录）。
const WORLD_CANDIDATES: &[&str] = &[
    "world",
    "world_nether",
    "world_the_end",
    "horizon-world",
    "horizon-worlds",
];

/// 打包时永远跳过的名字：备份自身、日志、可由安装器重建的依赖、运行时锁。
const SKIP_NAMES: &[&str] = &[
    "backups",
    "logs",
    "libraries",
    "versions",
    "cache",
    "jre",
    "crash-reports",
    "node.pid",
    "session.lock",
];

/// 回档时禁止覆盖的顶层保留项（面板元数据与节点自身文件）。
const RESERVED_TOP: &[&str] = &[
    "backups",
    "logs",
    "libraries",
    "versions",
    "cache",
    "jre",
    "node.json",
    "node.pid",
    "instance-paths.json",
];

/* ---------------- 时间与路径工具 ---------------- */

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn backups_dir(dir: &Path) -> PathBuf {
    dir.join("backups")
}

/// 备份 id 只允许字母数字与 `-`/`_`，杜绝用 id 做路径穿越。
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn backup_path(dir: &Path, id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("备份标识非法".to_owned());
    }
    let path = backups_dir(dir).join(format!("{id}.zip"));
    if !path.is_file() {
        return Err(format!("备份 {id} 不存在"));
    }
    Ok(path)
}

/// 逐段拼接并校验，防止 zip 条目名里藏 `..` 或绝对路径。
fn join_checked(base: &Path, name: &str) -> Result<PathBuf, String> {
    let mut out = base.to_path_buf();
    for part in name.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(format!("备份条目含越界路径，已拒绝：{name}"));
        }
        out.push(part);
    }
    Ok(out)
}

fn skip_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SKIP_NAMES.iter().any(|item| lower == *item) || lower.ends_with(".log")
}

/* ---------------- 备份范围 ---------------- */

/// 从 server.properties 读 `level-name`（默认 world）。
/// 只取纯名字，含路径分隔符或 `..` 时按默认处理，避免把范围扩到实例目录外。
fn level_name(dir: &Path) -> String {
    let Ok(text) = fs::read_to_string(dir.join("server.properties")) else {
        return "world".to_owned();
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("level-name=") {
            let value = rest.trim();
            if !value.is_empty()
                && !value.contains("..")
                && !value.contains('/')
                && !value.contains('\\')
            {
                return value.to_owned();
            }
            return "world".to_owned();
        }
    }
    "world".to_owned()
}

/// 该实例实际存在的世界目录（自定义 level-name 也会被带上，含对应的 nether/end）。
fn world_dirs(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let level = level_name(dir);
    for candidate in [
        level.clone(),
        format!("{level}_nether"),
        format!("{level}_the_end"),
    ] {
        if !names.contains(&candidate) {
            names.push(candidate);
        }
    }
    for candidate in WORLD_CANDIDATES {
        let value = (*candidate).to_owned();
        if !names.contains(&value) {
            names.push(value);
        }
    }
    names.retain(|name| dir.join(name).is_dir());
    names
}

/// 本次备份要打包的顶层条目（已过滤不存在的）。
fn plan(dir: &Path, mode: &str) -> Vec<String> {
    let mut items = world_dirs(dir);
    if mode == MODE_FULL {
        for name in CONFIG_ITEMS.iter().chain(MOD_ITEMS.iter()) {
            let name = *name;
            if dir.join(name).exists() && !items.iter().any(|item| item.as_str() == name) {
                items.push(name.to_owned());
            }
        }
    }
    items
}

/* ---------------- 文件收集 ---------------- */

struct Entry {
    /// ZIP 内条目名（目录以 `/` 结尾）。
    name: String,
    path: PathBuf,
    size: u64,
}

struct Totals {
    files: usize,
    dirs: usize,
    bytes: u64,
}

fn collect(
    root: &Path,
    prefix: &str,
    out: &mut Vec<Entry>,
    totals: &mut Totals,
) -> Result<(), String> {
    let dir = root.join(prefix);
    let read = fs::read_dir(&dir).map_err(|error| format!("读取目录 {prefix} 失败: {error}"))?;
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if skip_name(&name) {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        // 符号链接一律跳过：防止指到实例目录外，也避免递归成环。
        if kind.is_symlink() {
            continue;
        }
        let relative = format!("{prefix}{name}");
        if kind.is_dir() {
            out.push(Entry {
                name: format!("{relative}/"),
                path: dir.join(&name),
                size: 0,
            });
            totals.dirs += 1;
            collect(root, &format!("{relative}/"), out, totals)?;
        } else if kind.is_file() {
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            if size > MAX_SINGLE_BYTES {
                return Err(format!(
                    "{relative} 超过 512 MB，手机内存不足，请先在电脑上精简存档再备份"
                ));
            }
            totals.bytes += size;
            totals.files += 1;
            out.push(Entry {
                name: relative,
                path: dir.join(&name),
                size,
            });
        }
    }
    Ok(())
}

/* ---------------- 创建备份 ---------------- */

/// 打包一份备份，返回元数据 JSON。
///
/// `report` 用来把进度推给面板（0-100 + 一行说明），由调用方决定写进 job。
pub fn create(
    dir: &Path,
    mode: &str,
    name: &str,
    note: &str,
    engine: &str,
    game_version: &str,
    report: &mut dyn FnMut(u8, String),
) -> Result<Json, String> {
    let mode = match mode {
        MODE_WORLD => MODE_WORLD,
        _ => MODE_FULL,
    };
    let targets = plan(dir, mode);
    if targets.is_empty() {
        return Err("实例里还没有世界目录，先启动一次服务器生成存档再备份".to_owned());
    }

    report(5, format!("扫描 {} 个目录…", targets.len()));
    let mut entries: Vec<Entry> = Vec::new();
    let mut totals = Totals {
        files: 0,
        dirs: 0,
        bytes: 0,
    };
    for item in &targets {
        let path = dir.join(item);
        if path.is_dir() {
            entries.push(Entry {
                name: format!("{item}/"),
                path: path.clone(),
                size: 0,
            });
            totals.dirs += 1;
            collect(dir, &format!("{item}/"), &mut entries, &mut totals)?;
        } else if path.is_file() {
            let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            totals.bytes += size;
            totals.files += 1;
            entries.push(Entry {
                name: item.clone(),
                path,
                size,
            });
        }
    }
    if totals.bytes > MAX_TOTAL_BYTES {
        return Err(format!(
            "待备份内容约 {} GB，超过 3.5 GB 的 ZIP 上限，请改用「仅世界数据」模式",
            totals.bytes / 1024 / 1024 / 1024
        ));
    }
    report(
        10,
        format!(
            "共 {} 个文件 / {} 个目录，原始大小约 {} MB",
            totals.files,
            totals.dirs,
            totals.bytes / 1024 / 1024
        ),
    );

    let id = format!("b{}-{}", now_ms(), mode);
    let backups = backups_dir(dir);
    fs::create_dir_all(&backups).map_err(|error| format!("创建备份目录失败: {error}"))?;
    let final_path = backups.join(format!("{id}.zip"));
    // 先写 .part，成功后再改名：中途失败/断电不会留下一个看起来正常、实际残缺的备份。
    let tmp_path = backups.join(format!("{id}.zip.part"));

    let display_name = {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            if mode == MODE_FULL {
                "完整备份".to_owned()
            } else {
                "世界数据备份".to_owned()
            }
        } else {
            trimmed.chars().take(60).collect()
        }
    };
    let note_text: String = note.trim().chars().take(200).collect();
    let meta = crate::json! {
        "format" => FORMAT,
        "id" => id.as_str(),
        "name" => display_name.as_str(),
        "note" => note_text.as_str(),
        "created_at" => now_secs(),
        "mode" => mode,
        "engine" => engine,
        "game_version" => game_version,
        "files" => totals.files as u64,
        "dirs" => totals.dirs as u64,
        "raw_bytes" => totals.bytes,
    };

    let write_result = (|| -> Result<u64, String> {
        let file =
            File::create(&tmp_path).map_err(|error| format!("创建备份文件失败: {error}"))?;
        let mut writer = crate::zip::ZipWriter::new(file, true);
        writer.add(META_ENTRY, meta.to_string_compact().as_bytes())?;

        let mut done = 0u64;
        let mut last_percent = 0u8;
        for entry in &entries {
            if entry.name.ends_with('/') {
                writer.add(&entry.name, b"")?;
                continue;
            }
            let data = fs::read(&entry.path)
                .map_err(|error| format!("读取 {} 失败: {error}", entry.name))?;
            writer.add(&entry.name, &data)?;
            done += entry.size;
            // 10-95 之间按字节推进，避免大文件长时间没有反馈。
            let percent = if totals.bytes == 0 {
                95
            } else {
                (10 + 85 * done / totals.bytes).min(95) as u8
            };
            if percent > last_percent {
                last_percent = percent;
                report(
                    percent,
                    format!("打包 {} / {}", done / 1024 / 1024, totals.bytes / 1024 / 1024),
                );
            }
        }
        let file = writer.finish()?;
        let size = file
            .metadata()
            .map_err(|error| format!("读取备份大小失败: {error}"))?
            .len();
        Ok(size)
    })();

    let size = match write_result {
        Ok(size) => size,
        Err(error) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(error);
        }
    };
    fs::rename(&tmp_path, &final_path).map_err(|error| {
        let _ = fs::remove_file(&tmp_path);
        format!("备份落盘失败: {error}")
    })?;

    report(
        100,
        format!(
            "备份完成：{} MB（原始 {} MB）",
            size / 1024 / 1024,
            totals.bytes / 1024 / 1024
        ),
    );
    Ok(crate::json! {
        "id" => id.as_str(),
        "name" => display_name.as_str(),
        "note" => note.trim(),
        "created_at" => now_secs(),
        "mode" => mode,
        "engine" => engine,
        "game_version" => game_version,
        "files" => totals.files as u64,
        "dirs" => totals.dirs as u64,
        "raw_bytes" => totals.bytes,
        "size" => size,
    })
}

/* ---------------- 读取元数据 / 列表 ---------------- */

fn read_meta(path: &Path) -> Result<Json, String> {
    let mut file = File::open(path).map_err(|error| format!("打开备份失败: {error}"))?;
    let length = file
        .metadata()
        .map_err(|error| format!("读取备份大小失败: {error}"))?
        .len();
    let metas = crate::zip::archive_meta(&mut file, length)?;
    let entry = metas
        .iter()
        .find(|meta| meta.name == META_ENTRY)
        .ok_or_else(|| "不是 MC Node 备份包（缺少元数据）".to_owned())?;
    let data = crate::zip::extract_from(&mut file, entry)?;
    let text = String::from_utf8(data).map_err(|_| "备份元数据不是 UTF-8".to_owned())?;
    crate::json::parse(&text)
}

/// 列出全部备份（按创建时间倒序），顺带统计占用。
pub fn list(dir: &Path) -> Json {
    let backups = backups_dir(dir);
    let mut rows: Vec<(u64, Json)> = Vec::new();
    let mut total_size = 0u64;
    if let Ok(entries) = fs::read_dir(&backups) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("zip") {
                continue;
            }
            let id = path
                .file_stem()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            total_size += size;
            match read_meta(&path) {
                Ok(meta) => {
                    let created = meta.get("created_at").and_then(Json::as_u64).unwrap_or(0);
                    let mode = meta.get("mode").and_then(Json::as_str).unwrap_or(MODE_FULL);
                    rows.push((
                        created,
                        crate::json! {
                            "id" => id.as_str(),
                            "name" => meta.get("name").and_then(Json::as_str).unwrap_or("备份"),
                            "note" => meta.get("note").and_then(Json::as_str).unwrap_or(""),
                            "created_at" => created,
                            "mode" => mode,
                            "engine" => meta.get("engine").and_then(Json::as_str).unwrap_or(""),
                            "game_version" => meta.get("game_version").and_then(Json::as_str).unwrap_or(""),
                            "files" => meta.get("files").and_then(Json::as_u64).unwrap_or(0),
                            "raw_bytes" => meta.get("raw_bytes").and_then(Json::as_u64).unwrap_or(0),
                            "size" => size,
                            "broken" => "",
                        },
                    ));
                }
                Err(error) => {
                    // 损坏或手工拷进来的包也列出来，让用户能删掉或下载检查。
                    rows.push((
                        0,
                        crate::json! {
                            "id" => id.as_str(),
                            "name" => id.as_str(),
                            "note" => "",
                            "created_at" => 0u64,
                            "mode" => "unknown",
                            "engine" => "",
                            "game_version" => "",
                            "files" => 0u64,
                            "raw_bytes" => 0u64,
                            "size" => size,
                            "broken" => error.as_str(),
                        },
                    ));
                }
            }
        }
    }
    rows.sort_by(|left, right| right.0.cmp(&left.0));
    let items: Vec<Json> = rows.into_iter().map(|(_, value)| value).collect();
    crate::json! {
        "ok" => true,
        "count" => items.len() as u64,
        "total_size" => total_size,
        "items" => Json::Arr(items),
    }
}

/* ---------------- 回档 ---------------- */

fn remove_path(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        fs::remove_dir_all(path).map_err(|error| format!("删除 {} 失败: {error}", path.display()))
    } else {
        fs::remove_file(path).map_err(|error| format!("删除 {} 失败: {error}", path.display()))
    }
}

/// 用备份覆盖实例数据（世界 + 配置 + 模组）。
///
/// 注意：调用方必须保证实例已停止；本函数只做文件操作，不碰进程。
pub fn restore(dir: &Path, id: &str, report: &mut dyn FnMut(u8, String)) -> Result<Json, String> {
    let zip_path = backup_path(dir, id)?;
    let meta = read_meta(&zip_path).unwrap_or(Json::Null);

    let mut file = File::open(&zip_path).map_err(|error| format!("打开备份失败: {error}"))?;
    let length = file
        .metadata()
        .map_err(|error| format!("读取备份大小失败: {error}"))?
        .len();
    let metas = crate::zip::archive_meta(&mut file, length)?;
    if metas.is_empty() {
        return Err("备份包是空的".to_owned());
    }

    // 先整体校验一遍，确认没有越界条目、没有想覆盖保留项的东西，
    // 再动手删文件——避免删了一半才发现包有问题。
    let mut tops: BTreeSet<String> = BTreeSet::new();
    for entry in &metas {
        if entry.name == META_ENTRY {
            continue;
        }
        let top = entry.name.split('/').next().unwrap_or("").to_owned();
        if top.is_empty() {
            continue;
        }
        if RESERVED_TOP.iter().any(|item| top.eq_ignore_ascii_case(item)) {
            return Err(format!("备份包含保留条目 {top}，为安全已拒绝回档"));
        }
        tops.insert(top);
    }
    if tops.is_empty() {
        return Err("备份里没有可还原的数据".to_owned());
    }
    report(
        10,
        format!("校验通过：{} 个条目，将还原 {}", metas.len(), tops.len()),
    );

    for (index, top) in tops.iter().enumerate() {
        let target = dir.join(top);
        if target.exists() {
            // 先删再解压：不删的话旧存档里多出来的 region 会和新存档混在一起。
            remove_path(&target)?;
        }
        report(
            10 + (20 * index / tops.len().max(1)) as u8,
            format!("清理旧数据 {top}"),
        );
    }

    let mut written = 0u64;
    let mut files = 0usize;
    let total = metas.len().max(1);
    for (index, entry) in metas.iter().enumerate() {
        if entry.name == META_ENTRY {
            continue;
        }
        let destination = join_checked(dir, &entry.name)?;
        if entry.name.ends_with('/') {
            fs::create_dir_all(&destination)
                .map_err(|error| format!("创建目录 {} 失败: {error}", entry.name))?;
        } else {
            let data = crate::zip::extract_from(&mut file, entry)?;
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("创建父目录失败: {error}"))?;
            }
            fs::write(&destination, &data)
                .map_err(|error| format!("写出 {} 失败: {error}", entry.name))?;
            written += data.len() as u64;
            files += 1;
        }
        let percent = 30 + (68 * (index + 1) / total) as u8;
        if (index + 1) % 20 == 0 || index + 1 == total {
            report(percent.min(98), format!("还原 {}/{}", index + 1, total));
        }
    }

    report(100, format!("回档完成：{files} 个文件，{} MB", written / 1024 / 1024));
    Ok(crate::json! {
        "ok" => true,
        "id" => id,
        "files" => files as u64,
        "bytes" => written,
        "tops" => Json::Arr(tops.into_iter().map(Json::Str).collect()),
        "name" => meta.get("name").and_then(Json::as_str).unwrap_or(""),
        "created_at" => meta.get("created_at").and_then(Json::as_u64).unwrap_or(0),
    })
}

/// 删除备份文件。
pub fn remove(dir: &Path, id: &str) -> Result<(), String> {
    let path = backup_path(dir, id)?;
    fs::remove_file(&path).map_err(|error| format!("删除备份失败: {error}"))
}

/// 下载用：返回路径与文件名。
pub fn path_for(dir: &Path, id: &str) -> Result<(PathBuf, String), String> {
    let path = backup_path(dir, id)?;
    Ok((path.clone(), format!("{id}.zip")))
}

/// 读取某份备份的元数据（前端展示"这份备份是什么"用）。
pub fn meta_of(dir: &Path, id: &str) -> Result<Json, String> {
    read_meta(&backup_path(dir, id)?)
}

/* ---------------- 异步任务（进度 + 日志） ---------------- */

pub struct Job {
    pub id: String,
    pub instance: String,
    pub kind: &'static str,
    pub state: &'static str,
    pub step: String,
    pub progress: u8,
    pub logs: Vec<String>,
    pub error: String,
    pub started_at: u64,
    /// 完成后给前端的一句话结论。
    pub result: String,
}

fn jobs() -> &'static Mutex<BTreeMap<String, Arc<Mutex<Job>>>> {
    static JOBS: OnceLock<Mutex<BTreeMap<String, Arc<Mutex<Job>>>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn log(job: &Arc<Mutex<Job>>, line: impl Into<String>) {
    let text = line.into();
    println!("[mc-node/backup] {text}");
    if let Ok(mut guard) = job.lock() {
        guard.logs.push(text);
        if guard.logs.len() > 300 {
            let drop = guard.logs.len() - 300;
            guard.logs.drain(0..drop);
        }
    }
}

fn set_step(job: &Arc<Mutex<Job>>, progress: u8, step: impl Into<String>) {
    let text = step.into();
    if let Ok(mut guard) = job.lock() {
        guard.progress = progress;
        guard.step = text;
    }
}

fn finish(job: &Arc<Mutex<Job>>, state: &'static str, result: String, error: String) {
    if let Ok(mut guard) = job.lock() {
        if state == "error" {
            guard.error = error.clone();
            guard.step = "失败".to_owned();
        } else {
            guard.progress = 100;
            guard.step = "完成".to_owned();
            guard.result = result;
        }
        guard.state = state;
        if !error.is_empty() {
            guard.logs.push(format!("错误：{error}"));
        }
        if guard.logs.len() > 300 {
            let drop = guard.logs.len() - 300;
            guard.logs.drain(0..drop);
        }
    }
}

/// 该实例是否有进行中的备份/回档任务。
pub fn busy(instance: &str) -> bool {
    jobs()
        .lock()
        .ok()
        .and_then(|guard| guard.get(instance).cloned())
        .map(|job| {
            job.lock()
                .map(|inner| inner.state == "running")
                .unwrap_or(false)
        })
        .unwrap_or(false)
}

/// 查询当前任务状态，无任务返回 None。
pub fn job_status(instance: &str) -> Option<Json> {
    let job = jobs().lock().ok()?.get(instance).cloned()?;
    let guard = job.lock().ok()?;
    Some(crate::json! {
        "id" => guard.id.as_str(),
        "kind" => guard.kind,
        "state" => guard.state,
        "step" => guard.step.as_str(),
        "progress" => guard.progress as u64,
        "logs" => Json::Arr(guard.logs.iter().map(|line| Json::Str(line.clone())).collect()),
        "error" => guard.error.as_str(),
        "result" => guard.result.as_str(),
        "started_at" => guard.started_at,
    })
}

fn new_job(instance: &str, kind: &'static str) -> Arc<Mutex<Job>> {
    let job = Arc::new(Mutex::new(Job {
        id: format!("{}-{}", kind, now_ms()),
        instance: instance.to_owned(),
        kind,
        state: "running",
        step: "准备中".to_owned(),
        progress: 0,
        logs: Vec::new(),
        error: String::new(),
        started_at: now_secs(),
        result: String::new(),
    }));
    if let Ok(mut registry) = jobs().lock() {
        // 每个实例只保留最近一个任务，历史任务没有查询价值。
        registry.insert(instance.to_owned(), job.clone());
    }
    job
}

fn is_running(shared: &Arc<Mutex<NodeState>>, id: &str) -> bool {
    let Ok(mut state) = shared.lock() else {
        return false;
    };
    match state.instances.get_mut(id).and_then(|item| item.child.as_mut()) {
        Some(child) => matches!(child.try_wait(), Ok(None)),
        None => false,
    }
}

fn stop_instance(shared: &Arc<Mutex<NodeState>>, id: &str) -> Result<(), String> {
    let mut state = shared
        .lock()
        .map_err(|_| "节点状态锁异常，无法停止实例".to_owned())?;
    if state
        .instances
        .get(id)
        .and_then(|item| item.child.as_ref())
        .is_none()
    {
        return Ok(());
    }
    state.stop(id)
}

fn start_instance(shared: &Arc<Mutex<NodeState>>, id: &str) -> Result<(), String> {
    let mut state = shared
        .lock()
        .map_err(|_| "节点状态锁异常，无法启动实例".to_owned())?;
    state.start(id)
}

fn instance_brief(shared: &Arc<Mutex<NodeState>>, id: &str) -> Result<(String, String), String> {
    let state = shared
        .lock()
        .map_err(|_| "节点状态锁异常".to_owned())?;
    let instance = state
        .instances
        .get(id)
        .ok_or_else(|| "实例不存在".to_owned())?;
    Ok((
        instance.meta.engine.clone(),
        instance.meta.game_version.clone(),
    ))
}

/// 启动一次备份任务，返回任务 id。
///
/// `keep_running`：备份前实例在运行、这里为 true 时，备份完成后自动拉起。
pub fn start_backup(
    shared: Arc<Mutex<NodeState>>,
    instance: String,
    mode: String,
    name: String,
    note: String,
    keep_running: bool,
) -> Result<String, String> {
    if busy(&instance) {
        return Err("该实例已有进行中的备份/回档任务，请等它结束".to_owned());
    }
    let dir = {
        let state = shared.lock().map_err(|_| "节点状态锁异常".to_owned())?;
        state.instance_dir(&instance)
    };
    if !dir.is_dir() {
        return Err("实例目录不存在".to_owned());
    }
    let (engine, game) = instance_brief(&shared, &instance)?;
    let job = new_job(&instance, "backup");
    let job_id = job
        .lock()
        .map(|guard| guard.id.clone())
        .unwrap_or_default();
    log(
        &job,
        format!(
            "开始备份：{} 模式，目标 {}",
            if mode == MODE_WORLD { "仅世界数据" } else { "完整" },
            dir.display()
        ),
    );

    let worker = job.clone();
    std::thread::spawn(move || {
        let was_running = is_running(&shared, &instance);
        if was_running {
            log(&worker, "实例正在运行，先停服以拿到一致的存档（服务端会在此过程存盘）…");
            if let Err(error) = stop_instance(&shared, &instance) {
                finish(&worker, "error", String::new(), format!("停服失败：{error}"));
                return;
            }
            log(&worker, "实例已停止，开始打包");
        }

        let job_for_report = worker.clone();
        let mut report = move |percent: u8, step: String| {
            set_step(&job_for_report, percent, step.clone());
            log(&job_for_report, step);
        };
        let outcome = create(&dir, &mode, &name, &note, &engine, &game, &mut report);

        match outcome {
            Ok(meta) => {
                let size = meta.get("size").and_then(Json::as_u64).unwrap_or(0);
                let files = meta.get("files").and_then(Json::as_u64).unwrap_or(0);
                log(
                    &worker,
                    format!("备份已生成：{} 个文件，{} MB", files, size / 1024 / 1024),
                );
                if was_running && keep_running {
                    log(&worker, "按原状态重新启动实例…");
                    match start_instance(&shared, &instance) {
                        Ok(()) => log(&worker, "实例已重新启动"),
                        Err(error) => log(&worker, format!("自动启动失败，请手动点启动：{error}")),
                    }
                } else if was_running {
                    log(&worker, "实例保持停止状态（你取消了自动启动）");
                }
                finish(
                    &worker,
                    "done",
                    format!("备份完成，{} MB", size / 1024 / 1024),
                    String::new(),
                );
            }
            Err(error) => {
                log(&worker, format!("备份失败：{error}"));
                if was_running && keep_running {
                    log(&worker, "尝试把实例恢复运行…");
                    let _ = start_instance(&shared, &instance);
                }
                finish(&worker, "error", String::new(), error);
            }
        }
    });
    Ok(job_id)
}

/// 启动一次回档任务。
///
/// `safety_backup`：回档前先自动备份当前存档（默认开），回错了还能再回来。
pub fn start_restore(
    shared: Arc<Mutex<NodeState>>,
    instance: String,
    backup_id: String,
    safety_backup: bool,
    keep_running: bool,
) -> Result<String, String> {
    if busy(&instance) {
        return Err("该实例已有进行中的备份/回档任务，请等它结束".to_owned());
    }
    if !valid_id(&backup_id) {
        return Err("备份标识非法".to_owned());
    }
    let dir = {
        let state = shared.lock().map_err(|_| "节点状态锁异常".to_owned())?;
        state.instance_dir(&instance)
    };
    let meta = meta_of(&dir, &backup_id)?;
    let mode = meta
        .get("mode")
        .and_then(Json::as_str)
        .unwrap_or(MODE_FULL)
        .to_owned();
    let mode = if mode == MODE_WORLD { MODE_WORLD } else { MODE_FULL };
    let (engine, game) = instance_brief(&shared, &instance)?;
    let job = new_job(&instance, "restore");
    let job_id = job
        .lock()
        .map(|guard| guard.id.clone())
        .unwrap_or_default();
    log(
        &job,
        format!(
            "开始回档：{}（{}）",
            meta.get("name")
                .and_then(Json::as_str)
                .unwrap_or(backup_id.as_str()),
            backup_id
        ),
    );

    let worker = job.clone();
    std::thread::spawn(move || {
        let was_running = is_running(&shared, &instance);
        if was_running {
            log(&worker, "实例正在运行，先停服再回档…");
            if let Err(error) = stop_instance(&shared, &instance) {
                finish(&worker, "error", String::new(), format!("停服失败：{error}"));
                return;
            }
            log(&worker, "实例已停止");
        }

        // 保险备份：失败就直接中止回档，绝不在没有退路的情况下覆盖存档。
        if safety_backup {
            log(&worker, "回档前先备份当前存档（回错了可以再回档回来）…");
            let job_for_report = worker.clone();
            let mut report = move |percent: u8, step: String| {
                // 保险备份占 0-30 的进度区间。
                let scaled = (percent as u16 * 30 / 100) as u8;
                set_step(&job_for_report, scaled, step.clone());
                log(&job_for_report, step);
            };
            match create(
                &dir,
                &mode,
                "回档前自动备份",
                "回档操作前由系统自动生成",
                &engine,
                &game,
                &mut report,
            ) {
                Ok(_) => log(&worker, "保险备份完成"),
                Err(error) => {
                    if was_running && keep_running {
                        let _ = start_instance(&shared, &instance);
                    }
                    finish(
                        &worker,
                        "error",
                        String::new(),
                        format!("回档前保险备份失败，已中止回档（存档未被修改）：{error}"),
                    );
                    return;
                }
            }
        }

        let job_for_report = worker.clone();
        let mut report = move |percent: u8, step: String| {
            let scaled = 30 + (percent as u16 * 70 / 100).min(70) as u8;
            set_step(&job_for_report, scaled.min(100), step.clone());
            log(&job_for_report, step);
        };
        let outcome = restore(&dir, &backup_id, &mut report);

        match outcome {
            Ok(result) => {
                let files = result.get("files").and_then(Json::as_u64).unwrap_or(0);
                log(&worker, format!("已还原 {files} 个文件"));
                // 回档后配置可能变了（端口、level-name），让面板数据跟着磁盘走。
                if let Ok(mut state) = shared.lock() {
                    if let Some(item) = state.instances.get_mut(&instance) {
                        for note in crate::config_sync::sync_from_disk(&dir, &mut item.meta) {
                            let _ = note;
                        }
                        let _ = fs::write(
                            dir.join("node.json"),
                            item.meta.to_json().to_string_compact(),
                        );
                    }
                }
                if keep_running {
                    log(&worker, "启动实例…");
                    match start_instance(&shared, &instance) {
                        Ok(()) => log(&worker, "实例已启动"),
                        Err(error) => log(&worker, format!("自动启动失败，请手动点启动：{error}")),
                    }
                }
                finish(&worker, "done", "回档完成".to_owned(), String::new());
            }
            Err(error) => {
                log(&worker, format!("回档失败：{error}"));
                if was_running && keep_running {
                    log(&worker, "尝试把实例恢复运行…");
                    let _ = start_instance(&shared, &instance);
                }
                finish(&worker, "error", String::new(), error);
            }
        }
    });
    Ok(job_id)
}
