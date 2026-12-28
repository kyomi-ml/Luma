//! Anonymous, opt-in performance measurements. No process names, paths, PIDs,
//! screen coordinates or foreground app details cross the webview boundary.
use serde_json::{Value, json};
use std::mem::size_of;
use tauri::WebviewWindow;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows_core::Interface;
use windows_sys::Win32::{
    Foundation::{CloseHandle, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow},
    System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::{GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    },
    UI::WindowsAndMessaging::{
        GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    },
};

fn covers_monitor(window: RECT, screen: RECT) -> bool {
    screen.right > screen.left
        && screen.bottom > screen.top
        && window.left <= screen.left
        && window.top <= screen.top
        && window.right >= screen.right
        && window.bottom >= screen.bottom
}
fn other_fullscreen() -> bool {
    // SAFETY: all HWND/HMONITORs are borrowed. Each call checks for a window
    // disappearing. Handles and the geometry stay entirely in this stack frame.
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null()
            || w == GetDesktopWindow()
            || w == GetShellWindow()
            || IsIconic(w) != 0
            || IsWindowVisible(w) == 0
        {
            return false;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(w, &mut pid) == 0 || pid == GetCurrentProcessId() {
            return false;
        }
        let monitor = MonitorFromWindow(w, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut bounds = RECT::default();
        !monitor.is_null()
            && GetMonitorInfoW(monitor, &mut info) != 0
            && GetWindowRect(w, &mut bounds) != 0
            && covers_monitor(bounds, info.rcMonitor)
    }
}
pub fn hint() -> Value {
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: power is writable and sized for the lifetime of the call.
    let battery = unsafe { GetSystemPowerStatus(&mut power) != 0 }
        && power.ACLineStatus == 0
        && power.BatteryFlag != 128;
    json!({"battery":battery,"fullscreen":other_fullscreen()})
}

fn working_set(pid: u32) -> Option<usize> {
    // SAFETY: only WebView2's own PIDs are accepted, with query access only.
    // The acquired handle is closed exactly once even when the process exits.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut info = PROCESS_MEMORY_COUNTERS::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = K32GetProcessMemoryInfo(handle, &mut info, size) != 0;
        CloseHandle(handle);
        ok.then_some(info.WorkingSetSize)
    }
}
fn owned_processes(
    environment: ICoreWebView2Environment,
) -> windows_core::Result<Vec<(usize, u32)>> {
    let env = environment.cast::<ICoreWebView2Environment8>()?;
    let mut out = Vec::new();
    // SAFETY: COM objects are used synchronously inside the owning WebView2
    // callback. Only plain numeric measurements leave the COM apartment.
    unsafe {
        let infos = env.GetProcessInfos()?;
        let mut count = 0;
        infos.Count(&mut count)?;
        for i in 0..count.min(256) {
            let item = infos.GetValueAtIndex(i)?;
            let mut kind = COREWEBVIEW2_PROCESS_KIND_BROWSER;
            let mut pid = 0;
            item.Kind(&mut kind)?;
            item.ProcessId(&mut pid)?;
            let bucket = match kind {
                COREWEBVIEW2_PROCESS_KIND_BROWSER => 0,
                COREWEBVIEW2_PROCESS_KIND_RENDERER => 1,
                COREWEBVIEW2_PROCESS_KIND_GPU => 2,
                _ => continue,
            };
            if pid > 0 {
                out.push((bucket, pid as u32))
            }
        }
    }
    Ok(out)
}

fn report(totals: [Option<usize>; 3]) -> Value {
    json!({"browserBytes":totals[0],"rendererBytes":totals[1],"gpuProcessBytes":totals[2]})
}
pub async fn memory(w: &WebviewWindow) -> Value {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if w.with_webview(move |webview| {
        let _ = tx.send(owned_processes(webview.environment()).ok());
    })
    .is_err()
    {
        return report([None; 3]);
    }
    let Ok(Ok(Some(procs))) = tokio::time::timeout(std::time::Duration::from_secs(2), rx).await
    else {
        return report([None; 3]);
    };
    let mut totals: [Option<usize>; 3] = [None; 3];
    let mut missing = [false; 3];
    for (bucket, pid) in procs {
        if let Some(size) = working_set(pid) {
            totals[bucket] = Some(totals[bucket].unwrap_or_default().saturating_add(size));
        } else {
            missing[bucket] = true;
        }
    }
    for i in 0..3 {
        if missing[i] {
            totals[i] = None
        }
    }
    report(totals)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn use_whole_monitor_not_work_area() {
        let screen = RECT {
            left: -1920,
            top: 200,
            right: 0,
            bottom: 1280,
        };
        assert!(covers_monitor(screen, screen));
        assert!(!covers_monitor(
            RECT {
                bottom: 1240,
                ..screen
            },
            screen
        ));
        assert!(!covers_monitor(RECT::default(), RECT::default()));
        assert_eq!(
            report([Some(22), None, None]),
            json!({"browserBytes":22,"rendererBytes":null,"gpuProcessBytes":null})
        );
    }
}
