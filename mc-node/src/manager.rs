//! 实例管理：创建、启动、停止、状态、日志、文件。零依赖版本。
//! 每个实例就是一个独立的 Pumpkin 服务端目录，由本节点拉起进程。

use crate::config::{now_secs, resolve_path, CreateRequest, InstanceMeta, NodeConfig};
use crate::console::Console;
use crate::json::Json;
use crate::{ports, pumpkin};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// supervisor 日志上限：超过就在下次启动实例时清掉重来，避免长跑实例堆到几十 MB。
const SUPERVISOR_LOG_LIMIT: u64 = 4 * 1024 * 1024;

/// 0.4.0：预置世界的名字，也是传给专用服 `--world` 的值。
///
/// 它是 PC 上 Horizon 客户端 `saves/新的世界` 的字节级副本（DataVersion 5023 / 26.3）。
/// 之前启动命令只传 `--universe` 与 `--port`，没传 `--world`，引擎就按 CLI 默认值
/// `New World` 在 `<实例>/saves/New World/` 开一个全新空世界：玩家搭的红石装置、
/// 游戏规则、数据包设置（禁用 redstone_experiments）全都没被加载，于是看起来像是
/// 「游戏特性没保存下来」，TNT 复制与地毯复制机自然也不会运作。
pub const HORIZON_WORLD_NAME: &str = "新的世界";

/// 0.5.0：连续自动重启上限。超过后暂停守护，避免 Mod 停服 → 无限重启刷屏。
const MAX_AUTO_RESTART: u32 = 5;
/// 自动重启前的冷却秒数，给存档落盘与世界卸载留时间。
const RESTART_COOLDOWN_SECS: u64 = 3;
/// 稳定运行超过这个秒数就认为「这次启动是成功的」，清零连续崩溃计数。
const HEALTHY_AFTER_SECS: u64 = 60;

pub struct Instance {
    pub meta: InstanceMeta,
    /// 0.5.0 起 Fabric 也用独立子进程，与 Horizon 完全统一。
    pub child: Option<Child>,
    pub started_at: Option<u64>,
    /// 0.2.4：实例控制台，真实接管该实例进程的 stdin / stdout / stderr。
    /// 每个实例一份，跟着实例走，不会串到别的实例。
    pub console: Arc<Mutex<Console>>,
    /// 0.5.0：进程守护开关。启动成功后置 true，用户显式「停止」时置 false。
    /// 打开时子进程意外退出（含 Mod 调 System.exit）会被自动拉起。
    pub supervise: bool,
    /// 0.5.0：待自动重启标记，由 status() 在检测到子进程退出时置位。
    pub pending_restart: bool,
    /// 0.5.0：连续自动重启次数，稳定运行时长超过 HEALTHY_AFTER_SECS 会清零。
    pub crash_streak: u32,
    /// 0.5.0：上次进程退出的时间戳，用于重启冷却。
    pub last_exit_at: u64,
    /// 0.5.0：守护已被暂停（连续崩溃过多），需用户手动点启动恢复。
    pub supervise_paused: bool,
    /// 0.5.1：绑定配置文件（node.json / server.properties / mcnode.conf /
    /// eula.txt / pumpkin.toml）的合并指纹。watchdog 检测到外部编辑后，
    /// 自动把磁盘值回灌面板数据，实现「面板 ↔ 配置文件」双向同步。
    pub config_fingerprint: u64,
}

/// 新建实例时一次性摇出的一组端口，保证互不重复且都不被系统占用。
pub struct Ports {
    pub game: u16,
    pub query: u16,
    pub management: u16,
    pub bedrock: u16,
    pub panel: u16,
    pub api: u16,
}

pub struct NodeState {
    pub root: PathBuf,
    pub config: NodeConfig,
    pub instances: BTreeMap<String, Instance>,
}

impl NodeState {
    pub fn load(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let config_path = root.join("node.toml");
        let config = if config_path.exists() {
            let text = fs::read_to_string(&config_path).map_err(|e| e.to_string())?;
            NodeConfig::from_table(&crate::toml::parse(&text)?)
        } else {
            let config = NodeConfig::default();
            fs::write(&config_path, config.to_toml()).map_err(|e| e.to_string())?;
            config
        };

        let data_root = resolve_path(root, &config.data_dir);
        fs::create_dir_all(&data_root).map_err(|e| e.to_string())?;
        let mut instances = BTreeMap::new();
        for entry in fs::read_dir(&data_root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            load_instance_from_dir(&entry.path(), &mut instances);
        }
        // 0.5.3：创建时选了自定义存放路径的实例登记在根目录的
        // instance-paths.json 里（它们不在默认 instances 目录下，要补扫）。
        for (id, storage) in read_custom_paths(root) {
            if instances.contains_key(&id) {
                continue;
            }
            let dir = resolve_path(root, &storage).join(&id);
            if !dir.is_dir() {
                continue;
            }
            eprintln!("[mc-node] 装载自定义路径实例 {id}: {}", dir.display());
            load_instance_from_dir(&dir, &mut instances);
        }

        let mut state = Self {
            root: root.to_path_buf(),
            config,
            instances,
        };
        if state.config.autostart {
            let ids: Vec<String> = state
                .instances
                .values()
                .filter(|instance| instance.meta.autostart)
                .map(|instance| instance.meta.id.clone())
                .collect();
            for id in ids {
                if let Err(error) = state.start(&id) {
                    eprintln!("[mc-node] 自动启动 {id} 失败: {error}");
                }
            }
        }
        Ok(state)
    }

    pub fn save_config(&self) -> Result<(), String> {
        fs::write(self.root.join("node.toml"), self.config.to_toml()).map_err(|e| e.to_string())
    }

    pub fn instance_dir(&self, id: &str) -> PathBuf {
        // 0.5.3：创建时选了自定义存放路径的实例，目录跟着 meta 走。
        if let Some(instance) = self.instances.get(id) {
            let custom = instance.meta.storage_dir.trim();
            if !custom.is_empty() {
                return resolve_path(&self.root, custom).join(id);
            }
        }
        resolve_path(&self.root, &self.config.data_dir).join(id)
    }

    pub fn status(&mut self, id: &str) -> Json {
        let mut alive = false;
        let mut fabric = false;
        let mut result = {
            let Some(instance) = self.instances.get_mut(id) else {
                return crate::json! { "id" => id, "phase" => "missing" };
            };
            fabric = crate::fabric::is_fabric(&instance.meta.engine);
            let mut exit_code: Option<i32> = None;
            if let Some(child) = instance.child.as_mut() {
                match child.try_wait() {
                    Ok(None) => alive = true,
                    Ok(Some(status)) => exit_code = Some(status.code().unwrap_or(-1)),
                    Err(_) => alive = true,
                }
            }
            if exit_code.is_some() {
                // 0.5.0：进程退出只把子进程句柄清空；控制台缓冲、seq 游标、
                // 面板轮询全部保持，守护线程会按策略自动拉起。
                instance.child = None;
                instance.last_exit_at = now_secs();
                if instance.supervise && !instance.supervise_paused {
                    instance.pending_restart = true;
                }
                crate::console::handle(&instance.console).mark_exited(exit_code);
            }
            if alive {
                let healthy = instance
                    .started_at
                    .map(|at| now_secs().saturating_sub(at) >= HEALTHY_AFTER_SECS)
                    .unwrap_or(false);
                if healthy && instance.crash_streak > 0 {
                    instance.crash_streak = 0;
                }
            }
            crate::json! {
                "id" => instance.meta.id.as_str(),
                "name" => instance.meta.name.as_str(),
                "phase" => if alive { "running" } else { "stopped" },
                "game_port" => instance.meta.game_port,
                "panel_port" => instance.meta.panel_port,
                "started_at" => instance.started_at.unwrap_or(0),
                "autostart" => instance.meta.autostart,
                "engine" => instance.meta.engine.as_str(),
                "game_version" => instance.meta.game_version.as_str(),
                "loader_version" => instance.meta.loader_version.as_str(),
                "supervise" => instance.supervise,
                "crash_streak" => instance.crash_streak,
                "supervise_paused" => instance.supervise_paused,
            }
        };
        // Fabric 实例没有 Horizon 的 api.json，不做附加状态拉取。
        if alive && !fabric {
            if let Some((address, token)) = self.endpoint(id) {
                if let Ok(value) = crate::http::api_call(
                    address,
                    &token,
                    "GET",
                    "/api/v1/status",
                    None,
                    Duration::from_secs(3),
                ) {
                    if let (Json::Obj(target), Json::Obj(source)) = (&mut result, value) {
                        for (key, value) in source {
                            target.insert(key, value);
                        }
                    }
                }
            }
        }
        result
    }

    /// 0.5.0：进程守护轮询（每 2 秒由 main.rs 的后台线程调用）。
    ///
    /// 服务端因 Mod 主动 `System.exit`、崩溃或 OOM 退出后自动重新拉起；
    /// 节点与控制台始终在线，用户无需「从最近任务划掉 App」。连续失败超过
    /// MAX_AUTO_RESTART 次会暂停守护并给出可执行的处置建议。
    /// 0.5.1：每 2 秒比对绑定配置文件的合并指纹；外部编辑（文件管理上传、
    /// 浏览器里手改 server.properties / mcnode.conf 等）会被立刻感知，并自动
    /// 把磁盘值回灌面板数据。同步后重算指纹，避免自己写 node.json 造成的
    /// mtime 变化被误判成又一次外部修改。
    fn sync_config_tick(&mut self) {
        let ids: Vec<String> = self.instances.keys().cloned().collect();
        for id in ids {
            let dir = self.instance_dir(&id);
            let current = crate::config_sync::fingerprint(&dir);
            let Some(instance) = self.instances.get_mut(&id) else {
                continue;
            };
            if current == instance.config_fingerprint {
                continue;
            }
            let changes = crate::config_sync::sync_from_disk(&dir, &mut instance.meta);
            instance.config_fingerprint = crate::config_sync::fingerprint(&dir);
            if !changes.is_empty() {
                crate::console::handle(&instance.console).push(
                    "sys",
                    format!(
                        "配置同步：检测到实例配置文件被外部修改，面板数据已更新 —— {}",
                        changes.join("；")
                    ),
                );
            }
        }
    }

    pub fn supervise_tick(&mut self) {
        // 配置绑定同步不依赖面板是否有人打开：关掉浏览器也照样生效。
        self.sync_config_tick();
        let now = now_secs();
        // 0.5.0：守护线程自己 reap 子进程，不依赖面板是否有人轮询。
        // 否则用户关掉浏览器后，服务端退出会变成僵尸进程且永远不会自动重启，
        // 「保留进程」就只剩下一句文案。status() 里同样的处理是幂等的：
        // 谁先回收谁清空 child，另一方看到 child=None 直接跳过。
        let ids: Vec<String> = self.instances.keys().cloned().collect();
        for id in ids {
            let outcome = match self.instances.get_mut(&id) {
                Some(instance) => match instance.child.as_mut() {
                    Some(child) => child.try_wait(),
                    None => continue,
                },
                None => continue,
            };
            match outcome {
                Ok(None) | Err(_) => {
                    // 稳定运行满 HEALTHY_AFTER_SECS 就把连续崩溃计数清零，
                    // 避免偶发故障累积到上限后守护被永久暂停。
                    if let Some(instance) = self.instances.get_mut(&id) {
                        let healthy = instance
                            .started_at
                            .map(|at| now.saturating_sub(at) >= HEALTHY_AFTER_SECS)
                            .unwrap_or(false);
                        if healthy && instance.crash_streak > 0 {
                            instance.crash_streak = 0;
                        }
                    }
                }
                Ok(Some(status)) => {
                    let code = status.code();
                    if let Some(instance) = self.instances.get_mut(&id) {
                        instance.child = None;
                        instance.last_exit_at = now;
                        if instance.supervise && !instance.supervise_paused {
                            instance.pending_restart = true;
                        }
                        crate::console::handle(&instance.console).mark_exited(code);
                    }
                }
            }
        }
        let candidates: Vec<String> = self
            .instances
            .iter()
            .filter(|(_, instance)| {
                instance.supervise
                    && instance.pending_restart
                    && !instance.supervise_paused
                    && instance.child.is_none()
                    && now.saturating_sub(instance.last_exit_at) >= RESTART_COOLDOWN_SECS
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in candidates {
            let (streak, dir) = {
                let Some(instance) = self.instances.get(&id) else {
                    continue;
                };
                (instance.crash_streak, self.instance_dir(&id))
            };
            if streak >= MAX_AUTO_RESTART {
                if let Some(instance) = self.instances.get_mut(&id) {
                    instance.pending_restart = false;
                    instance.supervise_paused = true;
                    let console = &instance.console;
                    crate::console::handle(console).push(
                        "sys",
                        format!(
                            "已连续自动重启 {streak} 次仍退出，暂停守护以避免无限重启刷屏。\n\
                             常见原因：Mod 原生库在 Android 上加载失败、启动文件/服务端版本不匹配、配置错误或存档损坏，服务端主动退出。\n\
                             处置：先看控制台最后几行报错；点「兼容修复」隔离问题 Mod、点「配置同步」核对面板与配置文件是否一致、到「文件」页检查 mods/ 与 server.properties；然后手动点「启动」。"
                        ),
                    );
                }
                continue;
            }
            let label = self
                .instances
                .get(&id)
                .map(|i| i.meta.name.clone())
                .unwrap_or_else(|| id.clone());
            let fabric = self
                .instances
                .get(&id)
                .map(|i| crate::fabric::is_fabric(&i.meta.engine))
                .unwrap_or(false);
            if fabric {
                // 重启前再跑一次兼容修复：Mod 首次运行会从 jar 里解压 .so 到 tmp/，
                // 此刻才能对它们做 glibc SONAME 等长补丁。
                crate::compat::patch_instance(&dir);
            }
            if let Some(instance) = self.instances.get_mut(&id) {
                instance.pending_restart = false;
                instance.crash_streak += 1;
                crate::console::handle(&instance.console).push(
                    "sys",
                    format!(
                        "进程守护：检测到「{label}」已退出，{} 秒冷却结束，正在第 {} 次自动重启（控制台保持在线）…",
                        RESTART_COOLDOWN_SECS, instance.crash_streak
                    ),
                );
            }
            if let Err(error) = self.start(&id) {
                if let Some(instance) = self.instances.get_mut(&id) {
                    instance.pending_restart = true;
                    instance.last_exit_at = now;
                    crate::console::handle(&instance.console)
                        .push("err", format!("进程守护：自动重启失败：{error}"));
                }
            }
        }
    }

    fn endpoint(&self, id: &str) -> Option<(SocketAddr, String)> {
        let text = fs::read_to_string(self.instance_dir(id).join(".horizon/api.json")).ok()?;
        let value = crate::json::parse(&text).ok()?;
        let address = value.get("address")?.as_str()?.parse().ok()?;
        let token = value.get("token")?.as_str()?.to_owned();
        Some((address, token))
    }

    pub fn api(
        &self,
        id: &str,
        method: &str,
        path: &str,
        body: Option<&Json>,
    ) -> Result<Json, String> {
        let (address, token) = self
            .endpoint(id)
            .ok_or_else(|| "实例控制 API 尚未就绪".to_owned())?;
        crate::http::api_call(address, &token, method, path, body, Duration::from_secs(30))
    }

    pub fn start(&mut self, id: &str) -> Result<(), String> {
        if self
            .instances
            .get(id)
            .and_then(|instance| instance.child.as_ref())
            .is_some()
        {
            return Err("实例已经在运行".into());
        }
        // 0.2.8：按实例自身的 engine 分叉，不再依赖节点级开关。
        let engine = self
            .instances
            .get(id)
            .map(|instance| instance.meta.engine.clone())
            .ok_or_else(|| "实例不存在".to_owned())?;
        if crate::fabric::is_fabric(&engine) {
            return self.start_fabric(id);
        }
        let dir = self.instance_dir(id);
        let horizon = self.config.horizon();
        let game_port = self
            .instances
            .get(id)
            .map(|instance| instance.meta.game_port)
            .unwrap_or(25565);
        let mut whitelist_notice: Option<String> = None;
        let resources = if horizon {
            let prepared = horizon_resources(&self.config)?;
            prepare_horizon_instance(&dir, game_port).map_err(|e| e.to_string())?;
            // 0.3.1：white-list=true + 空 whitelist.json 会把所有玩家拒之门外，
            // 必须在 spawn 之前把开关写回 false（服务端启动时就会读取该配置）。
            whitelist_notice = crate::whitelist::disable_if_empty(&dir);
            Some(prepared)
        } else {
            if !dir.join("pumpkin.toml").exists() {
                return Err("pumpkin.toml 不存在".into());
            }
            None
        };
        let bin = if horizon {
            horizon_binary(&self.config)?
        } else {
            server_binary(&self.config)?
        };
        let logs = dir.join("logs");
        fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
        let log = open_supervisor_log(&logs)?;
        let mut command = Command::new(&bin);
        // 0.2.4：三条管道全部接给实例控制台，stdout / stderr 由后台线程实时读取，
        // stdin 保留为可写句柄，面板输入的命令真正送进服务端进程。
        command
            .current_dir(&dir)
            .env("RUST_BACKTRACE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(prepared) = resources.as_ref() {
            // 0.2.6：--resources 必须排在 --dedicated 之前，horizon-client 会把
            // --dedicated 之后的参数原样交给专用服解析（只认 --nogui/--port/--world/--universe）。
            command
                .arg("--resources")
                .arg(prepared)
                .arg("--dedicated")
                .arg("--nogui")
                .arg("--universe")
                .arg(&dir)
                // 0.4.0：必须显式指定世界，否则专用服按 CLI 默认 "New World" 开空世界。
                // --world 是 saves/ 下的文件夹名，对应 prepare_horizon_world 挂载的目录。
                .arg("--world")
                .arg(HORIZON_WORLD_NAME)
                .arg("--port")
                .arg(game_port.to_string())
                .env("HORIZON_NO_AUDIO", "1")
                .env("HOME", &dir)
                .env("XDG_CACHE_HOME", dir.join("cache"));
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("启动 {} 失败: {e}", bin.display()))?;
        let pid = child.id();
        let _ = fs::write(dir.join("node.pid"), pid.to_string());
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "无法接管进程 stdin".to_owned())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "无法接管进程 stdout".to_owned())?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| "无法接管进程 stderr".to_owned())?;
        let instance = self
            .instances
            .get_mut(id)
            .ok_or_else(|| "实例不存在".to_owned())?;
        crate::console::handle(&instance.console).push(
            "sys",
            format!("—— 启动实例 {}（{}）——", instance.meta.name, bin.display()),
        );
        if let Some(notice) = whitelist_notice {
            crate::console::handle(&instance.console).push("sys", notice);
        }
        crate::console::attach(&instance.console, pid, stdin, stdout, stderr, Some(log));
        instance.child = Some(child);
        instance.started_at = Some(now_secs());
        Ok(())
    }

    /// 0.5.0：Java 版实例启动 —— 独立 JVM 子进程。
    ///
    /// 既支持玩家自己放入的现成服务端，也支持面板「在线搭建」下载的完整服务端。
    /// JVM 在全新进程里创建，因此可以无限次启停；主类的 System.exit 不会带走面板。
fn start_fabric(&mut self, id: &str) -> Result<(), String> {
    let dir = self.instance_dir(id);
    let (console, name, version, java_version) = {
        let instance = self
            .instances
            .get(id)
            .ok_or_else(|| "实例不存在".to_owned())?;
        if !crate::fabric::is_fabric(&instance.meta.engine) {
            return Err("该实例不是 Fabric 引擎".to_owned());
        }
        let java_version = if instance.meta.java_version > 0 {
            instance.meta.java_version
        } else {
            crate::fabric::java_version_for_game(&instance.meta.game_version)
        };
        (
            Arc::clone(&instance.console),
            instance.meta.name.clone(),
            instance.meta.game_version.clone(),
            java_version,
        )
    };

    // 0.5.0：启动前做 Android 兼容修复（Mod 隔离 + 已解压 .so 的 glibc SONAME 补丁）。
    for note in crate::compat::prepare_instance(&dir) {
        crate::console::handle(&console).push("sys", note);
    }

    // 0.5.1：启动前把面板数据与磁盘配置文件对齐；只补缺失键，绝不覆盖
    // 玩家手动改过或随服务端上传进来的 server.properties。
    {
        let mut snapshot = self
            .instances
            .get(id)
            .ok_or_else(|| "实例不存在".to_owned())?
            .meta
            .clone();
        for note in crate::config_sync::sync_from_disk(&dir, &mut snapshot) {
            crate::console::handle(&console).push("sys", format!("配置同步：{note}"));
        }
        for note in crate::config_sync::ensure_defaults(&dir, &snapshot).unwrap_or_default() {
            crate::console::handle(&console).push("sys", note);
        }
        if let Some(instance) = self.instances.get_mut(id) {
            instance.meta.game_port = snapshot.game_port;
            instance.config_fingerprint = crate::config_sync::fingerprint(&dir);
        }
    }

    // 只认本地现成文件：缺文件 / 主类未知，全部在这里拦下。
    let layout = match crate::fabric::resolve_launch(&dir) {
        Ok(value) => value,
        Err(error) => return Self::fabric_fail(&console, error),
    };
    for note in &layout.notes {
        crate::console::handle(&console).push("sys", note.clone());
    }

    let jre = crate::fabric::jre_dir(&self.root, java_version);
    if !crate::fabric::jre_ready(&self.root, java_version) {
        return Self::fabric_fail(
            &console,
            format!(
                "Java {} 运行时未就绪：{}（App 首启会解压随包的 Java 17/21/25，可在面板「运行时」页查看）",
                java_version,
                jre.display()
            ),
        );
    }
    if let Err(error) = crate::jvm::ensure_java_version(&jre) {
        return Self::fabric_fail(&console, error);
    }
    // eula.txt 已由配置同步按需补齐，这里只在缺失 / 未同意时写，不再覆盖玩家内容。
    let eula_text = fs::read_to_string(dir.join("eula.txt")).unwrap_or_default();
    if !eula_text.contains("eula=true") {
        if let Err(error) = crate::fabric::write_eula(&dir) {
            return Self::fabric_fail(&console, format!("写入 eula.txt 失败：{error}"));
        }
    }
    if let Some(notice) = crate::whitelist::disable_if_empty(&dir) {
        crate::console::handle(&console).push("sys", notice);
    }
    // classpath = 主 jar + mcnode.conf 的 classpath= 条目。
    let mut class_path_items = vec![layout.jar.display().to_string()];
    for item in &layout.class_path {
        let candidate = std::path::PathBuf::from(item);
        class_path_items.push(if candidate.is_absolute() {
            candidate.display().to_string()
        } else {
            dir.join(candidate).display().to_string()
        });
    }
    let native_dir = native_library_dir();
    let plan = crate::jvm::LaunchPlan {
        jre_dir: jre.clone(),
        work_dir: dir.clone(),
        jar: layout.jar.clone(),
        game_jar: layout.game_jar.clone(),
        class_path: class_path_items.join(":"),
        main_class: layout.main_class.clone(),
        main_args: vec!["nogui".to_owned()],
        native_lib_dir: native_dir.clone(),
        xmx_mb: self.config.jvm_xmx_mb(),
        extra_options: layout.extra_options.clone(),
        compat_dir: crate::fabric::compat_dir(&self.root),
        cacerts: jre.join("lib/security/cacerts"),
    };
    crate::console::handle(&console).push(
        "sys",
        format!(
            "—— 启动 {name}：Java {java_version} / 本地服务端（{version}）/ 主类 {} ——",
            layout.main_class
        ),
    );
    crate::console::handle(&console).push(
        "sys",
        "进程守护已开启：Mod 意外停服会自动重启，节点与控制台保持在线。".to_owned(),
    );

    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
    let log = open_supervisor_log(&logs)?;
    let mut child = match crate::jvm::spawn_child(&plan, None) {
        Ok(child) => child,
        Err(error) => return Self::fabric_fail(&console, error),
    };
    let pid = child.id();
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "无法接管 Java 子进程 stdin".to_owned())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法接管 Java 子进程 stdout".to_owned())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "无法接管 Java 子进程 stderr".to_owned())?;
    {
        let instance = self
            .instances
            .get_mut(id)
            .ok_or_else(|| "实例不存在".to_owned())?;
        crate::console::attach(
            &instance.console,
            pid,
            stdin,
            stdout,
            stderr,
            Some(log),
        );
        instance.child = Some(child);
        instance.started_at = Some(now_secs());
        instance.supervise = true;
        instance.pending_restart = false;
        instance.supervise_paused = false;
    }
    // 子进程 PID 与节点不同，可以安全写 node.pid 供残留清理使用。
    let _ = std::fs::write(dir.join("node.pid"), pid.to_string());
    Ok(())
}

/// 启动前置失败：把原因写进控制台再返回，保证用户在控制台里能看到完整诊断。
fn fabric_fail(console: &Arc<Mutex<Console>>, error: String) -> Result<(), String> {
    crate::console::handle(console).push("err", error.clone());
    Err(error)
}

    pub fn stop(&mut self, id: &str) -> Result<(), String> {
        if !self.instances.contains_key(id) {
            return Err("实例不存在".into());
        }
        // 0.5.0：显式停止 = 关闭进程守护，避免 watchdog 立刻把实例又拉起来。
        if let Some(instance) = self.instances.get_mut(id) {
            instance.supervise = false;
            instance.pending_restart = false;
            instance.supervise_paused = false;
            instance.crash_streak = 0;
        }
        let fabric = self
            .instances
            .get(id)
            .map(|instance| crate::fabric::is_fabric(&instance.meta.engine))
            .unwrap_or(false);
        if self
            .instances
            .get(id)
            .and_then(|instance| instance.child.as_ref())
            .is_none()
        {
            return Err("实例未运行".into());
        }
        if fabric {
            // 通过 stdin 发 stop，让 Minecraft 走完存盘 / 关线程钩子。
            let _ = self.console_command(id, "stop");
        }
        let deadline = Instant::now() + Duration::from_secs(if fabric { 25 } else { 10 });
        let mut exit_code: Option<i32> = None;
        let mut forced = false;
        loop {
            let done = match self.instances.get_mut(id).and_then(|instance| instance.child.as_mut()) {
                None => true,
                Some(child) => match child.try_wait() {
                    Ok(Some(status)) => {
                        exit_code = status.code();
                        true
                    }
                    Ok(None) => false,
                    Err(_) => false,
                },
            };
            if done {
                break;
            }
            if Instant::now() > deadline {
                if let Some(child) = self.instances.get_mut(id).and_then(|i| i.child.as_mut()) {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                forced = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if let Some(instance) = self.instances.get_mut(id) {
            instance.child = None;
            instance.started_at = None;
            // 0.2.4：停止后立刻在控制台体现，面板无需等下一次状态轮询。
            let code = if forced { Some(-1) } else { exit_code };
            crate::console::handle(&instance.console).mark_exited(code);
        }
        let _ = fs::remove_file(self.instance_dir(id).join("node.pid"));
        Ok(())
    }

    pub fn restart(&mut self, id: &str) -> Result<(), String> {
        let busy = self
            .instances
            .get(id)
            .map(|instance| instance.child.is_some())
            .unwrap_or(false);
        if busy {
            self.stop(id)?;
        }
        self.start(id)
    }

    pub fn create(&mut self, request: &CreateRequest) -> Result<InstanceMeta, String> {
        let name = request.name.trim();
        if name.is_empty() {
            return Err("实例名称不能为空".into());
        }
        let id = make_id(name);
        if self.instances.contains_key(&id) {
            return Err("同名实例已存在".into());
        }
        // 0.5.3：存放路径可由面板选择（默认 instances 目录 / 共享存储 / 自定义）。
        let storage = validate_storage_dir(&self.root, &request.storage_dir)?;
        let dir = if storage.is_empty() {
            resolve_path(&self.root, &self.config.data_dir).join(&id)
        } else {
            resolve_path(&self.root, &storage).join(&id)
        };
        if dir.exists() {
            return Err(format!("所选位置已存在同名目录：{}", dir.display()));
        }
        fs::create_dir_all(dir.join("logs")).map_err(|e| {
            // Android 10+ 分区存储：/storage/emulated/0 下只能写自己的目录，
            // 除非应用拿到「所有文件访问权限」（MANAGE_EXTERNAL_STORAGE）。
            let text = e.to_string();
            if text.contains("os error 1") || text.contains("os error 13") {
                format!(
                    "创建实例目录失败：{text}（系统不允许写 {}；请在手机设置里给本应用开启「所有文件访问权限」，或改选「应用外部目录」）",
                    dir.parent().map(|p| p.display().to_string()).unwrap_or_default()
                )
            } else {
                format!("创建实例目录失败：{text}")
            }
        })?;
        let pick = self.allocate_ports(request.game_port)?;
        // 0.2.8：引擎与版本在创建时固化进 node.json，后续启动不再看节点级开关。
        let fabric = crate::fabric::is_fabric(&request.engine);
        let game_version = if fabric {
            let wanted = request.game_version.trim();
            if wanted.is_empty() {
                crate::fabric::HORIZON_VERSION.to_owned()
            } else {
                wanted.to_owned()
            }
        } else {
            // Rust(Horizon) 引擎只做 26.3，不接受其他版本。
            crate::fabric::HORIZON_VERSION.to_owned()
        };
        let loader_version = if fabric && !request.loader_version.trim().is_empty() {
            request.loader_version.trim().to_owned()
        } else {
            crate::fabric::DEFAULT_LOADER.to_owned()
        };
        let installer_version = if fabric && !request.installer_version.trim().is_empty() {
            request.installer_version.trim().to_owned()
        } else {
            crate::fabric::DEFAULT_INSTALLER.to_owned()
        };
        // 0.2.9：把实例用的 Java 版本固化到 meta，重启后不随推导规则漂移。
        let java_version = if fabric {
            if request.java_version > 0 {
                request.java_version
            } else {
                crate::fabric::java_version_for_game(&game_version)
            }
        } else {
            crate::fabric::DEFAULT_JAVA_VERSION
        };
        let mut meta = InstanceMeta {
            id: id.clone(),
            name: name.to_owned(),
            game_port: pick.game,
            panel_port: pick.panel,
            api_port: pick.api,
            query_port: pick.query,
            management_port: pick.management,
            bedrock_port: pick.bedrock,
            autostart: request.autostart,
            created: now_secs(),
            engine: if fabric {
                let requested = request.engine.trim().to_ascii_lowercase();
                if requested.is_empty() {
                    crate::fabric::FABRIC_ENGINE.to_owned()
                } else {
                    requested
                }
            } else {
                crate::fabric::HORIZON_ENGINE.to_owned()
            },
            game_version,
            loader_version,
            installer_version,
            java_version,
            storage_dir: storage.clone(),
        };
        let flag = |value: bool| if value { "true".to_owned() } else { "false".to_owned() };
        let pascal_or = |value: &str, fallback: &str| {
            let mapped = crate::config::pascal(value);
            if mapped.is_empty() {
                fallback.to_owned()
            } else {
                mapped
            }
        };
        let simulation = request.view_distance.saturating_sub(1).max(2);
        // 0.6.5：极限模式不是 gamemode 枚举值，Pumpkin / Horizon 用顶层 hardcore=true。
        let hardcore = request.game_mode.trim().eq_ignore_ascii_case("hardcore");
        let mode_value = if hardcore {
            "Survival".to_owned()
        } else {
            pascal_or(&request.game_mode, "Survival")
        };
        let overrides = vec![
            ("motd".to_owned(), pumpkin::quote(&request.motd)),
            (
                "default_gamemode".to_owned(),
                pumpkin::quote(&mode_value),
            ),
            ("hardcore".to_owned(), hardcore.to_string()),
            (
                "default_difficulty".to_owned(),
                pumpkin::quote(&pascal_or(&request.difficulty, "Normal")),
            ),
            (
                "networking.java.address".to_owned(),
                pumpkin::quote(&format!("0.0.0.0:{}", meta.game_port)),
            ),
            (
                "networking.java.max_players".to_owned(),
                request.max_players.to_string(),
            ),
            (
                "networking.java.view_distance".to_owned(),
                request.view_distance.to_string(),
            ),
            (
                "networking.java.simulation_distance".to_owned(),
                simulation.to_string(),
            ),
            (
                "networking.java.online_mode".to_owned(),
                flag(request.online_mode),
            ),
            (
                "networking.query.address".to_owned(),
                pumpkin::quote(&format!("0.0.0.0:{}", meta.query_port)),
            ),
            (
                "networking.management.address".to_owned(),
                pumpkin::quote(&format!("127.0.0.1:{}", meta.management_port)),
            ),
            (
                "networking.bedrock.nethernet.address".to_owned(),
                pumpkin::quote(&format!("0.0.0.0:{}", meta.bedrock_port)),
            ),
        ];
        // Fabric 实例用 Java 版标准配置（server.properties + eula.txt），不生成 pumpkin.toml。
        // 0.5.1：只补缺失，绝不覆盖玩家上传的完整服务端配置；磁盘里已有端口时
        // 反向回灌面板，保证「面板数据 ↔ 配置文件」从创建那一刻起就是同步的。
        if fabric {
            for note in crate::config_sync::prepare_created(
                &dir,
                &mut meta,
                request.motd.trim(),
                &request.game_mode.trim().to_lowercase(),
                &request.difficulty.trim().to_lowercase(),
                request.max_players,
                request.view_distance,
                request.online_mode,
            )? {
                eprintln!("[mc-node] 配置同步 {id}: {note}");
            }
        }
        let template = pumpkin::template_with("由 MC Node 生成：Pumpkin 26.3 Rust 服务端", &overrides)?;
        if !fabric {
            fs::write(dir.join("pumpkin.toml"), template).map_err(|e| e.to_string())?;
        }
        if !fabric && self.config.horizon() {
            // 0.2.6：Horizon 专用服从工作目录读 server.properties 与 eula.txt，按创建参数生成。
            // pumpkin.toml 仍保留，把 engine 改成 "pumpkin" 即可回退到旧引擎。
            prepare_horizon_instance(&dir, meta.game_port).map_err(|e| e.to_string())?;
            let (horizon_mode, horizon_hardcore) = crate::fabric::game_mode_parts(&request.game_mode);
            let horizon_difficulty = if horizon_hardcore {
                "hard".to_owned()
            } else {
                request.difficulty.trim().to_lowercase()
            };
            let properties = format!(
                "# MC Node 生成：Horizon 26.3 专用服配置\n\
                 motd={}\n\
                 server-port={}\n\
                 level-name=新的世界\n\
                 online-mode={}\n\
                 max-players={}\n\
                 difficulty={}\n\
                 gamemode={}\n\
                 hardcore={}\n\
                 view-distance={}\n\
                 simulation-distance={}\n\
                 white-list=false\n\
                 enforce-whitelist=false\n",
                request.motd.trim(),
                meta.game_port,
                flag(request.online_mode),
                request.max_players,
                horizon_difficulty,
                horizon_mode,
                if horizon_hardcore { "true" } else { "false" },
                request.view_distance,
                simulation,
            );
            // 0.5.1：玩家已上传 server.properties 时不覆盖（尤其 level-name=新的世界
            // 关系到 26.3 预置世界与 TNT / 地毯复制机），只在缺失时生成。
            let horizon_props = dir.join("server.properties");
            if !horizon_props.is_file() {
                fs::write(&horizon_props, properties).map_err(|e| e.to_string())?;
            }
        }
        fs::write(dir.join("node.json"), meta.to_json().to_string_compact())
            .map_err(|e| e.to_string())?;
        // 0.5.3：自定义存放路径登记到根目录索引，节点重启后能重新装载。
        if !storage.is_empty() {
            let mut paths = read_custom_paths(&self.root);
            paths.insert(id.clone(), storage);
            write_custom_paths(&self.root, &paths)?;
        }
        self.instances.insert(
            id.clone(),
            Instance {
                meta: meta.clone(),
                child: None,
                started_at: None,
                console: Console::shared(),
                supervise: false,
                pending_restart: false,
                crash_streak: 0,
                last_exit_at: 0,
                supervise_paused: false,
                config_fingerprint: crate::config_sync::fingerprint(&dir),
            },
        );
        Ok(meta)
    }

    /// 端口是否已被本节点、其它实例或系统里别的程序占用。
    fn port_taken(&self, port: u16) -> bool {
        if port == 0 {
            return true;
        }
        // 节点自身监听端口（如 8081）绝不能被实例抢走。
        if let Some(bound) = self
            .config
            .bind
            .rsplit(':')
            .next()
            .and_then(|value| value.trim().parse::<u16>().ok())
        {
            if bound == port {
                return true;
            }
        }
        self.instances.values().any(|instance| {
            let meta = &instance.meta;
            meta.game_port == port
                || meta.panel_port == port
                || meta.api_port == port
                || meta.query_port == port
                || meta.management_port == port
                || meta.bedrock_port == port
        })
    }

    /// 在区间内随机取一个可用端口，随机失败则线性兜底扫描（最多 500 次尝试）。
    fn pick_port(&self, min: u16, max: u16, udp: bool) -> Result<u16, String> {
        for _ in 0..200 {
            let candidate = ports::random_port(min, max);
            if self.port_taken(candidate) {
                continue;
            }
            let free = if udp {
                ports::udp_free(candidate)
            } else {
                ports::tcp_free(candidate)
            };
            if free {
                return Ok(candidate);
            }
        }
        for candidate in min..=max {
            if !self.port_taken(candidate) {
                let free = if udp {
                    ports::udp_free(candidate)
                } else {
                    ports::tcp_free(candidate)
                };
                if free {
                    return Ok(candidate);
                }
            }
        }
        Err(format!("{min}-{max} 区间内没有可用端口"))
    }

    fn allocate_ports(&self, wanted: u16) -> Result<Ports, String> {
        // 同一实例的关联端口必须两两互不相同，否则 query / bedrock 会和主端口撞车。
        let mut used: Vec<u16> = Vec::new();
        let game = if wanted != 0 {
            self.check_port(None, wanted)?;
            used.push(wanted);
            wanted
        } else {
            self.pick_unique(25565, 25999, false, &mut used)?
        };
        let query = self.pick_unique(25565, 25999, false, &mut used)?;
        let management = self.pick_unique(25585, 26099, false, &mut used)?;
        let bedrock = self.pick_unique(19132, 19532, true, &mut used)?;
        let panel = self.pick_unique(8082, 8982, false, &mut used)?;
        let mut api = panel.saturating_add(1);
        while used.contains(&api) || self.port_taken(api) || !ports::tcp_free(api) || api == panel {
            api = api.saturating_add(1);
            if api == 0 || api > 65535 {
                return Err("无法分配实例管理端口".into());
            }
        }
        used.push(api);
        Ok(Ports {
            game,
            query,
            management,
            bedrock,
            panel,
            api,
        })
    }

    /// 随机取端口，且排除本批次已占用的候选（用于同一实例的多端口分配）。
    fn pick_unique(
        &self,
        min: u16,
        max: u16,
        udp: bool,
        used: &mut Vec<u16>,
    ) -> Result<u16, String> {
        for _ in 0..40 {
            let candidate = self.pick_port(min, max, udp)?;
            if used.contains(&candidate) {
                continue;
            }
            used.push(candidate);
            return Ok(candidate);
        }
        for candidate in min..=max {
            if used.contains(&candidate) || self.port_taken(candidate) {
                continue;
            }
            let free = if udp {
                ports::udp_free(candidate)
            } else {
                ports::tcp_free(candidate)
            };
            if free {
                used.push(candidate);
                return Ok(candidate);
            }
        }
        Err(format!("{min}-{max} 区间内没有可用端口"))
    }

    /// 端口合法性校验：范围、占用、与其它实例、与节点自身、同实例其它端口冲突。
    pub fn check_port(&self, id: Option<&str>, port: u16) -> Result<(), String> {
        if port == 0 {
            return Err("端口不能为 0".into());
        }
        if let Some(bound) = self
            .config
            .bind
            .rsplit(':')
            .next()
            .and_then(|value| value.trim().parse::<u16>().ok())
        {
            if bound == port {
                return Err(format!("{port} 是节点面板自身端口，不能用于游戏"));
            }
        }
        if let Some(current) = id.and_then(|id| self.instances.get(id)) {
            let meta = &current.meta;
            for (label, used) in [
                ("实例面板", meta.panel_port),
                ("实例管理 API", meta.api_port),
                ("Query", meta.query_port),
                ("管理端口", meta.management_port),
                ("Bedrock", meta.bedrock_port),
            ] {
                if used == port {
                    return Err(format!("{port} 已被同一实例的{label}占用"));
                }
            }
        }
        let conflict = self.instances.iter().find(|(other, instance)| {
            Some(other.as_str()) != id
                && [
                    instance.meta.game_port,
                    instance.meta.panel_port,
                    instance.meta.api_port,
                    instance.meta.query_port,
                    instance.meta.management_port,
                    instance.meta.bedrock_port,
                ]
                .contains(&port)
        });
        if let Some((_, instance)) = conflict {
            return Err(format!("{port} 已被实例「{}」占用", instance.meta.name));
        }
        if !ports::tcp_free(port) {
            return Err(format!("{port} 已被系统内其它程序占用"));
        }
        Ok(())
    }

    /// 新建实例前的端口推荐：给表单「随机」按钮用，不含任何实例归属校验。
    pub fn random_free_port(&self) -> Result<u16, String> {
        self.pick_port(25565, 25999, false)
    }

    /// 面板「随机」按钮：给指定实例摇一个没被占用的新游戏端口（不落盘）。
    pub fn random_game_port(&self, id: &str) -> Result<u16, String> {
        if !self.instances.contains_key(id) {
            return Err("实例不存在".into());
        }
        self.pick_port(25565, 25999, false)
    }

    /// 0.5.1：修改实例游戏端口 —— 一次写齐「配置文件 + node.json」。
    /// 旧实现只认 pumpkin.toml，Fabric / Horizon 实例改端口必然报「读取
    /// pumpkin.toml 失败」，且即便写成功也不会同步 server.properties 的
    /// server-port，面板显示与服务端实际监听长期不一致。
    pub fn set_game_port(&mut self, id: &str, port: u16) -> Result<Json, String> {
        let (old, running) = {
            let instance = self
                .instances
                .get(id)
                .ok_or_else(|| "实例不存在".to_owned())?;
            (instance.meta.game_port, instance.child.is_some())
        };
        let dir = self.instance_dir(id);
        if old == port {
            // 端口未变时也顺手保证磁盘与面板一致（外部改过配置文件的场景）。
            if let Some(instance) = self.instances.get(id) {
                let _ = crate::config_sync::sync_to_disk(&dir, &instance.meta);
            }
            if let Some(instance) = self.instances.get_mut(id) {
                instance.config_fingerprint = crate::config_sync::fingerprint(&dir);
            }
            return Ok(crate::json! {
                "game_port" => port,
                "changed" => false,
                "restart_required" => false,
                "synced" => true,
                "file" => crate::config_sync::config_file(&dir),
            });
        }
        self.check_port(Some(id), port)?;
        let mut result = {
            let instance = self
                .instances
                .get_mut(id)
                .ok_or_else(|| "实例不存在".to_owned())?;
            crate::config_sync::write_game_port(&dir, &mut instance.meta, port)?
        };
        if let Some(instance) = self.instances.get_mut(id) {
            instance.config_fingerprint = crate::config_sync::fingerprint(&dir);
        }
        if let Json::Obj(map) = &mut result {
            map.insert("running".to_owned(), Json::Bool(running));
            map.insert("restart_required".to_owned(), Json::Bool(running));
        }
        Ok(result)
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        if !self.instances.contains_key(id) {
            return Err("实例不存在".into());
        }
        // 运行中的实例先停机再删除：旧版直接返回“请先停止实例”，
        // 面板上表现为点删除毫无反应，属于误用最多的入口。
        // 0.5.0：Fabric 也用 child 判活，不再有「进程内 JVM」的特例。
        let running = self
            .instances
            .get(id)
            .map(|instance| instance.child.is_some())
            .unwrap_or(false);
        if running {
            self.stop(id)?;
        }
        let dir = self.instance_dir(id);
        if dir.exists() {
            // 兜底收掉可能残留的子进程，避免目录被占用导致删除失败。
            kill_stale(&dir);
            fs::remove_dir_all(&dir)
                .map_err(|error| format!("删除失败: {error}（{}）", dir.display()))?;
        }
        self.instances.remove(id);
        // 0.5.3：自定义存放路径的实例删除后同步清掉登记，避免下次启动扫描报警告。
        let mut paths = read_custom_paths(&self.root);
        if paths.remove(id).is_some() {
            let _ = write_custom_paths(&self.root, &paths);
        }
        Ok(())
    }

    pub fn logs(&self, id: &str, limit: usize) -> String {
        let dir = self.instance_dir(id);
        for path in [dir.join("logs/node-supervisor.log"), dir.join("logs/latest.log")] {
            if let Ok(text) = fs::read_to_string(&path) {
                let lines: Vec<&str> = text.lines().collect();
                let start = lines.len().saturating_sub(limit);
                return lines[start..].join("\n");
            }
        }
        String::new()
    }

    /* ---------------- 0.2.4 实例控制台 ---------------- */

    fn console_of(&self, id: &str) -> Result<Arc<Mutex<Console>>, String> {
        self.instances
            .get(id)
            .map(|instance| Arc::clone(&instance.console))
            .ok_or_else(|| "实例不存在".to_owned())
    }

    /// 增量拉取控制台：返回 `since` 之后的新行与当前进程状态。
    pub fn console_snapshot(&self, id: &str, since: u64, limit: usize) -> Result<Json, String> {
        let shared = self.console_of(id)?;
        let mut value = crate::console::handle(&shared).snapshot(since, limit);
        if let Json::Obj(object) = &mut value {
            object.insert("id".to_owned(), Json::Str(id.to_owned()));
        }
        Ok(value)
    }

    /// 把一行命令写进实例进程 stdin；未运行时明确报错，不做假回显。
    pub fn console_command(&self, id: &str, line: &str) -> Result<Json, String> {
        let shared = self.console_of(id)?;
        let mut console = crate::console::handle(&shared);
        console.command(line)
    }

    pub fn console_clear(&self, id: &str) -> Result<Json, String> {
        let shared = self.console_of(id)?;
        let seq = crate::console::handle(&shared).clear();
        Ok(crate::json! { "ok" => true, "id" => id, "seq" => seq })
    }

    pub fn list_files(&self, id: &str, relative: &str) -> Result<Json, String> {
        let dir = safe_child(&self.instance_dir(id), relative)?;
        if !dir.exists() {
            return Err("路径不存在".into());
        }
        let mut items = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let metadata = entry.metadata().map_err(|e| e.to_string())?;
            let child_relative = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            items.push(crate::json! {
                "name" => name.as_str(),
                "path" => child_relative.as_str(),
                "dir" => metadata.is_dir(),
                "size" => metadata.len(),
            });
        }
        items.sort_by(|a, b| {
            let a_dir = a.get("dir").and_then(Json::as_bool).unwrap_or(false);
            let b_dir = b.get("dir").and_then(Json::as_bool).unwrap_or(false);
            b_dir.cmp(&a_dir).then_with(|| {
                a.get("name")
                    .and_then(Json::as_str)
                    .cmp(&b.get("name").and_then(Json::as_str))
            })
        });
        Ok(crate::json! { "path" => relative, "items" => Json::Arr(items) })
    }

    pub fn read_file(&self, id: &str, relative: &str) -> Result<String, String> {
        let path = safe_child(&self.instance_dir(id), relative)?;
        let mut text = String::new();
        File::open(path)
            .map_err(|e| e.to_string())?
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        Ok(text)
    }

    pub fn write_file(&self, id: &str, relative: &str, content: &str) -> Result<(), String> {
        let path = safe_child(&self.instance_dir(id), relative)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(path, content).map_err(|e| e.to_string())
    }
}

fn safe_child(base: &Path, relative: &str) -> Result<PathBuf, String> {
    let mut target = base.to_path_buf();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => target.push(Path::new(part)),
            Component::CurDir => {}
            _ => return Err("非法路径".into()),
        }
    }
    let base_canonical = fs::canonicalize(base).map_err(|_| "实例目录不存在".to_owned())?;
    let target_parent = target
        .parent()
        .and_then(|p| fs::canonicalize(p).ok())
        .unwrap_or_else(|| base_canonical.clone());
    if !target_parent.starts_with(&base_canonical) {
        return Err("路径越界".into());
    }
    Ok(target)
}

/// 打开实例的 supervisor 日志。文件过大先清掉重来，避免长跑实例把日志堆到几十 MB
/// 导致面板每次读日志都吃满内存。
fn open_supervisor_log(logs: &Path) -> Result<File, String> {
    let path = logs.join("node-supervisor.log");
    if let Ok(metadata) = fs::metadata(&path) {
        if metadata.len() > SUPERVISOR_LOG_LIMIT {
            let _ = fs::remove_file(&path);
        }
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("打开日志失败: {error}"))
}

/// 加载已有实例时，把上一次运行的 supervisor 日志尾部回放进控制台缓冲，
/// 这样刚打开面板 / 重启节点后也能立刻看到历史输出；实时输出仍由管道线程追加。
fn replay_console(dir: &Path, console: &Arc<Mutex<Console>>) {
    let Ok(text) = fs::read_to_string(dir.join("logs").join("node-supervisor.log")) else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(200);
    if start >= lines.len() {
        return;
    }
    let mut guard = crate::console::handle(console);
    guard.replay("sys", &["—— 以下为上次运行的日志回放（node-supervisor.log 尾部）——"]);
    guard.replay("out", &lines[start..]);
}

fn make_id(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        format!("server-{}", now_secs())
    } else {
        format!("{slug}-{}", now_secs() % 100000)
    }
}

/// 0.5.3：从磁盘目录装载一个实例（目录里必须有 node.json）。
/// 默认 instances 目录与自定义存放路径共用同一套装载逻辑。
fn load_instance_from_dir(dir: &Path, instances: &mut BTreeMap<String, Instance>) {
    if !dir.is_dir() || !dir.join("node.json").exists() {
        return;
    }
    let text = match fs::read_to_string(dir.join("node.json")) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("[mc-node] 跳过实例 {}: 读 node.json 失败: {error}", dir.display());
            return;
        }
    };
    let value = match crate::json::parse(&text) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("[mc-node] 跳过实例 {}: {error}", dir.display());
            return;
        }
    };
    let mut meta = match InstanceMeta::from_json(&value) {
        Ok(meta) => meta,
        Err(error) => {
            eprintln!("[mc-node] 跳过实例 {}: {error}", dir.display());
            return;
        }
    };
    kill_stale(dir);
    // 0.5.1：节点启动时以磁盘配置文件为准，回灌面板数据（外部编辑过
    // server.properties 的场景，重启 App 后端口不会再显示成旧值）。
    for note in crate::config_sync::sync_from_disk(dir, &mut meta) {
        eprintln!("[mc-node] 配置同步 {}: {note}", meta.id);
    }
    let console = Console::shared();
    replay_console(dir, &console);
    let config_fingerprint = crate::config_sync::fingerprint(dir);
    instances.insert(
        meta.id.clone(),
        Instance {
            meta,
            child: None,
            started_at: None,
            console,
            supervise: false,
            pending_restart: false,
            crash_streak: 0,
            last_exit_at: 0,
            supervise_paused: false,
            config_fingerprint,
        },
    );
}

/// 0.5.3：自定义存放路径的登记表（节点根/instance-paths.json，id -> 父目录）。
fn read_custom_paths(root: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(text) = fs::read_to_string(root.join("instance-paths.json")) {
        if let Ok(Json::Obj(object)) = crate::json::parse(text.trim()) {
            for (id, value) in object {
                if let Json::Str(storage) = value {
                    map.insert(id, storage);
                }
            }
        }
    }
    map
}

fn write_custom_paths(root: &Path, paths: &BTreeMap<String, String>) -> Result<(), String> {
    let mut object = Json::obj();
    for (id, storage) in paths {
        object.set(id, Json::Str(storage.clone()));
    }
    fs::write(
        root.join("instance-paths.json"),
        object.to_string_compact(),
    )
    .map_err(|e| format!("写 instance-paths.json 失败：{e}"))
}

/// 0.5.3：校验并归一化用户输入的存放路径。
/// 允许：节点根内的相对子路径；应用私有/外部目录与共享存储内的绝对路径。
/// 返回登记用的字符串（相对路径保持相对，绝对路径原样）。
fn validate_storage_dir(root: &Path, raw: &str) -> Result<String, String> {
    let value = raw.trim().trim_end_matches(['/', '\\']).to_owned();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.contains("..") || value.contains('\\') || value.contains('\0') {
        return Err(format!("存放路径「{value}」包含非法字符"));
    }
    let resolved = resolve_path(root, &value);
    if resolved == root {
        return Err("存放路径不能是节点根目录本身".into());
    }
    // 绝对路径必须在允许的存储根之下；相对路径必然落在节点根内。
    let absolute = if resolved.is_absolute() {
        resolved.clone()
    } else {
        return Ok(value);
    };
    let mut allowed: Vec<PathBuf> = vec![root.to_path_buf()];
    if let Ok(external) = std::env::var("MC_NODE_EXTERNAL_DIR") {
        let external = external.trim();
        if !external.is_empty() {
            allowed.push(PathBuf::from(external));
        }
    }
    allowed.push(PathBuf::from("/storage/emulated/0"));
    allowed.push(PathBuf::from("/sdcard"));
    if !allowed
        .iter()
        .any(|base| absolute.starts_with(base) && absolute != *base)
    {
        return Err(format!(
            "存放路径必须在允许的存储范围内（节点目录 / 应用外部目录 / 手机共享存储）：{}",
            absolute.display()
        ));
    }
    Ok(value)
}

pub fn server_binary(config: &NodeConfig) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if !config.server_bin.is_empty() {
        candidates.push(PathBuf::from(&config.server_bin));
    }
    if let Ok(path) = std::env::var("PUMPKIN_BIN") {
        candidates.push(PathBuf::from(path));
    }
    candidates.push(PathBuf::from("pumpkin"));
    candidates.push(native_library_dir().join("libpumpkin.so"));
    for candidate in candidates {
        if candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "找不到 pumpkin 服务端；请在 node.toml 设置 server_bin（已尝试 {}）",
        native_library_dir().display()
    ))
}

/// 0.2.6：Horizon 引擎二进制。优先 node.toml 的 engine_bin，其次 HORIZON_BIN 环境变量，
/// 最后回退 nativeLibraryDir/libhorizon-client.so（Android 10+ 只能从只读 lib 目录执行）。
pub fn horizon_binary(config: &NodeConfig) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if !config.engine_bin.is_empty() {
        candidates.push(PathBuf::from(&config.engine_bin));
    }
    if let Ok(path) = std::env::var("HORIZON_BIN") {
        candidates.push(PathBuf::from(path));
    }
    candidates.push(native_library_dir().join("libhorizon-client.so"));
    candidates.push(PathBuf::from("horizon-client"));
    for candidate in &candidates {
        if candidate.exists() {
            return Ok(candidate.clone());
        }
    }
    Err(format!(
        "找不到 horizon-client 引擎；请在 node.toml 设置 engine_bin（已尝试 {}）",
        native_library_dir().join("libhorizon-client.so").display()
    ))
}

/// 0.2.6：Horizon 的 prepared 资源根目录，必须包含 horizon-resources.json。
pub fn horizon_resources(config: &NodeConfig) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if !config.resources_dir.is_empty() {
        candidates.push(PathBuf::from(&config.resources_dir));
    }
    if let Ok(path) = std::env::var("HORIZON_RESOURCES") {
        candidates.push(PathBuf::from(path));
    }
    for candidate in &candidates {
        if candidate.join("horizon-resources.json").exists() {
            return Ok(candidate.clone());
        }
    }
    Err(format!(
        "找不到 Horizon 资源目录（需含 horizon-resources.json），请在 node.toml 设置 resources_dir（已尝试 {}）",
        candidates
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(" | ")
    ))
}

/// 0.4.0：把随包的预置世界模板（PC 存档字节级副本）挂到 `<实例>/saves/新的世界/`。
/// 只在 level.dat 缺失时复制，绝不覆盖玩家之后保存的进度；模板不存在时静默跳过，
/// 保持旧行为（引擎自己生成世界），不阻断启动。
fn prepare_horizon_world(dir: &Path) -> std::io::Result<()> {
    let target = dir.join("saves").join(HORIZON_WORLD_NAME);
    if target.join("level.dat").is_file() {
        return Ok(());
    }
    let Some(template) = horizon_world_template() else {
        return Ok(());
    };
    fs::create_dir_all(target.parent().unwrap_or(&target))?;
    copy_tree(&template, &target)?;
    Ok(())
}

/// 预置世界模板目录：由 App 层通过 `HORIZON_WORLD_TEMPLATE` 注入绝对路径；
/// 桌面 / 手工部署时回退到 `<cwd>/horizon-world/新的世界`。
fn horizon_world_template() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(path) = std::env::var("HORIZON_WORLD_TEMPLATE") {
        candidates.push(PathBuf::from(path));
    }
    candidates.push(PathBuf::from("horizon-world").join(HORIZON_WORLD_NAME));
    for candidate in candidates {
        if candidate.join("level.dat").is_file() {
            return Some(candidate);
        }
    }
    None
}

fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&from, &to)?;
        } else if kind.is_file() {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// 0.2.6：Horizon 专用服从工作目录读 eula.txt 和 server.properties，缺一个都起不来。
/// 0.4.0：同时把预置世界挂到 saves/ 下，专用服才会加载玩家那个真实存档。
fn prepare_horizon_instance(dir: &Path, port: u16) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    prepare_horizon_world(dir)?;
    let eula = dir.join("eula.txt");
    let text = fs::read_to_string(&eula).unwrap_or_default();
    let agreed = text
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case("eula=true"));
    if !agreed {
        fs::write(
            &eula,
            "# MC Node 生成：专用服启动前需同意 Minecraft EULA（https://aka.ms/MinecraftEULA）\neula=true\n",
        )?;
    }
    let properties = dir.join("server.properties");
    if !properties.exists() {
        fs::write(
            &properties,
            format!(
                "# MC Node 生成：Horizon 26.3 专用服配置\n\
                 motd=MC Node · Horizon 26.3\n\
                 server-port={port}\n\
                 level-name=新的世界\n\
                 online-mode=false\n\
                 max-players=10\n\
                 difficulty=easy\n\
                 gamemode=creative\n\
                 view-distance=6\n\
                 simulation-distance=5\n\
                 white-list=false\n\
                 enforce-whitelist=false\n"
            ),
        )?;
    }
    Ok(())
}

fn native_library_dir() -> PathBuf {
    // Android 壳通过 MC_NODE_NATIVE_LIB_DIR 传入 getApplicationInfo().nativeLibraryDir。
    // 旧版本在这里硬编码了 Starling 的包名，与本工程 com.mcserver.node 不符，
    // 会导致回退查找 libpumpkin.so 时永远找不到。
    if let Ok(dir) = std::env::var("MC_NODE_NATIVE_LIB_DIR") {
        return PathBuf::from(dir);
    }
    PathBuf::from("/data/local/tmp")
}

fn kill_stale(dir: &Path) {
    let Ok(text) = fs::read_to_string(dir.join("node.pid")) else {
        return;
    };
    let self_pid = std::process::id() as i64;
    if let Ok(pid) = text.trim().parse::<i64>() {
        if pid > 0 {
            // 0.3.2：Fabric 与节点同进程，旧版本会把节点自身 PID 写进 node.pid。
            // 绝不能 kill 自己，否则删除或重启实例会把整个面板进程干掉。
            if pid == self_pid {
                let _ = fs::remove_file(dir.join("node.pid"));
                return;
            }
            let _ = Command::new("kill").arg("-9").arg(pid.to_string()).status();
        }
    }
    let _ = fs::remove_file(dir.join("node.pid"));
}
