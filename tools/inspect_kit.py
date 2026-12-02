import hashlib
import io
import zipfile
from pathlib import Path

folder = Path(r"C:/Users/QIUSHIQI/Desktop/APK/output")
for apk in sorted(folder.glob("*.apk")):
    with zipfile.ZipFile(apk) as z:
        raw = z.read("assets/prepare-kit.zip")
    with zipfile.ZipFile(io.BytesIO(raw)) as kit:
        items = []
        for i in kit.infolist():
            if i.is_dir():
                continue
            data = kit.read(i.filename)
            items.append((i.filename, i.file_size, hashlib.sha256(data).hexdigest()[:12]))
    print(f"\n=== {apk.name} ({len(items)} files) ===")
    for name, size, digest in items:
        print(f"  {size:>9}  {digest}  {name}")
