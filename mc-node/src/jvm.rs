//! 0.5.0：Fabric（Java 版）引擎 —— **独立 JVM 子进程**。
//!
//! 0.4.3 及以前用 `JNI_CreateJavaVM` 在节点进程内建 VM，带来三个无解问题：
//!   1. JNI 规定一个进程只能创建一个 JVM，`DestroyJavaVM` 后不能重建；
//!      服务端一旦退出（很多 mod 会主动 System.exit），再点「启动」必定 -1/-5。
//!   2. 服务端调 `System.exit()` 会把节点（面板 HTTP 服务）一起带走。
//!   3. 控制台靠 dup2 接管 fd 1/2，进程退出即「控制台连接已断开」。
//!
//! 0.5.0 改为：主节点 spawn 自身 ELF 的 `run-java` 子命令，在**全新进程**里
//! dlopen libjvm.so → JNI_CreateJavaVM → 调用主类。子进程天然继承
//! stdin/stdout/stderr 管道，节点用 `console::attach` 采集；每次启动都是干净进程，
//! 可以无限次启停；mod 停服只结束子进程，面板常驻、控制台缓冲与轮询不中断。
//!
//! ELF 位于 nativeLibraryDir（只读、可执行），符合 Android 10+ 的 W^X 限制。

use std::ffi::{CStr, CString};
use std::io::{BufRead, BufReader, Write};
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicPtr;
use std::sync::Arc;
use std::thread;

use crate::json::{self, Json};

const RTLD_NOW: c_int = 0x0002;
const RTLD_GLOBAL: c_int = 0x0100;
/// 1.8 版本号在 JDK 8 ~ JDK 25 上都能被接受。
const JNI_VERSION_1_8: c_int = 0x0001_0008;

// JNINativeInterface_ 函数表下标（与 jni-sys 0.3 的字段顺序一致）。
const IDX_FIND_CLASS: usize = 6;
const IDX_EXCEPTION_DESCRIBE: usize = 16;
const IDX_EXCEPTION_CLEAR: usize = 17;
const IDX_GET_STATIC_METHOD_ID: usize = 113;
const IDX_CALL_STATIC_VOID_METHOD_A: usize = 143;
const IDX_CALL_STATIC_OBJECT_METHOD_A: usize = 116;
const IDX_NEW_STRING_UTF: usize = 167;
const IDX_GET_STRING_UTF_CHARS: usize = 169;
const IDX_RELEASE_STRING_UTF_CHARS: usize = 170;
const IDX_NEW_OBJECT_ARRAY: usize = 172;
const IDX_SET_OBJECT_ARRAY_ELEMENT: usize = 174;
const IDX_EXCEPTION_CHECK: usize = 228;

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *mut c_char;
}

#[repr(C)]
struct JavaVmOption {
    option_string: *const c_char,
    extra_info: *mut c_void,
}

#[repr(C)]
struct JavaVmInitArgs {
    version: c_int,
    n_options: c_int,
    options: *mut JavaVmOption,
    ignore_unrecognized: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
union JniValue {
    l: *mut c_void,
    i: c_int,
}

type CreateJavaVmFn =
    unsafe extern "system" fn(*mut *mut c_void, *mut *mut c_void, *mut JavaVmInitArgs) -> c_int;

/// 一次 Java 启动所需的全部参数（可序列化到 plan 文件交给子进程）。
pub struct LaunchPlan {
    pub jre_dir: PathBuf,
    pub work_dir: PathBuf,
    pub jar: PathBuf,
    pub game_jar: Option<PathBuf>,
    pub class_path: String,
    pub main_class: String,
    /// 0.5.0：main(String[]) 的参数，普通服务端为 ["nogui"]，
    /// 在线搭建跑 Fabric installer 时为 ["server", "-mcversion", ...]。
    pub main_args: Vec<String>,
    pub native_lib_dir: PathBuf,
    pub xmx_mb: u32,
    pub extra_options: Vec<String>,
    /// 0.5.0：bionic/glibc SONAME 兼容 stub 目录（App 首启从 assets 释放）。
    pub compat_dir: PathBuf,
    /// 0.5.0：随包 cacerts 信任库，修 trustAnchors 为空导致的 HTTPS 全面失败。
    pub cacerts: PathBuf,
}

impl LaunchPlan {
    fn jvm_options(&self) -> Vec<String> {
        let mut list = vec![
            format!("-Djava.home={}", self.jre_dir.display()),
            format!("-Djava.class.path={}", self.class_path),
            format!("-Duser.home={}", self.work_dir.display()),
            format!("-Djava.io.tmpdir={}", self.work_dir.join("tmp").display()),
            format!("-Djava.library.path={}", self.native_lib_dir.display()),
            "-Duser.timezone=Asia/Shanghai".to_owned(),
            "-Duser.language=zh".to_owned(),
            "-Duser.country=CN".to_owned(),
            "-Dfile.encoding=UTF-8".to_owned(),
            "-Dstdout.encoding=UTF-8".to_owned(),
            "-Dstderr.encoding=UTF-8".to_owned(),
            "-Dsun.stdout.encoding=UTF-8".to_owned(),
            "-Dsun.stderr.encoding=UTF-8".to_owned(),
            "-Djava.awt.headless=true".to_owned(),
            "-Dlog4j2.disableJmx=true".to_owned(),
            format!("-Duser.dir={}", self.work_dir.display()),
            format!("-Xmx{}M", self.xmx_mb.max(512)),
            "-Xms256M".to_owned(),
            "-XX:+UseSerialGC".to_owned(),
            "-Dmcnode.engine=fabric".to_owned(),
            // 注意：不要加 -Djava.security.manager=allow。0.5.0 曾加上它想压掉
            // 旧库的弃用警告，结果 JDK 24 起（JEP 486）SecurityManager 被
            // 永久禁用，任何 allow/default 值都会让 VM 在 initPhase1 直接失败：
            // "Error occurred during initialization of VM ... Enabling a
            //  Security Manager is not supported."（0.5.1 真机日志实证）。
            // 不设置该属性时 JDK 17/21/25 都能正常启动，缺的只是一条警告。
        ];
        // 0.5.0：Termux 精简 JRE 里没有 lib/security/cacerts，
        // authlib / meta API / 下载器全部会因 trustAnchors 为空而 SSL 握手失败。
        // 显式指向随包释放的信任库，Java 侧联网能力就此恢复。
        if self.cacerts.is_file() {
            list.push(format!(
                "-Djavax.net.ssl.trustStore={}",
                self.cacerts.display()
            ));
            list.push("-Djavax.net.ssl.trustStorePassword=changeit".to_owned());
            list.push("-Djavax.net.ssl.trustStoreType=JKS".to_owned());
        }
        if let Some(game_jar) = &self.game_jar {
            list.push(format!(
                "-D{}={}",
                crate::fabric::GAME_JAR_PROPERTY,
                game_jar.display()
            ));
            list.push(format!(
                "-D{}.server={}",
                crate::fabric::GAME_JAR_PROPERTY,
                game_jar.display()
            ));
        }
        for extra in &self.extra_options {
            list.push(extra.clone());
        }
        list
    }

    pub fn to_json(&self) -> Json {
        let mut obj = Json::obj();
        obj.set("jre_dir", Json::Str(self.jre_dir.display().to_string()));
        obj.set("work_dir", Json::Str(self.work_dir.display().to_string()));
        obj.set("jar", Json::Str(self.jar.display().to_string()));
        obj.set(
            "game_jar",
            match &self.game_jar {
                Some(path) => Json::Str(path.display().to_string()),
                None => Json::Str(String::new()),
            },
        );
        obj.set("class_path", Json::Str(self.class_path.clone()));
        obj.set("main_class", Json::Str(self.main_class.clone()));
        obj.set(
            "main_args",
            Json::Arr(self.main_args.iter().cloned().map(Json::Str).collect()),
        );
        obj.set(
            "native_lib_dir",
            Json::Str(self.native_lib_dir.display().to_string()),
        );
        obj.set("xmx_mb", Json::Num(self.xmx_mb as f64));
        obj.set(
            "extra_options",
            Json::Arr(self.extra_options.iter().cloned().map(Json::Str).collect()),
        );
        obj.set(
            "compat_dir",
            Json::Str(self.compat_dir.display().to_string()),
        );
        obj.set("cacerts", Json::Str(self.cacerts.display().to_string()));
        obj
    }

    pub fn from_json(value: &Json) -> Result<Self, String> {
        let text = |key: &str| -> Result<String, String> {
            value
                .get(key)
                .and_then(Json::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("plan 缺少 {key}"))
        };
        let arr = |key: &str| -> Vec<String> {
            value
                .get(key)
                .and_then(Json::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(Json::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        let game = text("game_jar")?;
        Ok(Self {
            jre_dir: PathBuf::from(text("jre_dir")?),
            work_dir: PathBuf::from(text("work_dir")?),
            jar: PathBuf::from(text("jar")?),
            game_jar: if game.is_empty() {
                None
            } else {
                Some(PathBuf::from(game))
            },
            class_path: text("class_path")?,
            main_class: text("main_class")?,
            main_args: {
                let v = arr("main_args");
                if v.is_empty() {
                    vec!["nogui".to_owned()]
                } else {
                    v
                }
            },
            native_lib_dir: PathBuf::from(text("native_lib_dir")?),
            xmx_mb: value
                .get("xmx_mb")
                .and_then(Json::as_u64)
                .unwrap_or(1536) as u32,
            extra_options: arr("extra_options"),
            compat_dir: PathBuf::from(text("compat_dir").unwrap_or_default()),
            cacerts: PathBuf::from(text("cacerts").unwrap_or_default()),
        })
    }
}

/// 主节点侧：启动一个独立的 Java 子进程。
///
/// 返回 `Child` 交给 `console::attach`，与 Horizon 引擎走完全相同的管道采集路径。
pub fn spawn_child(plan: &LaunchPlan, log_file: Option<std::fs::File>) -> Result<Child, String> {
    let plan_path = plan.work_dir.join("mcnode-java-plan.json");
    std::fs::write(&plan_path, plan.to_json().to_string_compact())
        .map_err(|e| format!("写入 Java 启动计划失败：{e}"))?;

    // 自身 ELF：从 nativeLibraryDir 执行，不触碰 /data/data/.../files 里的 ELF。
    let self_exe = plan.native_lib_dir.join("libmcnode.so");
    if !self_exe.exists() {
        return Err(format!(
            "找不到节点可执行文件 {}（无法启动 Java 子进程）",
            self_exe.display()
        ));
    }

    let lib_path = preload_dirs(&plan.jre_dir, &plan.native_lib_dir)
        .iter()
        .map(|dir| dir.display().to_string())
        .chain(std::iter::once(plan.compat_dir.display().to_string()))
        .collect::<Vec<_>>()
        .join(":");

    let mut command = Command::new(&self_exe);
    command
        .arg("run-java")
        .arg("--plan")
        .arg(&plan_path)
        .current_dir(&plan.work_dir)
        .env("LD_LIBRARY_PATH", &lib_path)
        .env("JAVA_HOME", plan.jre_dir.display().to_string())
        .env("TMPDIR", plan.work_dir.join("tmp").display().to_string())
        .env("MC_NODE_COMPAT_DIR", plan.compat_dir.display().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(file) = log_file {
        // 日志由 console::attach 负责，这里只是保持接口对称。
        drop(file);
    }
    let child = command
        .spawn()
        .map_err(|e| format!("启动 Java 子进程失败：{e}"))?;
    Ok(child)
}

/// 子进程入口：`libmcnode.so run-java --plan <file>`。
/// 返回值即进程退出码；所有输出直接写 stdout/stderr，由父节点采集。
pub fn run_java_entry(args: &[String]) -> i32 {
    let mut plan_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--plan" {
            plan_path = args.get(i + 1).map(PathBuf::from);
            i += 2;
        } else {
            i += 1;
        }
    }
    let Some(path) = plan_path else {
        eprintln!("[mc-node] run-java 缺少 --plan 参数");
        return 2;
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("[mc-node] 读取 Java 启动计划失败：{error}");
            return 2;
        }
    };
    let value = match json::parse(&text) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("[mc-node] 解析 Java 启动计划失败：{error}");
            return 2;
        }
    };
    let plan = match LaunchPlan::from_json(&value) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("[mc-node] Java 启动计划无效：{error}");
            return 2;
        }
    };
    match run_java_child(&plan) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("[mc-node] Java 服务端启动失败：{error}");
            1
        }
    }
}

fn run_java_child(plan: &LaunchPlan) -> Result<i32, String> {
    let jvm_lib = jvm_library(&plan.jre_dir);
    if !jvm_lib.exists() {
        return Err(format!(
            "未找到 libjvm.so：{}（JRE 可能未解压完成）",
            jvm_lib.display()
        ));
    }
    if !plan.jar.exists() && plan.main_class != "net.fabricmc.installer.ServerLauncher" {
        return Err(format!("服务端 jar 不存在：{}", plan.jar.display()));
    }
    std::fs::create_dir_all(plan.work_dir.join("tmp"))
        .map_err(|error| format!("创建 JVM 临时目录失败：{error}"))?;

    println!("[mc-node] Java 子进程就绪：pid {}", std::process::id());
    println!("[mc-node] JRE：{}", plan.jre_dir.display());
    println!("[mc-node] 工作目录：{}", plan.work_dir.display());
    println!("[mc-node] 主类：{}", plan.main_class);
    let _ = std::io::stdout().flush();

    // 0.5.0：先预加载 bionic/glibc SONAME 兼容 stub。
    // 玩家 mod 自带的 native .so（JNA / sqlite-jdbc / async-profiler）按 glibc 编译，
    // DT_NEEDED 写的是 libc.so.6 / libm.so.6 / libdl.so.2，Android bionic 只提供
    // libc.so / libm.so / libdl.so。把同名 stub 以 RTLD_GLOBAL 拉起来后，
    // linker 解析 NEEDED 时就能命中，符号由 stub 依赖链上的真 bionic 库提供。
    for line in preload_compat(&plan.native_lib_dir, &plan.compat_dir) {
        println!("{line}");
    }
    for line in preload_runtime_deps(&plan.jre_dir, &plan.native_lib_dir) {
        println!("{line}");
    }
    println!(
        "[mc-node] 正在创建 JVM：{}（-Xmx{}M）",
        jvm_lib.display(),
        plan.xmx_mb.max(512)
    );
    let _ = std::io::stdout().flush();

    let vm_slot = Arc::new(AtomicPtr::new(std::ptr::null_mut()));
    let env = unsafe { boot(&jvm_lib, plan, &vm_slot) }?;
    unsafe { log_java_version(env) };
    println!(
        "[mc-node] 调用 {}#main({})",
        plan.main_class,
        plan.main_args.join(" ")
    );
    let _ = std::io::stdout().flush();
    let code = unsafe { invoke_main(env, plan) };
    // DestroyJavaVM 会等所有非守护线程结束（服务端停完）才返回。
    unsafe { destroy_vm(&vm_slot) };
    println!("[mc-node] JVM 已退出（exit code {}）", code.unwrap_or(0));
    let _ = std::io::stdout().flush();
    Ok(code.unwrap_or(0))
}

fn jvm_library(jre: &Path) -> PathBuf {
    const RELATIVE: [&str; 5] = [
        "lib/server/libjvm.so",
        "lib/aarch64/server/libjvm.so",
        "lib/aarch64/libjvm.so",
        "lib/libjvm.so",
        "server/libjvm.so",
    ];
    for candidate in RELATIVE {
        let path = jre.join(candidate);
        if path.exists() {
            return path;
        }
    }
    if let Ok(entries) = std::fs::read_dir(jre) {
        for entry in entries.flatten() {
            let nested = entry.path();
            if !nested.is_dir() {
                continue;
            }
            for candidate in RELATIVE {
                let path = nested.join(candidate);
                if path.exists() {
                    return path;
                }
            }
        }
    }
    jre.join("lib/server/libjvm.so")
}

fn cstring(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap_or_else(|_| CString::new("").unwrap())
}

unsafe fn jni_slot(env: *mut c_void, index: usize) -> *mut c_void {
    let table = *(env as *const *const *const c_void);
    *table.add(index) as *mut c_void
}

unsafe fn jni_vm_slot(vm: *mut c_void, index: usize) -> *mut c_void {
    let table = *(vm as *const *const *const c_void);
    *table.add(index) as *mut c_void
}

unsafe fn call_find_class(env: *mut c_void, name: &CString) -> *mut c_void {
    let func: unsafe extern "system" fn(*mut c_void, *const c_char) -> *mut c_void =
        std::mem::transmute(jni_slot(env, IDX_FIND_CLASS));
    func(env, name.as_ptr())
}

unsafe fn call_get_static_method(
    env: *mut c_void,
    class: *mut c_void,
    name: &CString,
    signature: &CString,
) -> *mut c_void {
    let func: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const c_char,
        *const c_char,
    ) -> *mut c_void = std::mem::transmute(jni_slot(env, IDX_GET_STATIC_METHOD_ID));
    func(env, class, name.as_ptr(), signature.as_ptr())
}

unsafe fn call_static_void(
    env: *mut c_void,
    class: *mut c_void,
    method: *mut c_void,
    args: &[JniValue],
) {
    let func: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *const JniValue) =
        std::mem::transmute(jni_slot(env, IDX_CALL_STATIC_VOID_METHOD_A));
    func(env, class, method, args.as_ptr());
}

unsafe fn call_static_object(
    env: *mut c_void,
    class: *mut c_void,
    method: *mut c_void,
    args: &[JniValue],
) -> *mut c_void {
    let func: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *const JniValue,
    ) -> *mut c_void = std::mem::transmute(jni_slot(env, IDX_CALL_STATIC_OBJECT_METHOD_A));
    func(env, class, method, args.as_ptr())
}

unsafe fn call_new_string(env: *mut c_void, value: &CString) -> *mut c_void {
    let func: unsafe extern "system" fn(*mut c_void, *const c_char) -> *mut c_void =
        std::mem::transmute(jni_slot(env, IDX_NEW_STRING_UTF));
    func(env, value.as_ptr())
}

unsafe fn call_new_object_array(
    env: *mut c_void,
    length: c_int,
    element_class: *mut c_void,
) -> *mut c_void {
    let func: unsafe extern "system" fn(
        *mut c_void,
        c_int,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void = std::mem::transmute(jni_slot(env, IDX_NEW_OBJECT_ARRAY));
    func(env, length, element_class, std::ptr::null_mut())
}

unsafe fn call_set_object_array(
    env: *mut c_void,
    array: *mut c_void,
    index: c_int,
    value: *mut c_void,
) {
    let func: unsafe extern "system" fn(*mut c_void, *mut c_void, c_int, *mut c_void) =
        std::mem::transmute(jni_slot(env, IDX_SET_OBJECT_ARRAY_ELEMENT));
    func(env, array, index, value);
}

unsafe fn exception_pending(env: *mut c_void) -> bool {
    let func: unsafe extern "system" fn(*mut c_void) -> u8 =
        std::mem::transmute(jni_slot(env, IDX_EXCEPTION_CHECK));
    func(env) != 0
}

unsafe fn clear_exception(env: *mut c_void) {
    let describe: unsafe extern "system" fn(*mut c_void) =
        std::mem::transmute(jni_slot(env, IDX_EXCEPTION_DESCRIBE));
    describe(env);
    let clear: unsafe extern "system" fn(*mut c_void) =
        std::mem::transmute(jni_slot(env, IDX_EXCEPTION_CLEAR));
    clear(env);
}

unsafe fn destroy_vm(vm: &Arc<AtomicPtr<c_void>>) {
    let handle = vm.load(std::sync::atomic::Ordering::SeqCst);
    if handle.is_null() {
        return;
    }
    let func: unsafe extern "system" fn(*mut c_void) -> c_int =
        std::mem::transmute(jni_vm_slot(handle, 3));
    func(handle);
}

/// Termux 版 libjvm.so 的依赖链：libjvm → libandroid-spawn → libc++_shared；
/// libjli/libzip → libz.so.1。
const PRELOAD_DEPS: [&str; 3] = ["libc++_shared.so", "libandroid-spawn.so", "libz.so.1"];

/// 0.5.0：glibc SONAME 兼容 stub。
///
/// 这些 .so 随 APK 放在 `lib/arm64-v8a/libgcompat_*.so`，由系统解压到只读的
/// nativeLibraryDir（Android 10+ 禁止 dlopen 私有可写目录下的 ELF）。
/// 文件名无所谓，ELF 里的 DT_SONAME 才是 linker 按 NEEDED 匹配时用的名字。
/// 每个 stub 都引用了真实的 bionic 库，符号会沿依赖链解析到 libc.so / libm.so。
const COMPAT_STUBS: [(&str, &str); 5] = [
    ("libc.so.6", "libgcompat_libc.so"),
    ("libm.so.6", "libgcompat_libm.so"),
    ("libdl.so.2", "libgcompat_libdl.so"),
    ("libpthread.so.0", "libgcompat_libpthread.so"),
    ("librt.so.1", "libgcompat_librt.so"),
];

fn push_unique_dir(list: &mut Vec<PathBuf>, value: PathBuf) {
    if !list.iter().any(|item| item == &value) {
        list.push(value);
    }
}

fn preload_dirs(jre_dir: &Path, native_lib_dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for rel in ["", "lib", "lib/server", "lib/aarch64", "lib/aarch64/server", "bin"] {
        let dir = if rel.is_empty() {
            jre_dir.to_path_buf()
        } else {
            jre_dir.join(rel)
        };
        push_unique_dir(&mut dirs, dir);
    }
    if let Ok(entries) = std::fs::read_dir(jre_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            push_unique_dir(&mut dirs, path.join("lib"));
            push_unique_dir(&mut dirs, path);
        }
    }
    push_unique_dir(&mut dirs, native_lib_dir.to_path_buf());
    dirs
}

fn dlopen_report(path: &Path, label: &str) -> String {
    let Ok(text) = CString::new(path.display().to_string()) else {
        return format!("PRELOAD {label}：路径非法 {}", path.display());
    };
    unsafe { dlerror() };
    let handle = unsafe { dlopen(text.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
    if handle.is_null() {
        let raw = unsafe { dlerror() };
        let reason = if raw.is_null() {
            "未知原因".to_owned()
        } else {
            unsafe { CStr::from_ptr(raw) }
                .to_string_lossy()
                .into_owned()
        };
        format!("PRELOAD {label}：{} -> 失败：{reason}", path.display())
    } else {
        format!("PRELOAD {label}：{} -> ok", path.display())
    }
}

/// 预加载 glibc SONAME 兼容 stub（优先 nativeLibraryDir，其次兼容目录）。
fn preload_compat(native_lib_dir: &Path, compat_dir: &Path) -> Vec<String> {
    let mut lines = Vec::new();
    for (soname, file_name) in COMPAT_STUBS {
        let primary = native_lib_dir.join(file_name);
        let fallback = compat_dir.join(soname);
        let path = if primary.is_file() { primary } else { fallback };
        if !path.is_file() {
            lines.push(format!("COMPAT {soname}：未找到 {}（跳过，仅影响部分 Mod 的原生库）", path.display()));
            continue;
        }
        lines.push(dlopen_report(&path, soname));
    }
    lines
}

fn preload_runtime_deps(jre_dir: &Path, native_lib_dir: &Path) -> Vec<String> {
    let dirs = preload_dirs(jre_dir, native_lib_dir);
    let mut lines = Vec::new();
    for name in PRELOAD_DEPS {
        let mut file_names: Vec<&str> = vec![name];
        if name == "libz.so.1" {
            file_names.push("libz.so");
        }
        if name == "libc++_shared.so" {
            file_names.push("libc++.so");
        }
        let mut found: Option<PathBuf> = None;
        'outer: for dir in dirs.iter() {
            for file_name in file_names.iter() {
                let candidate = dir.join(file_name);
                if candidate.is_file() {
                    found = Some(candidate);
                    break 'outer;
                }
            }
        }
        match found {
            Some(path) => lines.push(dlopen_report(&path, name)),
            None => lines.push(format!("PRELOAD {name}：未找到（已查找 {} 个目录）", dirs.len())),
        }
    }
    lines
}

unsafe fn boot(
    jvm_lib: &Path,
    plan: &LaunchPlan,
    vm_slot: &Arc<AtomicPtr<c_void>>,
) -> Result<*mut c_void, String> {
    let path = cstring(&jvm_lib.display().to_string());
    let handle = dlopen(path.as_ptr(), RTLD_NOW | RTLD_GLOBAL);
    if handle.is_null() {
        let raw = dlerror();
        let message = if raw.is_null() {
            "未知原因".to_owned()
        } else {
            CStr::from_ptr(raw).to_string_lossy().into_owned()
        };
        return Err(format!("dlopen libjvm.so 失败：{message}"));
    }
    let symbol = cstring("JNI_CreateJavaVM");
    let entry = dlsym(handle, symbol.as_ptr());
    if entry.is_null() {
        return Err("libjvm.so 未导出 JNI_CreateJavaVM".to_owned());
    }
    let create: CreateJavaVmFn = std::mem::transmute(entry);

    let option_strings: Vec<CString> = plan
        .jvm_options()
        .iter()
        .map(|line| cstring(line))
        .collect();
    let mut options: Vec<JavaVmOption> = option_strings
        .iter()
        .map(|line| JavaVmOption {
            option_string: line.as_ptr(),
            extra_info: std::ptr::null_mut(),
        })
        .collect();
    let mut args = JavaVmInitArgs {
        version: JNI_VERSION_1_8,
        n_options: options.len() as c_int,
        options: options.as_mut_ptr(),
        ignore_unrecognized: 1,
    };
    let mut vm: *mut c_void = std::ptr::null_mut();
    let mut env: *mut c_void = std::ptr::null_mut();
    let code = create(&mut vm, &mut env, &mut args);
    if code != 0 || vm.is_null() || env.is_null() {
        let reason = match code {
            -1 => "JNI_ERR：一般错误",
            -2 => "JNI_EDETACHED：当前线程未附加到 VM",
            -3 => "JNI_EVERSION：JNI 版本不被该 JRE 支持",
            -4 => "JNI_ENOMEM：内存不足，请调低 -Xmx 后重试",
            -5 => "JNI_EEXIST：本进程已存在 Java 虚拟机",
            -6 => "JNI_EINVAL：JVM 启动参数无效",
            0 => "创建返回成功但 VM / JNIEnv 句柄为空",
            _ => "未知错误",
        };
        return Err(format!("JNI_CreateJavaVM 返回 {code}：{reason}。"));
    }
    vm_slot.store(vm, std::sync::atomic::Ordering::SeqCst);
    Ok(env)
}

unsafe fn log_java_version(env: *mut c_void) {
    let class_name = cstring("java/lang/System");
    let class = call_find_class(env, &class_name);
    if class.is_null() {
        clear_exception(env);
        return;
    }
    let name = cstring("getProperty");
    let signature = cstring("(Ljava/lang/String;)Ljava/lang/String;");
    let method = call_get_static_method(env, class, &name, &signature);
    if method.is_null() {
        clear_exception(env);
        return;
    }
    let key = cstring("java.version");
    let key_string = call_new_string(env, &key);
    let value = call_static_object(env, class, method, &[JniValue { l: key_string }]);
    if value.is_null() {
        clear_exception(env);
        return;
    }
    let get_chars: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u8) -> *mut c_char =
        std::mem::transmute(jni_slot(env, IDX_GET_STRING_UTF_CHARS));
    let release: unsafe extern "system" fn(*mut c_void, *mut c_void, *const c_char) =
        std::mem::transmute(jni_slot(env, IDX_RELEASE_STRING_UTF_CHARS));
    let raw = get_chars(env, value, std::ptr::null_mut());
    if !raw.is_null() {
        let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
        release(env, value, raw);
        println!("[mc-node] JVM 已创建：java.version={text}");
    }
}

unsafe fn invoke_main(env: *mut c_void, plan: &LaunchPlan) -> Option<i32> {
    let class_name = cstring(&plan.main_class.replace('.', "/"));
    let class = call_find_class(env, &class_name);
    if class.is_null() {
        clear_exception(env);
        eprintln!("[mc-node] 启动失败：找不到主类 {}", plan.main_class);
        return Some(1);
    }
    let name = cstring("main");
    let signature = cstring("([Ljava/lang/String;)V");
    let method = call_get_static_method(env, class, &name, &signature);
    if method.is_null() {
        clear_exception(env);
        eprintln!(
            "[mc-node] 启动失败：{} 没有 main(String[])",
            plan.main_class
        );
        return Some(1);
    }
    let string_class_name = cstring("java/lang/String");
    let string_class = call_find_class(env, &string_class_name);
    let array = call_new_object_array(env, plan.main_args.len() as c_int, string_class);
    for (index, arg) in plan.main_args.iter().enumerate() {
        let text = cstring(arg);
        let value = call_new_string(env, &text);
        call_set_object_array(env, array, index as c_int, value);
    }
    call_static_void(env, class, method, &[JniValue { l: array }]);
    if exception_pending(env) {
        clear_exception(env);
        return Some(1);
    }
    Some(0)
}

/// 供 manager 复用：把一段既有日志文件接进控制台（改 fd 前的旧输出）。
/// 0.5.0：JVM 已改为独立子进程，这里只保留给 Horizon 引擎的历史日志回放。
pub fn tail_log_into_console(path: &Path, console: Arc<std::sync::Mutex<crate::console::Console>>) {
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    thread::spawn(move || {
        let mut reader = BufReader::new(file);
        let mut buffer = String::new();
        while let Ok(read) = reader.read_line(&mut buffer) {
            if read == 0 {
                break;
            }
            let line = buffer.trim_end().to_owned();
            crate::console::handle(&console).push("out", line);
            buffer.clear();
        }
    });
}

/// 0.5.0：JNI 单例限制已随「独立子进程」架构彻底消失。
/// 保留这两个函数是为了面板 /api/runtime 的字段兼容，语义改为「是否受限」。
pub fn jvm_slot_consumed() -> bool {
    false
}

pub fn active_jre_dir() -> Option<String> {
    None
}

pub fn ensure_java_version(_jre_dir: &Path) -> Result<(), String> {
    Ok(())
}
