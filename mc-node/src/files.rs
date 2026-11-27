//! 实例目录内的文件浏览 / 读取 / 写入 / 上传 / 重命名 / 新建 / 删除。
//! 所有路径都限制在实例根目录内，避免越权访问面板进程可写的其它目录。

use crate::json::Json;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// 把相对路径安全地拼到实例根目录上。目标允许尚不存在（新建 / 上传），
/// 但已存在的最近父级必须仍在根目录内。
pub fn resolve(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let base = root
        .canonicalize()
        .map_err(|error| format!("实例目录不可访问: {error}"))?;
    let mut target = base.clone();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => target.push(part),
            Component::CurDir => {}
            _ => return Err("非法路径".into()),
        }
    }
    let mut probe = target.clone();
    while !probe.exists() {
        match probe.parent() {
            Some(parent) => probe = parent.to_path_buf(),
            None => break,
        }
    }
    let probe = probe.canonicalize().map_err(|error| error.to_string())?;
    if !probe.starts_with(&base) {
        return Err("路径越界".into());
    }
    Ok(target)
}

fn join_relative(relative: &str, name: &str) -> String {
    if relative.is_empty() {
        name.to_owned()
    } else {
        format!("{}/{}", relative.trim_end_matches('/'), name)
    }
}

/// 列出目录内容：目录优先，其次按名称排序。
pub fn list(root: &Path, relative: &str) -> Result<Json, String> {
    let dir = resolve(root, relative)?;
    if !dir.exists() {
        return Err("路径不存在".into());
    }
    if !dir.is_dir() {
        return Err("不是目录".into());
    }
    let mut rows: Vec<(bool, String, u64, u64)> = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|error| format!("读取目录失败: {error}"))? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        let is_dir = metadata.is_dir();
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        rows.push((is_dir, name, metadata.len(), modified));
    }
    rows.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.to_lowercase().cmp(&right.1.to_lowercase()))
    });

    let mut items = Vec::with_capacity(rows.len());
    for (is_dir, name, size, modified) in rows {
        let child = join_relative(relative, &name);
        items.push(crate::json! {
            "name" => name.as_str(),
            "path" => child.as_str(),
            "dir" => is_dir,
            "size" => size,
            "modified" => modified,
        });
    }
    Ok(crate::json! {
        "path" => relative,
        "items" => Json::Arr(items),
    })
}

pub fn read_text(root: &Path, relative: &str) -> Result<(String, u64), String> {
    let path = resolve(root, relative)?;
    if !path.exists() {
        return Err("文件不存在".into());
    }
    if path.is_dir() {
        return Err("目标是目录，不能按文件读取".into());
    }
    let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
    if metadata.len() > 4 * 1024 * 1024 {
        return Err("文件超过 4 MB，面板不支持在线编辑；请使用上传/下载方式处理".into());
    }
    let bytes = fs::read(&path).map_err(|error| format!("读取失败: {error}"))?;
    let content = String::from_utf8_lossy(&bytes).into_owned();
    Ok((content, metadata.len()))
}

pub fn write_text(root: &Path, relative: &str, content: &str) -> Result<u64, String> {
    if relative.trim().is_empty() {
        return Err("缺少文件路径".into());
    }
    let path = resolve(root, relative)?;
    if path.is_dir() {
        return Err("目标是目录，不能写入".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建目录失败: {error}"))?;
    }
    fs::write(&path, content.as_bytes()).map_err(|error| format!("保存失败: {error}"))?;
    Ok(content.as_bytes().len() as u64)
}

pub fn write_bytes(root: &Path, relative: &str, bytes: &[u8]) -> Result<u64, String> {
    if relative.trim().is_empty() {
        return Err("缺少文件路径".into());
    }
    let path = resolve(root, relative)?;
    if path.is_dir() {
        return Err("目标是目录，不能写入".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建目录失败: {error}"))?;
    }
    fs::write(&path, bytes).map_err(|error| format!("上传失败: {error}"))?;
    Ok(bytes.len() as u64)
}

pub fn remove(root: &Path, relative: &str) -> Result<(), String> {
    if relative.trim().is_empty() {
        return Err("不能删除实例根目录".into());
    }
    let path = resolve(root, relative)?;
    if !path.exists() {
        return Err("目标不存在".into());
    }
    if path.is_dir() {
        fs::remove_dir_all(&path).map_err(|error| format!("删除目录失败: {error}"))
    } else {
        fs::remove_file(&path).map_err(|error| format!("删除文件失败: {error}"))
    }
}

pub fn mkdir(root: &Path, relative: &str) -> Result<(), String> {
    if relative.trim().is_empty() {
        return Err("缺少目录名".into());
    }
    let path = resolve(root, relative)?;
    fs::create_dir_all(&path).map_err(|error| format!("创建目录失败: {error}"))
}

pub fn rename(root: &Path, relative: &str, new_name: &str) -> Result<String, String> {
    let name = new_name.trim();
    if name.is_empty() {
        return Err("缺少新名称".into());
    }
    if name.contains('/') || name.contains('\\') {
        return Err("新名称不能包含路径分隔符".into());
    }
    let source = resolve(root, relative)?;
    if !source.exists() {
        return Err("目标不存在".into());
    }
    let parent_relative = relative.rsplit_once('/').map(|(head, _)| head).unwrap_or("");
    let destination_relative = join_relative(parent_relative, name);
    let destination = resolve(root, &destination_relative)?;
    if destination.exists() {
        return Err("同名文件或目录已存在".into());
    }
    fs::rename(&source, &destination).map_err(|error| format!("重命名失败: {error}"))?;
    Ok(destination_relative)
}

/// 极简 base64 解码：面板上传走 JSON，避免二进制 body 破坏 HTTP/1.1 解析。
pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3 + 3);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err("非法的 base64 内容".into()),
        } as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}
