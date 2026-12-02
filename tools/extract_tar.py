import pathlib
import tarfile

src = pathlib.Path(r"C:/Users/QIUSHIQI/Desktop/APK/starling-src.tar.gz")
dst = pathlib.Path(r"C:/Users/QIUSHIQI/Desktop/APK/starling-src")
dst.mkdir(parents=True, exist_ok=True)

with tarfile.open(src, "r:gz") as tf:
    for member in tf:
        parts = pathlib.PurePosixPath(member.name).parts
        if len(parts) < 2:
            continue
        rel = pathlib.Path(*parts[1:])
        target = dst / rel
        if member.isdir():
            target.mkdir(parents=True, exist_ok=True)
        elif member.isfile():
            target.parent.mkdir(parents=True, exist_ok=True)
            source = tf.extractfile(member)
            if source is not None:
                target.write_bytes(source.read())
        elif member.issym() or member.islnk():
            # Windows cannot reliably create symlinks; store the link target as text.
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(member.linkname, encoding="utf-8")

print("extracted into", dst)
