import hashlib
import io
import zipfile
from pathlib import Path

folder = Path(r"C:/Users/QIUSHIQI/Desktop/APK/output")
kits = {}
for apk in sorted(folder.glob("*.apk")):
    with zipfile.ZipFile(apk) as z:
        raw = z.read("assets/prepare-kit.zip")
    with zipfile.ZipFile(io.BytesIO(raw)) as kit:
        kits[apk.name] = {
            i.filename: hashlib.sha256(kit.read(i.filename)).hexdigest()
            for i in kit.infolist()
            if not i.is_dir()
        }

names = set().union(*(set(v) for v in kits.values()))
print("union files:", len(names))
for name in sorted(names):
    vals = {apk: kits[apk].get(name) for apk in kits}
    distinct = {v for v in vals.values() if v is not None}
    if len(distinct) > 1 or any(v is None for v in vals.values()):
        print("DIFF", name)
        for apk, v in vals.items():
            print("   ", apk.replace("starling-0.9.0-", "").replace(".apk", ""), (v or "MISSING")[:16])
