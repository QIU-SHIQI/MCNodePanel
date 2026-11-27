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

pub struct Instance {
    pub meta: InstanceMeta,
    pub child: Option<Child>,
    pub started_at: Option<u64>,
    /// 0.2.4：实例控制台，真实接管该实例进程的 stdin / stdout / stderr。
    /// 每个实例一份，跟着实例走，不会串到别的实例。
    pub console: Arc<Mutex<Console>>,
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
            let dir = entry.path();
            if !dir.is_dir() || !dir.join("node.json").exists() {
                continue;
            }
            let text = fs::read_to_string(dir.join("node.json")).map_err(|e| e.to_string())?;
            let value = crate::json::parse(&text)?;
            let meta = match InstanceMeta::from_json(&value) {
                Ok(meta) => meta,
                Err(error) => {
                    eprintln!("[mc-node] 跳过实例 {}: {error}", dir.display());
                    continue;
                }
            };
            kill_stale(&dir);
            let console = Console::shared();
            replay_console(&dir, &console);
            instances.insert(
                meta.id.clone(),
                Instance {
                    meta,
                    child: None,
                    started_at: None,
                    console,
                },
            );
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
        resolve_path(&self.root, &self.config.data_dir).join(id)
    }

    pub fn status(&mut self, id: &str) -> Json {
        let mut alive = false;
        let mut result = {
            let Some(instance) = self.instances.get_mut(id) else {
                return crate::json! { "id" => id, "phase" => "missing" };
            };
            let mut exit_code: Option<i32> = None;
            if let Some(child) = instance.child.as_mut() {
                match child.try_wait() {
                    Ok(None) => alive = true,
                    Ok(Some(status)) => exit_code = Some(status.code().unwrap_or(-1)),
                    Err(_) => alive = true,
                }
            }
            if exit_code.is_some() {
                // 0.2.4：进程自己退出（崩溃 / 手动结束后台）也要在控制台留痕。
                instance.child = None;
                crate::console::handle(&instance.console).mark_exited(exit_code);
            }
            crate::json! {
                "id" => instance.meta.id.as_str(),
                "name" => instance.meta.name.as_str(),
                "phase" => if alive { "running" } else { "stopped" },
                "game_port" => instance.meta.game_port,
                "panel_port" => instance.meta.panel_port,
                "started_at" => instance.started_at.unwrap_or(0),
                "autostart" => instance.meta.autostart,
            }
        };
        if alive {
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
        let dir = self.instance_dir(id);
        if !dir.join("pumpkin.toml").exists() {
            return Err("pumpkin.toml 不存在".into());
        }
        let bin = server_binary(&self.config)?;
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
        crate::console::attach(&instance.console, pid, stdin, stdout, stderr, Some(log));
        instance.child = Some(child);
        instance.started_at = Some(now_secs());
        Ok(())
    }

    pub fn stop(&mut self, id: &str) -> Result<(), String> {
        if !self.instances.contains_key(id) {
            return Err("实例不存在".into());
        }
        if self
            .instances
            .get(id)
            .and_then(|instance| instance.child.as_ref())
            .is_none()
        {
            return Err("实例未运行".into());
        }
        let deadline = Instant::now() + Duration::from_secs(10);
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
        if self
            .instances
            .get(id)
            .and_then(|instance| instance.child.as_ref())
            .is_some()
        {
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
        let dir = self.instance_dir(&id);
        fs::create_dir_all(dir.join("logs")).map_err(|e| e.to_string())?;
        let pick = self.allocate_ports(request.game_port)?;
        let meta = InstanceMeta {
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
        let overrides = vec![
            ("motd".to_owned(), pumpkin::quote(&request.motd)),
            (
                "default_gamemode".to_owned(),
                pumpkin::quote(&pascal_or(&request.game_mode, "Survival")),
            ),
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
        let template = pumpkin::template_with("由 MC Node 生成：Pumpkin 26.3 Rust 服务端", &overrides)?;
        fs::write(dir.join("pumpkin.toml"), template).map_err(|e| e.to_string())?;
        fs::write(dir.join("node.json"), meta.to_json().to_string_compact())
            .map_err(|e| e.to_string())?;
        self.instances.insert(
            id.clone(),
            Instance {
                meta: meta.clone(),
                child: None,
                started_at: None,
                console: Console::shared(),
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

    /// 修改实例游戏端口：只替换成指定端口，监听地址与其它配置保持不变。
    pub fn set_game_port(&mut self, id: &str, port: u16) -> Result<Json, String> {
        let old = self
            .instances
            .get(id)
            .map(|instance| instance.meta.game_port)
            .ok_or_else(|| "实例不存在".to_owned())?;
        if old == port {
            return Ok(crate::json! {
                "game_port" => port,
                "changed" => false,
                "restart_required" => false,
            });
        }
        self.check_port(Some(id), port)?;
        let dir = self.instance_dir(id);
        let path = dir.join("pumpkin.toml");
        let original = fs::read_to_string(&path).map_err(|e| format!("读取 pumpkin.toml 失败: {e}"))?;
        let address = pumpkin::current_value(&original, "networking.java.address")
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| "0.0.0.0:25565".to_owned());
        let next_address = pumpkin::with_port(&address, port);
        let updated = pumpkin::apply(
            &original,
            &[(
                "networking.java.address".to_owned(),
                pumpkin::quote(&next_address),
            )],
        )?;
        pumpkin::validate(&updated)?;
        fs::copy(&path, dir.join("pumpkin.toml.bak"))
            .map_err(|e| format!("备份 pumpkin.toml 失败: {e}"))?;
        fs::write(&path, &updated).map_err(|e| format!("写入 pumpkin.toml 失败: {e}"))?;
        let running = self
            .instances
            .get(id)
            .and_then(|instance| instance.child.as_ref())
            .is_some();
        if let Some(instance) = self.instances.get_mut(id) {
            instance.meta.game_port = port;
            let json = instance.meta.to_json().to_string_compact();
            let _ = fs::write(dir.join("node.json"), json);
        }
        Ok(crate::json! {
            "game_port" => port,
            "address" => next_address.as_str(),
            "changed" => true,
            "running" => running,
            "restart_required" => running,
        })
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        if !self.instances.contains_key(id) {
            return Err("实例不存在".into());
        }
        // 运行中的实例先停机再删除：旧版直接返回“请先停止实例”，
        // 面板上表现为点删除毫无反应，属于误用最多的入口。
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
    if let Ok(pid) = text.trim().parse::<i32>() {
        if pid > 0 {
            let _ = Command::new("kill").arg("-9").arg(pid.to_string()).status();
        }
    }
    let _ = fs::remove_file(dir.join("node.pid"));
}
