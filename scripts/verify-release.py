"""Verify the ZIP payload and Windows launcher of each requested edition."""
import os
import struct
import sys
from pathlib import Path
from zipfile import ZipFile

sys.dont_write_bytecode = True
import portable


def verify(target, offline):
    with ZipFile(target) as z:
        portable.check_payload(z, offline)
        names = z.namelist()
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
        assert not set(names).intersection({"node.exe", "service.cjs", "dpapi.node"}), "Unexpected sidecar"
        assert b"LUMA_QA_ROOT" not in app, "QA-only host in release payload"
        for data in [launcher, app]:
            for enc in ("utf-8", "utf-16le"):
                for prefix in (os.environ["USERPROFILE"], str(Path.cwd())):
                    for s in (prefix, prefix.replace("\\", "/")):
                        assert s.lower().encode(enc) not in data.lower(), "Build path embedded"
    print("PASS", target, len(names), "files, CRC, matching binaries, clean paths, SHA256", portable.checksum(target))


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run release verification without Python optimization flags.")
    for i, target in enumerate(portable.targets(portable.read_variant())):
        verify(target, offline=i > 0)
