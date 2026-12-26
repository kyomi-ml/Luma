"""Exercise both editions with tiny local fixtures, never the developer's EXE or models."""
import hashlib
import io
import os
from pathlib import Path
import runpy
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

sys.dont_write_bytecode = True
import portable as pack

verify = runpy.run_path(str(Path(__file__).with_name("verify-release.py")))["verify"]


def put(path, data):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def sha(data):
    return hashlib.sha256(data).hexdigest()


class Editions(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(temp.name)
        self.models = Path("models").resolve()
        self.weights = {"htdemucs.onnx", "encoder_model_quantized.onnx", "decoder_model_quantized.onnx"}
        self.assertEqual(self.weights, pack.WEIGHTS)
        self.light = Path("release/noctlume-1.0.1-Portable.exe")
        self.full = Path("release/noctlume-1.0.1-Offline.exe")
        put("package.json", b'{"version":"1.0.1"}')
        for name in pack.ASSETS:
            data = name.encode()
            if name not in self.weights:
                put(self.models / name, data)
        pins = {k: (len(k), sha(k.encode())) for k in pack.ASSETS}
        self.override(patch.dict(pack.ASSETS, pins))
        # runpy returns a shallow copy of the namespace of the recovery functions.
        for namespace in (pack.recovery, pack.recovery["verify_local"].__globals__):
            self.override(patch.dict(namespace, MODELS=self.models))
        self.override(patch.dict(os.environ, USERPROFILE=str(Path.cwd()), NOCTLUME_VARIANT="both"))
        self.override(patch.object(pack, "urlopen", side_effect=AssertionError("unexpected network request")))
        put("LICENSE", b"GNU GENERAL PUBLIC LICENSE\nTest fixture for v3")
        put(pack.ROOT / "THIRD-PARTY-NOTICES.txt", b"noctlume GPL-3.0-only\n" + Path("LICENSE").read_bytes())
        for name in pack.PROGRAMS:
            put(pack.ROOT / name, name.encode())
        # Synthetic icon directory with nine distinct layers for the existing EXE checks.
        ico = bytearray(struct.pack("<HHH", 0, 1, 9) + bytes(9 * 16))
        for idx, size in enumerate((16, 20, 24, 32, 48, 64, 96, 128, 256)):
            layer = b"\x89PNG" + str(size).encode()
            struct.pack_into("<B7xII", ico, 6 + 16 * idx, size % 256, len(layer), len(ico))
            ico.extend(layer)
            if size in (24, 256):
                put("public/tray.png" if size == 24 else "public/icon.png", layer)
        put("public/icon.ico", ico)
        put(pack.LAUNCHER, b"MZ" + ico)
        put(pack.ROOT / "noctlume.exe", b"MZ" + ico)
        for name in ("node/dist/index.js", "common/dist/cjs/index.js", "node/package.json", "common/package.json",
                     "node/bin/napi-v6/win32/x64/onnxruntime_binding.node", "node/bin/napi-v6/win32/x64/onnxruntime.dll"):
            path = Path("node_modules/onnxruntime-" + name)
            put(path, b"runtime")
            put(pack.ROOT / path, b"runtime")
        with ZipFile(pack.CRT, "w") as archive:
            for dll in pack.CRT_DLLS:
                archive.writestr(pack.CRT_DIR + dll, dll.encode())
        self.override(patch.object(pack, "CRT_URL", "fixture/" + sha(pack.CRT.read_bytes()) + "/crt.vsix"))
        self.override(patch.object(pack, "CAB_SHA256", sha(b"cab")))

    def override(self, change):
        change.start()
        self.addCleanup(change.stop)

    def supply_offline_files(self):
        for name in self.weights:
            put(self.models / name, name.encode())
        put(pack.CAB, b"cab")

    def test_light_without_models_webview_or_previous_exe(self):
        put(pack.ROOT / "models/htdemucs.onnx", b"stale")
        pack.build("light")
        verify(self.light, False)
        self.assertFalse(self.full.exists())
        self.assertFalse(pack.CAB.exists())
        with ZipFile(self.light) as z:
            self.assertIn("models/tokenizer.json", z.namelist())
            self.assertIn("models/tokenizer_config.json", z.namelist())
            self.assertNotIn("webview.cab", z.namelist())
            self.assertFalse(any(n.endswith(".onnx") for n in z.namelist()))

    def test_default_both_differ_only_in_four_offline_files(self):
        self.supply_offline_files()
        with patch.object(sys, "argv", ["portable.py"]):
            del os.environ["NOCTLUME_VARIANT"]
            pack.build(pack.read_variant())
        verify(self.light, False)
        verify(self.full, True)
        with ZipFile(self.light) as light, ZipFile(self.full) as full:
            extra = {"models/" + name for name in self.weights} | {"webview.cab"}
            self.assertEqual(set(full.namelist()), set(light.namelist()) | extra)
            for name in light.namelist():
                self.assertEqual(full.read(name), light.read(name))
        with self.assertRaises(ValueError):
            verify(self.full, False)

    def test_failed_build_preserves_existing_artifacts(self):
        put(self.light, b"previous")
        put(self.full, b"previous")
        with self.assertRaisesRegex(ValueError, "variant light"):
            pack.build("both")
        self.supply_offline_files()
        put(self.models / "htdemucs.onnx", b"broken")
        with self.assertRaisesRegex(ValueError, "htdemucs"):
            pack.build("both")
        self.supply_offline_files()
        put(pack.ROOT / "THIRD-PARTY-NOTICES.txt", b"GPL-3.0-only")
        with self.assertRaisesRegex(ValueError, "license"):
            pack.build("both")
        for target in (self.light, self.full):
            self.assertEqual(target.read_bytes(), b"previous")

    def test_tampered_archive_and_incomplete_download(self):
        pack.build("light")
        with ZipFile(self.light, "a") as z:
            z.writestr("profile/session.bin", b"test")
        with self.assertRaises(ValueError):
            verify(self.light, False)
        with patch.object(pack, "urlopen", return_value=io.BytesIO(b"short")):
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                pack.ensure_runtime(pack.CAB, "fixture", sha(b"complete"), 100)
        self.assertFalse(pack.CAB.exists())

    def test_override_variant(self):
        with patch.object(sys, "argv", ["portable.py", "--variant", "LIGHT"]):
            self.assertEqual(pack.read_variant(), "light")
        with patch.object(sys, "argv", ["portable.py"]):
            os.environ["NOCTLUME_VARIANT"] = "light"
            self.assertEqual(pack.read_variant(), "light")


if __name__ == "__main__":
    unittest.main()
