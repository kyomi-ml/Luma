"""Verify the ZIP payload and Windows launcher before sharing."""
import hashlib
import json
import os
import struct
from pathlib import Path
from zipfile import ZipFile

version = json.loads(Path("package.json").read_text(encoding="utf-8-sig"))["version"]
target = Path("release") / f"noctlume-{version}-Portable.exe"
h = hashlib.sha256()
with target.open("rb") as f:
    for block in iter(lambda: f.read(2**20), b""):
        h.update(block)
with ZipFile(target) as z:
    assert z.testzip() is None
    names = z.namelist()
    assert len(set(names)) == len(names)
    assert all(not Path(name).is_absolute() and ".." not in Path(name).parts for name in names)
    assert all(not any(s in name.lower() for s in ("profile/", "appdata", "local storage", "files.json", ".sqlite", "library-import.tmp", "session.bin", "versions.json", ".log", "cookies", ".cache", "electron")) for name in names)
    for name in ("noctlume.exe", "noctlume-output.exe", "service.cjs", "infer.cjs", "dpapi.node", "node.exe"):
        assert z.read(name) == (Path("release/noctlume-x64") / name).read_bytes()
    with target.open("rb") as f:
        launcher = f.read(min(i.header_offset for i in z.infolist()))
    assert launcher == Path(".cache/launcher.exe").read_bytes()
    icon = Path("public/icon.ico").read_bytes()
    layers = struct.unpack_from("<H", icon, 4)[0]
    assert layers == 9
    app = z.read("noctlume.exe")
    for idx in range(layers):
        length, start = struct.unpack_from("<II", icon, 6 + idx * 16 + 8)
        png = icon[start:start + length]
        assert len(png) == length and png.startswith(b"\x89PNG")
        size = icon[6 + idx * 16] or 256
        assert png in launcher and png in app, f"Missing {size}px Windows icon layer"
        if size in (24, 256):
            preview = Path("public/tray.png" if size == 24 else "public/icon.png")
            assert png == preview.read_bytes(), f"Stale {preview.name}"
    for data in [launcher, *(z.read(name) for name in ("noctlume.exe", "noctlume-output.exe", "service.cjs", "infer.cjs"))]:
        for enc in ("utf-8", "utf-16le"):
            for prefix in (os.environ["USERPROFILE"], str(Path.cwd())):
                for s in (prefix, prefix.replace("\\", "/")):
                    assert s.lower().encode(enc) not in data.lower(), "Build path embedded"
print("PASS", version, len(names), "files, CRC, matching binaries, clean paths, SHA256", h.hexdigest())
