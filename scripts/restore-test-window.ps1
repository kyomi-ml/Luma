#Requires -Version 7.0
param(
    [Parameter(Mandatory)] [int] $ProcessId,
    [Parameter(Mandatory)] [string] $Executable,
    [IntPtr] $WindowHandle = [IntPtr]::Zero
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
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int cmd);
    public static bool Owned(IntPtr hwnd, uint pid) {
        return hwnd != IntPtr.Zero && GetWindowThreadProcessId(hwnd, out uint owner) != 0 && owner == pid;
    }
    public static IntPtr FindMinimized(uint pid) {
        // Process.MainWindowHandle can refer to a different top-level HWND.
        IntPtr found = IntPtr.Zero;
        int count = 0;
        EnumWindows((window, arg) => {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == pid && IsWindowVisible(window) && IsIconic(window)) {
                found = window;
                count++;
            }
            return true;
        }, IntPtr.Zero);
        return count == 1 ? found : IntPtr.Zero;
    }
}
'@
# UIA Invoke can return before the next WARP frame commits the minimize.
# IntPtr.Zero is truthy in PowerShell, so test the actual handle explicitly.
$target = $WindowHandle
$deadline = [DateTime]::UtcNow.AddSeconds(6)
do {
    if ($player.HasExited) { throw 'Test player exited before minimize.' }
    if ($WindowHandle -eq [IntPtr]::Zero) { $target = [TestWindow]::FindMinimized($player.Id) }
    if ($target -ne [IntPtr]::Zero) {
        if (![TestWindow]::Owned($target, $player.Id)) { throw 'The player window changed owner.' }
        if ([TestWindow]::IsIconic($target)) { break }
    }
    if ([DateTime]::UtcNow -gt $deadline) { throw 'The player window never minimized.' }
    Start-Sleep -Milliseconds 40
} while ($true)
if (![TestWindow]::ShowWindowAsync($target, 9)) { throw 'Windows rejected SW_RESTORE.' }
$deadline = [DateTime]::UtcNow.AddSeconds(6)
do {
    if ($player.HasExited -or ![TestWindow]::Owned($target, $player.Id)) { throw 'The restored window disappeared.' }
    if (![TestWindow]::IsIconic($target) -and [TestWindow]::IsWindowVisible($target)) { break }
    if ([DateTime]::UtcNow -gt $deadline) { throw 'SW_RESTORE did not restore the player.' }
    Start-Sleep -Milliseconds 50
} while ($true)
