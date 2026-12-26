"""Select a test folder only in the native file chooser of our isolated Tauri process."""
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path
import subprocess
import sys
import time

root = Path(__file__).resolve().parents[1]
pid = int(sys.argv[1])
playlist = sys.argv[3:] == ["--playlist"]
folder = Path(sys.argv[2]).resolve(strict=not playlist)
if playlist:
    if folder.suffix.lower() not in (".m3u8", ".xspf", ".png", ".json") or not folder.parent.is_dir():
        raise ValueError("Expected a test playlist")
    if folder.exists() and (folder.name not in ("sample.m3u8", "layout.json") or not folder.is_file()):
        raise ValueError("Cannot overwrite a test playlist")
relative = folder.relative_to((root / ".cache/v05").resolve(strict=True))
if (not playlist and not folder.is_dir()) or not relative.parts or not relative.parts[0].startswith("qa-"):
    raise ValueError("A host-test folder under .cache/v05/qa-* is required")
exe = (root / "release/noctlume-x64/noctlume.exe").resolve()
# Portable exits after unpacking. Only accept one player under this test profile,
# then verify the process image again via its handle before touching the dialog.
runtime = (root / ".cache/v05" / relative.parts[0] / "nosociety-music/runtime").resolve()
if runtime.is_dir():
    query = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Process -Name noctlume -ErrorAction SilentlyContinue | ForEach-Object { Write-Output ($_.Id.ToString() + '|' + $_.Path) }; exit 0"
    output = subprocess.check_output(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", query],
                                     encoding="utf-8-sig", timeout=8, creationflags=subprocess.CREATE_NO_WINDOW)
    players = []
    for line in output.splitlines():
        number, _, image = line.partition("|")
        path = Path(image).resolve()
        if path.name.lower() == "noctlume.exe" and path.parent.parent == runtime:
            players.append((int(number), path))
    if len(players) == 1:
        pid, exe = players[0]
win = c.WinDLL("user32", use_last_error=True)
kernel = c.WinDLL("kernel32", use_last_error=True)
callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)


def api(dll, name, result, *args):
    fn = getattr(dll, name)
    fn.restype = result
    fn.argtypes = args
    return fn


open_process = api(kernel, "OpenProcess", w.HANDLE, w.DWORD, w.BOOL, w.DWORD)
process_path = api(kernel, "QueryFullProcessImageNameW", w.BOOL, w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD))
close_handle = api(kernel, "CloseHandle", w.BOOL, w.HANDLE)
windows = api(win, "EnumWindows", w.BOOL, callback, w.LPARAM)
children = api(win, "EnumChildWindows", w.BOOL, w.HWND, callback, w.LPARAM)
owner = api(win, "GetWindowThreadProcessId", w.DWORD, w.HWND, c.POINTER(w.DWORD))
class_name = api(win, "GetClassNameW", c.c_int, w.HWND, w.LPWSTR, c.c_int)
control_id = api(win, "GetDlgCtrlID", c.c_int, w.HWND)
parent = api(win, "GetParent", w.HWND, w.HWND)
visible = api(win, "IsWindowVisible", w.BOOL, w.HWND)
enabled = api(win, "IsWindowEnabled", w.BOOL, w.HWND)
post = api(win, "PostMessageW", w.BOOL, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
send = api(win, "SendMessageTimeoutW", w.LPARAM, w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(w.WPARAM))


def message(hwnd, msg, wp, lp):
    result = w.WPARAM()
    if not send(hwnd, msg, wp, lp, 2, 2000, c.byref(result)):
        raise RuntimeError("The native test dialog stopped responding")
    return result.value


def ours(hwnd):
    result = w.DWORD()
    owner(hwnd, c.byref(result))
    return result.value == pid


def kind(hwnd):
    value = c.create_unicode_buffer(128)
    class_name(hwnd, value, len(value))
    return value.value


def find(dialog=None):
    found = []

    @callback
    def collect(hwnd, _):
        if ours(hwnd) and visible(hwnd):
            found.append(hwnd)
        return True

    if dialog:
        children(dialog, collect, 0)
    else:
        windows(collect, 0)
    return found


def select():
    end = time.monotonic() + 16
    seen = []
    while time.monotonic() < end:
        time.sleep(0.1)
        dialogs = [h for h in find() if kind(h) == "#32770" and enabled(h)]
        if len(dialogs) != 1:
            continue
        dialog = dialogs[0]
        controls = find(dialog)
        ok = [h for h in controls if kind(h) == "Button" and control_id(h) == 1]
        # Depending on Windows the folder edit is edt1 or inside cmb13.
        edits = [h for h in controls if kind(h) == "Edit" and enabled(h) and
                 (control_id(h) == 1152 or control_id(parent(h)) == 1148 or kind(parent(h)) in ("ComboBox", "ComboBoxEx32"))]
        seen = [(kind(h), control_id(h), control_id(parent(h))) for h in controls
                if kind(h) in ("Button", "Edit", "ComboBox")]
        if len(ok) != 1 or len(edits) != 1:
            continue
        edit = edits[0]
        value = c.create_unicode_buffer(str(folder))
        if not message(edit, 0x000C, 0, c.addressof(value)):  # WM_SETTEXT
            raise RuntimeError("Could not fill the folder field")
        time.sleep(0.18)
        check = c.create_unicode_buffer(len(value) + 1)
        message(edit, 0x000D, len(check), c.addressof(check))  # WM_GETTEXT
        if check.value != str(folder) or not ours(ok[0]) or not enabled(ok[0]):
            raise RuntimeError("Invalid folder selection")
        if not post(ok[0], 0x00F5, 0, 0):  # BM_CLICK only on IDOK
            raise RuntimeError("Could not confirm the selected folder")
        while time.monotonic() < end:
            if not ours(dialog) or not visible(dialog):
                return
            time.sleep(0.1)
        raise TimeoutError("The test folder picker did not close")
    raise TimeoutError(f"Native test folder picker not found. Control IDs: {seen}")


handle = open_process(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
if not handle:
    raise RuntimeError("The test process is unavailable")
try:
    path = c.create_unicode_buffer(32768)
    length = w.DWORD(len(path))
    if not process_path(handle, 0, path, c.byref(length)) or Path(path.value).resolve() != exe:
        raise RuntimeError("Expected the unpacked noctlume test process")
    select()
finally:
    close_handle(handle)
