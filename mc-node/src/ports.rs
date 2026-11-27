//! 端口工具：随机摇号 + 占用探测（零外部依赖，仅标准库）。
//!
//! 面板新建实例时不再固定从 25565 往上递增，而是先在区间里随机摇一个当前没被
//! 占用的端口，避免多实例（或多台设备同一局域网）撞车；用户的机器上已经有其它
//! 程序占了某个端口时，也能自动跳过。

use std::net::{TcpListener, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// splitmix64：用时间 + 进程号 + 自增计数混出一个随机数，
/// 不引入 rand 依赖，也避免用固定种子导致同一秒内多实例端口相同。
fn next_rand() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|span| span.as_nanos() as u64)
        .unwrap_or(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let seed = nanos
        ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ count.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 闭区间 [min, max] 内的随机端口号。
pub fn random_port(min: u16, max: u16) -> u16 {
    if max <= min {
        return min;
    }
    let span = (max - min) as u64 + 1;
    (min as u64 + next_rand() % span) as u16
}

/// TCP 端口是否可绑定（false 表示已被占用）。
pub fn tcp_free(port: u16) -> bool {
    TcpListener::bind(("0.0.0.0", port)).is_ok()
}

/// UDP 端口是否可绑定（false 表示已被占用）。
pub fn udp_free(port: u16) -> bool {
    UdpSocket::bind(("0.0.0.0", port)).is_ok()
}
