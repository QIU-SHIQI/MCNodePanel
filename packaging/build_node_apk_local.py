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
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKSPACE = ROOT.parent
SDK = WORKSPACE / ".toolchain" / "android-sdk"
JDK = WORKSPACE / ".toolchain" / "jdk25" / "jdk-25.0.5.1+2"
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

# Pumpkin 官方 0.2.2+26.3-26.60 的 aarch64 Android 二进制校验和。
PUMPKIN_SHA256 = "77a0fc7f2ec01646b849524509043ba884a246a7687a838c78a7bfb40b171ab1"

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
OUTPUT = ROOT / "output" / f"mc-node-{VERSION_NAME}.apk"


def run(*args, **kwargs):
    print("+", " ".join(str(a) for a in args), flush=True)
    subprocess.run([str(a) for a in args], check=True, **kwargs)


def check():
    for path in (
        JDK,
        BUILD_TOOLS,
        ANDROID_JAR,
        NDK_CLANG,
        CARGO_BIN / "rustc.exe",
        ROOT / "packaging" / "panel-base" / "app.js",
        ROOT / "packaging" / "panel-base" / "index.html",
        ROOT / "mc-node" / "panel" / "app.js",
        ROOT / "mc-node" / "panel" / "index.html",
        ROOT / "mc-node" / "panel" / "panel.css",
    ):
        if not path.exists():
            sys.exit(f"missing tool or file: {path}")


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

    # 本机应用控制策略会随机拒绝执行 rustc，因此默认复用已编译好的 ELF；
    # base 缺失或设置了 MC_NODE_FORCE_REBUILD=1 时必须 rustc 全量重编译，
    # 编译成功后再把新产物写回 base，并同步 panel-base 基线。
    node_target = lib_dir / "libmcnode.so"
    can_reuse = BASE_ELF.exists() and not FORCE_REBUILD
    if can_reuse:
        patch_panel_assets()
        if valid_elf(PATCHED_ELF):
            print("reusing cached mc-node ELF:", PATCHED_ELF)
            shutil.copy2(PATCHED_ELF, node_target)
    else:
        reason = "MC_NODE_FORCE_REBUILD=1" if FORCE_REBUILD else "基线 ELF 缺失"
        print(f"{reason}，rustc 全量重编译 mc-node（面板资源随源码重新编入）")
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
        print("baseline ELF refreshed:", BASE_ELF)
        sync_panel_baseline()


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
    sources = [APP / "src" / "com" / "mcserver" / "node" / "MainActivity.java"]
    sources.extend(gen.rglob("*.java"))
    run(javac, "-source", "17", "-target", "17", "-cp", ANDROID_JAR, "-d", classes, *sources)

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


def assemble():
    apk_root = BUILD / "apkroot"
    if apk_root.exists():
        shutil.rmtree(apk_root)
    apk_root.mkdir(parents=True)
    with zipfile.ZipFile(BUILD / "unsigned.apk") as archive:
        archive.extractall(apk_root)
    shutil.copy2(BUILD / "classes.dex", apk_root / "classes.dex")

    # 两个 Rust ELF 作为 native library 随包安装，由系统解压到 nativeLibraryDir。
    lib_src = BUILD / "lib"
    if not lib_src.exists():
        sys.exit("缺少 lib/ 目录")
    for name in ("libmcnode.so", "libpumpkin.so"):
        if not (lib_src / "arm64-v8a" / name).exists():
            sys.exit(f"缺少 native library: {name}")
    shutil.copytree(lib_src, apk_root / "lib", dirs_exist_ok=True)

    staged = BUILD / "staged.apk"
    with zipfile.ZipFile(staged, "w", zipfile.ZIP_DEFLATED) as out:
        for file in sorted(apk_root.rglob("*")):
            if not file.is_file():
                continue
            name = file.relative_to(apk_root).as_posix()
            # Android 11+（targetSdk >= 30）要求 resources.arsc 未压缩且 4 字节对齐。
            # 否则安装时提示解析包失败／安装包损坏。
            if name == "resources.arsc":
                info = zipfile.ZipInfo(name, date_time=time.localtime(file.stat().st_mtime))
                info.compress_type = zipfile.ZIP_STORED
                info.external_attr = 0o644 << 16
                with file.open("rb") as source, out.open(info, "w") as target:
                    shutil.copyfileobj(source, target)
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
    run(
        java, "-cp", apksigner, "com.android.apksigner.ApkSignerTool",
        "sign", "--ks", keystore, "--ks-pass", "pass:android",
        "--key-pass", "pass:android", "--v1-signing-enabled", "true",
        "--v2-signing-enabled", "true", "--v3-signing-enabled", "true", OUTPUT,
    )
    run(
        java, "-cp", apksigner, "com.android.apksigner.ApkSignerTool",
        "verify", "--verbose", "--print-certs", OUTPUT,
    )
    print(f"\nAPK: {OUTPUT} ({OUTPUT.stat().st_size} bytes)")


def main():
    check()
    print(f"version: {VERSION_NAME} (versionCode {VERSION_CODE}) -> {OUTPUT}")
    if BUILD.exists():
        shutil.rmtree(BUILD)
    BUILD.mkdir(parents=True)
    print("[1/3] building Rust binaries")
    build_rust()
    print("[2/3] building Android shell")
    build_java()
    print("[3/3] assembling and signing APK")
    assemble()


if __name__ == "__main__":
    main()
