import hashlib
import zipfile
from pathlib import Path

folder = Path(r"C:/Users/QIUSHIQI/Desktop/APK/output")
apks = sorted(folder.glob("*.apk"))
entries = {}
for apk in apks:
    with zipfile.ZipFile(apk) as z:
        entries[apk.name] = {
            i.filename: (i.file_size, i.compress_type, hashlib.sha256(z.read(i.filename)).hexdigest())
            for i in z.infolist()
            if not i.is_dir()
        }

names = set().union(*(set(v) for v in entries.values()))
non_lib = sorted(n for n in names if not n.startswith("lib/"))
print("total entries:", len(names), "non-lib entries:", len(non_lib))
print("\nEntries whose content differs across APKs (excluding lib/):")
diffs = []
for n in non_lib:
    vals = {apk.name: entries[apk.name].get(n) for apk in apks}
    distinct = {v for v in vals.values() if v is not None}
    if len(distinct) > 1:
        diffs.append(n)
for n in diffs:
    print(" DIFF", n)
    for apk in apks:
        print("   ", apk.name, entries[apk.name].get(n))
if not diffs:
    print(" (none - all non-lib files are byte-identical)")

print("\nlib entries per APK:")
for apk in apks:
    libs = sorted(k for k in entries[apk.name] if k.startswith("lib/"))
    print(" ", apk.name, len(libs), libs[:4], "..." if len(libs) > 4 else "")
