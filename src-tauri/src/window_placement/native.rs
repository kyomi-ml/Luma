//! Use the same physical bounds and scale-aware placement as the classic window.
use super::{Bounds, Saved, Screen, accessible, load, placement, write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
        MONITORINFOEXW, MonitorFromWindow,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::*,
    },
};

fn bounds(r: RECT) -> Bounds {
    Bounds {
        x: r.left,
        y: r.top,
        width: r.right.saturating_sub(r.left).max(0) as u32,
        height: r.bottom.saturating_sub(r.top).max(0) as u32,
    }
}
fn screen(handle: HMONITOR) -> Option<(Screen, bool)> {
    let mut m = MONITORINFOEXW::default();
    m.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let (mut x, mut y) = (96, 96);
    // SAFETY: the display handle is supplied by the monitor enumerator or
    // MonitorFromWindow. The OS fills only the initialized output structs.
    unsafe {
        if GetMonitorInfoW(handle, &mut m.monitorInfo) == 0 {
            return None;
        }
        let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    let id = String::from_utf16_lossy(
        &m.szDevice[..m
            .szDevice
            .iter()
            .position(|v| *v == 0)
            .unwrap_or(m.szDevice.len())],
    );
    Some((
        Screen {
            id,
            area: bounds(m.monitorInfo.rcWork),
            scale: f64::from(x) / 96.,
        },
        m.monitorInfo.dwFlags & 1 != 0,
    ))
}
unsafe extern "system" fn visit(handle: HMONITOR, _: HDC, _: *mut RECT, ptr: LPARAM) -> i32 {
    if let Some((s, primary)) = screen(handle) {
        // SAFETY: displays passes the one live Vec to this synchronous callback.
        let output = unsafe { &mut *(ptr as *mut Vec<Screen>) };
        if primary {
            output.insert(0, s)
        } else {
            output.push(s)
        }
    }
    1
}
fn displays() -> Vec<Screen> {
    let mut output = Vec::new();
    // SAFETY: synchronous enumeration; the callback does not retain the pointer.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(visit),
            std::ptr::from_mut(&mut output) as LPARAM,
        )
    };
    output
}
fn read(hwnd: HWND) -> Option<Bounds> {
    let mut raw = RECT::default();
    // SAFETY: called by the window owner with a stack output buffer.
    (unsafe { GetWindowRect(hwnd, &mut raw) } != 0).then(|| bounds(raw))
}
fn apply(hwnd: HWND, b: Bounds) {
    // SAFETY: apply only to the caller's own top-level window on its UI thread.
    unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            b.x,
            b.y,
            b.width as i32,
            b.height as i32,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    };
}
pub struct Placement {
    file: PathBuf,
    last: Option<Bounds>,
    dirty: Option<Instant>,
    revision: u64,
    saved: Option<Saved>,
    writing: Option<tokio::task::JoinHandle<()>>,
}
impl Placement {
    pub fn new(hwnd: HWND, dir: &Path) -> Self {
        let file = dir.with_file_name("window-v1.json");
        let screens = displays();
        let initial = screens
            .first()
            .and_then(|s| placement(load(&file).as_ref(), &screens, s));
        if let Some(saved) = &initial {
            apply(hwnd, saved.bounds);
        }
        Self {
            file,
            last: initial.as_ref().map(|s| s.bounds),
            dirty: None,
            revision: 0,
            saved: initial,
            writing: None,
        }
    }
    pub fn tick(&mut self, hwnd: HWND, flush: bool) {
        // The isolated DPI probe deliberately renders a viewport larger than
        // the work area. Restoring it to the monitor would silently cap zoom.
        #[cfg(feature = "qa")]
        if std::env::var("LUMA_QA_DPI").as_deref() == Ok("1") {
            return;
        }
        if let Some(b) = read(hwnd)
            && b.width > 0
            && b.height > 0
            && self.last != Some(b)
        {
            self.last = Some(b);
            self.dirty = Some(Instant::now());
        }
        if !flush
            && (self
                .dirty
                .is_none_or(|t| t.elapsed() < Duration::from_millis(440))
                || self.writing.as_ref().is_some_and(|job| !job.is_finished()))
        {
            return;
        }
        let Some(b) = self.last else { return };
        if self.dirty.take().is_none() {
            return;
        }
        // SAFETY: the HWND belongs to the calling thread.
        let Some((s, _)) = screen(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
        else {
            return;
        };
        if !accessible(b, std::slice::from_ref(&s)) {
            if let Some(restored) = placement(self.saved.as_ref(), &displays(), &s) {
                apply(hwnd, restored.bounds);
            }
            return;
        }
        let next = Saved {
            screen: s,
            bounds: b,
        };
        if self.saved.as_ref() == Some(&next) {
            return;
        }
        self.saved = Some(next.clone());
        self.revision += 1;
        let revision = self.revision;
        let path = self.file.clone();
        let last = self.writing.take();
        self.writing = Some(tokio::spawn(async move {
            if let Some(job) = last {
                let _ = job.await;
            }
            let _ = tokio::task::spawn_blocking(move || write(&path, &next, revision)).await;
        }));
    }
    pub async fn finish(&mut self) {
        if let Some(job) = self.writing.take() {
            let _ = job.await;
        }
    }
}
