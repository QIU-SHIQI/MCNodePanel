#!/usr/bin/env bash
# Build Starling (Rust Minecraft Java Edition port) APK for a chosen Android ABI.
# Usage: ./build_apk.sh arm64-v8a [--dev|--preview] [--zip]
set -euo pipefail

ROOT="/c/Users/QIUSHIQI/Desktop/APK"
TOOLS="$ROOT/.toolchain"
ABI="${1:-arm64-v8a}"
shift || true

export PATH="$TOOLS/mingw/mingw64/bin:/c/Users/QIUSHIQI/.cargo/bin:$PATH"

JDKDIR="$(find "$TOOLS/jdk25" -maxdepth 1 -type d -name 'jdk-*' | head -1)"
if [ -z "$JDKDIR" ]; then
  echo "JDK 25 not found under $TOOLS/jdk25" >&2
  exit 1
fi
export JAVA_HOME="$(cygpath -w "$JDKDIR")"
export PATH="$(cygpath -u "$JAVA_HOME")/bin:$PATH"

export ANDROID_HOME="$TOOLS/android-sdk"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"

java -version
rustc --version
cargo ndk --version

cd "$ROOT/starling-src"
python packaging/android/build_apk.py --abi "$ABI" "$@"
