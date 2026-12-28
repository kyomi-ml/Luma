#Requires -Version 7.0
param(
    [Parameter(Mandatory)] [int] $ProcessId,
    [Parameter(Mandatory)] [string] $Executable
)
$ErrorActionPreference = 'Stop'
$player = Get-Process -Id $ProcessId
if ($player.Path -ne $Executable -or $player.Name -ne 'noctlume') {
    throw 'Expected the test window started by host-test.mjs.'
}
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class TestWindow {
    private delegate bool EnumCallback(IntPtr hwnd, IntPtr data);
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumCallback callback, IntPtr data);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int cmd);
    public static IntPtr FindMinimized(uint pid) {
        // Process.MainWindowHandle can refer to a different top-level HWND.
        IntPtr found = IntPtr.Zero;
        int count = 0;
        EnumWindows((window, arg) => {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == pid && IsIconic(window)) {
                found = window;
                count++;
            }
            return true;
        }, IntPtr.Zero);
        return count == 1 ? found : IntPtr.Zero;
    }
}
'@
$target = [TestWindow]::FindMinimized($player.Id)
if (!$target -or $player.HasExited) {
    throw 'The test process does not have a minimized main window.'
}
[void][TestWindow]::ShowWindowAsync($target, 9)
$deadline = [DateTime]::UtcNow.AddSeconds(6)
while ([TestWindow]::IsIconic($target)) {
    if ($player.HasExited -or [DateTime]::UtcNow -gt $deadline) { throw 'SW_RESTORE did not restore the player.' }
    Start-Sleep -Milliseconds 50
}
