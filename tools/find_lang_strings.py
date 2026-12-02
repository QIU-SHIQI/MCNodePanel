import re
import sys
import zipfile

APK = r"C:/Users/QIUSHIQI/Desktop/APK/output/starling-0.9.0-universal.apk"
targets = sys.argv[1:] or ["lib/armeabi-v7a/libhorizon_android.so"]
pattern = re.compile(rb"[ -~]{4,}")

with zipfile.ZipFile(APK) as z:
    for name in targets:
        data = z.read(name)
        print(f"\n===== {name} ({len(data)} bytes) =====")
        for m in pattern.finditer(data):
            s = m.group()
            if b"en_us" in s or b"zh_cn" in s or b"lang" in s.lower():
                print(f"  @{m.start():>10}  {s[:160].decode('ascii', 'replace')}")
