//! 0.5.3：手机资源实时监测 —— 运行内存（RAM）与存储空间、节点/Java 进程内存。
//!
//! 零依赖实现：
//!   - RAM / Swap / 进程 RSS：直接读 /proc（Android 与 Linux 通用）；
//!   - 存储容量：Linux/Android 下用 statvfs（bionic 与 glibc 的 LP64 布局一致），
//!     其它平台（本机 Windows 调试编译）返回空数据，不影响其余接口。
//!
//! 面板前端每 3 秒轮询 GET /api/metrics，用进度条实时展示。

use crate::json::Json;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod statvfs_ffi {
    use std::os::raw::c_char;

    /// bionic / glibc LP64 的 struct statvfs 布局（aarch64 上 unsigned long = 8 字节）。
    #[repr(C)]
    pub struct StatVfs {
        pub f_bsize: u64,
        pub f_frsize: u64,
        pub f_blocks: u64,
        pub f_bfree: u64,
        pub f_bavail: u64,
        pub f_files: u64,
        pub f_ffree: u64,
        pub f_favail: u64,
        pub f_fsid: u64,
        pub f_flag: u64,
        pub f_namemax: u64,
        pub f_spare: [u32; 6],
    }

    extern "C" {
        pub fn statvfs(path: *const c_char, buf: *mut StatVfs) -> i32;
    }
}

/// (total_bytes, free_bytes, available_bytes)
#[cfg(unix)]
fn statvfs_bytes(path: &Path) -> Option<(u64, u64, u64)> {
    let text = std::ffi::CString::new(path.display().to_string()).ok()?;
    let mut stats = statvfs_ffi::StatVfs {
        f_bsize: 0,
        f_frsize: 0,
        f_blocks: 0,
        f_bfree: 0,
        f_bavail: 0,
        f_files: 0,
        f_ffree: 0,
        f_favail: 0,
        f_fsid: 0,
        f_flag: 0,
        f_namemax: 0,
        f_spare: [0; 6],
    };
    let code = unsafe { statvfs_ffi::statvfs(text.as_ptr(), &mut stats) };
    if code != 0 || stats.f_frsize == 0 {
        return None;
    }
    let unit = stats.f_frsize;
    Some((
        stats.f_blocks.saturating_mul(unit),
        stats.f_bfree.saturating_mul(unit),
        stats.f_bavail.saturating_mul(unit),
    ))
}

#[cfg(not(unix))]
fn statvfs_bytes(_path: &Path) -> Option<(u64, u64, u64)> {
    None
}

/// 读 /proc/meminfo 的指定键（单位 kB）。
fn meminfo_key(content: &str, key: &str) -> Option<u64> {
    for line in content.lines() {
        let line = line.trim_start();
        if let Some(rest) = line.strip_prefix(key) {
            let rest = rest.trim_start();
            let number: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            return number.parse::<u64>().ok().map(|kb| kb * 1024);
        }
    }
    None
}

/// /proc/<pid>/status 的 VmRSS（kB）。
fn process_rss_bytes(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let rss_kb = meminfo_key(&text, "VmRSS:")?;
    Some(rss_kb)
}

fn proc_cmdline(pid: u32) -> String {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|bytes| {
            bytes
                .split(|b| *b == 0)
                .filter(|part| !part.is_empty())
                .map(|part| String::from_utf8_lossy(part).into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

fn read_loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|text| {
            text.split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

/// 一个存储位置的容量信息。
fn storage_entry(label: &str, path: &Path) -> Option<Json> {
    let (total, free, available) = statvfs_bytes(path)?;
    let used = total.saturating_sub(free);
    let percent = if total > 0 {
        (used as f64 / total as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };
    Some(crate::json! {
        "label" => label,
        "path" => path.display().to_string(),
        "total" => total,
        "free" => free,
        "available" => available,
        "used" => used,
        "percent" => percent,
    })
}

/// 实时指标快照。`root` 是节点根目录（实例与 JRE 都在它下面）。
pub fn snapshot(root: &Path) -> Json {
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mem_total = meminfo_key(&meminfo, "MemTotal:").unwrap_or(0);
    let mem_available = meminfo_key(&meminfo, "MemAvailable:")
        .or_else(|| {
            // 老内核没有 MemAvailable，按 MemFree + Buffers + Cached 估算。
            let free = meminfo_key(&meminfo, "MemFree:").unwrap_or(0);
            let buffers = meminfo_key(&meminfo, "Buffers:").unwrap_or(0);
            let cached = meminfo_key(&meminfo, "Cached:").unwrap_or(0);
            let value = free + buffers + cached;
            if value > 0 { Some(value) } else { None }
        })
        .unwrap_or(0);
    let mem_used = mem_total.saturating_sub(mem_available);
    let swap_total = meminfo_key(&meminfo, "SwapTotal:").unwrap_or(0);
    let swap_free = meminfo_key(&meminfo, "SwapFree:").unwrap_or(0);
    let ram_percent = if mem_total > 0 {
        (mem_used as f64 / mem_total as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };

    // 节点自身与 Java 子进程（run-java）/ 引擎子进程的常驻内存。
    let self_pid = std::process::id();
    let node_rss = process_rss_bytes(self_pid).unwrap_or(0);
    let mut java = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Ok(pid) = name.parse::<u32>() else { continue };
            if pid == self_pid {
                continue;
            }
            let cmdline = proc_cmdline(pid);
            let is_java_child = cmdline.contains("run-java");
            let is_engine_child = !is_java_child && cmdline.contains("libmcnode.so");
            if !is_java_child && !is_engine_child {
                continue;
            }
            if let Some(rss) = process_rss_bytes(pid) {
                java.push((pid, cmdline.trim().to_owned(), rss));
            }
        }
    }
    let java_total: u64 = java.iter().map(|(_, _, rss)| rss).sum();
    let java_entries: Vec<Json> = java
        .iter()
        .take(16)
        .map(|(pid, cmdline, rss)| {
            crate::json! {
                "pid" => *pid,
                "rss" => *rss,
                "cmd" => cmdline.chars().take(120).collect::<String>(),
            }
        })
        .collect();

    // 存储位置：节点数据目录 + 手机共享存储（存在且是不同挂载点时才列出）。
    let mut storage: Vec<Json> = Vec::new();
    if let Some(entry) = storage_entry("节点数据目录", root) {
        storage.push(entry);
    }
    for (label, path) in [
        ("手机共享存储", PathBuf::from("/storage/emulated/0")),
        ("SD 卡", PathBuf::from("/storage/emulated/1")),
    ] {
        if !path.is_dir() {
            continue;
        }
        // 与节点根目录同一块分区就不再重复展示。
        if let (Some((root_total, _, _)), Some(entry)) = (statvfs_bytes(root), storage_entry(label, &path)) {
            let Json::Obj(object) = &entry else { continue };
            let same = object
                .get("total")
                .and_then(Json::as_u64)
                .map(|total| total == root_total)
                .unwrap_or(false);
            if same {
                continue;
            }
        }
        if let Some(entry) = storage_entry(label, &path) {
            storage.push(entry);
        }
    }

    crate::json! {
        "ok" => true,
        "ram" => crate::json! {
            "total" => mem_total,
            "used" => mem_used,
            "available" => mem_available,
            "percent" => ram_percent,
        },
        "swap" => crate::json! {
            "total" => swap_total,
            "free" => swap_free,
        },
        "loadavg" => read_loadavg(),
        "storage" => Json::Arr(storage),
        "process" => crate::json! {
            "node_pid" => self_pid,
            "node_rss" => node_rss,
            "java_total_rss" => java_total,
            "java" => Json::Arr(java_entries),
        },
    }
}
