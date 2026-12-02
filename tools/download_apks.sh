#!/usr/bin/env bash
# Download Starling v0.9.0 release APKs (built in Rust by upstream CI) for all four Android ABIs.
set -euo pipefail

DIR="/c/Users/QIUSHIQI/Desktop/APK/output"
BASE="https://github.com/starling-client/starling/releases/download/v0.9.0"
mkdir -p "$DIR"

dl() {
  local name="$1" size="$2" sha="$3" url="$BASE/$1"
  local tmp="$DIR/.parts-$name"
  rm -rf "$tmp"
  mkdir -p "$tmp"
  local n=8
  for i in $(seq 0 $((n - 1))); do
    local s=$((i * size / n))
    local e=$(((i + 1) * size / n - 1))
    curl -fsSL --ssl-no-revoke --retry 3 -r "${s}-${e}" -o "$tmp/$i" "$url" &
  done
  wait
  cat "$tmp"/* > "$DIR/$name"
  local actual
  actual="$(sha256sum "$DIR/$name" | cut -d' ' -f1)"
  if [ "$actual" != "$sha" ]; then
    echo "CHECKSUM MISMATCH: $name (got $actual)" >&2
    exit 1
  fi
  echo "OK $name $(stat -c%s "$DIR/$name") bytes"
  rm -rf "$tmp"
}

dl starling-0.9.0-arm64-v8a.apk 95934766 fd31e8d90a0e787c315846ddaa81e66cc916607e67cba702658d2d569689a571
dl starling-0.9.0-armeabi-v7a.apk 45585804 9aac059fd3b74492149aa4132d5a1760dbec3d6b594d143fe607f7340c58d720
dl starling-0.9.0-x86_64.apk     53679480 7759e2f542e41ed60d4a87430df69565a3e9760ed5e2242e10661e5cae15a7b7
dl starling-0.9.0-x86.apk        58021228 2791bd273f6df0da3a255d0b855682eedeefaac3651556adda20f1e7040754b1
