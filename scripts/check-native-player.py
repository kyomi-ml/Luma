"""Exercise the native QA build twice on an isolated desktop or disposable VM.

Only the executable built with --features qa can be passed here. It contains
the test driver, silent output and deterministic library. No desktop switch,
user input, network, system media session or modification of system settings.
"""
import ctypes
import ctypes.wintypes as w
import json
import math
import os
from pathlib import Path
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import uuid

if sys.platform != "win32":
    raise SystemExit("Native GUI verification requires Windows x64.")

user = ctypes.WinDLL("user32", use_last_error=True)
kernel = ctypes.WinDLL("kernel32", use_last_error=True)


class Startup(ctypes.Structure):
    _fields_ = [
        ("cb", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR),
        *[(name, w.DWORD) for name in ("x", "y", "width", "height", "columns", "rows", "colour", "flags")],
        ("show", w.WORD), ("length", w.WORD), ("data", w.LPVOID),
        ("stdin", w.HANDLE), ("stdout", w.HANDLE), ("stderr", w.HANDLE),
    ]


class Process(ctypes.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, w.LPVOID, w.DWORD, w.DWORD, w.LPVOID]
user.CreateDesktopW.restype = w.HANDLE
user.CloseDesktop.argtypes = [w.HANDLE]
kernel.CreateProcessW.argtypes = [
    w.LPCWSTR, w.LPWSTR, w.LPVOID, w.LPVOID, w.BOOL, w.DWORD, w.LPVOID, w.LPCWSTR,
    ctypes.POINTER(Startup), ctypes.POINTER(Process),
]
kernel.CloseHandle.argtypes = [w.HANDLE]
kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
kernel.GetExitCodeProcess.argtypes = [w.HANDLE, ctypes.POINTER(w.DWORD)]
kernel.TerminateProcess.argtypes = [w.HANDLE, w.UINT]


def hosted_windows() -> bool:
    return (os.environ.get("GITHUB_ACTIONS") == "true"
            and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("RUNNER_OS") == "Windows"
            and os.environ.get("GITHUB_REPOSITORY", "").lower() == "kyomi-ml/luma")


def run(exe: Path, root: Path) -> None:
    name = "LumaQA" + uuid.uuid4().hex
    # Local tests always get a separate desktop. On an ephemeral hosted VM
    # run the WebView2 migration on the same desktop as the MSI upgrade test.
    hosted = hosted_windows() and os.environ.get("LUMA_QA_BACKGROUND") == "1"
    desktop = None if hosted else user.CreateDesktopW(name, None, None, 0, 0x000F01FF, None)
    if not hosted and not desktop:
        raise ctypes.WinError(ctypes.get_last_error())
    cmd = ctypes.create_unicode_buffer(subprocess.list2cmdline([str(exe)]))
    try:
        start, process = Startup(), Process()
        start.cb, start.desktop = ctypes.sizeof(start), None if hosted else name
        if not kernel.CreateProcessW(
            str(exe), cmd, None, None, False, 0x08000000, None, None,
            ctypes.byref(start), ctypes.byref(process),
        ):
            raise ctypes.WinError(ctypes.get_last_error())
        kernel.CloseHandle(process.thread)
        try:
            if kernel.WaitForSingleObject(process.process, 100000) != 0:
                # The handle belongs exclusively to this freshly created QA child.
                kernel.TerminateProcess(process.process, 91)
                kernel.WaitForSingleObject(process.process, 5000)
                raise TimeoutError("Native test window did not close")
            code = w.DWORD()
            if not kernel.GetExitCodeProcess(process.process, ctypes.byref(code)):
                raise ctypes.WinError(ctypes.get_last_error())
            if code.value:
                panic = root / "panic.log"
                detail = panic.read_text(encoding="utf-8").splitlines()[:5] if panic.is_file() else []
                raise RuntimeError(f"Native QA exited with {code.value}: {detail}")
        finally:
            kernel.CloseHandle(process.process)
    finally:
        if desktop:
            user.CloseDesktop(desktop)


def check_motion(root: Path) -> None:
    """Compare the lens with the real selected row, even on a scaled desktop.

    The compositor may choose software rendering or reduced motion in CI.
    Record timings without asserting hardware performance on a VM.
    """
    samples = json.loads((root / "motion.json").read_text(encoding="utf-8"))
    for group, scope, far, end in [(0, "library", 4, 3), (1, "settings", 7, 5)]:
        rows = [s for s in samples if s[0] == group]
        assert rows and all(math.isfinite(s[4]) for s in rows)
        assert any(s[3] == far for s in rows if 3 <= s[1] <= 6), scope
        assert any(s[5] for s in rows if 7 <= s[1] <= 20), scope
        for phase, target in [(6, 2), (20, end)]:
            same = [s for s in rows if s[1] == phase]
            assert len(same) >= 2, (scope, phase)
            settled = next(i for i, s in enumerate(same)
                           if s[3] == target and abs(s[4] - target) < 0.003 and not s[5] and not s[6])
            last_second = same[settled:]
            assert last_second[-1][2] - last_second[0][2] >= 1000, (scope, phase)
            assert all(s[3] == target and abs(s[4] - target) < 0.003 and not s[5] for s in last_second), (
                scope, phase, last_second[0], last_second[-1]
            )
        reversal = [s for s in rows if 3 <= s[1] <= 6]
        gaps = [b[2] - a[2] for a, b in zip(rows, rows[1:]) if 1 <= b[1] <= 20]
        assert gaps and min(gaps) >= 0
        if all(s[7] for s in rows) and len(reversal) > 30 and max(gaps) < 100:
            assert any(s[6] and 0.05 < s[4] < far - 0.05 for s in reversal), scope
        ordered = sorted(gaps)
        print(f"PASS {scope} reversal, drag and settled second, {len(gaps)} frame intervals, "
              f"median {statistics.median(gaps):.2f} ms, p95 {ordered[int(len(ordered)*.95)]:.2f} ms, "
              f"max {max(gaps):.2f} ms, animation {rows[-1][7]}")


def inspect(root: Path, previous: float | None) -> float:
    events = [json.loads(line) for line in (root / "result.jsonl").read_text(encoding="utf-8").splitlines()]
    stages = "home library settings playing skip pause resume min restore tray show full window".split()
    assert [row["stage"] for row in events] == stages, events
    state = {row["stage"]: row for row in events}
    assert [state[key]["page"] for key in stages[:3]] == stages[:3]
    assert all(row["storage"] is None and row["error"] is None for row in events)
    assert all(b["at"] > a["at"] and b["frames"] > a["frames"] for a, b in zip(events, events[1:]))
    if previous is None:
        assert state["home"]["queue"] == 0
    else:
        first = state["home"]
        assert first["queue"] == 12 and first["index"] == 3 and not first["playing"]
        assert first["resume"]["id"] == "local-4" and abs(first["elapsed"] - previous) < 1.5, first
    assert state["playing"]["index"] == 0
    assert all(row["queue"] == 12 and row["duration"] == 60 for row in events[3:])
    assert all(row["index"] == 3 and row["active"] == state["skip"]["active"] for row in events[4:])
    assert abs(state["pause"]["elapsed"] - 20) < 0.3
    assert not state["pause"]["playing"] and all(state[s]["playing"] for s in stages[3:] if s != "pause")
    assert all(b["elapsed"] > a["elapsed"] for a, b in zip(events[5:], events[6:]))
    assert all(row["visible"] == (row["stage"] not in ("min", "tray")) for row in events)
    # A minimized tool window looks hidden to the app but Windows leaves a
    # draggable desktop tile. Only the tray step should actually hide the HWND.
    assert all(row["hwndVisible"] == (row["stage"] != "tray") for row in events), events
    assert all(row["inTray"] == (row["stage"] == "tray") for row in events), events
    for key in ("tray", "show"):
        assert max(abs(a - b) for a, b in zip(state["restore"]["bounds"], state[key]["bounds"])) <= 2, state[key]
    assert state["full"]["zoom"] and not state["window"]["zoom"]
    before = state["show"]["bounds"]
    after = state["window"]["bounds"]
    assert max(abs(a - b) for a, b in zip(before, after)) <= 2, (before, after)
    profile = root / "local/nosociety-music/profile/v6/profile-1.sqlite3"
    db = sqlite3.connect(profile.resolve().as_uri() + "?mode=ro", uri=True)
    try:
        assert db.execute("PRAGMA quick_check").fetchall() == [("ok",)]
        saved = json.loads(db.execute("SELECT resume FROM playback WHERE singleton=1").fetchone()[0])
        assert saved["id"] == "local-4" and abs(saved["time"] - state["window"]["elapsed"]) < 1.5
        intervals = db.execute(
            "SELECT count(DISTINCT event_id), count(*),sum(played_ms) FROM listen_intervals"
        ).fetchone()
        assert intervals[0] >= 2 and intervals[1] > intervals[0] and intervals[2] > 1000, intervals
    finally:
        db.close()
    samples = json.loads((root / "times.json").read_text(encoding="utf-8"))
    assert len(samples) > 20 and all(math.isfinite(x) and x >= 0 for x in samples)
    print(f"PASS 13 native stages, saved {saved['time']:.2f} s, {intervals[1]} active intervals, "
          f"{len(samples)} updates, median {statistics.median(samples):.2f} ms (includes tray)")
    return saved["time"]


def check_power(root: Path) -> None:
    """Measure a steady window, not the transition or the first shader compilation."""
    events = [json.loads(line) for line in (root / "result.jsonl").read_text(encoding="utf-8").splitlines()]
    # These are upper limits on scheduled work. Slow software adapters can
    # render fewer frames. Never use a wall-clock CPU threshold on a shared VM.
    limits = {"idle": 28, "playing": 52, "library": 52, "tray": 6, "sleeping": 1.5, "restored": 28}
    memory = {line.split()[0]: int(line.split()[1]) for line in (root / "stages.log").read_text().splitlines()}
    assert len(events) == len(limits) * 2, events
    failures = []
    for (stage, limit), first, last in zip(limits.items(), events[::2], events[1::2]):
        assert first["stage"] == stage and last["stage"] == stage + "-end"
        seconds = (last["at"] - first["at"]) / 1000
        assert seconds >= 3 and last["frames"] > first["frames"]
        hidden = stage in ("tray", "sleeping")
        playing = stage in ("playing", "library", "tray")
        for event in (first, last):
            assert event["inTray"] == hidden and event["hwndVisible"] != hidden, event
            assert event["playing"] == playing and not event["error"] and not event["storage"], event
            assert event["bounds"] == events[0]["bounds"], event
        advance = last["elapsed"] - first["elapsed"]
        assert abs(advance - (seconds if playing else 0)) < 0.8, (stage, seconds, advance, first, last)
        rate = (last["frames"] - first["frames"]) / seconds
        cpu = (last["cpuMs"] - first["cpuMs"]) / seconds
        print(f"{stage}: {rate:.2f} updates/s, {cpu:.1f} process CPU ms/s, "
              f"{memory[stage + '-end']/1048576:.1f} MiB private physical")
        if rate > limit:
            failures.append((stage, rate, limit))
    assert not failures, failures
    print("PASS native frame budgets, tray playback, pause and restore")


def main():
    if len(sys.argv) < 2 or sys.argv[2:] not in ([], ["--upgrade"], ["--dpi"], ["--power"]) or not __debug__:
        raise SystemExit("python scripts/check-native-player.py path/to/QA/noctlume.exe [--upgrade | --dpi | --power]")
    upgrade = "--upgrade" in sys.argv
    exe = Path(sys.argv[1]).resolve(strict=True)
    if exe.name.lower() != "noctlume.exe" or b"LUMA_QA_ROOT" not in exe.read_bytes():
        raise SystemExit("Refusing to start a non-QA executable.")
    fixture_dir = None
    if hosted_windows():
        fixture_dir = Path(".cache").resolve()
        fixture_dir.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="luma-native-", dir=fixture_dir) as temp:
        root = Path(temp).resolve()
        os.environ["LUMA_QA_ROOT"] = str(root)
        for key, subdir in [("LOCALAPPDATA", "local"), ("APPDATA", "roaming")]:
            (root / subdir).mkdir()
            os.environ[key] = str(root / subdir)
        os.environ.pop("LUMA_QA_SMTC", None)
        os.environ.pop("LUMA_QA_INTERACTIVE", None)
        os.environ["LUMA_QA_BACKGROUND"] = "1" if upgrade else "0"
        (root / ".luma-test-only").write_text("fixture", encoding="utf-8")
        os.environ.pop("LUMA_QA_POWER", None)
        if "--power" in sys.argv:
            os.environ["LUMA_QA_POWER"] = "1"
            os.environ.pop("LUMA_QA_DPI", None)
            os.environ.pop("LUMA_QA_MOTION", None)
            run(exe, root)
            check_power(root)
            return
        if upgrade:
            (root / "local/nosociety-music/profile/v5/web").mkdir(parents=True)
        if "--dpi" in sys.argv:
            os.environ["LUMA_QA_DPI"] = "1"
            os.environ["LUMA_QA_MOTION"] = "0"
            run(exe, root)
            out = Path(".cache", "dpi-" + uuid.uuid4().hex)
            out.mkdir(parents=True)
            for scale in [100, 125, 150, 175, 200]:
                file = root / f"dpi-{scale}.png"
                data = file.read_bytes()
                assert data[:8] == b"\x89PNG\r\n\x1a\n" and len(data) > 1024
                (out / file.name).write_bytes(data)
            print((root / "result.jsonl").read_text(encoding="utf-8").replace("·", "-"))
            print("PASS five native QA captures", out)
            return
        os.environ.pop("LUMA_QA_DPI", None)
        saved = None
        image = None
        for attempt in range(2):
            os.environ["LUMA_QA_MOTION"] = "1" if attempt == 0 else "0"
            run(exe, root)
            if attempt == 0:
                if not (root / "motion.json").is_file():
                    # The normal application profile is never read by this driver.
                    # Report only the last synthetic stage and the number of readers.
                    result = root / "result.jsonl"
                    rows = result.read_text(encoding="utf-8").splitlines() if result.is_file() else []
                    state = json.loads(rows[-1]) if rows else {}
                    count = root / "reader-count"
                    readers = count.stat().st_size if count.is_file() else 0
                    raise RuntimeError(f"No motion report, readers={readers}, stage={state.get('stage')}, "
                                       f"error={state.get('error')}, storage={state.get('storage')}, "
                                       f"elapsed={state.get('at')} ms")
                check_motion(root)
            saved = inspect(root, saved)
            if upgrade:
                target = root / "local/nosociety-music/profile/v6/appearance/1/ce7bde01-0123-4567-a898-e4012b9328f5.webp"
                data = target.read_bytes()
                assert data[:4] == b"RIFF" and data[8:12] == b"WEBP"
                assert not list(target.parent.glob("*.partial"))
                current = (target.stat().st_mtime_ns, data)
                assert image is None or image == current
                assert (root / "reader-count").read_text() == "11"
                with sqlite3.connect(target.parents[2].joinpath("device.sqlite3").as_uri()+"?mode=ro",uri=True) as db:
                    old=json.loads(db.execute("SELECT data FROM device_values WHERE key='source'").fetchone()[0])
                    assert old["volume"] == 0.28 and old["history"][0]["id"] == "previous-1"
                db.close()
                image = current
        if upgrade:
            print("PASS legacy Storage and IndexedDB background transfer, restart without WebView")
        for stage in (root / "stages.log").read_text(encoding="utf-8").splitlines()[-13:]:
            name, physical, resident, commit = stage.split()
            print(f"{name}: private physical {int(physical)/1048576:.1f} MiB, "
                  f"working set {int(resident)/1048576:.1f} MiB, committed {int(commit)/1048576:.1f} MiB")


if __name__ == "__main__":
    main()
