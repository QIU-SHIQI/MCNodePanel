#!/usr/bin/env python3
"""生成随包 JRE（assets/jre.zip）供 MC Node 的 Fabric 引擎使用。

来源：Termux openjdk-25_25.0.5.1_aarch64.deb（唯一可在 Android 上运行的 aarch64 JDK25）。
- jre25-min/          从 deb 抽取并按 JRE 结构精简后的运行时（bin/conf/etc/lib，93 文件）
- jre25-native-libs/  deb 内全部原生库，用来补齐 jre25-min/lib 中缺失的部分
- libz.so.1           Termux 的 libz（Android 系统只有 libz.so，libjvm.so 的 NEEDED 是 libz.so.1）

产物结构（App 首启解压到 <节点根>/jre）：
  bin/java  conf/*  lib/modules  lib/server/libjvm.so  lib/libz.so.1  lib/libandroid-spawn.so ...

说明：
- 不改写任何 .so 的 SONAME / DT_NEEDED，只按名称补齐文件。
- libjvm.so 只保留 lib/server/ 下那一份（jre25-native-libs 里的是同一文件的副本），
  避免 21.8 MiB 冗余。

用法：
  python packaging/build_jre_zip.py [--min-dir DIR] [--libs-dir DIR] [--libz FILE] [--out FILE]
"""

import argparse
import hashlib
import os
import sys
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKSPACE = ROOT.parent

DEFAULT_MIN = WORKSPACE / "work" / "jre25-min"
DEFAULT_LIBS = WORKSPACE / "work" / "jre25-native-libs"
DEFAULT_LIBZ = WORKSPACE / "work" / "libz.so.1"
DEFAULT_OUT = WORKSPACE / "work" / "jre.zip"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--min-dir", default=str(DEFAULT_MIN))
    parser.add_argument("--libs-dir", default=str(DEFAULT_LIBS))
    parser.add_argument("--libz", default=str(DEFAULT_LIBZ))
    parser.add_argument("--out", default=str(DEFAULT_OUT))
    parser.add_argument("--level", type=int, default=6)
    args = parser.parse_args()

    min_dir = Path(args.min_dir)
    libs_dir = Path(args.libs_dir)
    libz = Path(args.libz)
    out = Path(args.out)

    for path in (min_dir, libs_dir, libz):
        if not path.exists():
            sys.exit(f"缺少 JRE 素材: {path}")

    entries = {}
    for current, dirs, files in os.walk(min_dir):
        dirs.sort()
        for name in sorted(files):
            full = Path(current) / name
            arc = full.relative_to(min_dir).as_posix()
            entries[arc] = full
    base_count = len(entries)

    added = []
    for name in sorted(os.listdir(libs_dir)):
        if not name.endswith(".so") or name == "libjvm.so":
            continue
        arc = "lib/" + name
        if arc in entries:
            continue
        entries[arc] = libs_dir / name
        added.append(name)
    entries["lib/libz.so.1"] = libz

    out.parent.mkdir(parents=True, exist_ok=True)
    started = time.time()
    raw = 0
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, allowZip64=True,
                         compresslevel=args.level) as archive:
        for arc in sorted(entries):
            src = entries[arc]
            raw += src.stat().st_size
            archive.write(src, arc)

    digest = hashlib.sha256(out.read_bytes()).hexdigest()
    size = out.stat().st_size
    print(f"entries={len(entries)} (jre-min {base_count} + 补齐 {len(added)} + libz 1)")
    print(f"补齐的原生库: {added}")
    print(f"raw={raw / 1048576:.2f} MiB  zip={size / 1048576:.2f} MiB  "
          f"ratio={size * 100 / raw:.1f}%  time={time.time() - started:.1f}s")
    print(f"sha256={digest}")
    print(f"out={out}")

    with zipfile.ZipFile(out) as archive:
        names = set(archive.namelist())
    for key in ("lib/server/libjvm.so", "lib/libz.so.1", "lib/libandroid-spawn.so",
                "bin/java", "conf/net.properties", "lib/modules", "release"):
        print(f"  {key}: {key in names}")


if __name__ == "__main__":
    main()
