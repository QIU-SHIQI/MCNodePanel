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

/// 0.3.3：分块上传。offset 为 0 时新建/重置文件，否则要求与当前文件大小一致后追加，
/// 避免中途重传把文件写花。返回写入后的文件总大小，前端据此校验连续性。
/// 服务端文件由玩家从电脑整目录放进来，单请求 base64 装不下上百 MB，必须分块。
pub fn append_chunk(root: &Path, relative: &str, offset: u64, bytes: &[u8]) -> Result<u64, String> {
    use std::io::{Seek, SeekFrom, Write};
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
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .open(&path)
        .map_err(|error| format!("打开文件失败: {error}"))?;
    let current = file
        .metadata()
        .map_err(|error| format!("读取文件大小失败: {error}"))?
        .len();
    let base = if offset == 0 {
        if current != 0 {
            file.set_len(0)
                .map_err(|error| format!("重置文件失败: {error}"))?;
        }
        0
    } else if current == offset {
        offset
    } else {
        return Err(format!(
            "分块不连续：服务器上文件已有 {current} 字节，但本次分块期望偏移 {offset}。请从头重传该文件。"
        ));
    };
    file.seek(SeekFrom::Start(base))
        .map_err(|error| format!("定位文件失败: {error}"))?;
    file.write_all(bytes)
        .map_err(|error| format!("写入分块失败: {error}"))?;
    Ok(base + bytes.len() as u64)
}

/* ---------------- 0.4.1：压缩 / 解压 / 下载（像 MCSManager / Pterodactyl） ---------------- */
// 手机内存有限：打包走 ZipWriter 流式写盘、解压走 archive_meta + 逐条目 seek，
// 下载走 Response::file 流式回传，全程都不把整份目录/压缩包读进内存。

fn safe_child(name: &str) -> Result<(), String> {
    if name.trim().is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
    {
        return Err(format!("非法的条目名：{name}"));
    }
    Ok(())
}

fn zip_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("请输入压缩包名称".into());
    }
    if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        return Err("压缩包名称不能包含路径分隔符".into());
    }
    Ok(if name.to_ascii_lowercase().ends_with(".zip") {
        name.to_owned()
    } else {
        format!("{name}.zip")
    })
}

/// 递归收集一个目录：目录本身写一条 `xxx/` 空条目（保住空目录），文件记录绝对路径。
fn collect_walk(
    dir: &Path,
    arc: &str,
    items: &mut Vec<(String, Option<PathBuf>)>,
    counts: &mut (usize, usize),
) -> Result<(), String> {
    let prefix = arc.trim_end_matches('/');
    items.push((format!("{prefix}/"), None));
    counts.1 += 1;
    let mut rows: Vec<(String, PathBuf, bool)> = Vec::new();
    for entry in fs::read_dir(dir).map_err(|error| format!("读取目录失败: {error}"))? {
        let entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_symlink() {
            continue; // 不跟随符号链接，避免把实例外的文件打进包
        }
        rows.push((
            entry.file_name().to_string_lossy().into_owned(),
            entry.path(),
            kind.is_dir(),
        ));
    }
    rows.sort_by(|left, right| {
        left.0
            .to_lowercase()
            .cmp(&right.0.to_lowercase())
    });
    for (name, path, is_dir) in rows {
        let child = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if is_dir {
            collect_walk(&path, &child, items, counts)?;
        } else {
            items.push((child, Some(path)));
            counts.0 += 1;
        }
    }
    Ok(())
}

/// 把当前目录里勾选的若干文件/文件夹打成一个 zip，写到当前目录。
/// 返回 (zip 字节数, 文件数, 目录数, zip 相对路径)。
pub fn compress(
    root: &Path,
    dir: &str,
    names: &[String],
    out_raw: &str,
) -> Result<(u64, usize, usize, String), String> {
    let base = resolve(root, dir)?;
    if !base.is_dir() {
        return Err("当前路径不是目录".into());
    }
    if names.is_empty() {
        return Err("请先勾选要压缩的文件或文件夹".into());
    }
    let out_name = zip_name(out_raw)?;
    let out_relative = join_relative(dir, &out_name);
    let out_path = resolve(root, &out_relative)?;

    let mut items: Vec<(String, Option<PathBuf>)> = Vec::new();
    let mut counts = (0usize, 0usize);
    for name in names {
        safe_child(name)?;
        if name == &out_name {
            continue;
        }
        let relative = join_relative(dir, name);
        let source = resolve(root, &relative)?;
        if !source.exists() {
            return Err(format!("{name} 不存在"));
        }
        let kind = fs::symlink_metadata(&source)
            .map_err(|error| format!("读取 {name} 失败: {error}"))?;
        if kind.file_type().is_symlink() {
            continue;
        }
        if source.is_dir() {
            collect_walk(&source, name, &mut items, &mut counts)?;
        } else {
            items.push((name.clone(), Some(source)));
            counts.0 += 1;
        }
    }
    if items.is_empty() {
        return Err("没有可压缩的文件".into());
    }

    let mut total = 0u64;
    let mut largest = 0u64;
    for (_, path) in &items {
        if let Some(path) = path {
            let size = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            total += size;
            largest = largest.max(size);
        }
    }
    if total > 2 * 1024 * 1024 * 1024 {
        return Err("选中内容超过 2 GB，请分批压缩".into());
    }
    if largest > 512 * 1024 * 1024 {
        return Err("单个文件超过 512 MB，手机内存不足，请拆分后再压缩".into());
    }

    let file = fs::File::create(&out_path)
        .map_err(|error| format!("创建压缩包失败: {error}"))?;
    let mut writer = crate::zip::ZipWriter::new(file, true);
    for (arc, path) in &items {
        match path {
            Some(path) if *path != out_path => {
                let data = fs::read(path).map_err(|error| format!("读取 {arc} 失败: {error}"))?;
                writer.add(arc, &data)?;
            }
            Some(_) => {} // 压缩包自身，跳过
            None => writer.add(arc, b"")?,
        }
    }
    let file = writer.finish()?;
    let size = file
        .metadata()
        .map_err(|error| format!("读取压缩包大小失败: {error}"))?
        .len();
    Ok((size, counts.0, counts.1, out_relative))
}

/// 找出所有条目共有的最外层目录名（玩家在电脑上压缩整个文件夹时几乎必然有）。
pub fn common_first_segment(metas: &[crate::zip::ZipEntryMeta]) -> Option<String> {
    let mut first: Option<String> = None;
    let mut nested = 0usize;
    for meta in metas {
        let Some((head, rest)) = meta.name.split_once('/') else {
            return None;
        };
        match &first {
            None => first = Some(head.to_owned()),
            Some(existing) if existing != head => return None,
            _ => {}
        }
        if !rest.is_empty() {
            nested += 1;
        }
    }
    match first {
        Some(name) if !name.is_empty() && nested > 0 => Some(name),
        _ => None,
    }
}

/// 预览压缩包内条目（不写盘）。
pub fn archive_list(
    root: &Path,
    zip_relative: &str,
) -> Result<Vec<crate::zip::ZipEntryMeta>, String> {
    let path = resolve(root, zip_relative)?;
    if !path.is_file() {
        return Err("压缩包不存在或不是文件".into());
    }
    let mut file = fs::File::open(&path).map_err(|error| format!("打开压缩包失败: {error}"))?;
    let length = file
        .metadata()
        .map_err(|error| format!("读取压缩包大小失败: {error}"))?
        .len();
    crate::zip::archive_meta(&mut file, length)
}

/// 解压 zip 到指定目录。`target` 为空表示解压到 zip 所在目录；
/// `strip=true` 时自动去掉所有条目共有的最外层文件夹。
/// 返回 (文件数, 目录数, 写入字节, 目标目录, 是否剥离了外层)。
pub fn decompress(
    root: &Path,
    zip_relative: &str,
    target: &str,
    strip: bool,
) -> Result<(usize, usize, u64, String, bool), String> {
    let zip_path = resolve(root, zip_relative)?;
    if !zip_path.is_file() {
        return Err("压缩包不存在或不是文件".into());
    }
    let mut file = fs::File::open(&zip_path).map_err(|error| format!("打开压缩包失败: {error}"))?;
    let length = file
        .metadata()
        .map_err(|error| format!("读取压缩包大小失败: {error}"))?
        .len();
    let metas = crate::zip::archive_meta(&mut file, length)?;
    if metas.is_empty() {
        return Err("压缩包里没有任何文件".into());
    }

    let parent = zip_relative
        .rsplit_once('/')
        .map(|(head, _)| head)
        .unwrap_or("");
    let target_rel = if target.trim().is_empty() {
        parent.to_owned()
    } else {
        target.trim().to_owned()
    };
    let target_dir = resolve(root, &target_rel)?;
    fs::create_dir_all(&target_dir).map_err(|error| format!("创建目标目录失败: {error}"))?;

    let stripped_name = common_first_segment(&metas);
    let do_strip = strip && stripped_name.is_some();

    let mut files = 0usize;
    let mut dirs = 0usize;
    let mut written = 0u64;
    for meta in &metas {
        let mut name = meta.name.clone();
        if do_strip {
            match name.split_once('/') {
                Some((_, rest)) if !rest.is_empty() => name = rest.to_owned(),
                Some(_) => continue, // 被剥掉的外层目录条目本身
                None => {}
            }
        }
        if name.is_empty() {
            continue;
        }
        let is_dir = name.ends_with('/');
        let relative = join_relative(&target_rel, name.trim_end_matches('/'));
        let destination = resolve(root, &relative)?; // 二次 zip-slip 校验
        if is_dir {
            fs::create_dir_all(&destination)
                .map_err(|error| format!("创建目录 {relative} 失败: {error}"))?;
            dirs += 1;
            continue;
        }
        if meta.size as u64 > 512 * 1024 * 1024 {
            return Err(format!("条目 {name} 超过 512 MB，手机内存不足，请在电脑上解压后再上传"));
        }
        let data = crate::zip::extract_from(&mut file, meta)?;
        if let Some(parent_path) = destination.parent() {
            fs::create_dir_all(parent_path)
                .map_err(|error| format!("创建父目录失败: {error}"))?;
        }
        fs::write(&destination, &data)
            .map_err(|error| format!("写出 {relative} 失败: {error}"))?;
        files += 1;
        written += data.len() as u64;
    }
    Ok((files, dirs, written, target_rel, do_strip))
}

/// 下载：只返回路径与文件名，交给 `Response::file` 用文件流回传（零内存拷贝）。
pub fn download_path(root: &Path, relative: &str) -> Result<(PathBuf, String, u64), String> {
    let path = resolve(root, relative)?;
    if !path.is_file() {
        return Err("文件不存在或不是文件".into());
    }
    let metadata = fs::metadata(&path).map_err(|error| format!("读取文件失败: {error}"))?;
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "download.bin".to_owned());
    Ok((path, name, metadata.len()))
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
