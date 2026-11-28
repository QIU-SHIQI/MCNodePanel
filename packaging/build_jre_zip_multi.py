#!/usr/bin/env python3
"""从 Termux openjdk deb 直接生成随包 JRE（多版本版）。

与 build_jre_zip.py 的区别：不需要预先手工解出 jreNN-min / jreNN-native-libs，
直接从 .deb（ar + data.tar.xz）里抽取，并按 JRE 结构精简后打成 zip。

精简规则（对齐现有 jre.zip 的 95 条目模板）：
  保留  bin/  conf/  etc/  lib/  release
  丢弃  include/  jmods/  demo/  man/  legal/  lib/src.zip

符号链接处理：
  deb 里有 210 个 symlink（209 相对 + 1 绝对 cacerts）。
  zip 不支持 POSIX symlink 且 Android 解压时不保证保留，
  因此全部按内容实体化（递归解析到真实文件），悬空链接直接跳过。

libz.so.1：
  Termux 的 openjdk 包里不含 libz.so.1，而 libjvm.so 的 DT_NEEDED 需要它，
  因此从 --libz 指定的文件补进 lib/libz.so.1（各版本通用，架构一致）。
libandroid-spawn.so / libc++_shared.so：
  Termux 版 libjvm.so 的 DT_NEEDED 含 libandroid-spawn.so，而它自身依赖 libc++_shared.so。
  Android 的 linker 不会到 so 所在目录找依赖，所以这两个库必须随 jre 一起打包，
  并在 dlopen libjvm.so 之前由 jvm.rs 用 RTLD_GLOBAL 预加载（见 PRELOAD_DEPS）。
  来源：termux-main 的 libandroid-spawn 与 libc++ 包（aarch64）。

用法：
  python packaging/build_jre_zip_multi.py --deb ../work/jre-debs/openjdk-17_x_aarch64.deb --version 17
  python packaging/build_jre_zip_multi.py --deb ... --version 21 --out ../work/jre21.zip
"""

import argparse
import io
import hashlib
import posixpath
import sys
import tarfile
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKSPACE = ROOT.parent

TERMUX_DEB_PREFIX = "data/data/com.termux/files/usr/lib/jvm"
KEEP_TOP = {"bin", "conf", "etc", "lib", "release"}
DROP_REL = {"lib/src.zip"}
DEFAULT_LIBZ = WORKSPACE / "work" / "libz.so.1"
DEFAULT_SPAWN = WORKSPACE / "work" / "libandroid-spawn.so"
DEFAULT_CXX = WORKSPACE / "work" / "libc++_shared.so"


def read_deb_data(path: Path) -> bytes:
    """从 .deb（ar 归档）里取出 data.tar.* 的原始字节。"""
    with open(path, "rb") as f:
        if f.read(8) != b"!<arch>\n":
            raise SystemExit(f"不是有效的 deb (ar) 文件: {path}")
        while True:
            hdr = f.read(60)
            if len(hdr) < 60:
                break
            name = hdr[0:16].decode("ascii", "ignore").strip().rstrip("/")
            size = int(hdr[48:58].decode("ascii", "ignore").strip() or 0)
            data = f.read(size)
            if size % 2:
                f.read(1)
            if name.startswith("data.tar"):
                return data
    raise SystemExit(f"deb 内没有 data.tar.*: {path}")


def norm(name: str) -> str:
    return name[2:] if name.startswith("./") else name


def collect(deb: Path, java_major: str):
    """返回 (entries, stats)；entries: 相对 jre 根的 posix 路径 -> tarinfo（已解析 symlink）。"""
    raw = read_deb_data(deb)
    tf = tarfile.open(fileobj=io.BytesIO(raw), mode="r:xz")
    members = tf.getmembers()

    root = f"{TERMUX_DEB_PREFIX}/java-{java_major}-openjdk"
    by_name = {}
    for m in members:
        by_name[norm(m.name)] = m

    def resolve(name, depth=0):
        if depth > 24:
            return None
        m = by_name.get(name)
        if m is None:
            return None
        if m.issym():
            link = m.linkname
            if link.startswith("/"):
                # 绝对链接：只可能指向 Termux 树内，映射后尝试解析，否则视为悬空
                if link.startswith("/" + TERMUX_DEB_PREFIX.lstrip("data/")):
                    pass
                cand = link.lstrip("/")
                # /data/data/com.termux/files/usr/... -> 同名字符串（tar 内路径即去前导 /）
                return resolve(cand, depth + 1) if cand in by_name else None
            tgt = posixpath.normpath(posixpath.join(posixpath.dirname(name), link))
            return resolve(tgt, depth + 1)
        if m.islnk():
            return resolve(m.linkname, depth + 1)
        return m if m.isreg() else None

    entries = {}
    dangling = []
    for full in by_name:
        if not full.startswith(root + "/"):
            continue
        rel = full[len(root) + 1:]
        top = rel.split("/")[0]
        if top not in KEEP_TOP and rel != "release":
            continue
        if rel in DROP_REL:
            continue
        src = resolve(full)
        if src is None:
            dangling.append(rel)
            continue
        entries[rel] = src

    stats = {
        "jvm_entries": sum(1 for n in by_name if n.startswith(root + "/")),
        "kept": len(entries),
        "dangling": dangling,
        "root": root,
    }
    return tf, entries, stats


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--deb", required=True)
    ap.add_argument("--version", required=True, help="Java 主版本号，如 17 / 21 / 25")
    ap.add_argument("--libz", default=str(DEFAULT_LIBZ))
    ap.add_argument("--spawn-so", default=str(DEFAULT_SPAWN))
    ap.add_argument("--cxx-so", default=str(DEFAULT_CXX))
    ap.add_argument("--out", default=None)
    ap.add_argument("--level", type=int, default=6)
    args = ap.parse_args()

    deb = Path(args.deb)
    if not deb.exists():
        sys.exit(f"缺少 deb: {deb}")
    out = Path(args.out) if args.out else WORKSPACE / "work" / f"jre{args.version}.zip"
    libz = Path(args.libz)
    if not libz.exists():
        sys.exit(f"缺少 libz.so.1: {libz}（可从现有 jre.zip 里 lib/libz.so.1 抽出）")

    tf, entries, stats = collect(deb, args.version)
    print(f"[{args.version}] deb 内 jvm 条目 {stats['jvm_entries']}，精简后保留 {stats['kept']}")
    if stats["dangling"]:
        print(f"[{args.version}] 悬空链接 {len(stats['dangling'])}: {stats['dangling'][:6]}")

    entries["lib/libz.so.1"] = ("__libz__", libz)
    # libjvm.so 的间接依赖：libandroid-spawn → libc++_shared，缺一个 dlopen 就会失败。
    for key, path in (
        ("lib/libandroid-spawn.so", Path(args.spawn_so)),
        ("lib/libc++_shared.so", Path(args.cxx_so)),
    ):
        if path.is_file():
            entries[key] = ("__dep__", path)
            print(f"[{args.version}] 附加依赖 {key} <= {path}")
        else:
            print(f"[{args.version}] 警告：缺少 {key}（{path}），libjvm.so 可能 dlopen 失败")

    out.parent.mkdir(parents=True, exist_ok=True)
    started = time.time()
    raw_total = 0
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, allowZip64=True,
                         compresslevel=args.level) as z:
        for arc in sorted(entries):
            item = entries[arc]
            if isinstance(item, tuple):
                src_bytes = item[1].read_bytes()
            else:
                fh = tf.extractfile(item)
                src_bytes = fh.read()
            raw_total += len(src_bytes)
            z.writestr(arc, src_bytes)

    size = out.stat().st_size
    digest = hashlib.sha256(out.read_bytes()).hexdigest()
    print(f"[{args.version}] entries={len(entries)} raw={raw_total/1048576:.2f} MiB "
          f"zip={size/1048576:.2f} MiB ratio={size*100/max(raw_total,1):.1f}% "
          f"time={time.time()-started:.1f}s")
    print(f"[{args.version}] sha256={digest}")
    print(f"[{args.version}] out={out}")

    with zipfile.ZipFile(out) as z:
        names = set(z.namelist())
    for key in ("lib/server/libjvm.so", "lib/libz.so.1", "lib/modules", "bin/java", "release"):
        print(f"  {key}: {key in names}")


if __name__ == "__main__":
    main()
