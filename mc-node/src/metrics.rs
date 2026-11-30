//! 0.5.3：手机资源实时监测 —— 运行内存（RAM）与存储空间、节点/Java 进程内存。
//! 0.5.5：新增 CPU 占用（全核 / 每核 / 节点与 Java 子进程）。
//!
//! 零依赖实现：
//!   - CPU：读 /proc/stat 的累计 jiffies，与上一次采样做差分；进程级读
//!     /proc/<pid>/stat 的 utime+stime，同样差分后按「占单核百分比」折算；
//!   - RAM / Swap / 进程 RSS：直接读 /proc（Android 与 Linux 通用）；
//!   - 存储容量：Linux/Android 下用 statvfs（bionic 与 glibc 的 LP64 布局一致），
//!     其它平台（本机 Windows 调试编译）返回空数据，不影响其余接口。
//!
//! 面板前端每 3 秒轮询 GET /api/metrics，用进度条实时展示。

use crate::json::Json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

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

fn read_loadavg(root: &Path) -> String {
    read_loadavg_text(root)
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .take(3)
        .collect::<Vec<_>>()
        .join(" ")
}

#[allow(dead_code)]
fn read_loadavg_unused() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|text| {
            text.split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

/* ---------------- CPU ---------------- */

/// USER_HZ：/proc/<pid>/stat 里 utime/stime 的单位（Android 与桌面 Linux 均为 100）。
const USER_HZ: f64 = 100.0;

/// 一次 CPU 采样。差分需要「上一次」，所以放在静态变量里跨请求保存。
#[derive(Default, Clone)]
struct CpuSample {
    at_ms: u64,
    total: u64,
    idle: u64,
    /// 每核 (total, idle)，顺序与 /proc/stat 里 cpu0..cpuN 一致。
    cores: Vec<(u64, u64)>,
    /// pid -> 累计 jiffies（utime + stime）
    procs: BTreeMap<u32, u64>,
    /// 所有可见进程的 jiffies 合计，用于 /proc/stat 被 ROM 拦时的兜底估算。
    all_procs: BTreeMap<u32, u64>,
    /// Java 层镜像的 Android 系统 CPU 累计时间（纳秒）与 App 自身 CPU 时间（毫秒）。
    amt_ns: Option<u64>,
    app_ms: Option<u64>,
    /// /proc/pressure/cpu 的 some avg10（CPU 压力百分比），不是占用率。
    pressure: Option<f64>,
}

static CPU_PREV: Mutex<Option<CpuSample>> = Mutex::new(None);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 解析 /proc/stat 的一行 `cpu...`，返回 (total, idle)。
/// total 是所有字段之和，idle 取 idle + iowait（iowait 期间 CPU 实际空闲）。
fn parse_cpu_fields(rest: &str) -> Option<(u64, u64)> {
    let values: Vec<u64> = rest
        .split_whitespace()
        .filter_map(|value| value.parse::<u64>().ok())
        .collect();
    if values.len() < 4 {
        return None;
    }
    let total: u64 = values.iter().sum();
    let idle = values.get(3).copied().unwrap_or(0) + values.get(4).copied().unwrap_or(0);
    Some((total, idle))
}

/// 读一次 CPU 计数；失败原因原样带出去，别只显示「读取失败」四个字。
fn read_cpu_pair(root: &Path) -> Result<(u64, u64, Vec<(u64, u64)>), String> {
    // 0.6.8：部分定制 ROM 直接拒绝 App 读 /proc/stat（EACCES）。
    // App 的 Java 层会每秒把同一份内容镜像到节点目录，这里作为第二来源。
    let text = std::fs::read_to_string("/proc/stat")
        .or_else(|_| std::fs::read_to_string(root.join("cpu-stat.txt")))
        .map_err(|e| e.to_string())?;
    if text.starts_with("ERROR:") {
        return Err(text.trim().to_owned());
    }
    parse_cpu_stat(&text).ok_or_else(|| "内容格式无法识别".to_owned())
}

fn mirror_u64(root: &Path, name: &str) -> Option<u64> {
    let text = std::fs::read_to_string(root.join(name)).ok()?;
    if text.starts_with("ERROR:") {
        return None;
    }
    text.trim().parse().ok()
}

fn mirror_f64(root: &Path, name: &str) -> Option<f64> {
    let text = std::fs::read_to_string(root.join(name)).ok()?;
    if text.starts_with("ERROR:") {
        return None;
    }
    text.trim().parse().ok()
}

fn read_loadavg_text(root: &Path) -> String {
    std::fs::read_to_string("/proc/loadavg")
        .or_else(|_| std::fs::read_to_string(root.join("cpu-loadavg.txt")))
        .unwrap_or_default()
}

/// 从 /proc/stat 文本里解析，抽出来便于单测。
fn parse_cpu_stat(text: &str) -> Option<(u64, u64, Vec<(u64, u64)>)> {
    let mut overall: Option<(u64, u64)> = None;
    let mut cores: Vec<(u64, u64)> = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("cpu") else {
            if overall.is_some() {
                break; // cpu 行连续排在最前面，遇到 ints/ctxt 就可以停
            }
            continue;
        };
        if rest.starts_with(|c: char| c.is_ascii_digit()) {
            let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            if let Some(pair) = parse_cpu_fields(rest) {
                cores.push(pair);
            }
        } else if let Some(pair) = parse_cpu_fields(rest) {
            overall = Some(pair);
        }
    }
    let (total, idle) = overall?;
    Some((total, idle, cores))
}

/// /proc/<pid>/stat 的 utime + stime（jiffies）。comm 可能含空格与括号，
/// 所以从最后一个 ')' 之后开始数：state 是第 3 字段，utime 第 14、stime 第 15。
fn process_cpu_jiffies(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let close = text.rfind(')')?;
    let fields: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(utime.saturating_add(stime))
}

/// /proc/stat 读不到时（部分定制 ROM 会拦），退而从
/// /sys/devices/system/cpu/possible 或并行度拿核数。
fn detected_cores() -> usize {
    if let Ok(text) = std::fs::read_to_string("/sys/devices/system/cpu/possible") {
        // 形如 "0-7" 或 "0-3,5"
        let mut total = 0_usize;
        for part in text.trim().split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            match part.split_once('-') {
                Some((start, end)) => {
                    if let (Ok(start), Ok(end)) =
                        (start.parse::<usize>(), end.parse::<usize>())
                    {
                        total += end.saturating_sub(start) + 1;
                    }
                }
                None => total += 1,
            }
        }
        if total > 0 {
            return total;
        }
    }
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
}

/// 1 分钟负载均值（读不到返回 None）。
fn load_percent(root: &Path, cores: usize) -> Option<f64> {
    let text = read_loadavg_text(root);
    let first: f64 = text.split_whitespace().next()?.parse().ok()?;
    let cores = cores.max(1) as f64;
    Some(((first / cores) * 100.0).clamp(0.0, 100.0).round_then_one_decimal())
}

/// f64 保留一位小数（不引入第三方 crate）。
trait RoundOne {
    fn round_then_one_decimal(self) -> f64;
}

impl RoundOne for f64 {
    fn round_then_one_decimal(self) -> f64 {
        (self * 10.0).round() / 10.0
    }
}

/// 由差分算出百分比，保留一位小数。
fn ratio_percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        return 0.0;
    }
    (part as f64 * 1000.0 / whole as f64).round() / 10.0
}

/// 进程 CPU 百分比：占「单核」的比例（多线程可超过 100%，与 top 一致）。
fn proc_percent(delta_jiffies: u64, delta_ms: u64) -> f64 {
    if delta_ms == 0 {
        return 0.0;
    }
    let seconds = delta_ms as f64 / 1000.0;
    ((delta_jiffies as f64 / USER_HZ) / seconds * 1000.0).round() / 10.0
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

    // 节点自身与 Java 子进程（run-java）/ 引擎子进程的常驻内存与 CPU 累计时间。
    let self_pid = std::process::id();
    let node_rss = process_rss_bytes(self_pid).unwrap_or(0);
    let at = now_ms();
    let mut procs_now: BTreeMap<u32, u64> = BTreeMap::new();
    let mut all_procs_now: BTreeMap<u32, u64> = BTreeMap::new();
    if let Some(jiffies) = process_cpu_jiffies(self_pid) {
        procs_now.insert(self_pid, jiffies);
    }
    let mut java = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Ok(pid) = name.parse::<u32>() else { continue };
            if pid == self_pid {
                continue;
            }
            if let Some(jiffies) = process_cpu_jiffies(pid) {
                all_procs_now.insert(pid, jiffies);
            }
            let cmdline = proc_cmdline(pid);
            let is_java_child = cmdline.contains("run-java");
            let is_engine_child = !is_java_child && cmdline.contains("libmcnode.so");
            if !is_java_child && !is_engine_child {
                continue;
            }
            if let Some(jiffies) = process_cpu_jiffies(pid) {
                procs_now.insert(pid, jiffies);
            }
            if let Some(rss) = process_rss_bytes(pid) {
                java.push((pid, cmdline.trim().to_owned(), rss));
            }
        }
    }

    // ---- CPU：与上一次采样差分 ----
    // 0.6.7：真机上「一直测量中」通常是两个原因：
    //   1) 第一次请求还没有上一轮样本 → 原地补采一次（300ms），首屏就能出数；
    //   2) 部分 ROM 的 /proc/stat 计数器几秒内不动 → 不再卡在 ready=false，
    //      改用 loadavg 估算并标注来源，或明确显示 0% + 说明。
    let ((mut cpu_total, mut cpu_idle, mut cores_now), stat_error) = match read_cpu_pair(root) {
        Ok(value) => (value, None),
        Err(error) => ((0, 0, Vec::new()), Some(error)),
    };
    // 核数以 Java 层从手机 Runtime.availableProcessors() 拿到的为准，
    // /proc/stat 被 ROM 拦时它是最可靠的来源；没有镜像再退回 proc / 并行度。
    let mirror_cores = mirror_u64(root, "cpu-cores.txt")
        .filter(|value| *value > 0)
        .map(|value| value as usize);
    let cores = mirror_cores.unwrap_or_else(|| {
        if cores_now.is_empty() {
            detected_cores()
        } else {
            cores_now.len()
        }
    });
    let mut previous = CPU_PREV.lock().ok().and_then(|guard| guard.clone());
    let mut sample_at = at;
    // 首次采样或距上次超过 60 秒：原地补采一次，避免首屏永远「测量中」。
    if cpu_total > 0
        && (previous.is_none() || at.saturating_sub(previous.as_ref().unwrap().at_ms) > 60_000)
    {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let at2 = now_ms();
        if let Ok((total, idle, cores)) = read_cpu_pair(root) {
            previous = Some(CpuSample {
                at_ms: at,
                total: cpu_total,
                idle: cpu_idle,
                cores: cores_now.clone(),
                procs: procs_now.clone(),
                all_procs: all_procs_now.clone(),
                amt_ns: mirror_u64(root, "cpu-amt.txt"),
                app_ms: mirror_u64(root, "cpu-app.txt"),
                pressure: mirror_f64(root, "cpu-pressure.txt"),
            });
            cpu_total = total;
            cpu_idle = idle;
            cores_now = cores;
            sample_at = at2;
        }
    }

    let mut cpu_ready = false;
    let mut cpu_percent = 0.0_f64;
    let mut cpu_source = "stat";
    let mut cpu_note = String::new();
    let mut per_core: Vec<Json> = Vec::new();
    let mut proc_percent_map: BTreeMap<u32, f64> = BTreeMap::new();
    if let Some(prev) = previous.as_ref() {
        let delta_ms = sample_at.saturating_sub(prev.at_ms);
        if delta_ms >= 150 && cpu_total >= prev.total {
            cpu_ready = true;
            let delta_total = cpu_total - prev.total;
            let delta_idle = cpu_idle.saturating_sub(prev.idle).min(delta_total);
            if delta_total == 0 {
                // 计数器几秒内没动：别再显示「测量中」，改用负载估算或明确 0%。
                if let Some(percent) = load_percent(root, cores) {
                    cpu_source = "loadavg";
                    cpu_percent = percent;
                    cpu_note = "/proc/stat 计数器未变化，按负载估算".to_owned();
                } else {
                    cpu_note = "/proc/stat 计数器未变化（可能被 ROM 限制）".to_owned();
                }
            } else {
                cpu_percent = ratio_percent(delta_total - delta_idle, delta_total);
                for (index, (total, idle)) in cores_now.iter().enumerate() {
                    let Some((prev_total, prev_idle)) = prev.cores.get(index) else {
                        continue;
                    };
                    let core_total = total.saturating_sub(*prev_total);
                    if core_total == 0 {
                        continue;
                    }
                    let core_idle = idle.saturating_sub(*prev_idle).min(core_total);
                    per_core.push(crate::json! {
                        "core" => index,
                        "percent" => ratio_percent(core_total - core_idle, core_total),
                    });
                }
            }
            for (pid, jiffies) in procs_now.iter() {
                let delta = jiffies.saturating_sub(*prev.procs.get(pid).unwrap_or(jiffies));
                proc_percent_map.insert(*pid, proc_percent(delta, delta_ms));
            }
        } else {
            cpu_note = format!("采样间隔 {}ms 或计数器回退，等下一次采样", delta_ms);
        }
    }
    if cpu_total == 0 {
        // /proc/stat 完全读不到 → 用 1 分钟负载 / 核数估算，并标 source=loadavg。
        if let Some(percent) = load_percent(root, cores) {
            cpu_source = "loadavg";
            cpu_percent = percent;
            cpu_ready = true;
            cpu_note = "无法读取 /proc/stat，按负载估算".to_owned();
        } else {
            cpu_source = "none";
            cpu_note = "无法读取 /proc/stat 与 /proc/loadavg".to_owned();
        }
    }
    // 0.6.8：上面两个都拿不到时，按「可见进程 jiffies 之和 / 总核数容量」估算。
    // 这不需要读聚合的 /proc/stat，只要 /proc/<pid>/stat 对 App 可见即可。
    if cpu_source == "none" && all_procs_now.len() >= 2 {
        if let Some(prev) = previous.as_ref() {
            if !prev.all_procs.is_empty() {
                let delta_ms = sample_at.saturating_sub(prev.at_ms);
                if delta_ms >= 150 {
                    let busy_now: u64 = all_procs_now.values().sum();
                    let busy_prev: u64 = prev.all_procs.values().sum();
                    let busy_delta = busy_now.saturating_sub(busy_prev);
                    let capacity = cores as f64 * USER_HZ * (delta_ms as f64 / 1000.0);
                    if capacity > 0.0 {
                        cpu_percent = ((busy_delta as f64 / capacity) * 1000.0).round() / 10.0;
                        cpu_percent = cpu_percent.clamp(0.0, 100.0);
                        cpu_source = "procs";
                        cpu_ready = true;
                        cpu_note = format!(
                            "按 {} 个可见进程合计估算（/proc/stat 被拦）",
                            all_procs_now.len()
                        );
                    }
                }
            }
        }
        if cpu_source == "none" {
            cpu_note.push_str("；正在采集进程样本，下一次刷新即可出数");
        }
    }
    // 0.7.3：系统级 /proc 全被 ROM 拦住时，继续试三个不依赖 /proc/stat 的来源。
    if cpu_source == "none" || cpu_source == "procs" {
        let more_cores = cores;
        let amt_now = mirror_u64(root, "cpu-amt.txt");
        let app_now = mirror_u64(root, "cpu-app.txt");
        let pressure = mirror_f64(root, "cpu-pressure.txt");
        if let Some(prev) = previous.as_ref() {
            let delta_ms = sample_at.saturating_sub(prev.at_ms);
            if delta_ms >= 150 {
                // Android 系统接口给的是系统累计 CPU 时间（纳秒），差分除以总核容量。
                if let (Some(now), Some(before)) = (amt_now, prev.amt_ns) {
                    if now > before {
                        let capacity = more_cores as u128 * 1_000_000u128 * delta_ms as u128;
                        if capacity > 0 {
                            cpu_percent = ((now - before) as f64 / capacity as f64 * 1000.0).round() / 10.0;
                            cpu_percent = cpu_percent.clamp(0.0, 100.0);
                            cpu_source = "system";
                            cpu_ready = true;
                            cpu_note = "通过 Android 系统接口取 CPU 时间估算".to_owned();
                        }
                    }
                }
                if cpu_source == "none" || cpu_source == "procs" {
                    // App 自身进程 CPU（单核口径），至少有个数可看。
                    if let (Some(now), Some(before)) = (app_now, prev.app_ms) {
                        if now > before {
                            cpu_percent = ((now - before) as f64 / delta_ms as f64 * 1000.0).round() / 10.0;
                            cpu_source = "app";
                            cpu_ready = true;
                            cpu_note = "系统 CPU 被 ROM 限制，显示 App 进程 CPU（单核）".to_owned();
                        }
                    }
                }
            }
        }
        if cpu_source == "none" || cpu_source == "procs" {
            if let Some(value) = pressure {
                cpu_percent = value.clamp(0.0, 100.0);
                cpu_source = "pressure";
                cpu_ready = true;
                cpu_note = "CPU 压力 some avg10（非占用率）".to_owned();
            }
        }
        if cpu_source == "none" {
            cpu_note = "该 ROM 禁止 App 读取 CPU 数据（/proc 与系统接口均不可用）".to_owned();
        }
    }
    if let Ok(mut guard) = CPU_PREV.lock() {
        *guard = Some(CpuSample {
            at_ms: sample_at,
            total: cpu_total,
            idle: cpu_idle,
            cores: cores_now.clone(),
            procs: procs_now.clone(),
            all_procs: all_procs_now.clone(),
            amt_ns: mirror_u64(root, "cpu-amt.txt"),
            app_ms: mirror_u64(root, "cpu-app.txt"),
            pressure: mirror_f64(root, "cpu-pressure.txt"),
        });
    }

    let node_cpu = proc_percent_map.get(&self_pid).copied().unwrap_or(0.0);
    let java_cpu: f64 = java
        .iter()
        .map(|(pid, _, _)| proc_percent_map.get(pid).copied().unwrap_or(0.0))
        .sum();

    let java_total: u64 = java.iter().map(|(_, _, rss)| rss).sum();
    let java_entries: Vec<Json> = java
        .iter()
        .take(16)
        .map(|(pid, cmdline, rss)| {
            crate::json! {
                "pid" => *pid,
                "rss" => *rss,
                "cpu" => proc_percent_map.get(pid).copied().unwrap_or(0.0),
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
        "loadavg" => read_loadavg(root),
        "cpu" => crate::json! {
            // ready=false 表示这是第一次采样（还没有上一轮可做差），前端显示「测量中」。
            "ready" => cpu_ready,
            "percent" => cpu_percent,
            "cores" => cores as u64,
            // stat=实测 / loadavg=按负载估算 / none=两个都读不到
            "source" => cpu_source,
            "error" => stat_error.unwrap_or_default(),
            "note" => cpu_note.as_str(),
            "stat_total" => cpu_total,
            "proc_visible" => all_procs_now.len() as u64,
            "node_percent" => node_cpu,
            "java_percent" => java_cpu,
            "per_core" => Json::Arr(per_core),
        },
        "storage" => Json::Arr(storage),
        "process" => crate::json! {
            "node_pid" => self_pid,
            "node_rss" => node_rss,
            "java_total_rss" => java_total,
            "java" => Json::Arr(java_entries),
        },
    }
}
