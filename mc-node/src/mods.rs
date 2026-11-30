//! 0.3.0：Horizon 服务端 mod（.hmod）管理。
//!
//! Horizon 自带 mod 加载器，服务端插件是 wasm32-unknown-unknown 编译出的 .hmod
//! 沙箱组件，安装在实例目录的 horizon-mods/ 下；启停由同目录的 horizon-mods.txt
//! 控制，格式为每行 `mod.<id>:true` / `mod.<id>:false`。
//! 本模块负责列举、上传安装、启停切换与删除，全部只动实例目录内的文件。
//! 注意：面板按「文件名去掉扩展名」作为 mod id（多数 mod 的文件名即其 id）；
//! 若 mod 使用了自定义 id，可直接用「文件」抽屉编辑 horizon-mods.txt 校正。

use crate::json::Json;
use std::fs;
use std::path::{Path, PathBuf};

pub const DIR: &str = "horizon-mods";
pub const INDEX: &str = "horizon-mods.txt";
pub const EXT: &str = ".hmod";

pub fn mods_dir(instance: &Path) -> PathBuf {
    instance.join(DIR)
}

pub fn index_path(instance: &Path) -> PathBuf {
    instance.join(INDEX)
}

/// 文件名是否为本模块管理的 mod 包。
fn is_mod_file(name: &str) -> bool {
    name.to_lowercase().ends_with(EXT)
}

/// mod id：文件名去掉最后一个扩展名（.hmod 即 Horizon 的 mod id）。
fn id_of(file: &str) -> String {
    match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_owned(),
        _ => file.to_owned(),
    }
}

/// 校验操作目标文件名，只允许一层文件名，避免跳出 mods 目录。
fn safe_file_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("缺少文件名".into());
    }
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("文件名不能包含路径分隔符".into());
    }
    Ok(name.to_owned())
}

/// 上传仍只接受 Horizon 的 .hmod 包。
fn safe_upload_name(name: &str) -> Result<String, String> {
    let name = safe_file_name(name)?;
    if !is_mod_file(&name) {
        return Err("只接受 .hmod 文件（Horizon 服务端 mod）".into());
    }
    Ok(name)
}

/// 读 horizon-mods.txt 里的开关表：id -> enabled。
fn load_index(instance: &Path) -> Vec<(String, bool)> {
    let Ok(text) = fs::read_to_string(index_path(instance)) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let Some((key, value)) = line.split_once(':').or_else(|| line.split_once('=')) else {
            continue;
        };
        let key = key.trim();
        let id = key.strip_prefix("mod.").unwrap_or(key).to_owned();
        let value = value.trim();
        let enabled = value.eq_ignore_ascii_case("true") || value == "1";
        rows.push((id, enabled));
    }
    rows
}

fn save_index(instance: &Path, rows: &[(String, bool)]) -> Result<(), String> {
    let mut text = String::from("# 由 MC Node 生成：Horizon 服务端 mod 开关（mod.<id>:true|false）\n");
    for (id, enabled) in rows {
        text.push_str(&format!("mod.{id}:{}\n", if *enabled { "true" } else { "false" }));
    }
    fs::write(index_path(instance), text)
        .map_err(|error| format!("写入 horizon-mods.txt 失败: {error}"))
}

fn enabled_of(rows: &[(String, bool)], id: &str) -> bool {
    rows.iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(id))
        .map(|(_, enabled)| *enabled)
        // 未在开关表登记时，与 Horizon 行为一致：默认启用
        .unwrap_or(true)
}

fn set_enabled_in(rows: &mut Vec<(String, bool)>, id: &str, enabled: bool) {
    if let Some(slot) = rows
        .iter_mut()
        .find(|(key, _)| key.eq_ignore_ascii_case(id))
    {
        slot.1 = enabled;
        return;
    }
    rows.push((id.to_owned(), enabled));
}

/// 面板响应体：目录、开关文件、mod 列表。
pub fn list(instance: &Path) -> Json {
    let rows = load_index(instance);
    let dir = mods_dir(instance);
    let mut items: Vec<Json> = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut files: Vec<(String, u64)> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            files.push((name.to_owned(), size));
        }
        files.sort_by(|left, right| left.0.to_lowercase().cmp(&right.0.to_lowercase()));
        for (file, size) in files {
            let id = id_of(&file);
            items.push(crate::json! {
                "file" => file.as_str(),
                "id" => id.as_str(),
                "size" => size as f64,
                "is_mod" => is_mod_file(&file),
                "enabled" => enabled_of(&rows, &id)
            });
        }
    }
    crate::json! {
        "ok" => true,
        "dir" => DIR,
        "index" => INDEX,
        "exists" => dir.is_dir(),
        "count" => items.len(),
        "mods" => Json::from(items)
    }
}

/// 安装（或覆盖）一个 .hmod，并在开关表里默认启用。
pub fn install(instance: &Path, name: &str, bytes: &[u8], enabled: bool) -> Result<Json, String> {
    let file = safe_upload_name(name)?;
    if bytes.is_empty() {
        return Err("上传内容为空".into());
    }
    if bytes.len() > 32 * 1024 * 1024 {
        return Err("mod 文件超过 32MB 上限".into());
    }
    let dir = mods_dir(instance);
    fs::create_dir_all(&dir).map_err(|error| format!("创建 horizon-mods 目录失败: {error}"))?;
    let target = dir.join(&file);
    fs::write(&target, bytes).map_err(|error| format!("写入 mod 文件失败: {error}"))?;

    let id = id_of(&file);
    let mut rows = load_index(instance);
    set_enabled_in(&mut rows, &id, enabled);
    save_index(instance, &rows)?;
    Ok(crate::json! {
        "ok" => true,
        "file" => file.as_str(),
        "id" => id.as_str(),
        "size" => bytes.len() as f64,
        "enabled" => enabled
    })
}

/// 启停单个 mod。
pub fn set_enabled(instance: &Path, file: &str, enabled: bool) -> Result<Json, String> {
    let file = safe_file_name(file)?;
    let target = mods_dir(instance).join(&file);
    if !target.is_file() {
        return Err(format!("{file} 不存在，请刷新后再试"));
    }
    let id = id_of(&file);
    let mut rows = load_index(instance);
    set_enabled_in(&mut rows, &id, enabled);
    save_index(instance, &rows)?;
    Ok(crate::json! {
        "ok" => true,
        "file" => file.as_str(),
        "id" => id.as_str(),
        "enabled" => enabled
    })
}

/// 删除 mod 文件并从开关表移除。
pub fn remove(instance: &Path, file: &str) -> Result<Json, String> {
    let file = safe_file_name(file)?;
    let target = mods_dir(instance).join(&file);
    if target.is_file() {
        fs::remove_file(&target).map_err(|error| format!("删除 mod 失败: {error}"))?;
    }
    let id = id_of(&file);
    let mut rows = load_index(instance);
    let before = rows.len();
    rows.retain(|(key, _)| !key.eq_ignore_ascii_case(&id));
    if rows.len() != before {
        save_index(instance, &rows)?;
    }
    Ok(crate::json! {
        "ok" => true,
        "file" => file.as_str(),
        "id" => id.as_str()
    })
}
