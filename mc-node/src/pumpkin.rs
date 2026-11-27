//! Pumpkin 26.3 `pumpkin.toml` 全量图形化配置的底层实现（零外部依赖）。
//!
//! 三件事：
//! 1. `SECTIONS` 静态表：描述官方默认配置里的每一个节和每一个键（类型、中文标签、
//!    一行说明、默认值、枚举项、数值范围），前端据此自动生成控件；
//! 2. 读：`describe()` 按行解析当前文件，返回 schema + 当前值 + 文件里存在但
//!    schema 未覆盖的未知键原文；
//! 3. 写：`apply()` 只替换已知键的值行，保留注释、键顺序、未知键与自定义子表，
//!    缺失的键追加到对应节末尾，缺失的节追加到文件末尾；落盘前 `validate()` 做
//!    一遍 TOML 语法自校验，失败返回带行号的错误，绝不写出半成品。

use crate::json::Json;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Bool,
    Int,
    Float,
    Text,
    Enum(&'static [&'static str]),
    List,
}

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub kind: Kind,
    /// 官方默认值，写成 TOML 字面量（字符串带引号，布尔写 true/false）。
    pub default: &'static str,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

pub struct Section {
    pub path: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub fields: &'static [Field],
}

const fn flag(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    default: &'static str,
) -> Field {
    Field {
        key,
        label,
        help,
        kind: Kind::Bool,
        default,
        min: 0.0,
        max: 0.0,
        step: 0.0,
    }
}

const fn num(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    default: &'static str,
    min: f64,
    max: f64,
    step: f64,
) -> Field {
    Field {
        key,
        label,
        help,
        kind: Kind::Int,
        default,
        min,
        max,
        step,
    }
}

const fn dec(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    default: &'static str,
    min: f64,
    max: f64,
    step: f64,
) -> Field {
    Field {
        key,
        label,
        help,
        kind: Kind::Float,
        default,
        min,
        max,
        step,
    }
}

const fn text(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    default: &'static str,
) -> Field {
    Field {
        key,
        label,
        help,
        kind: Kind::Text,
        default,
        min: 0.0,
        max: 0.0,
        step: 0.0,
    }
}

const fn pick(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    default: &'static str,
    options: &'static [&'static str],
) -> Field {
    Field {
        key,
        label,
        help,
        kind: Kind::Enum(options),
        default,
        min: 0.0,
        max: 0.0,
        step: 0.0,
    }
}

const fn list(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    default: &'static str,
) -> Field {
    Field {
        key,
        label,
        help,
        kind: Kind::List,
        default,
        min: 0.0,
        max: 0.0,
        step: 0.0,
    }
}

const OPT_DIFFICULTY: &[&str] = &["Peaceful", "Easy", "Normal", "Hard"];
const OPT_GAMEMODE: &[&str] = &["Survival", "Creative", "Adventure", "Spectator"];
const OPT_LOG_LEVEL: &[&str] = &["off", "error", "warn", "info", "debug", "trace"];
const OPT_LIGHTING: &[&str] = &["default"];
const OPT_CHUNK: &[&str] = &["pump"];

pub const SECTIONS: &[Section] = &[
    Section {
        path: "",
        label: "基础设置",
        help: "服务端全局开关：种子、难度、模式、白名单等。",
        fields: &[
            text("seed", "世界种子", "留空由服务端随机生成；填数字或任意字符串固定世界。", "\"1790155153199293024\""),
            pick("default_difficulty", "默认难度", "新玩家进入世界时的难度。", "\"Normal\"", OPT_DIFFICULTY),
            num("op_permission_level", "OP 权限等级", "默认授予管理员（OP）的权限等级，0 最低、4 最高。", "4", 0.0, 4.0, 1.0),
            flag("allow_nether", "允许下界", "关闭后玩家无法通过传送门进入下界。", "true"),
            flag("allow_end", "允许末地", "关闭后玩家无法进入末地。", "true"),
            flag("hardcore", "极限模式", "死亡后禁止复活（旁观），请谨慎开启。", "false"),
            dec("tps", "目标 TPS", "服务端每秒逻辑帧数，默认 20.0，调高会明显增加 CPU 占用。", "20.0", 1.0, 200.0, 0.5),
            pick("default_gamemode", "默认游戏模式", "新玩家首次进入时的游戏模式。", "\"Survival\"", OPT_GAMEMODE),
            flag("force_gamemode", "强制游戏模式", "开启后每次登录都重置为默认游戏模式。", "false"),
            flag("scrub_ips", "隐藏玩家 IP", "日志与状态接口中对玩家 IP 打码。", "true"),
            flag("use_favicon", "使用服务器图标", "读取根目录 server-icon.png 作为服务器图标。", "true"),
            text("default_level_name", "默认世界名", "主世界存档目录名，改动相当于换一个世界。", "\"world\""),
            flag("allow_chat_reports", "允许聊天举报", "允许客户端上报聊天记录。", "false"),
            flag("white_list", "启用白名单", "只允许白名单内玩家进入。", "false"),
            flag("enforce_whitelist", "强制执行白名单", "即使 online_mode 关闭也强制校验白名单。", "false"),
            flag("accepts_transfers", "接受跨服转入", "允许玩家从其它服务器直接转入本服。", "true"),
            num("spawn_protection", "出生点保护半径", "出生点周围禁止其他玩家破坏的方块半径，0 表示关闭。", "16", 0.0, 512.0, 1.0),
        ],
    },
    Section {
        path: "logging",
        label: "日志",
        help: "控制台与日志文件输出。",
        fields: &[
            flag("enabled", "启用日志", "关闭后不再输出任何日志。", "true"),
            pick("level", "日志级别", "输出的最低日志级别。", "\"info\"", OPT_LOG_LEVEL),
            flag("threads", "记录线程名", "日志前缀附带线程名。", "false"),
            flag("thread_ids", "记录线程 ID", "日志前缀附带线程 ID。", "false"),
            flag("target", "记录模块目标", "日志前缀附带来源模块。", "false"),
            flag("color", "彩色输出", "控制台日志按级别着色（写入文件时自动去色）。", "true"),
            flag("timestamp", "显示时间戳", "日志前缀带时间。", "true"),
            text("timestamp_format", "时间戳格式", "支持 [hour]/[minute]/[second]/[year]/[month]/[day] 占位符。", "\"[hour]:[minute]:[second]\""),
            text("file", "日志文件名", "写入实例目录下 logs/ 的文件名，如 latest.log。", "\"latest.log\""),
        ],
    },
    Section {
        path: "resource_pack.java",
        label: "资源包 · Java",
        help: "Java 版客户端资源包下发配置。",
        fields: &[
            flag("enabled", "启用", "向 Java 版客户端下发资源包。", "false"),
            text("url", "资源包地址", "直链地址，支持 http/https。", "\"\""),
            text("sha1", "SHA-1 校验值", "资源包 SHA-1，用于完整性校验。", "\"\""),
            text("prompt_message", "提示文案", "客户端下载资源包时显示的提示文字。", "\"\""),
            flag("force", "强制使用", "客户端拒绝下载则踢出。", "false"),
        ],
    },
    Section {
        path: "resource_pack.bedrock",
        label: "资源包 · Bedrock",
        help: "基岩版资源包列表。",
        fields: &[
            flag("enabled", "启用", "向基岩版客户端下发资源包。", "false"),
            flag("force", "强制使用", "客户端未应用资源包则踢出。", "false"),
            list("packs", "资源包 UUID 列表", "每行一个资源包 UUID，可增删。", "[]"),
        ],
    },
    Section {
        path: "world",
        label: "世界",
        help: "世界生成与自动保存。",
        fields: &[
            pick("lighting", "光照引擎", "default 为 Pumpkin 默认实现；其它实现可自行填写。", "\"default\"", OPT_LIGHTING),
            num("autosave_ticks", "自动保存间隔", "单位 tick，6000 tick 约 5 分钟。", "6000", 1.0, 200000.0, 100.0),
        ],
    },
    Section {
        path: "world.chunk",
        label: "世界 · 区块",
        help: "区块生成与管理实现。",
        fields: &[pick("type", "区块类型", "pump 为 Pumpkin 内置区块实现。", "\"pump\"", OPT_CHUNK)],
    },
    Section {
        path: "world.entity_islands",
        label: "世界 · 实体孤岛",
        help: "实体分片隔离参数，影响跨分片交互距离。",
        fields: &[
            dec("unaudited_reach", "未审核交互距离", "允许跨分片交互的缓冲距离（方块）。", "16.0", 0.0, 256.0, 0.5),
            dec("knockback_reach", "击退判定距离", "跨分片击退的判定距离（方块）。", "4.0", 0.0, 64.0, 0.5),
        ],
    },
    Section {
        path: "networking.query",
        label: "网络 · Query",
        help: "GameSpy4 Query 协议，供服务器列表工具读取在线信息（UDP）。",
        fields: &[
            flag("enabled", "启用", "开启后可用 Query 工具查询服务器状态。", "false"),
            text("address", "监听地址", "格式 IP:端口；改端口建议用上方端口卡片，避免与其它端口撞车。", "\"0.0.0.0:25565\""),
        ],
    },
    Section {
        path: "networking.management",
        label: "网络 · 管理接口",
        help: "Pumpkin 自带的 HTTP 管理接口，默认只监听本机。",
        fields: &[
            flag("enabled", "启用", "开启后可通过 HTTP 调用管理接口。", "false"),
            text("address", "监听地址", "默认 127.0.0.1:25585，仅本机可访问。", "\"127.0.0.1:25585\""),
            text("secret", "访问密钥", "调用管理接口时需携带的密钥，留空表示不校验。", "\"\""),
            list("allowed_origins", "允许的来源域", "跨域白名单，每行一个域名；为空表示不限制。", "[]"),
            num("status_heartbeat_interval", "状态心跳间隔", "秒；0 表示不主动上报心跳。", "0", 0.0, 86400.0, 1.0),
        ],
    },
    Section {
        path: "networking.proxy",
        label: "网络 · 代理总开关",
        help: "反向代理（Velocity / BungeeCord / Vine）总开关。",
        fields: &[flag("enabled", "启用代理", "开启后按下面对应代理类型生效。", "false")],
    },
    Section {
        path: "networking.proxy.velocity",
        label: "网络 · Velocity",
        help: "Velocity 现代转发。",
        fields: &[
            flag("enabled", "启用", "接受 Velocity 转发连接。", "false"),
            text("secret", "转发密钥", "需与 Velocity 配置中的 forwarding secret 一致。", "\"\""),
        ],
    },
    Section {
        path: "networking.proxy.bungeecord",
        label: "网络 · BungeeCord",
        help: "BungeeCord 传统转发。",
        fields: &[
            flag("enabled", "启用", "接受 BungeeCord 转发连接。", "false"),
            text("secret", "转发密钥", "需与 BungeeCord 的 ip_forward 密钥一致。", "\"\""),
        ],
    },
    Section {
        path: "networking.proxy.vine",
        label: "网络 · Vine",
        help: "Vine 代理转发。",
        fields: &[
            flag("enabled", "启用", "接受 Vine 转发连接。", "false"),
            text("public_key", "公钥", "Vine 代理公钥内容。", "\"\""),
            text("secret", "转发密钥", "与 Vine 配置一致的共享密钥。", "\"\""),
        ],
    },
    Section {
        path: "networking.lan_broadcast",
        label: "网络 · 局域网广播",
        help: "在局域网内广播服务器，让客户端「多人游戏」自动发现。",
        fields: &[flag("enabled", "启用", "开启局域网自动发现。", "false")],
    },
    Section {
        path: "networking.java",
        label: "网络 · Java 版",
        help: "Java 版主监听：端口、正版验证、人数、视距、MOTD。",
        fields: &[
            flag("enabled", "启用 Java 版", "关闭后 Java 版客户端无法连接。", "true"),
            text("address", "监听地址与端口", "格式 IP:端口，游戏主端口就在这里；建议用上方端口卡片修改。", "\"0.0.0.0:25565\""),
            flag("encryption", "启用加密", "与客户端协商加密通道，通常保持开启。", "true"),
            flag("online_mode", "正版验证", "开启后仅正版账号可进入（需能访问 Mojang 认证）。", "true"),
            num("max_players", "最大玩家数", "同时在线的玩家上限。", "1000", 1.0, 100000.0, 1.0),
            num("view_distance", "视距", "单位区块，越大越吃内存与带宽。", "16", 2.0, 32.0, 1.0),
            num("simulation_distance", "模拟距离", "实体与方块刻的模拟范围，单位区块。", "10", 2.0, 32.0, 1.0),
            num("keep_alive_time", "心跳超时", "秒；客户端超过该时长无响应则断开。", "15", 1.0, 300.0, 1.0),
            text("motd", "服务器描述 (MOTD)", "服务器列表里显示的描述文字。", "\"A blazingly fast Pumpkin server!\""),
        ],
    },
    Section {
        path: "networking.java.compression",
        label: "网络 · Java 压缩",
        help: "Java 版数据包压缩。",
        fields: &[
            flag("enabled", "启用压缩", "开启网络包压缩。", "true"),
            num("threshold", "压缩阈值", "超过该字节数的包才压缩。", "256", 0.0, 65536.0, 1.0),
            num("level", "压缩等级", "0-9，越大压缩率越高但更耗 CPU。", "4", 0.0, 9.0, 1.0),
        ],
    },
    Section {
        path: "networking.java.authentication",
        label: "网络 · Java 认证",
        help: "正版账号认证与回退服务。",
        fields: &[
            flag("enabled", "启用认证", "关闭相当于离线模式（需同时关闭 online_mode）。", "true"),
            list("fallbacks", "认证回退服务", "每行一个认证 API 基地址，主服务不可用时依次尝试。", "[]"),
            list("profile_by_name_fallbacks", "按名查询回退", "按玩家名查询资料的备用 API。", "[]"),
            list("profile_by_uuid_fallbacks", "按 UUID 查询回退", "按 UUID 查询资料的备用 API。", "[]"),
            num("connect_timeout", "连接超时", "毫秒。", "5000", 100.0, 120000.0, 100.0),
            num("read_timeout", "读取超时", "毫秒。", "5000", 100.0, 120000.0, 100.0),
            flag("prevent_proxy_connections", "禁止代理连接", "拒绝来自已知代理/VPN 网段的连接。", "false"),
        ],
    },
    Section {
        path: "networking.java.authentication.player_profile",
        label: "网络 · 玩家档案",
        help: "玩家档案属性校验。",
        fields: &[
            flag("allow_banned_players", "允许被封禁玩家", "允许携带封禁标记的档案进入。", "false"),
            list("allowed_actions", "允许的档案动作", "每行一个动作名，如 FORCED_NAME_CHANGE、USING_BANNED_SKIN。", "[\"FORCED_NAME_CHANGE\", \"USING_BANNED_SKIN\"]"),
        ],
    },
    Section {
        path: "networking.java.authentication.textures",
        label: "网络 · 皮肤纹理",
        help: "皮肤 / 披风纹理来源限制。",
        fields: &[
            flag("enabled", "启用纹理校验", "校验并代理客户端皮肤下载。", "true"),
            list("allowed_url_schemes", "允许的协议", "每行一个，如 http、https。", "[\"http\", \"https\"]"),
            list("allowed_url_domains", "允许的域名", "每行一个，填写形如 .mojang.com 的后缀。", "[\".minecraft.net\", \".mojang.com\"]"),
        ],
    },
    Section {
        path: "networking.java.authentication.textures.types",
        label: "网络 · 纹理类型",
        help: "允许下发的纹理种类。",
        fields: &[
            flag("skin", "皮肤", "下发玩家皮肤。", "true"),
            flag("cape", "披风", "下发玩家披风。", "true"),
            flag("elytra", "鞘翅", "下发鞘翅纹理。", "true"),
        ],
    },
    Section {
        path: "networking.java.packet_limiter",
        label: "网络 · Java 包限流",
        help: "防刷包踢人。",
        fields: &[
            flag("enabled", "启用限流", "超过速率判定的连接会被断开。", "true"),
            dec("max_packet_rate", "最大包速率", "每秒允许的包数量。", "500.0", 1.0, 100000.0, 10.0),
            dec("burst_capacity", "突发容量", "允许的瞬时突发包数量。", "500.0", 1.0, 100000.0, 10.0),
            text("kick_message", "踢出提示", "触发限流时展示给玩家的文字。", "\"Kicked for spamming packets\""),
        ],
    },
    Section {
        path: "networking.bedrock",
        label: "网络 · Bedrock 版",
        help: "基岩版监听与基础参数。",
        fields: &[
            flag("enabled", "启用 Bedrock 版", "关闭后基岩版客户端无法连接。", "true"),
            flag("online_mode", "Xbox 在线验证", "开启后仅正版 Xbox 账号可进入。", "true"),
            num("max_players", "最大玩家数", "同时在线的基岩版玩家上限。", "1000", 1.0, 100000.0, 1.0),
            num("view_distance", "视距", "单位区块。", "16", 2.0, 32.0, 1.0),
            num("simulation_distance", "模拟距离", "单位区块。", "10", 2.0, 32.0, 1.0),
            text("motd", "服务器描述 (MOTD)", "基岩版服务器列表显示的描述。", "\"A blazingly fast Pumpkin server!\""),
            text("username_prefix", "玩家名前缀", "显示在基岩版玩家名前的装饰文字。", "\"\""),
            flag("replace_username_spaces", "替换用户名空格", "把玩家名中的空格替换为下划线。", "true"),
            flag("chunk_caching", "区块缓存", "缓存已下发区块以减少带宽。", "true"),
        ],
    },
    Section {
        path: "networking.bedrock.compression",
        label: "网络 · Bedrock 压缩",
        help: "基岩版数据包压缩。",
        fields: &[
            flag("enabled", "启用压缩", "开启网络包压缩。", "true"),
            num("threshold", "压缩阈值", "超过该字节数的包才压缩。", "256", 0.0, 65536.0, 1.0),
            num("level", "压缩等级", "0-9，越大压缩率越高但更耗 CPU。", "4", 0.0, 9.0, 1.0),
        ],
    },
    Section {
        path: "networking.bedrock.authentication",
        label: "网络 · Bedrock 认证",
        help: "Xbox Live 在线认证。",
        fields: &[
            flag("enabled", "启用认证", "关闭相当于基岩版离线模式。", "true"),
            num("connect_timeout", "连接超时", "毫秒。", "5000", 100.0, 120000.0, 100.0),
            num("read_timeout", "读取超时", "毫秒。", "5000", 100.0, 120000.0, 100.0),
        ],
    },
    Section {
        path: "networking.bedrock.nethernet",
        label: "网络 · NetherNet",
        help: "基岩版 WebRTC 传输（默认 19132）。",
        fields: &[
            flag("enabled", "启用 NetherNet", "开启 WebRTC 传输通道。", "true"),
            text("address", "监听地址与端口", "格式 IP:端口；改端口建议用上方端口卡片。", "\"0.0.0.0:19132\""),
            text("external_ip", "对外 IP", "公网直连时填写公网 IP，留空自动探测。", "\"\""),
            text("identity_key", "身份密钥文件", "NetherNet 身份密钥的 DER 文件名。", "\"nethernet-key.der\""),
            list("stun_servers", "STUN 服务器", "每行一个 STUN 地址，用于 NAT 穿透。", "[]"),
        ],
    },
    Section {
        path: "networking.bedrock.packet_limiter",
        label: "网络 · Bedrock 包限流",
        help: "基岩版防刷包。",
        fields: &[
            flag("enabled", "启用限流", "超过速率判定的连接会被断开。", "true"),
            dec("max_packet_rate", "最大包速率", "每秒允许的包数量。", "500.0", 1.0, 100000.0, 10.0),
            dec("burst_capacity", "突发容量", "允许的瞬时突发包数量。", "500.0", 1.0, 100000.0, 10.0),
            text("kick_message", "踢出提示", "触发限流时展示给玩家的文字。", "\"Kicked for spamming packets\""),
        ],
    },
    Section {
        path: "commands",
        label: "命令与后台",
        help: "后台控制台与命令权限。",
        fields: &[
            flag("use_console", "启用控制台", "从标准输入读取后台命令。", "true"),
            flag("use_tty", "启用 TTY", "使用行编辑式的交互终端（不支持时自动降级）。", "true"),
            flag("log_console", "记录后台命令", "把后台命令写入日志。", "true"),
            flag("broadcast_console_to_ops", "后台命令回显给 OP", "后台执行的命令结果同步给在线管理员。", "true"),
            num("default_op_level", "默认命令权限等级", "非 OP 玩家可使用的命令等级上限，0-4。", "0", 0.0, 4.0, 1.0),
        ],
    },
    Section {
        path: "chat",
        label: "聊天",
        help: "聊天格式。",
        fields: &[text("format", "聊天格式", "支持 {DISPLAYNAME}、{MESSAGE} 等占位符。", "\"<{DISPLAYNAME}> {MESSAGE}\"")],
    },
    Section {
        path: "chat.anti_spam",
        label: "聊天 · 防刷屏",
        help: "基于积分的刷屏限制。",
        fields: &[
            flag("enabled", "启用防刷屏", "开启聊天频率限制。", "true"),
            num("spam_threshold", "刷屏阈值", "积分累计到该值即判定刷屏。", "200", 1.0, 100000.0, 1.0),
            num("message_cost", "单条消息积分", "每发一条消息增加的积分。", "20", 1.0, 10000.0, 1.0),
            num("decay_per_tick", "每 tick 衰减", "每 tick 减少的积分。", "1", 0.0, 1000.0, 1.0),
            flag("ops_bypass", "OP 免限制", "管理员不受刷屏限制。", "true"),
        ],
    },
    Section {
        path: "pvp",
        label: "PVP",
        help: "玩家对战相关行为。",
        fields: &[
            flag("enabled", "启用 PVP", "关闭后玩家之间无法造成伤害。", "true"),
            flag("hurt_animation", "受伤倾斜动画", "受击时模型倾斜。", "true"),
            flag("protect_creative", "保护创造模式", "创造模式玩家不受伤害。", "true"),
            flag("knockback", "击退", "受击产生击退。", "true"),
            flag("swing", "挥手动画", "攻击时播放挥手动画。", "true"),
        ],
    },
    Section {
        path: "server_links",
        label: "服务器链接",
        help: "客户端菜单里展示的链接按钮。",
        fields: &[
            flag("enabled", "启用链接", "在客户端菜单展示下列链接。", "true"),
            text("bug_report", "问题反馈", "反馈入口地址。", "\"https://github.com/Pumpkin-MC/Pumpkin/issues\""),
            text("support", "支持", "客服 / 帮助地址。", "\"\""),
            text("status", "运行状态", "状态页地址。", "\"\""),
            text("feedback", "意见反馈", "意见收集地址。", "\"\""),
            text("community", "社区", "社区入口地址。", "\"\""),
            text("website", "官网", "官网地址。", "\"\""),
            text("forums", "论坛", "论坛地址。", "\"\""),
            text("news", "新闻", "新闻页地址。", "\"\""),
            text("announcements", "公告", "公告页地址。", "\"\""),
        ],
    },
    Section {
        path: "player_data",
        label: "玩家数据",
        help: "玩家存档的保存策略。",
        fields: &[
            flag("save_player_data", "保存玩家数据", "退出时写入玩家存档。", "true"),
            num("save_player_cron_interval", "定时保存间隔", "秒。", "300", 1.0, 86400.0, 10.0),
        ],
    },
    Section {
        path: "fun",
        label: "趣味",
        help: "彩蛋类开关。",
        fields: &[flag("april_fools", "愚人节彩蛋", "4 月 1 日开启趣味内容。", "true")],
    },
    Section {
        path: "recipe",
        label: "合成表",
        help: "合成表同步。",
        fields: &[flag("send_recipes", "下发合成表", "登录时把合成表发给客户端。", "true")],
    },
    Section {
        path: "plugins",
        label: "插件",
        help: "插件系统的加载与权限策略。",
        fields: &[
            flag("enabled", "启用插件", "加载实例 plugins/ 目录下的插件。", "true"),
            flag("hot_reload", "热重载", "监听插件文件变化并自动重载。", "false"),
            flag("ask_permission_confirmation", "权限二次确认", "插件申请敏感权限时先询问。", "true"),
            flag("allow_unsigned", "允许未签名插件", "放行没有签名的插件。", "true"),
            list("allowed_permissions", "允许的权限", "每行一个权限名，留空表示按默认策略。", "[]"),
            list("blocked_permissions", "禁止的权限", "每行一个权限名，优先级高于允许列表。", "[]"),
            flag("inherit_env", "继承环境变量", "插件进程继承节点环境变量。", "false"),
            flag("loopback_only", "仅回环网络", "插件只能访问本机回环网络。", "false"),
            flag("verify_signatures", "校验插件签名", "加载时校验插件签名有效性。", "true"),
        ],
    },
    Section {
        path: "advancement",
        label: "进度",
        help: "成就 / 进度保存。",
        fields: &[flag("save_advancements", "保存进度", "保存玩家的进度数据。", "true")],
    },
    Section {
        path: "telemetry",
        label: "遥测",
        help: "匿名运行数据上报，可随时关闭。",
        fields: &[
            flag("enabled", "启用遥测", "匿名上报在线人数等运行指标。", "true"),
            text("endpoint", "上报地址", "遥测接收端点。", "\"https://market.pumpkinmc.org/api/v1/rest/telemetry/heartbeat\""),
            num("interval_secs", "上报间隔", "秒。", "300", 10.0, 86400.0, 10.0),
            flag("public", "公开统计", "允许把本服在线人数展示在公开列表。", "false"),
        ],
    },
];

/* ---------------- 文本工具 ---------------- */

/// 把一行拆成「代码部分」和「行尾注释」，字符串内的 # 不算注释。
fn split_comment(value: &str) -> (&str, &str) {
    let bytes = value.as_bytes();
    let mut in_string = false;
    let mut escaped = false;
    let mut index = 0;
    while index < bytes.len() {
        let c = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                in_string = false;
            }
        } else if c == b'"' {
            in_string = true;
        } else if c == b'#' {
            return (&value[..index], &value[index..]);
        }
        index += 1;
    }
    (value, "")
}

/// 未闭合的 [ / { 数量（负数归零），用于识别跨行的数组。
fn bracket_depth(value: &str) -> i32 {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for c in value.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    if depth < 0 {
        0
    } else {
        depth
    }
}

pub fn full_key(section: &str, key: &str) -> String {
    if section.is_empty() {
        key.to_owned()
    } else {
        format!("{section}.{key}")
    }
}

fn split_full_key(full: &str) -> (String, String) {
    match full.rfind('.') {
        Some(index) => (full[..index].to_owned(), full[index + 1..].to_owned()),
        None => (String::new(), full.to_owned()),
    }
}

fn unquote(raw: &str) -> String {
    let value = raw.trim();
    if value.len() < 2 || !value.starts_with('"') || !value.ends_with('"') {
        return value.to_owned();
    }
    let inner = &value[1..value.len() - 1];
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn split_top_level(inner: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_string = false;
    let mut escaped = false;
    let mut depth = 0i32;
    for c in inner.chars() {
        if in_string {
            current.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                current.push(c);
            }
            '[' | '{' => {
                depth += 1;
                current.push(c);
            }
            ']' | '}' => {
                depth -= 1;
                current.push(c);
            }
            ',' if depth == 0 => {
                items.push(current.trim().to_owned());
                current = String::new();
            }
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        items.push(current.trim().to_owned());
    }
    items
}

/// 把 TOML 值字面量转成 JSON 值，供前端回填控件。
pub fn value_json(raw: &str) -> Json {
    let value = raw.trim();
    if value.eq_ignore_ascii_case("true") {
        return Json::Bool(true);
    }
    if value.eq_ignore_ascii_case("false") {
        return Json::Bool(false);
    }
    if value.starts_with('"') {
        return Json::Str(unquote(value));
    }
    if value.starts_with('[') {
        let inner = value
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let mut items = Vec::new();
        for part in split_top_level(&inner) {
            if part.is_empty() {
                continue;
            }
            items.push(Json::Str(unquote(&part)));
        }
        return Json::Arr(items);
    }
    if let Ok(number) = value.parse::<f64>() {
        return Json::Num(number);
    }
    Json::Str(value.to_owned())
}

/* ---------------- 解析 ---------------- */

#[derive(Clone, Debug)]
pub struct Entry {
    pub section: String,
    pub key: String,
    pub raw: String,
    pub line: usize,
}

/// 按行扫描出所有 key = value，跨行数组会被合并成一条记录。
pub fn scan(text: &str) -> Vec<Entry> {
    let lines: Vec<&str> = text.lines().collect();
    let mut entries = Vec::new();
    let mut section = String::new();
    let mut index = 0;
    while index < lines.len() {
        let (code, _) = split_comment(lines[index]);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            index += 1;
            continue;
        }
        if trimmed.starts_with('[') {
            let name = trimmed.trim_start_matches('[').trim_end_matches(']');
            section = name.trim().to_owned();
            index += 1;
            continue;
        }
        match trimmed.split_once('=') {
            Some((key, rest)) => {
                let key = key.trim().to_owned();
                let mut value = rest.trim().to_owned();
                let mut depth = bracket_depth(&value);
                let mut end = index;
                while depth > 0 && end + 1 < lines.len() {
                    end += 1;
                    let (more, _) = split_comment(lines[end]);
                    value.push(' ');
                    value.push_str(more.trim());
                    depth = bracket_depth(&value);
                }
                entries.push(Entry {
                    section: section.clone(),
                    key,
                    raw: value,
                    line: index,
                });
                index = end + 1;
            }
            None => index += 1,
        }
    }
    entries
}

pub fn current_value(text: &str, full: &str) -> Option<Json> {
    let (section, key) = split_full_key(full);
    for entry in scan(text) {
        if entry.section == section && entry.key == key {
            return Some(value_json(&entry.raw));
        }
    }
    None
}

pub fn find_field(full: &str) -> Option<(&'static Section, &'static Field)> {
    let (section, key) = split_full_key(full);
    for item in SECTIONS {
        if item.path != section {
            continue;
        }
        for field in item.fields {
            if field.key == key {
                return Some((item, field));
            }
        }
    }
    None
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Bool => "bool",
        Kind::Int => "int",
        Kind::Float => "float",
        Kind::Text => "text",
        Kind::Enum(_) => "enum",
        Kind::List => "list",
    }
}

fn fmt_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/* ---------------- schema + 当前值 ---------------- */

/// 返回给前端的完整描述：sections（含每个键的类型/标签/说明/默认值/当前值）、
/// unknown（文件里存在但 schema 未覆盖的键，原样展示并保证不被改写）、total。
pub fn describe(text: &str) -> Json {
    let entries = scan(text);
    let mut values: BTreeMap<String, Json> = BTreeMap::new();
    for entry in &entries {
        values.insert(full_key(&entry.section, &entry.key), value_json(&entry.raw));
    }

    let mut known: BTreeSet<String> = BTreeSet::new();
    let mut sections_json: Vec<Json> = Vec::new();
    let mut total = 0usize;

    for section in SECTIONS {
        let mut fields_json: Vec<Json> = Vec::new();
        for field in section.fields {
            let key = full_key(section.path, field.key);
            known.insert(key.clone());
            let present = values.contains_key(&key);
            let value = match values.get(&key) {
                Some(value) => value.clone(),
                None => value_json(field.default),
            };
            let mut options: Vec<Json> = Vec::new();
            if let Kind::Enum(items) = field.kind {
                for item in items {
                    options.push(Json::Str((*item).to_owned()));
                }
            }
            fields_json.push(crate::json! {
                "key" => key.as_str(),
                "label" => field.label,
                "help" => field.help,
                "type" => kind_name(field.kind),
                "present" => present,
                "value" => value,
                "default" => value_json(field.default),
                "options" => Json::Arr(options),
                "min" => Json::Num(field.min),
                "max" => Json::Num(field.max),
                "step" => Json::Num(field.step),
            });
            total += 1;
        }
        sections_json.push(crate::json! {
            "path" => section.path,
            "label" => section.label,
            "help" => section.help,
            "fields" => Json::Arr(fields_json),
        });
    }

    let mut unknown: Vec<Json> = Vec::new();
    for entry in &entries {
        let key = full_key(&entry.section, &entry.key);
        if known.contains(&key) {
            continue;
        }
        unknown.push(crate::json! {
            "section" => entry.section.as_str(),
            "key" => entry.key.as_str(),
            "text" => entry.raw.as_str(),
        });
    }

    crate::json! {
        "sections" => Json::Arr(sections_json),
        "unknown" => Json::Arr(unknown),
        "total" => total,
        "file_keys" => entries.len(),
    }
}

/* ---------------- 值转换 ---------------- */

pub fn quote(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 前端提交的 JSON 值 → TOML 字面量（按 schema 的类型走，不靠猜）。
pub fn literal(kind: Kind, value: &Json) -> Result<String, String> {
    match kind {
        Kind::Bool => value
            .as_bool()
            .map(|flag| if flag { "true".to_owned() } else { "false".to_owned() })
            .ok_or_else(|| "需要布尔值".to_owned()),
        Kind::Int => {
            let number = value.as_f64().ok_or_else(|| "需要整数".to_owned())?;
            if number.fract() != 0.0 {
                return Err("需要整数".to_owned());
            }
            Ok(format!("{}", number as i64))
        }
        Kind::Float => {
            let number = value.as_f64().ok_or_else(|| "需要数字".to_owned())?;
            if number.fract() == 0.0 {
                Ok(format!("{:.1}", number))
            } else {
                Ok(fmt_number(number))
            }
        }
        Kind::Text => value
            .as_str()
            .map(quote)
            .ok_or_else(|| "需要字符串".to_owned()),
        Kind::Enum(_) => {
            let text = value.as_str().ok_or_else(|| "需要字符串".to_owned())?;
            if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()) {
                Ok(text.to_owned())
            } else {
                Ok(quote(text))
            }
        }
        Kind::List => {
            let items = value.as_array().ok_or_else(|| "需要数组".to_owned())?;
            let mut parts: Vec<String> = Vec::new();
            for item in items {
                match item.as_str() {
                    Some(text) => parts.push(quote(text)),
                    None => match item.as_f64() {
                        Some(number) => parts.push(fmt_number(number)),
                        None => return Err("数组元素必须是字符串".to_owned()),
                    },
                }
            }
            Ok(format!("[{}]", parts.join(", ")))
        }
    }
}

pub fn check_range(field: &Field, value: &Json) -> Result<(), String> {
    match field.kind {
        Kind::Int | Kind::Float => {
            let number = value.as_f64().ok_or_else(|| "必须是数字".to_owned())?;
            if matches!(field.kind, Kind::Int) && number.fract() != 0.0 {
                return Err("必须是整数".to_owned());
            }
            if field.max > field.min && (number < field.min || number > field.max) {
                return Err(format!(
                    "取值范围 {}-{}",
                    fmt_number(field.min),
                    fmt_number(field.max)
                ));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/* ---------------- 写回 ---------------- */

fn replace_value_line(line: &str, literal: &str) -> String {
    let (code, comment) = split_comment(line);
    let Some(position) = code.find('=') else {
        return line.to_owned();
    };
    let indent: String = code.chars().take_while(|c| c.is_whitespace()).collect();
    let key = code[..position].trim();
    let tail = if comment.is_empty() {
        String::new()
    } else {
        format!(" {}", comment)
    };
    format!("{indent}{key} = {literal}{tail}")
}

/// 当前值跨了多少行（未闭合括号数），用于替换多行数组时清掉续行。
fn value_line_span(lines: &[String], start: usize) -> usize {
    let mut level = 0i32;
    let mut cursor = start;
    loop {
        let (code, _) = split_comment(&lines[cursor]);
        let segment = if cursor == start {
            match code.find('=') {
                Some(position) => &code[position + 1..],
                None => code,
            }
        } else {
            code
        };
        level += bracket_depth(segment);
        if level <= 0 || cursor + 1 >= lines.len() {
            return cursor - start;
        }
        cursor += 1;
    }
}

fn insert_key(lines: &mut Vec<String>, section: &str, key: &str, literal: &str) {
    let text = lines.join("\n");
    let entries = scan(&text);
    let line_text = format!("{key} = {literal}");

    if section.is_empty() {
        let mut first_header = lines.len();
        for (index, line) in lines.iter().enumerate() {
            let (code, _) = split_comment(line);
            let trimmed = code.trim();
            if trimmed.len() >= 2 && trimmed.starts_with('[') && trimmed.ends_with(']') {
                first_header = index;
                break;
            }
        }
        let mut position = 0usize;
        for entry in &entries {
            if entry.section.is_empty() && entry.line < first_header {
                position = entry.line + 1;
            }
        }
        if position == 0 {
            position = first_header;
        }
        lines.insert(position, line_text);
        return;
    }

    let mut header: Option<usize> = None;
    let mut next_header = lines.len();
    for (index, line) in lines.iter().enumerate() {
        let (code, _) = split_comment(line);
        let trimmed = code.trim();
        if trimmed.len() >= 2 && trimmed.starts_with('[') && trimmed.ends_with(']') {
            let name = trimmed[1..trimmed.len() - 1].trim();
            if header.is_none() {
                if name == section {
                    header = Some(index);
                }
            } else {
                next_header = index;
                break;
            }
        }
    }

    match header {
        Some(index) => {
            let mut position = index + 1;
            for entry in &entries {
                if entry.section == section && entry.line > index && entry.line < next_header {
                    position = entry.line + 1;
                }
            }
            lines.insert(position, line_text);
        }
        None => {
            if lines
                .last()
                .map(|line| !line.trim().is_empty())
                .unwrap_or(false)
            {
                lines.push(String::new());
            }
            lines.push(format!("[{section}]"));
            lines.push(line_text);
        }
    }
}

/// 保守改写：只动已知键的值，其它行原样保留；最后做一次语法自校验。
pub fn apply(text: &str, updates: &[(String, String)]) -> Result<String, String> {
    let entries = scan(text);
    let mut lines: Vec<String> = text.split('\n').map(|line| line.to_owned()).collect();
    let mut missing: Vec<(String, String, String)> = Vec::new();

    for (full, literal) in updates {
        let (section, key) = split_full_key(full);
        let mut found: Option<usize> = None;
        for entry in &entries {
            if entry.section == section && entry.key == key {
                found = Some(entry.line);
                break;
            }
        }
        match found {
            Some(index) if index < lines.len() => {
                let span = value_line_span(&lines, index);
                lines[index] = replace_value_line(&lines[index], literal);
                let mut cursor = index + 1;
                let mut left = span;
                while left > 0 && cursor < lines.len() {
                    lines[cursor] = String::new();
                    left -= 1;
                    cursor += 1;
                }
            }
            _ => missing.push((section, key, literal.clone())),
        }
    }

    for (section, key, literal) in missing {
        insert_key(&mut lines, &section, &key, &literal);
    }

    let updated = lines.join("\n");
    validate(&updated)?;
    Ok(updated)
}

/* ---------------- 语法校验 ---------------- */

fn validate_value(raw: &str) -> Result<(), String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("缺少值".to_owned());
    }
    if value.starts_with('"') {
        if value.len() < 2 || !value.ends_with('"') {
            return Err("字符串缺少结束引号".to_owned());
        }
        return Ok(());
    }
    if value.starts_with('[') {
        if !value.ends_with(']') {
            return Err("数组缺少右方括号".to_owned());
        }
        return Ok(());
    }
    if value.starts_with('{') {
        if !value.ends_with('}') {
            return Err("内联表缺少右花括号".to_owned());
        }
        return Ok(());
    }
    if value.split_whitespace().count() != 1 {
        return Err(format!("值 {value} 不是合法的 TOML 值"));
    }
    Ok(())
}

pub fn validate(text: &str) -> Result<(), String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut section = String::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut index = 0;
    while index < lines.len() {
        let (code, _) = split_comment(lines[index]);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            index += 1;
            continue;
        }
        if trimmed.starts_with('[') {
            if !trimmed.ends_with(']') {
                return Err(format!("第 {} 行：节名缺少右方括号", index + 1));
            }
            let name = trimmed[1..trimmed.len() - 1].trim();
            if name.is_empty() {
                return Err(format!("第 {} 行：节名为空", index + 1));
            }
            section = name.to_owned();
            index += 1;
            continue;
        }
        let Some((key, rest)) = trimmed.split_once('=') else {
            return Err(format!("第 {} 行：缺少等号，不是合法的键值对", index + 1));
        };
        let key = key.trim();
        if key.is_empty() {
            return Err(format!("第 {} 行：键名为空", index + 1));
        }
        let mut value = rest.trim().to_owned();
        let mut depth = bracket_depth(&value);
        let mut end = index;
        while depth > 0 && end + 1 < lines.len() {
            end += 1;
            let (more, _) = split_comment(lines[end]);
            value.push(' ');
            value.push_str(more.trim());
            depth = bracket_depth(&value);
        }
        if let Err(message) = validate_value(&value) {
            return Err(format!("第 {} 行：{message}", index + 1));
        }
        let full = full_key(&section, key);
        if !seen.insert(full.clone()) {
            return Err(format!("第 {} 行：键 {full} 重复定义", index + 1));
        }
        index = end + 1;
    }
    Ok(())
}

/* ---------------- 默认模板与落盘 ---------------- */

/// 按 schema 生成一份完整的官方默认 pumpkin.toml（带分节注释）。
pub fn default_template(head: &str) -> String {
    let mut out = String::new();
    if !head.is_empty() {
        out.push_str(&format!("# {head}\n"));
    }
    for section in SECTIONS {
        out.push('\n');
        if section.path.is_empty() {
            out.push_str(&format!("# ===== {} =====\n", section.label));
        } else {
            out.push_str(&format!("[{}]\n", section.path));
            out.push_str(&format!("# {}\n", section.label));
        }
        if !section.help.is_empty() {
            out.push_str(&format!("# {}\n", section.help));
        }
        for field in section.fields {
            out.push_str(&format!("{} = {}\n", field.key, field.default));
        }
    }
    out
}

/// 生成带指定覆盖值的完整配置：先铺默认全量，再按 key 覆盖。
pub fn template_with(head: &str, overrides: &[(String, String)]) -> Result<String, String> {
    let base = default_template(head);
    apply(&base, overrides)
}

pub fn with_port(address: &str, port: u16) -> String {
    match address.rfind(':') {
        Some(index) => format!("{}:{port}", &address[..index]),
        None => format!("{address}:{port}"),
    }
}

pub fn address_port(address: &str) -> Option<u16> {
    address.rsplit(':').next().and_then(|value| value.trim().parse::<u16>().ok())
}

/// 落盘：先备份成 pumpkin.toml.bak，再写新内容；内容没变化则不写、不覆盖备份。
pub fn save_text(dir: &Path, updates: &[(String, String)]) -> Result<Json, String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建实例目录失败: {e}"))?;
    let path = dir.join("pumpkin.toml");
    let exists = path.exists();
    let original = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => default_template("Pumpkin 26.3 默认配置（由 MC Node 生成）"),
    };
    let updated = apply(&original, updates)?;
    if updated == original {
        return Ok(crate::json! {
            "changed" => false,
            "backup" => "",
            "size" => updated.len(),
        });
    }
    if exists {
        let backup = dir.join("pumpkin.toml.bak");
        fs::copy(&path, &backup).map_err(|e| format!("备份 pumpkin.toml 失败: {e}"))?;
    }
    fs::write(&path, &updated).map_err(|e| format!("写入 pumpkin.toml 失败: {e}"))?;
    Ok(crate::json! {
        "changed" => true,
        "backup" => if exists { "pumpkin.toml.bak" } else { "" },
        "size" => updated.len(),
    })
}
