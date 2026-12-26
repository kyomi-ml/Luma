"""Build noctlume Portable, optionally alongside a self-contained Offline edition."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import tempfile
from urllib.request import urlopen
from zipfile import ZIP_DEFLATED, ZIP_STORED, BadZipFile, ZipFile


ROOT = Path("release/noctlume-x64")
LAUNCHER = Path(".cache/launcher.exe")
# The source, recovery script and both archives must agree on every model and notice.
recovery = runpy.run_path(str(Path(__file__).with_name("restore-models.py")))
ASSETS = recovery["ASSETS"]
WEIGHTS = {name for name in ASSETS if name.endswith(".onnx")}
PROGRAMS = ("noctlume.exe", "node.exe", "service.cjs", "dpapi.node", "infer.cjs", "noctlume-output.exe")
CRT_DLLS = ("vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "msvcp140_1.dll")
CRT_DIR = "Contents/VC/Redist/MSVC/14.44.35112/x64/Microsoft.VC143.CRT/"
CRT = Path(".cache/crt.vsix")
CRT_URL = (
    "https://download.visualstudio.microsoft.com/download/pr/45d3b8dd-bced-4b37-9974-142f748d710c/"
    "4aaf54db0bfc9435f7c3660e1a00237a4b556042bfeea64bde44c2e0194e6ee5/"
    "Microsoft.VC.14.44.17.14.CRT.Redist.X64.base.vsix"
)
CAB = Path(".cache/v05/webview.cab")
CAB_URL = (
    "https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/"
    "bedba21e-005c-4139-81c2-3d01146d4940/Microsoft.WebView2.FixedVersionRuntime.159.0.4402.78.x64.cab"
)
CAB_SHA256 = "d54077f554cd2c9091184320396a4264dc21507c21c5985b487287ab9840682a"


def read_variant():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--variant", choices=("light", "both"), type=str.lower,
                        default=os.environ.get("NOCTLUME_VARIANT", "both"),
                        help="light = Portable only, both = Portable and Offline (default)")
    variant = parser.parse_args().variant
    if variant not in ("light", "both"):
        parser.error("NOCTLUME_VARIANT must be light or both")
    return variant


def targets(variant):
    version = json.loads(Path("package.json").read_text(encoding="utf-8-sig"))["version"]
    editions = ("Portable", "Offline") if variant == "both" else ("Portable",)
    return [ROOT.parent / f"noctlume-{version}-{edition}.exe" for edition in editions]


def checksum(path):
    with path.open("rb") as stream:
        return recovery["digest"](stream)


def ensure_runtime(path, url, expected, limit):
    if path.exists():
        if checksum(path) != expected:
            raise ValueError(f"SHA-256 mismatch for {path}")
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=path.parent) as temp:
        partial = Path(temp) / path.name
        with urlopen(url, timeout=60) as response, partial.open("xb") as dest:
            for chunk in iter(lambda: response.read(1024 * 1024), b""):
                if dest.tell() + len(chunk) > limit:
                    raise ValueError(f"Download too large for {path}")
                dest.write(chunk)
        if checksum(partial) != expected:
            raise ValueError(f"SHA-256 mismatch for downloaded {path}")
        partial.replace(path)


def program_files():
    files = [Path(name) for name in (*PROGRAMS, "THIRD-PARTY-NOTICES.txt")]
    for module in ("onnxruntime-node", "onnxruntime-common"):
        source = Path("node_modules", module)
        files.append(source / "package.json")
        files.extend(p for p in sorted((source / "dist").rglob("*"))
                     if p.is_file() and (p.suffix == ".js" or p.name == "package.json"))
    backend = Path("node_modules/onnxruntime-node/bin/napi-v6/win32/x64")
    files.extend(p for p in sorted(backend.iterdir()) if p.suffix in (".dll", ".node"))
    for required in ("node_modules/onnxruntime-common/dist/cjs/index.js", "node_modules/onnxruntime-node/dist/index.js",
                     backend / "onnxruntime_binding.node", backend / "onnxruntime.dll"):
        if Path(required) not in files:
            raise ValueError(f"Missing ONNX Runtime file: {required}")
    return files


def check_payload(bundle, offline):
    names = bundle.namelist()
    expected = {p.as_posix() for p in program_files()} | set(CRT_DLLS)
    expected.update("models/" + name for name in ASSETS if offline or name not in WEIGHTS)
    if offline:
        expected.add("webview.cab")
    if len(names) != len(expected) or set(names) != expected:
        raise ValueError("Unexpected, duplicate or missing files in the release archive")
    forbidden = ("profile/", "appdata", "local storage", "files.json", ".sqlite", "library-import.tmp",
                 "session.bin", "versions.json", ".bin.new", ".log", "cookies", ".cache", "electron", ".map")
    for name in names:
        if Path(name).is_absolute() or ".." in Path(name).parts or any(s in name.lower() for s in forbidden):
            raise ValueError(f"Forbidden archive path: {name}")
    corrupt = bundle.testzip()
    if corrupt:
        raise ValueError(f"CRC mismatch: {corrupt}")
    for name in PROGRAMS + ("THIRD-PARTY-NOTICES.txt",):
        if bundle.read(name) != (ROOT / name).read_bytes():
            raise ValueError(f"Wrong build of {name}")
    notices = bundle.read("THIRD-PARTY-NOTICES.txt")
    license_text = Path("LICENSE").read_bytes()
    if not (b"GPL-3.0-only" in notices.partition(b"\n")[0] and b"GNU GENERAL PUBLIC LICENSE" in license_text
            and license_text in notices):
        raise ValueError("Missing noctlume GPL-3.0-only notice or license text")
    for name, (_, expected_hash) in ASSETS.items():
        if name in WEIGHTS and not offline:
            continue
        with bundle.open("models/" + name) as payload:
            if name in WEIGHTS:
                actual = recovery["digest"](payload)
            else:
                actual = hashlib.sha256(payload.read().replace(b"\r\n", b"\n")).hexdigest()
        if actual != expected_hash:
            raise ValueError(f"Model asset mismatch: {name}")
    if offline:
        with bundle.open("webview.cab") as payload:
            if recovery["digest"](payload) != CAB_SHA256:
                raise ValueError("WebView2 integrity check failed")


def build(variant):
    outputs = targets(variant)
    offline = variant == "both"
    for name in ASSETS:
        if name in WEIGHTS and not offline:
            continue
        if name in WEIGHTS and not (recovery["MODELS"] / name).is_file():
            raise ValueError(f"Offline requires models/{name}. Supply the pinned models or use --variant light.")
        recovery["verify_local"](name)
    ensure_runtime(CRT, CRT_URL, CRT_URL.split("/")[-2], 4_000_000)
    if offline:
        ensure_runtime(CAB, CAB_URL, CAB_SHA256, 500_000_000)
    # Publish only after all requested editions have passed their checks.
    with tempfile.TemporaryDirectory(dir=ROOT.parent) as temp:
        light = Path(temp) / outputs[0].name
        shutil.copyfile(LAUNCHER, light)
        with ZipFile(light, "a", compression=ZIP_DEFLATED, compresslevel=5) as bundle:
            for relative in program_files():
                source = ROOT / relative
                if not source.resolve().is_relative_to(ROOT.resolve()) or {
                    ".qa", "data", "profile", "Local Storage"
                }.intersection(relative.parts):
                    raise ValueError(f"Unexpected build path: {relative}")
                bundle.write(source, relative.as_posix())
            for name in sorted(ASSETS.keys() - WEIGHTS):
                bundle.write(recovery["MODELS"] / name, "models/" + name)
            with ZipFile(CRT) as runtime:
                for dll in CRT_DLLS:
                    bundle.writestr(dll, runtime.read(CRT_DIR + dll))
        if offline:
            full = Path(temp) / outputs[1].name
            shutil.copyfile(light, full)
            with ZipFile(full, "a", compression=ZIP_DEFLATED, compresslevel=5) as bundle:
                for name in sorted(WEIGHTS):
                    bundle.write(recovery["MODELS"] / name, "models/" + name)
                bundle.write(CAB, "webview.cab", compress_type=ZIP_STORED)
        for target in outputs:
            with ZipFile(Path(temp) / target.name) as bundle:
                check_payload(bundle, target != outputs[0])
        for target in outputs:
            (Path(temp) / target.name).replace(target)
            print(target, target.stat().st_size, checksum(target))


if __name__ == "__main__":
    try:
        build(read_variant())
    except (OSError, KeyError, ValueError, BadZipFile) as error:
        raise SystemExit(f"Cannot build noctlume: {error}") from None
