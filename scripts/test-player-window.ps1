# Windows may report a tooltip, IME or accessibility helper as MainWindowHandle
# during UI Automation. Only consider a visible player of the exact test PID.
if (!('LumaTestWindow' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class LumaTestWindow {
    private delegate bool Callback(IntPtr window, IntPtr param);
    [StructLayout(LayoutKind.Sequential)] private struct Rect {
        internal int Left, Top, Right, Bottom;
    }
    [DllImport("user32.dll")] private static extern bool EnumWindows(Callback callback, IntPtr param);
    [DllImport("user32.dll")] private static extern int GetWindowThreadProcessId(IntPtr window, out int pid);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] private static extern bool PostMessageW(IntPtr window, uint message, IntPtr w, IntPtr l);

    public static IntPtr Find(int pid) {
        IntPtr found = IntPtr.Zero;
        long area = 0;
        EnumWindows((window, data) => {
            int id;
            GetWindowThreadProcessId(window, out id);
            Rect r;
            if (pid != id || !IsWindowVisible(window) || !GetWindowRect(window, out r)) return true;
            int width = r.Right - r.Left, height = r.Bottom - r.Top;
            if (width >= 400 && height >= 300 && (long)width * height > area) {
                found = window;
                area = (long)width * height;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static bool Close(int pid) => Close(pid, IntPtr.Zero);
    public static bool Close(int pid, IntPtr window) {
        if (window == IntPtr.Zero) window = Find(pid);
        int id;
        if (window == IntPtr.Zero || GetWindowThreadProcessId(window, out id) == 0 || id != pid) return false;
        return PostMessageW(window, 0x0010, IntPtr.Zero, IntPtr.Zero);
    }
}
"@
}
