//! 0.2.4 实例控制台：真实接管服务端子进程的 stdout / stderr / stdin。
//!
//! 启动实例时把三条管道交给本模块：两个后台线程按行读取进程输出写入环形缓冲，
//! 面板用 `since=<seq>` 增量拉取；输入框内容经同一条 stdin 管道真正写回进程。
//! 每个实例持有自己的 `Arc<Mutex<Console>>`，句柄随实例走，不会串到别的实例。
//!
//! 缓冲固定 `CAPACITY` 行（远超面板要求的 500 行），超出后被挤出的行数记在
//! `dropped` 里，面板会显示"已滚动丢弃 N 行"，避免误以为日志不完整。

use crate::json::Json;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

/// 环形缓冲容量。面板要求至少保留 500 行，这里留到 800 行。
pub const CAPACITY: usize = 800;

/// 单行最大字符数：服务端偶尔会打印超长行（如完整 NBT 转储），做截断保护。
const MAX_LINE_CHARS: usize = 4000;

pub struct Entry {
    pub seq: u64,
    pub stream: &'static str,
    pub text: String,
}

pub struct Console {
    lines: VecDeque<Entry>,
    seq: u64,
    dropped: u64,
    /// 0.2.8 起为多态写端：子进程是 ChildStdin，Fabric 引擎是同进程 JVM 的 socket 写端。
    stdin: Option<Box<dyn Write + Send>>,
    log: Option<File>,
    /// stopped：未运行 / running：进程在跑 / exited：进程已退出
    phase: &'static str,
    exit_code: Option<i32>,
    pid: Option<u32>,
    /// 仍打开的读取管道数量（stdout、stderr 各一），归零即进程输出结束。
    open_pipes: usize,
}

/// 取锁：即使之前有线程 panic 导致锁中毒，也继续用里面的数据，不让控制台卡死。
pub fn handle<'a>(shared: &'a Arc<Mutex<Console>>) -> MutexGuard<'a, Console> {
    match shared.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

impl Console {
    pub fn shared() -> Arc<Mutex<Console>> {
        Arc::new(Mutex::new(Console {
            lines: VecDeque::new(),
            seq: 0,
            dropped: 0,
            stdin: None,
            log: None,
            phase: "stopped",
            exit_code: None,
            pid: None,
            open_pipes: 0,
        }))
    }

    fn store(&mut self, stream: &'static str, text: String, persist: bool) {
        if persist {
            if let Some(file) = self.log.as_mut() {
                let _ = file.write_all(text.as_bytes());
                let _ = file.write_all(b"\n");
                let _ = file.flush();
            }
        }
        self.seq += 1;
        self.lines.push_back(Entry {
            seq: self.seq,
            stream,
            text,
        });
        while self.lines.len() > CAPACITY {
            self.lines.pop_front();
            self.dropped += 1;
        }
    }

    /// 写入一行。`stream`：out / err / in / sys。
    pub fn push(&mut self, stream: &'static str, text: impl Into<String>) {
        self.store(stream, text.into(), true);
    }

    /// 回放上次运行的历史日志：只进环形缓冲，不再写回日志文件。
    pub fn replay(&mut self, stream: &'static str, lines: &[&str]) {
        for line in lines {
            self.store(stream, (*line).to_owned(), false);
        }
    }

    /// 清空当前缓冲（不影响正在运行的进程），返回清空后的最新序号。
    pub fn clear(&mut self) -> u64 {
        self.dropped += self.lines.len() as u64;
        self.lines.clear();
        self.push("sys", "控制台缓冲区已清空（进程仍在运行，新输出会继续追加）");
        self.seq
    }

    /// 增量快照：只返回 seq > since 的行；limit 为 0 表示不限制。
    pub fn snapshot(&self, since: u64, limit: usize) -> Json {
        let pending = self.lines.iter().filter(|entry| entry.seq > since).count();
        let skip = if limit > 0 && pending > limit {
            pending - limit
        } else {
            0
        };
        let mut lines: Vec<Json> = Vec::new();
        let mut last_seq = since;
        for (index, entry) in self
            .lines
            .iter()
            .filter(|entry| entry.seq > since)
            .enumerate()
        {
            if index < skip {
                continue;
            }
            lines.push(crate::json! {
                "seq" => entry.seq,
                "stream" => entry.stream,
                "text" => entry.text.as_str(),
            });
            last_seq = entry.seq;
        }
        crate::json! {
            "phase" => self.phase,
            "running" => self.phase == "running",
            // 0.5.0：控制台是「面板会话」，不是进程管道。进程退出后会话仍然在线：
            // 环形缓冲、seq 游标、前端轮询全部保留，自动重启或手动启动会无缝续上。
            "connected" => true,
            "process_alive" => self.phase == "running",
            "exit_code" => match self.exit_code { Some(code) => Json::from(code), None => Json::Null },
            "pid" => match self.pid { Some(pid) => Json::from(pid), None => Json::Null },
            "seq" => last_seq,
            "latest" => self.seq,
            "dropped" => self.dropped,
            "capacity" => CAPACITY,
            "lines" => Json::Arr(lines),
        }
    }

    /// 把一行命令真实写进进程 stdin，并本地回显。
    pub fn command(&mut self, line: &str) -> Result<Json, String> {
        let text = line
            .trim_end_matches(|c| c == '\r' || c == '\n')
            .to_owned();
        if text.trim().is_empty() {
            return Err("命令不能为空".into());
        }
        let phase = self.phase;
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(if phase == "running" {
                "控制台尚未连上进程 stdin，请稍后重试".to_owned()
            } else {
                "实例未运行，命令无法发送".to_owned()
            });
        };
        stdin
            .write_all(text.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .map_err(|error| format!("写入进程 stdin 失败：{error}"))?;
        self.push("in", format!("> {text}"));
        Ok(crate::json! {
            "ok" => true,
            "seq" => self.seq,
            "command" => text,
        })
    }

    /// 进程确认退出（stop / 状态轮询发现 try_wait 有结果）。
    /// 0.5.0：只清进程相关句柄，控制台缓冲与会话保持不变。
    pub fn mark_exited(&mut self, code: Option<i32>) {
        self.stdin = None;
        self.log = None;
        self.pid = None;
        if self.phase != "running" {
            self.exit_code = code;
            return;
        }
        self.phase = "exited";
        self.open_pipes = 0;
        self.exit_code = code;
        let text = match code {
            Some(code) => format!("进程已退出（exit code {code}），控制台会话保持在线"),
            None => "进程已退出，控制台会话保持在线".to_owned(),
        };
        self.push("sys", text);
        self.push(
            "sys",
            "进程守护已接管：若这是意外退出会自动重启；也可直接点「启动」重新开服。",
        );
    }

    fn pipe_closed(&mut self) {
        self.open_pipes = self.open_pipes.saturating_sub(1);
        if self.open_pipes == 0 && self.phase == "running" {
            self.phase = "exited";
            self.stdin = None;
            self.log = None;
            self.pid = None;
            self.push("sys", "stdout / stderr 已全部关闭，服务端进程已结束（控制台会话保持在线）".to_owned());
        }
    }
}

/// 把刚 spawn 出来的进程三条管道交给控制台，随后由后台线程持续采集。
pub fn attach(
    shared: &Arc<Mutex<Console>>,
    pid: u32,
    stdin: ChildStdin,
    stdout: ChildStdout,
    stderr: ChildStderr,
    log: Option<File>,
) {
    {
        let mut console = handle(shared);
        console.stdin = Some(Box::new(stdin));
        console.log = log;
        console.phase = "running";
        console.exit_code = None;
        console.pid = Some(pid);
        console.open_pipes = 2;
        console.push(
            "sys",
            format!("控制台已连接：pid {pid}，开始实时采集 stdout / stderr（环形缓冲 {CAPACITY} 行）"),
        );
    }
    let out_shared = Arc::clone(shared);
    thread::spawn(move || pump(stdout, "out", out_shared));
    let err_shared = Arc::clone(shared);
    thread::spawn(move || pump(stderr, "err", err_shared));
}

fn pump<S: Read>(source: S, stream: &'static str, shared: Arc<Mutex<Console>>) {
    let mut reader = BufReader::new(source);
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => break,
            Ok(_) => {
                let text = clean(&String::from_utf8_lossy(&buffer));
                handle(&shared).push(stream, text);
            }
            Err(error) => {
                handle(&shared).push("sys", format!("读取 {stream} 管道失败：{error}"));
                break;
            }
        }
    }
    handle(&shared).pipe_closed();
}

/// 去掉 ANSI 颜色控制符与行尾换行，转义序列进浏览器 `pre` 只会变成乱码。
fn clean(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if let Some(kind) = chars.next() {
                if kind == '[' {
                    for mark in chars.by_ref() {
                        if mark.is_ascii_alphabetic() {
                            break;
                        }
                    }
                } else if kind == ']' {
                    for mark in chars.by_ref() {
                        if mark == '\u{7}' {
                            break;
                        }
                    }
                }
            }
            continue;
        }
        if c == '\r' || c == '\n' {
            continue;
        }
        if c == '\t' {
            out.push_str("    ");
            continue;
        }
        out.push(c);
    }
    if out.chars().count() > MAX_LINE_CHARS {
        let cut: String = out.chars().take(MAX_LINE_CHARS).collect();
        return format!("{cut} …（本行过长已截断）");
    }
    out
}
