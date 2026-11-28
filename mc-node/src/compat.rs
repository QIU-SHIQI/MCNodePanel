//! 0.5.0：Android / bionic 兼容层。
//!
//! 真机日志（0.4.3）里服务器其实已经 `Done (1.258s)` 并监听端口，但随后：
//!   - JNA / sqlite-jdbc / spark async-profiler 自带的 native .so 是 glibc 编译的，
//!     DT_NEEDED 写 `libc.so.6` / `libm.so.6` / `libdl.so.2`，Android bionic 只有
//!     `libc.so` / `libm.so` / `libdl.so` → `dlopen failed: library "libc.so.6" not found`。
//!   - EasyAuth 因 SQLite 原生库加载失败，直接 `Couldn't connect to database.
//!     Stopping server` 调用 System.exit，把刚启动的服务器关掉。
//!   - 精简 JRE 没有 cacerts，authlib 服务发现报 `trustAnchors parameter must be non-empty`。
//!
//! 本模块负责前两条里能在文件层面修的部分；cacerts 由 App 首启释放，
//! JVM 参数由 jvm.rs 注入。

use crate::json::Json;
use std::fs;
use std::io::{Read, Seek, Write};
use std::path::Path;

/// 会导致「启动成功后立刻主动停服」的已知 Mod 关键字。
/// 这些都是依赖 glibc 原生库、在 bionic 上必然失败且会调 System.exit 的模组，
/// 隔离后服务器本体与其它 Mod 全部正常。玩家可以随时还原。
const FATAL_MOD_MARKERS: [&str; 3] = ["easyauth", "authme", "sqlite-auth"];

/// 玩家在 mods/ 里放这个文件即关闭自动隔离。
const COMPAT_DISABLED_FLAG: &str = ".mcnode-compat-off";
/// 被隔离的 Mod 清单（纯文本，一行一个文件名）。
const ISOLATED_LIST: &str = ".mcnode-isolated.txt";
const ISOLATED_DIR: &str = "mods-disabled";

/// 等长 SONAME 替换表：新名字必须和旧名字**一样长**，不足补 \0。
/// 这样不需要重排 ELF 的 .dynstr，直接在原字节上覆盖即可。
const SONAME_PATCHES: [(&[u8], &[u8]); 5] = [
    (b"libc.so.6\0", b"libc.so\0\0\0\0"),
    (b"libm.so.6\0", b"libm.so\0\0\0\0"),
    (b"libdl.so.2\0", b"libdl.so\0\0\0\0"),
    (b"libpthread.so.0\0", b"libc.so\0\0\0\0\0\0\0\0\0"),
    (b"librt.so.1\0", b"libc.so\0\0\0\0"),
];

/// 启动前的完整兼容准备，返回要写进控制台的说明。
pub fn prepare_instance(dir: &Path) -> Vec<String> {
    let mut notes = Vec::new();
    notes.push("Android 兼容层：bionic/glibc SONAME 别名与原生库补丁已就绪。".to_owned());

    let patched = patch_instance(dir);
    if patched > 0 {
        notes.push(format!(
            "已对 {patched} 个原生库做 glibc→bionic SONAME 等长补丁（libc.so.6→libc.so 等）。"
        ));
    }

    if auto_isolate_enabled(dir) {
        let isolated = isolate_fatal_mods(dir);
        if !isolated.is_empty() {
            notes.push(format!(
                "已临时隔离 {} 个在 Android 上会主动停服的 Mod：{}。\n\
                 原因：它们的 SQLite / JNA 原生库按 glibc 编译，bionic 无法加载，\n\
                 加载失败后 Mod 会直接调用 System.exit 关闭刚启动的服务器。\n\
                 原文件保留在 {ISOLATED_DIR}/，可在实例卡片点「兼容修复」一键还原，\n\
                 或在 mods/ 新建 {COMPAT_DISABLED_FLAG} 关闭自动隔离。",
                isolated.len(),
                isolated.join("、")
            ));
        }
    } else {
        notes.push(format!(
            "检测到 {COMPAT_DISABLED_FLAG}，已跳过问题 Mod 自动隔离（服务器仍可能因 Mod 停服而反复重启）。"
        ));
    }
    notes
}

fn auto_isolate_enabled(dir: &Path) -> bool {
    !dir.join("mods").join(COMPAT_DISABLED_FLAG).is_file()
}

/// 把已知会停服的 Mod 从 mods/ 移到 mods-disabled/，返回被移动的文件名。
pub fn isolate_fatal_mods(dir: &Path) -> Vec<String> {
    let mods = dir.join("mods");
    let Ok(entries) = fs::read_dir(&mods) else {
        return Vec::new();
    };
    let mut moved = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".jar") || !FATAL_MOD_MARKERS.iter().any(|m| lower.contains(m)) {
            continue;
        }
        let target_dir = dir.join(ISOLATED_DIR);
        if fs::create_dir_all(&target_dir).is_err() {
            continue;
        }
        let target = target_dir.join(&name);
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        if fs::rename(&path, &target).is_ok() {
            moved.push(name);
        }
    }
    if !moved.is_empty() {
        let list = dir.join(ISOLATED_DIR).join(ISOLATED_LIST);
        let mut existing = fs::read_to_string(&list).unwrap_or_default();
        for name in &moved {
            if !existing.lines().any(|line| line == name) {
                existing.push_str(name);
                existing.push('\n');
            }
        }
        let _ = fs::write(list, existing);
    }
    moved
}

/// 还原所有被自动隔离的 Mod。
pub fn restore_mods(dir: &Path) -> Vec<String> {
    let disabled = dir.join(ISOLATED_DIR);
    let list = disabled.join(ISOLATED_LIST);
    let Ok(text) = fs::read_to_string(&list) else {
        return Vec::new();
    };
    let mods = dir.join("mods");
    let _ = fs::create_dir_all(&mods);
    let mut restored = Vec::new();
    for name in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let from = disabled.join(name);
        if !from.is_file() {
            continue;
        }
        let to = mods.join(name);
        if to.exists() {
            let _ = fs::remove_file(&to);
        }
        if fs::rename(&from, &to).is_ok() {
            restored.push(name.to_owned());
        }
    }
    let _ = fs::remove_file(&list);
    restored
}

/// 设置自动隔离开关；返回是否启用。
pub fn set_auto_isolate(dir: &Path, enabled: bool) -> Result<bool, String> {
    let mods = dir.join("mods");
    fs::create_dir_all(&mods).map_err(|e| e.to_string())?;
    let flag = mods.join(COMPAT_DISABLED_FLAG);
    if enabled {
        if flag.exists() {
            fs::remove_file(&flag).map_err(|e| e.to_string())?;
        }
    } else {
        fs::write(&flag, "MC Node: 关闭 Android 问题 Mod 自动隔离\n")
            .map_err(|e| e.to_string())?;
    }
    Ok(enabled)
}

/// 兼容状态（面板「兼容修复」抽屉）。
pub fn status(dir: &Path) -> Json {
    let disabled = dir.join(ISOLATED_DIR);
    let list = fs::read_to_string(disabled.join(ISOLATED_LIST)).unwrap_or_default();
    let isolated: Vec<Json> = list
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| Json::Str(s.to_owned()))
        .collect();
    crate::json! {
        "auto_isolate" => auto_isolate_enabled(dir),
        "isolated_count" => isolated.len(),
        "isolated" => Json::Arr(isolated),
        "isolated_dir" => ISOLATED_DIR,
        "flag_file" => format!("mods/{COMPAT_DISABLED_FLAG}"),
    }
}

/// 扫描实例目录里已解压的 native .so，做等长 SONAME 补丁。
///
/// Mod 首次启动才会把 .so 从 jar 解压到 `tmp/`、`.cache/JNA/temp/`、
/// `config/spark/tmp/`，因此每次启动与自动重启前都要跑一次；
/// 第二次重启时这些文件已经存在，补丁即可生效。
pub fn patch_instance(dir: &Path) -> usize {
    let mut total = 0;
    for relative in ["tmp", ".cache", "config", "mods", "libraries"] {
        total += patch_tree(&dir.join(relative), 0);
    }
    total
}

fn patch_tree(root: &Path, depth: usize) -> usize {
    if depth > 4 || !root.is_dir() {
        return 0;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut patched = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            patched += patch_tree(&path, depth + 1);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let lower = name.to_ascii_lowercase();
        // 只看可能装 native 库的文件名，避免把几十 MB 的 jar / 存档读进内存。
        if !lower.contains(".so")
            && !lower.ends_with(".tmp")
            && !lower.contains("jna")
            && !lower.contains("sqlite")
            && !lower.contains("profiler")
        {
            continue;
        }
        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() > 64 * 1024 * 1024 {
                continue;
            }
        }
        if patch_elf(&path) {
            patched += 1;
        }
    }
    patched
}

/// 原地覆盖 .dynstr 中的 glibc SONAME 字符串。返回是否真的改动了文件。
fn patch_elf(path: &Path) -> bool {
    let Ok(mut file) = fs::OpenOptions::new().read(true).write(true).open(path) else {
        return false;
    };
    let mut data = Vec::new();
    if file.read_to_end(&mut data).is_err() || data.len() < 8 || &data[0..4] != b"\x7fELF" {
        return false;
    }
    let mut changed = false;
    let mut output = data.clone();
    for (old, new) in SONAME_PATCHES {
        if old.len() != new.len() {
            continue;
        }
        let mut start = 0;
        while let Some(index) = find_subslice(&data, old, start) {
            output[index..index + old.len()].copy_from_slice(new);
            changed = true;
            start = index + old.len();
        }
    }
    if !changed {
        return false;
    }
    if file.seek(std::io::SeekFrom::Start(0)).is_err() {
        return false;
    }
    if file.write_all(&output).is_err() {
        return false;
    }
    let _ = file.flush();
    true
}

fn find_subslice(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= haystack.len() || haystack.len() < needle.len() {
        return None;
    }
    (from..=haystack.len() - needle.len())
        .find(|&i| &haystack[i..i + needle.len()] == needle)
}
