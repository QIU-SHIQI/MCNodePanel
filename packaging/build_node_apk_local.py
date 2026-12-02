#!/usr/bin/env python3
"""在本机构建 MC Node APK（不依赖 cargo 构建脚本）。

工具链：Rust 1.90 rustc + NDK clang（编译两个 Rust ELF）、JDK 25、Android SDK build-tools 35.0.0。
用法：python packaging/build_node_apk_local.py
"""

import hashlib
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKSPACE = ROOT.parent
SDK = WORKSPACE / ".toolchain" / "android-sdk"
JDK = WORKSPACE / ".toolchain" / "jdk25" / "jdk-25.0.5.1+2"
JDK_CACERTS = JDK / "lib" / "security" / "cacerts"
# 0.5.2：随包官方 Fabric Installer 1.1.2（用户提供的官方 jar，212 KB）。
BUNDLED_INSTALLER = ROOT / "packaging" / "assets" / "fabric-installer.jar"
# 0.5.6：随包 natfrp（SakuraFrp）frpc —— 官方 linux arm64 静态构建（无 INTERP，
# 不依赖 bionic/glibc 任何 .so）。必须以 lib*.so 命名装进 nativeLibraryDir 才能执行
# （Android 10+ 禁止从应用数据目录 exec），与引擎、libmcnode.so 同一套手法。
FRPC_SOURCE = ROOT / "packaging" / "frpc_linux_arm64_noupx"
FRPC_CACHE = WORKSPACE / "work" / "frpc_linux_arm64_noupx"
FRPC_URL = (
    "https://nya.globalslb.net/natfrp/client/frpc/0.51.0-sakura-15.1/frpc_linux_arm64_noupx"
)
FRPC_SHA256 = "ca9d98fa75cb138b7f2320175812664cf6c0c6ce758efd060f01a37ec6264bd7"
INSTALLER_URL = "https://maven.fabricmc.net/net/fabricmc/fabric-installer/1.1.2/fabric-installer-1.1.2.jar"
INSTALLER_SHA256 = "61e035bf7bf70153e127440ce34de47c9036f0a2d0c65d1529454bd35ceefe4f"
INSTALLER_CACHE = WORKSPACE / "work" / "fabric-installer-1.1.2.jar"
FINGERPRINT = WORKSPACE / "work" / "mc-node-android.sha256"
BUILD_TOOLS = SDK / "build-tools" / "35.0.0"
ANDROID_JAR = SDK / "platforms" / "android-35" / "android.jar"
NDK_CLANG = (
    SDK
    / "ndk"
    / "28.2.13676358"
    / "toolchains"
    / "llvm"
    / "prebuilt"
    / "windows-x86_64"
    / "bin"
    / "aarch64-linux-android24-clang.cmd"
)
CARGO_BIN = Path.home() / ".cargo" / "bin"
APP = ROOT / "android-app"
BUILD = ROOT / "build-local"
MANIFEST = APP / "AndroidManifest.xml"
BASE_ELF = WORKSPACE / "work" / "mc-node-android.base"
PATCHED_ELF = WORKSPACE / "work" / "mc-node-android"


def ensure_frpc() -> Path:
    """返回 SHA-256 校验通过的 frpc 路径。

    优先用仓库 packaging/ 下的副本，其次 work/ 缓存；都没有就按官方 CDN 下载。
    三条路径都要过同一个哈希，避免把半截文件或被人替换过的二进制打进 APK。
    """
    for candidate in (FRPC_SOURCE, FRPC_CACHE):
        if candidate.exists():
            digest = hashlib.sha256(candidate.read_bytes()).hexdigest()
            if digest == FRPC_SHA256:
                return candidate
            print(f"frpc 哈希不符，忽略 {candidate}（{digest[:12]}…）")
    print(f"下载 natfrp frpc：{FRPC_URL}")
    FRPC_CACHE.parent.mkdir(parents=True, exist_ok=True)
    urllib.request.urlretrieve(FRPC_URL, FRPC_CACHE)
    digest = hashlib.sha256(FRPC_CACHE.read_bytes()).hexdigest()
    if digest != FRPC_SHA256:
        sys.exit(f"frpc 校验失败：期望 {FRPC_SHA256}，实际 {digest}")
    return FRPC_CACHE


def ensure_installer() -> Path:
    """Return a SHA-256 verified Fabric Installer jar.

    Clean clones do not contain the binary jar. Prefer a local copy, then the
    work cache, otherwise download the official 1.1.2 jar from Fabric Maven.
    """
    for candidate in (BUNDLED_INSTALLER, INSTALLER_CACHE):
        if candidate.exists():
            digest = hashlib.sha256(candidate.read_bytes()).hexdigest()
            if digest == INSTALLER_SHA256:
                return candidate
            print(f"fabric installer 哈希不符，忽略 {candidate}（{digest[:12]}…）")
    print(f"下载 Fabric Installer：{INSTALLER_URL}")
    INSTALLER_CACHE.parent.mkdir(parents=True, exist_ok=True)
    urllib.request.urlretrieve(INSTALLER_URL, INSTALLER_CACHE)
    digest = hashlib.sha256(INSTALLER_CACHE.read_bytes()).hexdigest()
    if digest != INSTALLER_SHA256:
        sys.exit(f"Fabric Installer 校验失败：期望 {INSTALLER_SHA256}，实际 {digest}")
    return INSTALLER_CACHE


def ensure_dir(path: Path) -> Path:
    """Windows 上目录可能因句柄占用 / pending-delete 而 rmtree 失败（静默），
    若直接 mkdir(exist_ok=True) 就会复用脏目录、把旧残留打进 APK。
    这里改为「改名隔离 -> 重建」，保证拿到的一定是空目录。
    0.4.3：不再删除旧目录（一次性删 50+ 文件会触发安全策略的批量删除保护），
    改名为 build-local.stale* 保留，由使用者自行清理。"""
    for attempt in range(6):
        if not path.exists():
            path.mkdir(parents=True, exist_ok=True)
            return path
        stale = path.with_name(f"{path.name}.stale-{int(time.time())}-{attempt}")
        try:
            path.rename(stale)
        except OSError:
            shutil.rmtree(path, ignore_errors=True)
            time.sleep(0.5)
            continue
        print(f"旧构建目录已隔离保留：{stale}")
        return path
    raise RuntimeError(f"无法准备空目录（仍被占用）：{path}")

# Pumpkin 官方 0.2.2+26.3-26.60 的 aarch64 Android 二进制校验和（0.2.6 起仅作回退备选）。
PUMPKIN_SHA256 = "77a0fc7f2ec01646b849524509043ba884a246a7687a838c78a7bfb40b171ab1"

# 0.2.7：Horizon 服务端引擎（aarch64 Android ELF），随包作为 libhorizon-client.so 安装。
# 相对 0.2.6 重新编译：filelock.rs 用 bionic flock 取代 Android 上恒返回 Unsupported 的
# std File::try_lock，save.rs/logging.rs/supervisor.rs 区分「被占用」与「不支持」。
HORIZON_ELF = WORKSPACE / "work" / "horizon-client-aarch64-android"
HORIZON_SHA256 = "b0382a9aef85f337342785ded80e030514bf56d74b5dae13756e0cf2cb28e8b8"

# Horizon prepared 资源（派生自游戏本体，仅本地自用，禁止外传），随包放入 assets。
HORIZON_RESOURCES = WORKSPACE / "work" / "horizon-resources-26.3"
ASSET_RESOURCES = "horizon-resources.zip"

# 0.4.0：PC 上 Horizon 客户端的真实世界存档 saves/新的世界，字节级原样搬运（不改一个字节）。
# 专用服按 saves/<world>/ 读取世界，之前一直没传 --world，引擎每次都开默认的空世界
# "New World"，导致玩家建筑 / 游戏规则 / 数据包设置全部没有保存下来，TNT 与地毯复制机
# 自然也不会运作。这里把它作为预置世界随包，首启释放后由 mc-node 挂到实例的 saves/ 下。
HORIZON_WORLD_TEMPLATE = WORKSPACE / "work" / "horizon-world" / "新的世界"
ASSET_WORLD = "horizon-world.zip"

# 0.2.9：随包多版本 JRE（Termux openjdk 17/21/25 精简版，各含 libandroid-spawn.so + libz.so.1）。
# 打包成 assets/jre{17,21,25}.zip，App 首启解压到 <节点根>/jre/<版本>，由 mc-node 进程内
# dlopen lib/server/libjvm.so + JNI_CreateJavaVM 启动 Fabric 服务端（不需要 spawn java）。
# 三份包由 packaging/build_jre_zip_multi.py --deb ... --version ... 生成。
JRE_BUNDLES = (
    ("17", "jre17.zip"),
    ("21", "jre21.zip"),
    ("25", "jre25.zip"),
)
JRE_ZIPS = {version: WORKSPACE / "work" / name for version, name in JRE_BUNDLES}
# JRE 包已由 packaging/build_jre_zip.py 生成；缺失时可用 MC_NODE_SKIP_JRE=1 只验证链路。
SKIP_JRE = os.environ.get("MC_NODE_SKIP_JRE", "").strip().lower() not in (
    "",
    "0",
    "false",
    "no",
)
# 跳过资源（MC_NODE_SKIP_RESOURCES=1）用于快速验证代码链路，产出的 APK 不能真正开服。
SKIP_RESOURCES = os.environ.get("MC_NODE_SKIP_RESOURCES", "").strip().lower() not in (
    "",
    "0",
    "false",
    "no",
)

# 面板资源（include_str! 编入 .rodata），也是热补丁的等长比对基准。
PANEL_FILES = (("app.js", True), ("index.html", False), ("panel.css", False))

# 设置 MC_NODE_FORCE_REBUILD=1 可跳过缓存 ELF，强制 rustc 全量重编译。
FORCE_REBUILD = os.environ.get("MC_NODE_FORCE_REBUILD", "").strip().lower() not in (
    "",
    "0",
    "false",
    "no",
)


def read_version():
    """版本号唯一来源：AndroidManifest.xml，脚本内不再硬编码版本。"""
    if not MANIFEST.exists():
        sys.exit(f"missing manifest: {MANIFEST}")
    text = MANIFEST.read_text(encoding="utf-8")
    name = re.search(r'android:versionName="([^"]*)"', text)
    code = re.search(r'android:versionCode="([^"]*)"', text)
    if not name or not code:
        sys.exit("AndroidManifest.xml 缺少 android:versionName 或 android:versionCode")
    return name.group(1), code.group(1)


VERSION_NAME, VERSION_CODE = read_version()
OUTPUT = ROOT / "output" / f"mc-node-shell-{VERSION_NAME}.apk"


# 0.5.0：源码指纹。Rust 源码或面板资源有任何变化就自动强制全量重编，
# 避免「改了源码但复用了缓存 ELF」这种最难排查的假修复。
def source_fingerprint() -> str:
    digest = hashlib.sha256()
    for path in sorted((ROOT / "mc-node" / "src").glob("*.rs")):
        digest.update(path.name.encode("utf-8"))
        digest.update(path.read_bytes())
    for name, _ in PANEL_FILES:
        path = ROOT / "mc-node" / "panel" / name
        if path.exists():
            digest.update(name.encode("utf-8"))
            digest.update(path.read_bytes())
    return digest.hexdigest()


def needs_rebuild() -> bool:
    if FORCE_REBUILD:
        return True
    if not BASE_ELF.exists():
        return True
    if not FINGERPRINT.exists():
        return True
    try:
        return FINGERPRINT.read_text(encoding="utf-8").strip() != source_fingerprint()
    except OSError:
        return True


def run(*args, **kwargs):
    print("+", " ".join(str(a) for a in args), flush=True)
    subprocess.run([str(a) for a in args], check=True, **kwargs)


def check():
    for path in (
        JDK,
        JDK_CACERTS,
        BUNDLED_INSTALLER,
        BUILD_TOOLS,
        ANDROID_JAR,
        NDK_CLANG,
        CARGO_BIN / "rustc.exe",
        ROOT / "packaging" / "panel-base" / "app.js",
        ROOT / "packaging" / "panel-base" / "index.html",
        ROOT / "mc-node" / "panel" / "app.js",
        ROOT / "mc-node" / "panel" / "index.html",
        ROOT / "mc-node" / "panel" / "panel.css",
        HORIZON_ELF,
    ):
        if not path.exists():
            sys.exit(f"missing tool or file: {path}")
    if not SKIP_RESOURCES and not HORIZON_RESOURCES.exists():
        sys.exit(
            f"缺少 Horizon prepared 资源: {HORIZON_RESOURCES}\n"
            "先用 horizon-prepare 生成，或设 MC_NODE_SKIP_RESOURCES=1 只验证代码链路"
        )
    if not SKIP_JRE:
        missing = [
            f"Java {version}: {path}"
            for version, path in JRE_ZIPS.items()
            if not path.exists()
        ]
        if missing:
            sys.exit(
                "缺少 JRE 包:\n  "
                + "\n  ".join(missing)
                + "\n先运行 python packaging/build_jre_zip_multi.py 生成，或设 MC_NODE_SKIP_JRE=1"
            )


def sync_panel_baseline():
    """把 mc-node/panel 同步成 panel-base 基线。

    全量重编后 ELF 内嵌的就是这些字节，基线与之一致才能保证下次
    等长热补丁仍能精确定位并覆盖，不会错位。
    """
    target = ROOT / "packaging" / "panel-base"
    target.mkdir(parents=True, exist_ok=True)
    for name, _ in PANEL_FILES:
        source = ROOT / "mc-node" / "panel" / name
        if source.exists():
            shutil.copy2(source, target / name)
            print(f"  baseline {name}: {source.stat().st_size} bytes")


def patch_panel_assets():
    """把修正后的面板资源等长热补丁进缓存的 mc-node ELF。

    mc-node 用 include_str! 把 index.html / panel.css / app.js 编译进 .rodata，
    这些资源在 ELF 中都是唯一、连续的字节串，直接做等长覆盖即可
    （&str 长度是编译期常量，不能变长，多余部分用空格填充 —— JS 顶层空白
    与 </html> 后的空白都无害）。
    """
    base = BASE_ELF.read_bytes()
    blob = bytearray(base)

    for name, compact_js in PANEL_FILES:
        orig_path = ROOT / "packaging" / "panel-base" / name
        live_path = ROOT / "mc-node" / "panel" / name
        if not orig_path.exists() or not live_path.exists():
            continue
        orig = orig_path.read_bytes()
        live = live_path.read_bytes()
        if compact_js:
            lines = []
            for line in live.decode("utf-8").splitlines():
                stripped = line.strip()
                if not stripped or stripped.startswith("//"):
                    continue
                lines.append(stripped)
            payload = "\n".join(lines).encode("utf-8")
        else:
            payload = live
        if len(payload) > len(orig):
            sys.exit(
                f"{name} 为 {len(payload)} 字节，超过 ELF 槽位 {len(orig)} 字节；"
                "请删除 work/mc-node-android.base 强制全量重编"
            )
        index = base.find(orig)
        if index < 0:
            sys.exit(f"在原始 ELF 中找不到 {name}，ELF 与 panel-base 不匹配")
        if base.find(orig, index + 1) >= 0:
            sys.exit(f"{name} 在 ELF 中有多个副本，无法安全替换")
        blob[index:index + len(orig)] = payload + b" " * (len(orig) - len(payload))
        print(f"  {name}: {len(payload)} bytes + {len(orig) - len(payload)} padding @ {index}")

    PATCHED_ELF.write_bytes(blob)
    print("panel assets hot-patched into mc-node ELF")


def valid_elf(path):
    """确认是 aarch64 的 ELF64 可执行文件，避免把残缺文件打进 APK。"""
    try:
        with path.open("rb") as handle:
            head = handle.read(20)
        return (
            len(head) == 20
            and head[:4] == b"\x7fELF"
            and head[4] == 2
            and int.from_bytes(head[18:20], "little") == 183
        )
    except OSError:
        return False


# 0.5.0：glibc SONAME -> APK 内文件名 -> 额外链接的 bionic 真库。
COMPAT_STUBS = (
    ("libc.so.6", "libgcompat_libc.so", ()),
    ("libm.so.6", "libgcompat_libm.so", ("-lm",)),
    ("libdl.so.2", "libgcompat_libdl.so", ("-ldl",)),
    ("libpthread.so.0", "libgcompat_libpthread.so", ()),
    ("librt.so.1", "libgcompat_librt.so", ()),
)

COMPAT_C_SOURCE = """/* MC Node 0.5.0 bionic/glibc SONAME 兼容 stub。
   引用 malloc / sqrt 保证 ELF 里真的带上 libc.so / libm.so 依赖，
   linker 解析符号时沿依赖链就能找到 bionic 的实现。 */
#include <stdlib.h>
#include <math.h>
void *mcnode_gcompat_stub(void) {
    volatile double value = 2.0;
    return malloc((size_t)(sqrt(value) > 1.0 ? 0 : 0));
}
"""


def build_compat_stubs(lib_dir: Path):
    """编译 5 个 DT_SONAME 为 glibc 名字的空壳 .so。

    放 lib/arm64-v8a/ 由系统解压到只读 nativeLibraryDir（Android 10+ 不允许
    dlopen 私有可写目录下的 ELF）；同时在 assets/compat/ 留一份同名兜底。
    编译失败只降级跳过，不阻断出包。
    """
    src = BUILD / "gcompat_stub.c"
    src.write_text(COMPAT_C_SOURCE, encoding="utf-8")
    assets_compat = BUILD / "assets" / "compat"
    assets_compat.mkdir(parents=True, exist_ok=True)
    for soname, filename, extra in COMPAT_STUBS:
        target = lib_dir / filename
        command = [
            str(NDK_CLANG), "-shared", "-fPIC", "-O0",
            "-Wl,-soname," + soname, str(src), "-o", str(target), *extra,
        ]
        try:
            subprocess.run(command, check=True, capture_output=True, timeout=120)
        except Exception as error:
            print(f"  compat stub {filename} 编译失败，跳过（不影响启动）: {error}")
            if target.exists():
                try:
                    target.unlink()
                except OSError:
                    pass
            continue
        if not valid_elf(target):
            print(f"  compat stub {filename} 不是有效 ELF，跳过")
            target.unlink(missing_ok=True)
            continue
        os.chmod(target, 0o644)
        shutil.copy2(target, assets_compat / soname)
        print(f"  {filename}: SONAME={soname}, {target.stat().st_size} bytes")


def build_rust():
    env = dict(os.environ)
    env["PATH"] = str(CARGO_BIN) + os.pathsep + env.get("PATH", "")
    # Android 10+ 禁止执行 /data/data/.../files 下的 ELF。
    # 必须以 native library 的形式放进 lib/arm64-v8a/，配合
    # AndroidManifest.xml 的 android:extractNativeLibs="true" 由系统解压到只读目录。
    lib_dir = BUILD / "lib" / "arm64-v8a"
    lib_dir.mkdir(parents=True, exist_ok=True)

    # 先校验 Pumpkin 二进制完整性：残缺文件是"安装包损坏"的常见原因。
    pumpkin = WORKSPACE / "work" / "pumpkin-aarch64-android"
    if not pumpkin.exists():
        sys.exit(f"Pumpkin 二进制不存在: {pumpkin}")
    digest = hashlib.sha256(pumpkin.read_bytes()).hexdigest()
    if digest != PUMPKIN_SHA256:
        sys.exit(
            f"Pumpkin 二进制校验失败（可能是未下载完的残缺文件）: "
            f"期望 {PUMPKIN_SHA256}，实际 {digest}，大小 {pumpkin.stat().st_size}"
        )
    pumpkin_target = lib_dir / "libpumpkin.so"
    shutil.copy2(pumpkin, pumpkin_target)
    os.chmod(pumpkin_target, 0o755)

    # 0.2.6：Horizon 引擎同样必须以 native library 形式安装，才能从
    # nativeLibraryDir（只读、非 noexec）执行。
    digest = hashlib.sha256(HORIZON_ELF.read_bytes()).hexdigest()
    if digest != HORIZON_SHA256:
        sys.exit(
            f"Horizon ELF 校验失败: 期望 {HORIZON_SHA256}，实际 {digest}，"
            f"大小 {HORIZON_ELF.stat().st_size}"
        )
    horizon_target = lib_dir / "libhorizon-client.so"
    shutil.copy2(HORIZON_ELF, horizon_target)
    os.chmod(horizon_target, 0o755)
    print(f"  libhorizon-client.so: {horizon_target.stat().st_size} bytes")

    # 0.3.1：Termux 版 libjvm.so 的 NEEDED 依赖（libandroid-spawn / libc++_shared / libz.so.1）
    # 也放进 lib/arm64-v8a。系统会把它们解压到 nativeLibraryDir（linker 的默认搜索路径），
    # 即便 jvm.rs 的绝对路径预加载没命中，libjvm.so 也能解析到这些依赖。
    # 注意 APK 只认 lib*.so，libz.so.1 必须改名 libz.so（其 SONAME 仍是 libz.so.1）。
    for source_name, target_name in (
        ("libc++_shared.so", "libc++_shared.so"),
        ("libandroid-spawn.so", "libandroid-spawn.so"),
        ("libz.so.1", "libz.so"),
    ):
        source = WORKSPACE / "work" / source_name
        if not source.exists():
            sys.exit(f"JVM 依赖库不存在: {source}")
        target = lib_dir / target_name
        shutil.copy2(source, target)
        os.chmod(target, 0o755)
        print(f"  {target_name}: {target.stat().st_size} bytes")

    # 0.5.0：bionic/glibc SONAME 兼容 stub。玩家 Mod 自带的 native .so
    # （JNA / sqlite-jdbc / spark async-profiler）按 glibc 编译，NEEDED 写
    # libc.so.6 / libm.so.6 / libdl.so.2；Android bionic 只有 libc.so 等。
    # 这些 stub 的 DT_SONAME 设成 glibc 名字，被 RTLD_GLOBAL 预加载后
    # linker 解析 NEEDED 即可命中，符号沿依赖链落到真 bionic 库。
    build_compat_stubs(lib_dir)

    # 0.5.6：内网穿透 frpc。仓库 .gitignore 排除了这个 17 MB 的二进制，
    # 换机器构建时按官方 CDN 现下，并用固定 SHA-256 校验来源。
    frpc_source = ensure_frpc()
    frpc_target = lib_dir / "libnatfrp_frpc.so"
    shutil.copy2(frpc_source, frpc_target)
    os.chmod(frpc_target, 0o755)
    print(f"  libnatfrp_frpc.so: {frpc_target.stat().st_size} bytes (natfrp frpc)")

    # 源码指纹变化就强制全量重编译；面板资源热补丁只在源码未变时可用。
    rebuild = needs_rebuild()
    node_target = lib_dir / "libmcnode.so"
    can_reuse = BASE_ELF.exists() and not rebuild
    if can_reuse:
        patch_panel_assets()
        if valid_elf(PATCHED_ELF):
            print("reusing cached mc-node ELF:", PATCHED_ELF)
            shutil.copy2(PATCHED_ELF, node_target)
    else:
        print("源码/指纹变化，rustc 全量重编译 mc-node（面板资源随源码重新编入）")
    rebuilt = False
    if not valid_elf(node_target):
        run(
            str(CARGO_BIN / "rustc.exe"),
            "--edition", "2021",
            "--target", "aarch64-linux-android",
            "-C", f"linker={NDK_CLANG}",
            "-C", "opt-level=s",
            str(ROOT / "mc-node" / "src" / "main.rs"),
            "-o", str(node_target),
            env=env,
        )
        rebuilt = True
    if not valid_elf(node_target):
        sys.exit("mc-node ELF 未生成或不是有效的 aarch64 ELF（本机 rustc 可能被策略拦截）")
    os.chmod(node_target, 0o755)
    if rebuilt:
        shutil.copy2(node_target, BASE_ELF)
        shutil.copy2(node_target, PATCHED_ELF)
        FINGERPRINT.parent.mkdir(parents=True, exist_ok=True)
        FINGERPRINT.write_text(source_fingerprint(), encoding="utf-8")
        print("baseline ELF refreshed:", BASE_ELF)
        sync_panel_baseline()

    # 0.3.1：rustc 编译会在输出目录留下 `libmcnode.so.tmpXXXX`、`rmetaXXXX/full.rmeta`
    # 之类的中间件，若不清理会被原样打进 APK 的 lib/arm64-v8a（安装器会报无用文件）。
    keep = {
        "libmcnode.so",
        "libpumpkin.so",
        "libhorizon-client.so",
        "libandroid-spawn.so",
        "libc++_shared.so",
        "libz.so",
        "libnatfrp_frpc.so",
        "libgcompat_libc.so",
        "libgcompat_libm.so",
        "libgcompat_libdl.so",
        "libgcompat_libpthread.so",
        "libgcompat_librt.so",
    }
    for stray in list(lib_dir.iterdir()):
        if stray.name in keep:
            continue
        if stray.is_dir():
            shutil.rmtree(stray, ignore_errors=True)
        else:
            stray.unlink(missing_ok=True)
        print(f"  dropped stray build artifact: {stray.name}")


def build_java():
    gen = BUILD / "gen"
    classes = BUILD / "classes"
    gen.mkdir(parents=True, exist_ok=True)
    classes.mkdir(parents=True, exist_ok=True)

    res_zip = BUILD / "resources.zip"
    run(BUILD_TOOLS / "aapt2.exe", "compile", "--dir", APP / "res", "-o", res_zip)
    run(
        BUILD_TOOLS / "aapt2.exe",
        "link",
        "-o", BUILD / "unsigned.apk",
        "-I", ANDROID_JAR,
        "--manifest", APP / "AndroidManifest.xml",
        "--java", gen,
        "--min-sdk-version", "26",
        "--target-sdk-version", "35",
        res_zip,
    )

    javac = JDK / "bin" / "javac.exe"
    sources = sorted((APP / "src" / "com" / "mcserver" / "node").glob("*.java"))
    sources.extend(gen.rglob("*.java"))
    run(javac, "-encoding", "UTF-8", "--release", "17", "-cp", ANDROID_JAR,
        "-d", classes, *sources)

    java = JDK / "bin" / "java.exe"
    dex = BUILD / "classes.dex"
    class_files = list(classes.rglob("*.class"))
    run(
        java,
        "-cp", BUILD_TOOLS / "lib" / "d8.jar",
        "com.android.tools.r8.D8",
        "--lib", ANDROID_JAR,
        "--min-api", "26",
        "--output", BUILD,
        *class_files,
    )
    if not dex.exists():
        sys.exit("d8 did not produce classes.dex")


def build_assets():
    """把 Horizon prepared 资源打包成 assets/horizon-resources.zip。

    用 ZIP_STORED（不压缩）：这些资源本身已是 JSON/NBT 等紧凑格式，压缩收益小，
    但不压缩可以让 APK 构建快很多，也避免首启解压时长时间的 CPU 占用。
    """
    assets = BUILD / "assets"
    assets.mkdir(parents=True, exist_ok=True)

    # 0.5.0：随包 JDK 25 cacerts（JKS 信任库）。Termux 精简 JRE 缺它，
    # 导致 authlib / 下载器报 trustAnchors 为空而完全无法 HTTPS 联网。
    shutil.copy2(JDK_CACERTS, assets / "cacerts")
    print(f"assets/cacerts: {(assets / 'cacerts').stat().st_size} bytes (JKS trust store)")

    # 0.5.2：官方 Fabric Installer 1.1.2 随包，在线搭建时直接调用，
    # 不再依赖已下线的 meta /server/json 端点与不稳定的 installer 下载。
    shutil.copy2(ensure_installer(), assets / "fabric-installer.jar")
    print(f"assets/fabric-installer.jar: {(assets / 'fabric-installer.jar').stat().st_size} bytes")

    # 0.2.8：JRE 包先拷，避免 MC_NODE_SKIP_RESOURCES 提前 return 时漏打包。
    if SKIP_JRE:
        print("MC_NODE_SKIP_JRE=1，跳过 JRE 打包（APK 不含 JRE，Fabric 引擎不可用）")
    else:
        total_jre = 0
        for version, source in JRE_ZIPS.items():
            name = f"jre{version}.zip"
            jre_dest = assets / name
            shutil.copy2(source, jre_dest)
            total_jre += jre_dest.stat().st_size
            jre_sha = hashlib.sha256(jre_dest.read_bytes()).hexdigest()
            print(f"assets/{name}: Java {version}, "
                  f"{jre_dest.stat().st_size / 1048576:.1f} MB sha256={jre_sha[:16]}")
        print(f"随包 JRE 合计 {total_jre / 1048576:.1f} MB")
    if SKIP_RESOURCES:
        print("MC_NODE_SKIP_RESOURCES=1，跳过资源打包（APK 不含资源，仅验证代码链路）")
        return assets

    dest = assets / ASSET_RESOURCES
    # Windows 长路径：加 \\?\ 前缀，避免深层 datapacks 路径超 MAX_PATH。
    root = "\\\\?\\" + str(HORIZON_RESOURCES.resolve())
    count = 0
    total = 0
    with zipfile.ZipFile(dest, "w", zipfile.ZIP_STORED, allowZip64=True) as archive:
        for current, dirs, files in os.walk(root):
            dirs.sort()
            for name in sorted(files):
                full = os.path.join(current, name)
                rel = os.path.relpath(full, root).replace(os.sep, "/")
                archive.write(full, rel)
                count += 1
                try:
                    total += os.path.getsize(full)
                except OSError:
                    pass
                if count % 2000 == 0:
                    print(f"  packed {count} files / {total / 1048576:.1f} MB", flush=True)
    print(f"assets/{ASSET_RESOURCES}: {count} files, {total / 1048576:.1f} MB raw, "
          f"{dest.stat().st_size / 1048576:.1f} MB zip")

    # 0.4.0：预置世界（Horizon PC 存档字节级搬运，不改动任何一个字节）。
    # zip 内条目不带「新的世界/」前缀，App 层解压到
    # <filesDir>/mcnode/horizon-world/新的世界/ 后即为标准 26.3 世界布局。
    world_dest = assets / ASSET_WORLD
    if not HORIZON_WORLD_TEMPLATE.is_dir():
        sys.exit(f"缺少预置世界模板：{HORIZON_WORLD_TEMPLATE}")
    world_root = "\\\\?\\" + str(HORIZON_WORLD_TEMPLATE.resolve())
    wcount = 0
    wtotal = 0
    with zipfile.ZipFile(world_dest, "w", zipfile.ZIP_STORED, allowZip64=True) as archive:
        for current, dirs, files in os.walk(world_root):
            dirs.sort()
            for name in sorted(files):
                full = os.path.join(current, name)
                rel = os.path.relpath(full, world_root).replace(os.sep, "/")
                archive.write(full, rel)
                wcount += 1
                wtotal += os.path.getsize(full)
    if wcount == 0:
        sys.exit(f"预置世界模板为空：{HORIZON_WORLD_TEMPLATE}")
    print(f"assets/{ASSET_WORLD}: {wcount} files, {wtotal / 1048576:.2f} MB raw, "
          f"{world_dest.stat().st_size / 1048576:.2f} MB zip")
    return assets


def assemble():
    apk_root = BUILD / "apkroot"
    ensure_dir(apk_root)
    with zipfile.ZipFile(BUILD / "unsigned.apk") as archive:
        archive.extractall(apk_root)
    shutil.copy2(BUILD / "classes.dex", apk_root / "classes.dex")

    # 两个 Rust ELF 作为 native library 随包安装，由系统解压到 nativeLibraryDir。
    lib_src = BUILD / "lib"
    if not lib_src.exists():
        sys.exit("缺少 lib/ 目录")
    for name in ("libmcnode.so", "libpumpkin.so", "libhorizon-client.so", "libnatfrp_frpc.so"):
        if not (lib_src / "arm64-v8a" / name).exists():
            sys.exit(f"缺少 native library: {name}")
    shutil.copytree(lib_src, apk_root / "lib", dirs_exist_ok=True)

    # 0.2.6：Horizon 资源随包（assets），首启由 MainActivity 释放到 filesDir。
    assets_src = BUILD / "assets"
    if not assets_src.exists():
        sys.exit("缺少 assets/ 目录（build_assets 未执行）")
    shutil.copytree(assets_src, apk_root / "assets", dirs_exist_ok=True)

    staged = BUILD / "staged.apk"
    with zipfile.ZipFile(staged, "w", zipfile.ZIP_DEFLATED) as out:
        for file in sorted(apk_root.rglob("*")):
            if not file.is_file():
                continue
            name = file.relative_to(apk_root).as_posix()
            # Android 11+（targetSdk >= 30）要求 resources.arsc 未压缩且 4 字节对齐。
            # 否则安装时提示解析包失败／安装包损坏。
            # assets/horizon-resources.zip 已是压缩包，二次 deflate 无收益且拖慢构建，
            # 直接 STORED，同时保证 AssetFileDescriptor.getLength() 可用（解压进度依赖它）。
            if name == "resources.arsc" or name.startswith("assets/"):
                out.write(file, name, compress_type=zipfile.ZIP_STORED)
            else:
                out.write(file, name)

    aligned = BUILD / "aligned.apk"
    run(BUILD_TOOLS / "zipalign.exe", "-f", "4", staged, aligned)
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(aligned, OUTPUT)

    keytool = JDK / "bin" / "keytool.exe"
    keystore = WORKSPACE / "output" / "universal.jks"
    if not keystore.exists():
        run(
            keytool, "-genkeypair", "-v", "-keystore", keystore,
            "-alias", "androiddebugkey", "-keyalg", "RSA", "-keysize", "2048",
            "-validity", "10000", "-storepass", "android", "-keypass", "android",
            "-dname", "CN=com.mcserver.node, OU=Android, O=WorkBuddy, C=CN",
        )
    java = JDK / "bin" / "java.exe"
    apksigner = BUILD_TOOLS / "lib" / "apksigner.jar"
    # 0.3.1：apksigner 内部用 Files.move 落盘，目标已存在会抛 FileAlreadyExistsException
    # （Windows 上不会覆盖），所以先生成到临时名再替换，允许重复出包。
    signed = BUILD / f"signed-{OUTPUT.name}"
    if signed.exists():
        signed.unlink()
    run(
        java, "-cp", apksigner, "com.android.apksigner.ApkSignerTool",
        "sign", "--ks", keystore, "--ks-pass", "pass:android",
        "--key-pass", "pass:android", "--v1-signing-enabled", "true",
        "--v2-signing-enabled", "true", "--v3-signing-enabled", "true",
        "--out", signed, OUTPUT,
    )
    shutil.move(str(signed), str(OUTPUT))
    run(
        java, "-cp", apksigner, "com.android.apksigner.ApkSignerTool",
        "verify", "--verbose", "--print-certs", OUTPUT,
    )
    print(f"\nAPK: {OUTPUT} ({OUTPUT.stat().st_size} bytes)")


def main():
    check()
    print(f"version: {VERSION_NAME} (versionCode {VERSION_CODE}) -> {OUTPUT}")
    # 0.4.3：走 ensure_dir 的改名隔离，不再 rmtree 整个构建目录（会触发批量删除保护）。
    ensure_dir(BUILD)
    print("[1/4] staging native libraries")
    build_rust()
    print("[2/4] building Android shell")
    build_java()
    print("[3/4] packing Horizon resources into assets")
    build_assets()
    print("[4/4] assembling and signing APK")
    assemble()


if __name__ == "__main__":
    main()
