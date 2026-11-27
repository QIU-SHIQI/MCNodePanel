#!/usr/bin/env python3
"""Build a Rust Minecraft server APK for Android arm64.

It packages three Rust pieces built from source:
  * server-android  -- NativeActivity entry point (this project)
  * mc-node         -- MCSManager-style multi-instance panel/daemon (this project)
  * horizon-server  -- Rust supervisor / CLI (from HORIZON_SRC)
  * horizon-engine  -- headless engine (horizon-game --no-default-features)

Requires: Rust 1.90+, cargo-ndk, Android SDK (platform 36, build-tools 35.0.0, NDK), JDK.
The APK contains no Minecraft files; prepared 26.3 resources must be supplied
separately (see README.md).

Usage:
    HORIZON_SRC=/path/to/starling python packaging/build_server_apk.py
"""

import hashlib
import os
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
HORIZON_SRC = Path(os.environ.get("HORIZON_SRC", ROOT.parent / "starling-src")).resolve()
BUILD = ROOT / "build"
APK_ROOT = BUILD / "apkroot"
ABI = "arm64-v8a"
TRIPLE = "aarch64-linux-android"
PLATFORM = "26"
APPLICATION_ID = "io.github.juanluci.mcserver"
VERSION_NAME = "0.2.0"
VERSION_CODE = 2

# Official SakuraFrp frpc, v0.51.0-sakura-15.1, linux arm64, UPX-free.
# Bundled in this project so the APK build does not depend on the CDN.
FRPC_SOURCE = ROOT / "packaging" / "frpc_linux_arm64_noupx"
FRPC_SHA256 = "ca9d98fa75cb138b7f2320175812664cf6c0c6ce758efd060f01a37ec6264bd7"


def tool(name: str, env: dict | None = None) -> str:
    found = shutil.which(name, path=(env or {}).get("PATH"))
    if not found:
        sys.exit(f"build_server_apk: '{name}' not found on PATH")
    return found


def run(*args, cwd: Path | None = None, env: dict | None = None, capture: bool = False):
    print("+", " ".join(str(a) for a in args), flush=True)
    kwargs = {"check": True, "cwd": str(cwd) if cwd else None, "env": env, "text": True}
    if capture:
        kwargs["stdout"] = subprocess.PIPE
        kwargs["stderr"] = subprocess.PIPE
    return subprocess.run([str(a) for a in args], **kwargs)


def sdk_paths():
    sdk = Path(os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT") or "")
    if not sdk.is_dir():
        sys.exit("set ANDROID_HOME to an Android SDK with platform 36 and build-tools 35.0.0")
    platform = sdk / "platforms" / "android-36" / "android.jar"
    build_tools = sdk / "build-tools" / "35.0.0"
    for p in (platform, build_tools / "aapt2.exe", build_tools / "zipalign.exe", build_tools / "apksigner.bat"):
        if not p.exists():
            sys.exit(f"missing SDK component: {p}")
    return platform, build_tools


def java_paths():
    java_home = Path(os.environ["JAVA_HOME"])
    suffixes = (".exe", ".bat", "")
    def find(name):
        for s in suffixes:
            p = java_home / "bin" / (name + s)
            if p.exists():
                return p
        sys.exit(f"missing JDK tool: {name}")
    return find("keytool"), find("java")


def cargo_ndk_build(manifest: Path, package: str, extra: list[str] | None = None):
    run("cargo", "ndk", "-t", ABI, "--platform", PLATFORM, "build", "--release",
        "--manifest-path", manifest, "-p", package, *(extra or []))


def main():
    if not HORIZON_SRC.is_dir():
        sys.exit(f"HORIZON_SRC not found: {HORIZON_SRC}")
    platform, bt = sdk_paths()
    keytool, _ = java_paths()
    tool("cargo")
    tool("cargo-ndk")

    env = dict(os.environ)
    env["ANDROID_HOME"] = str(platform.parents[2])
    env["ANDROID_SDK_ROOT"] = env["ANDROID_HOME"]

    if BUILD.exists():
        shutil.rmtree(BUILD)
    APK_ROOT.mkdir(parents=True)

    print("[1/5] building Rust crates for Android")
    cargo_ndk_build(ROOT / "Cargo.toml", "server-android")
    cargo_ndk_build(ROOT / "Cargo.toml", "mc-node")
    cargo_ndk_build(HORIZON_SRC / "Cargo.toml", "horizon-server")
    cargo_ndk_build(HORIZON_SRC / "Cargo.toml", "horizon-game", ["--no-default-features"])

    print("[2/5] collecting native executables")
    project_out = ROOT / "target" / TRIPLE / "release"
    horizon_out = HORIZON_SRC / "target" / TRIPLE / "release"
    binaries = {
        "libserver_android.so": project_out / "libserver_android.so",
        "libmc_node.so": project_out / "mc-node",
        "libhorizon_server.so": horizon_out / "horizon-server",
        "libhorizon_engine.so": horizon_out / "horizon-client",
    }
    lib_dir = APK_ROOT / "lib" / ABI
    lib_dir.mkdir(parents=True)
    for name, src in binaries.items():
        if not src.is_file():
            sys.exit(f"expected build output not found: {src}")
        shutil.copy2(src, lib_dir / name)
        os.chmod(lib_dir / name, 0o755)

    # Bundle the official natfrp (SakuraFrp) frpc client for automatic tunneling.
    if not FRPC_SOURCE.is_file():
        sys.exit(f"frpc binary not found: {FRPC_SOURCE}")
    digest = hashlib.sha256(FRPC_SOURCE.read_bytes()).hexdigest()
    if digest != FRPC_SHA256:
        sys.exit(f"frpc SHA-256 mismatch: expected {FRPC_SHA256}, got {digest}")
    shutil.copy2(FRPC_SOURCE, lib_dir / "libnatfrp_frpc.so")
    os.chmod(lib_dir / "libnatfrp_frpc.so", 0o755)

    print("[3/5] building APK skeleton with aapt2")
    res_zip = BUILD / "resources.zip"
    run(bt / "aapt2", "compile", "--dir", ROOT / "res", "-o", res_zip)
    generated = BUILD / "gen"
    generated.mkdir(exist_ok=True)
    unsigned = BUILD / "unsigned.apk"
    run(bt / "aapt2", "link", "-o", unsigned, "-I", platform,
        "--manifest", ROOT / "AndroidManifest.xml", "--java", generated, res_zip)

    print("[4/5] adding native libraries and aligning")
    with zipfile.ZipFile(unsigned) as z:
        z.extractall(APK_ROOT)
    staged = BUILD / "staged.apk"
    with zipfile.ZipFile(staged, "w") as out:
        for file in sorted(APK_ROOT.rglob("*")):
            if file.is_file():
                out.write(file, file.relative_to(APK_ROOT).as_posix())
    aligned = BUILD / "aligned.apk"
    run(bt / "zipalign", "-f", "-P", "16", "4", staged, aligned)

    print("[5/5] signing")
    keystore = Path(os.environ.get("KEYSTORE", BUILD / "server-debug.jks"))
    if not keystore.exists():
        run(keytool, "-genkeypair", "-v", "-keystore", keystore,
            "-alias", "androiddebugkey", "-keyalg", "RSA", "-keysize", "2048",
            "-validity", "10000", "-storepass", "android", "-keypass", "android",
            "-dname", f"CN={APPLICATION_ID}, OU=Android, O=WorkBuddy, C=CN")
    final = ROOT / "output" / f"mc-server-android-{VERSION_NAME}.apk"
    final.parent.mkdir(exist_ok=True)
    shutil.copy2(aligned, final)
    apksigner = bt / ("apksigner.bat" if os.name == "nt" else "apksigner")
    run(apksigner, "sign", "--ks", keystore, "--ks-pass", "pass:android",
        "--key-pass", "pass:android", "--v1-signing-enabled", "true",
        "--v2-signing-enabled", "true", "--v3-signing-enabled", "true", final)
    run(apksigner, "verify", "--verbose", final)
    print(f"\nAPK: {final} ({final.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
