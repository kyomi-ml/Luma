"""Restore pinned noctlume model assets without launching the Windows executable."""
import argparse
import hashlib
import os
from pathlib import Path
import tempfile
from zipfile import BadZipFile, ZipFile
from zlib import error as ZlibError


MODELS = Path(__file__).resolve().parents[1] / "models"
# Size and SHA-256 of each allowed archive member. Never extract paths supplied by the ZIP.
ASSETS = {
    "encoder_model_quantized.onnx": (51628446, "97f28d8295d231b7da721ded06fa8c034787df2122cd8f85b904abdc4d15bd53"),
    "decoder_model_quantized.onnx": (58560874, "7e4e602c31130176b086cd4bf31d6d08d44a6a367617e910870e0ea3e5408574"),
    "htdemucs.onnx": (165612636, "d05c269d0178d2a72ad484b10b11dd370193fc923201c3b27a99f848745db70a"),
    "tokenizer_config.json": (280, "cafb5494f14bc8d395cc02ddaeeb0f8d85b0d9e20fd48371b5edc104cc2020ba"),
    "tokenizer.json": (7205388, "981cd3d9fef6bb4dda8082afda716b65deb6717cb3ef35ac0b57002c09dec2bb"),
    "Node-LICENSE.txt": (157609, "5888dbb9a1d2b18f2c3e6c5f6af1b39de658372b402a0577b002777f14c62ace"),
    "AutoEq-LICENSE.txt": (1076, "a6e96e96a51b5bd7df0b926c325f7cef267064bc4b3c013a61a7565521a6a77a"),
    "Demucs-LICENSE.txt": (1087, "cf9b17822d1fcd4ff32ccbe14183386fb3adf6f2ff92dc184130823f7fc28173"),
    "Apache-2.txt": (11358, "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30"),
    "ORT-NOTICES.txt": (334795, "d8696258afcf9df7827a5e01d6b6d55ee9b461b4e82020f5f48242deb9cc2270"),
}


def digest(stream, dest=None):
    checksum = hashlib.sha256()
    for chunk in iter(lambda: stream.read(1024 * 1024), b""):
        if dest is not None:
            dest.write(chunk)
        checksum.update(chunk)
    return checksum.hexdigest()


def verify_local(name):
    target = MODELS / name
    size, expected = ASSETS[name]
    if target.is_symlink() or not target.is_file() or target.resolve().parent != MODELS:
        raise ValueError(f"Expected a local file in models/: {name}")
    if name.endswith(".onnx"):
        with target.open("rb") as stream:
            valid = target.stat().st_size == size and digest(stream) == expected
    else:
        # Windows checkouts may use CRLF. Keep these files exactly as the developer checked them out.
        valid = target.stat().st_size <= 2 * size and hashlib.sha256(
            target.read_bytes().replace(b"\r\n", b"\n")
        ).hexdigest() == expected
    if not valid:
        raise ValueError(f"Unexpected data in models/{name}. Back up this file before retrying.")


def restore(archive, expected_exe):
    with archive.open("rb") as source, ZipFile(source) as bundle:
        entries = bundle.infolist()
        head_size = min((entry.header_offset for entry in entries), default=0)
        if not 0 < head_size <= 4 * 1024 * 1024:
            raise ValueError("Missing or unexpected Portable launcher")
        source.seek(0)
        header = source.read(head_size)
        marker = "ProductVersion\0".encode("utf-16le")
        versions = [f"{v}\0".encode("utf-16le") for v in ("1.0.0", "1.0.1", "1.1.0", "1.2.0", "1.7.0", "2.0.0", "2.1.0", "2.1.1", "3.0.0", "3.0.1", "3.0.2")]
        if not header.startswith(b"MZ") or not any(marker + pad + version in header for version in versions for pad in (b"", b"\0\0")):
            raise ValueError("Expected noctlume 1.0.x Portable or a supported Offline executable")
        if expected_exe:
            source.seek(0)
            if digest(source) != expected_exe.lower():
                raise ValueError("Portable SHA-256 mismatch")
        if len(set(bundle.namelist())) != len(entries):
            raise ValueError("Unexpected duplicate archive entries")
        for name, (size, _) in ASSETS.items():
            entry = bundle.getinfo("models/" + name)
            if entry.file_size != size or entry.flag_bits & 1:
                raise ValueError(f"Unexpected ZIP entry for {name}")

        MODELS.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=MODELS) as tmp:
            missing = []
            for name, (_, expected) in ASSETS.items():
                target = MODELS / name
                if target.exists() or target.is_symlink():
                    verify_local(name)
                    continue
                with bundle.open("models/" + name) as payload, (Path(tmp) / name).open("xb") as dest:
                    if digest(payload, dest) != expected:
                        raise ValueError(f"Model asset SHA-256 mismatch for {name}")
                missing.append(name)
            # Publish only verified files. Windows rename fails if the destination now exists.
            for name in missing:
                if os.name == "nt":
                    (Path(tmp) / name).rename(MODELS / name)
                else:
                    os.link(Path(tmp) / name, MODELS / name)
            print(f"Restored {len(missing)} files")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("portable", type=Path, nargs="?", help="local noctlume-3.0.0-Offline.exe")
    parser.add_argument("--sha256", help="expected SHA-256 of the entire Portable executable")
    parser.add_argument("--check", action="store_true", help="verify local files only")
    args = parser.parse_args()
    if args.check == bool(args.portable) or (args.check and args.sha256):
        parser.error("provide the Portable file or --check")
    if MODELS.is_symlink() or MODELS.resolve() != MODELS:
        raise ValueError("Expected a regular models directory inside the project")
    if args.portable:
        restore(args.portable, args.sha256)
    for name in ASSETS:
        verify_local(name)
    print("PASS 3 ONNX models, tokenizer files and license notices")


if __name__ == "__main__":
    try:
        main()
    except (OSError, KeyError, ValueError, BadZipFile, ZlibError, RuntimeError) as error:
        raise SystemExit(f"Cannot restore models: {error}") from None
