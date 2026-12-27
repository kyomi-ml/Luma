"""Run the real WAV parser with generated silence. --inspect-wav never opens an audio endpoint."""
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import wave

binary = Path(sys.argv[1] if len(sys.argv) > 1 else ".cache/target/release/noctlume-output.exe").resolve(strict=True)
with tempfile.TemporaryDirectory(dir=os.environ.get("TEMP")) as directory:
    path = (Path(directory) / "Тест • Direct.wav").resolve()
    for rate in [44100, 48000, 88200, 96000, 176400, 192000, 32000]:
        for width in [2, 3, 4]:
            for channels in [1, 2]:
                content = io.BytesIO()
                with wave.open(content, "wb") as stream:
                    stream.setnchannels(channels)
                    stream.setsampwidth(width)
                    stream.setframerate(rate)
                    stream.writeframes(bytes(width * channels * 500))
                path.write_bytes(content.getvalue())
                data = (str(path) + "\n").encode()
                result = subprocess.run([binary, "--inspect-wav"], input=data, capture_output=True, timeout=5)
                if channels == 1 or rate == 32000:
                    assert result.returncode != 0 and not result.stdout
                else:
                    assert result.returncode == 0
                    assert result.stdout.decode().strip() == f"wave {rate} {width*8} {width*8} 500 0"
    path.write_bytes(b"not a WAV")
    failed = subprocess.run([binary, "--inspect-wav"], input=data, capture_output=True, timeout=5)
    assert failed.returncode != 0 and str(path).encode() not in failed.stderr
print("PASS native WAV inspector, 42 format combinations, Unicode and malformed input. No output device opened.")
