import zipfile
from pathlib import Path

OUT = Path(r"C:/Users/QIUSHIQI/Desktop/APK/output")
apk_names = [
    "starling-0.9.0-armeabi-v7a.apk",
    "starling-0.9.0-arm64-v8a.apk",
    "starling-0.9.0-x86.apk",
    "starling-0.9.0-x86_64.apk",
]
base = OUT / apk_names[0]
target = OUT / "starling-0.9.0-universal-unsigned.apk"

# Base = armv7 APK: its manifest marks Vulkan optional (required=false), so
# GLES-only devices can still attempt to start. All other files are identical
# across the four release APKs except lib/ and signature metadata.
with zipfile.ZipFile(base) as z:
    base_infos = z.infolist()
    base_data = {i.filename: z.read(i.filename) for i in base_infos if not i.is_dir()}

lib_data = {}
for name in apk_names:
    with zipfile.ZipFile(OUT / name) as z:
        for i in z.infolist():
            if i.filename.startswith("lib/") and not i.is_dir():
                lib_data[i.filename] = (z.read(i.filename), i.compress_type)

with zipfile.ZipFile(target, "w") as out:
    for i in base_infos:
        if i.is_dir() or i.filename.startswith("META-INF/"):
            continue
        if i.filename.startswith("lib/"):
            data, ctype = lib_data[i.filename]
        else:
            data, ctype = base_data[i.filename], i.compress_type
        out.writestr(i.filename, data, compress_type=ctype)
    for name, (data, ctype) in sorted(lib_data.items()):
        if name not in base_data:
            out.writestr(name, data, compress_type=ctype)

print("wrote", target, target.stat().st_size)
with zipfile.ZipFile(target) as z:
    print("entries:", len(z.infolist()))
    print("ABIs:", sorted({n.split("/")[1] for n in z.namelist() if n.startswith("lib/")}))
