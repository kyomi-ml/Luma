use crate::{window_motion, window_placement::native::Placement};
use luma_ui::eframe::egui::{Context, ViewportCommand as Cmd};
use std::path::Path;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Dwm::{
        DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
    },
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub(super) fn reduced() -> bool {
    let mut enabled = 1i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION uses an output pointer to BOOL.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::from_mut(&mut enabled).cast(),
            0,
        ) != 0
            && enabled == 0
    }
}

pub(super) fn reduced_transparency() -> bool {
    transparency_disabled(|path, name| winreg::HKCU.open_subkey(path)?.get_value(name))
}

fn transparency_disabled(read_dword: impl FnOnce(&str, &str) -> std::io::Result<u32>) -> bool {
    // Only an explicit Windows opt-out overrides the profile's glass preference.
    const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    matches!(read_dword(PERSONALIZE, "EnableTransparency"), Ok(0))
}

const EDGE: usize = 0x4c554d41;
const TRAY_TIMER: usize = 0x4c554d54;
const TRAY_WAKE: u32 = WM_APP + 0x154;

// winit's Windows backend requests RDW_INTERNALPAINT. Windows drops those
// requests for hidden windows, so the owner needs its own background wake.
// Route it through winit's normal redraw handler on the UI thread, without
// ever showing, minimizing or resizing the hidden window.
pub(super) fn wake_tray(id: std::num::NonZeroIsize) {
    // SAFETY: this is a payload-free message for the main window's subclass.
    // A queued wake after a restore is ignored. No reference crosses threads.
    unsafe { PostMessageW(id.get() as HWND, TRAY_WAKE, 0, 0) };
}

unsafe extern "system" fn edges(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    tray: usize,
) -> LRESULT {
    super::appearance::input_message(msg);
    // SAFETY: this subclass is installed for the lifetime of the given top
    // level HWND. All calls are synchronous on its own message loop.
    unsafe {
        if msg == WM_NCDESTROY {
            if tray != 0 {
                KillTimer(hwnd, TRAY_TIMER);
            }
            RemoveWindowSubclass(hwnd, Some(edges), EDGE);
        }
        if msg == TRAY_WAKE || (msg == WM_TIMER && wp == TRAY_TIMER) {
            return if tray != 0 {
                DefSubclassProc(hwnd, WM_PAINT, 0, 0)
            } else {
                0
            };
        }
        if tray != 0 {
            if msg == WM_NCHITTEST {
                return HTTRANSPARENT as LRESULT;
            }
            if msg == WM_WINDOWPOSCHANGING && lp != 0 {
                // eframe shows every window after its first frame, even on a
                // hidden startup. Windows supplies a writable WINDOWPOS here.
                (*(lp as *mut WINDOWPOS)).flags &= !SWP_SHOWWINDOW;
            }
            if msg == WM_STYLECHANGING && wp as i32 == GWL_STYLE && lp != 0 {
                // winit also reapplies the visible style after ShowWindow.
                // The STYLESTRUCT is writable only during this callback.
                (*(lp as *mut STYLESTRUCT)).styleNew &= !WS_VISIBLE;
            }
        }
        if msg == WM_NCHITTEST && IsZoomed(hwnd) == 0 && GetPropW(hwnd, FULL.as_ptr()).is_null() {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r) != 0 {
                let x = (lp as i16) as i32;
                let y = ((lp >> 16) as i16) as i32;
                if x >= r.left && x < r.right && y >= r.top && y < r.bottom {
                    let margin = (5 * GetDpiForWindow(hwnd).max(96) / 96) as i32;
                    let edge = match (
                        x - r.left < margin,
                        x >= r.right - margin,
                        y - r.top < margin,
                        y >= r.bottom - margin,
                    ) {
                        (true, _, true, _) => HTTOPLEFT,
                        (_, true, true, _) => HTTOPRIGHT,
                        (true, _, _, true) => HTBOTTOMLEFT,
                        (_, true, _, true) => HTBOTTOMRIGHT,
                        (true, _, _, _) => HTLEFT,
                        (_, true, _, _) => HTRIGHT,
                        (_, _, true, _) => HTTOP,
                        (_, _, _, true) => HTBOTTOM,
                        _ => 0,
                    };
                    if edge != 0 {
                        return edge as LRESULT;
                    }
                }
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
const FULL: &[u16] = &[76, 117, 109, 97, 46, 70, 117, 108, 108, 0];
pub struct Window {
    pub hwnd: HWND,
    pub placement: Placement,
    pub fullscreen: bool,
    tray_interval: Option<u32>,
    pending_exit: bool,
    transitions: Option<bool>,
    zoomed: bool,
    restore_normal: bool,
    saved_placement: Option<WINDOWPLACEMENT>,
}
fn attribute(hwnd: HWND, key: i32, value: i32) {
    // SAFETY: both attributes below use a four-byte value copied by DWM.
    unsafe { DwmSetWindowAttribute(hwnd, key as u32, std::ptr::from_ref(&value).cast(), 4) };
}
impl Window {
    pub fn new(hwnd: HWND, dir: &Path, hidden: bool) -> Self {
        // SAFETY: on the UI thread, no application data is retained in the subclass.
        unsafe { SetWindowSubclass(hwnd, Some(edges), EDGE, 0) };
        attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, 2);
        let mut window = Self {
            hwnd,
            placement: Placement::new(hwnd, dir),
            fullscreen: false,
            tray_interval: None,
            pending_exit: false,
            transitions: None,
            zoomed: false,
            restore_normal: false,
            saved_placement: None,
        };
        if hidden {
            window.hide_to_tray();
        }
        window
    }
    pub fn in_tray(&self) -> bool {
        self.tray_interval.is_some()
    }
    pub fn visible(&self) -> bool {
        // SAFETY: the owner holds the window throughout the eframe callback.
        !self.in_tray() && unsafe { IsIconic(self.hwnd) == 0 && IsWindowVisible(self.hwnd) != 0 }
    }
    #[cfg(feature = "qa")]
    pub fn measured_visible(&self) -> bool {
        // SAFETY: query the actual HWND, independent of application flags.
        unsafe { IsWindowVisible(self.hwnd) != 0 }
    }
    pub fn maximized(&self) -> bool {
        // SAFETY: query this active native window.
        self.fullscreen || unsafe { IsZoomed(self.hwnd) != 0 }
    }
    #[cfg(feature = "qa")]
    pub fn measured_rect(&self) -> [i32; 4] {
        let mut r = RECT::default();
        // SAFETY: this QA hook only reads the window on the current thread.
        unsafe { GetWindowRect(self.hwnd, &mut r) };
        [r.left, r.top, r.right, r.bottom]
    }
    fn hide_to_tray(&mut self) -> bool {
        if self.tray_interval.is_some() {
            return true;
        }
        // SAFETY: all calls run on the HWND owner. Updating the same subclass
        // ID changes only its integer reference value. Arm the timer first so
        // failure cannot strand an invisible player with no control channel.
        unsafe {
            if SetTimer(self.hwnd, TRAY_TIMER, 125, None) == 0 {
                return false;
            }
            if SetWindowSubclass(self.hwnd, Some(edges), EDGE, 1) == 0 {
                KillTimer(self.hwnd, TRAY_TIMER);
                return false;
            }
            self.tray_interval = Some(125);
            ShowWindow(self.hwnd, SW_HIDE);
        }
        true
    }
    pub fn background_timer(&mut self, interval: u32) -> bool {
        let Some(old) = self.tray_interval else {
            return false;
        };
        // SAFETY: replace only our own timer. Never reset an unchanged timer
        // on a wake, or frequent hotkeys could starve background playback.
        if old != interval && unsafe { SetTimer(self.hwnd, TRAY_TIMER, interval, None) } != 0 {
            self.tray_interval = Some(interval);
        }
        true
    }
    fn leave_tray(&mut self) -> bool {
        if self.tray_interval.take().is_none() {
            return false;
        }
        // SAFETY: the same thread that installed the timer and subclass.
        unsafe {
            KillTimer(self.hwnd, TRAY_TIMER);
            if SetWindowSubclass(self.hwnd, Some(edges), EDGE, 0) == 0 {
                RemoveWindowSubclass(self.hwnd, Some(edges), EDGE);
            }
        }
        true
    }
    pub fn tick(&mut self, ctx: &Context, closing: bool) {
        if self.visible() {
            // Winit snapshots WINDOWPLACEMENT after it has started changing
            // window styles. Some drivers report the monitor as the restore
            // rectangle at that point. Prefer our pre-transition placement.
            if !self.fullscreen
                && let Some(saved) = self.saved_placement.take()
            {
                // SAFETY: restore only our window from GetWindowPlacement.
                unsafe {
                    SetWindowPlacement(self.hwnd, &saved);
                }
                ctx.request_repaint();
            }
            if self.pending_exit {
                self.command(ctx, "exitFullscreen", false);
            }
            if !self.maximized() && self.saved_placement.is_none() {
                self.placement.tick(self.hwnd, closing);
            }
        }
    }
    pub fn command(&mut self, ctx: &Context, op: &str, animation: bool) {
        let send = |command| ctx.send_viewport_cmd(command);
        let animate = animation && window_motion::system_motion();
        if self.transitions != Some(animate) {
            attribute(
                self.hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                i32::from(!animate),
            );
            self.transitions = Some(animate);
        }
        if op == "show" {
            if self.leave_tray() {
                // SAFETY: show our HWND on its owner thread. Preserve the
                // normal/maximized placement without an extra SW_RESTORE.
                unsafe { ShowWindow(self.hwnd, SW_SHOW) };
            }
            send(Cmd::Visible(true));
            send(Cmd::Minimized(false));
            send(Cmd::Focus);
            ctx.request_repaint();
            return;
        }
        if !self.visible() {
            if op == "tray" && self.hide_to_tray() {
                send(Cmd::Visible(false));
            }
            self.pending_exit |= op == "exitFullscreen";
            return;
        }
        if !self.maximized() && self.saved_placement.is_none() {
            self.placement.tick(self.hwnd, true);
        }
        self.pending_exit = false;
        match op {
            "min" => send(Cmd::Minimized(true)),
            "tray" => {
                if self.hide_to_tray() {
                    send(Cmd::Visible(false));
                } else {
                    send(Cmd::Minimized(true));
                }
            }
            "max" if !self.fullscreen => send(Cmd::Maximized(!self.maximized())),
            "toggleFullscreen" | "fullscreen" | "max" | "exitFullscreen" => {
                let enter = op == "fullscreen" || (op == "toggleFullscreen" && !self.fullscreen);
                if enter == self.fullscreen {
                    return;
                }
                if enter {
                    self.zoomed = self.maximized();
                    let mut saved = WINDOWPLACEMENT {
                        length: size_of::<WINDOWPLACEMENT>() as u32,
                        ..Default::default()
                    };
                    // SAFETY: the initialized structure is valid for this call only.
                    if self.saved_placement.is_none()
                        && unsafe { GetWindowPlacement(self.hwnd, &mut saved) } != 0
                    {
                        self.saved_placement = Some(saved);
                    }
                    // SetWindowPos alone would snap. Ask DWM for the actual
                    // maximize/restore transition, just like the classic host.
                    // The renderer receives the final bounds in this batch.
                    self.restore_normal = animate && !self.zoomed;
                    if self.restore_normal {
                        send(Cmd::Maximized(true));
                    }
                }
                self.fullscreen = enter;
                // SAFETY: this property is a boolean marker, not a dereferenced pointer.
                unsafe {
                    if enter {
                        SetPropW(self.hwnd, FULL.as_ptr(), std::ptr::dangling_mut());
                    } else {
                        RemovePropW(self.hwnd, FULL.as_ptr());
                    }
                }
                send(Cmd::Fullscreen(enter));
                if !enter && (self.zoomed || self.restore_normal) {
                    send(Cmd::Maximized(self.zoomed));
                }
            }
            _ => {}
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::{null, null_mut};

    #[test]
    fn windows_transparency_only_forces_solid_when_explicitly_disabled() {
        assert!(transparency_disabled(|path, name| {
            assert_eq!(
                path,
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
            );
            assert_eq!(name, "EnableTransparency");
            Ok(0)
        }));
        assert!(!transparency_disabled(|_, _| Ok(1)));
        assert!(!transparency_disabled(|_, _| Err(
            std::io::ErrorKind::NotFound.into()
        )));
    }

    // A window procedure below our subclass stands in for winit. Only a
    // forwarded redraw can return this value. No rendering, focus or user
    // interaction is involved.
    unsafe extern "system" fn probe(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        if msg == WM_PAINT {
            return 42;
        }
        // SAFETY: forward the same parameters synchronously on the owner.
        unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
    }

    #[test]
    fn tray_is_not_an_iconic_tool_window_and_wakes_only_while_hidden() {
        // SAFETY: own a temporary, never-shown stock window on this test
        // thread. Callback refdata is integral and all sends are synchronous.
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                800,
                600,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!hwnd.is_null());
            assert_ne!(SetWindowSubclass(hwnd, Some(probe), 1, 0), 0);
            let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let mut window = Window::new(hwnd, &root.join("v5"), true);
            for _ in 0..2 {
                assert!(window.hide_to_tray());
                assert!(window.in_tray() && !window.visible());
                assert_eq!(IsWindowVisible(hwnd), 0);
                assert_eq!(IsIconic(hwnd), 0);
                assert_eq!(GetWindowLongPtrW(hwnd, GWL_EXSTYLE), style);
                assert_eq!(
                    SendMessageW(hwnd, WM_NCHITTEST, 0, 0),
                    HTTRANSPARENT as LRESULT
                );
                assert!(window.background_timer(1500));
                assert_eq!(SendMessageW(hwnd, TRAY_WAKE, 0, 0), 42);
                assert!(window.background_timer(250));
                assert_eq!(SendMessageW(hwnd, WM_TIMER, TRAY_TIMER, 0), 42);
                assert!(window.leave_tray());
                assert!(!window.leave_tray());
                assert!(!window.background_timer(250));
                assert_eq!(SendMessageW(hwnd, TRAY_WAKE, 0, 0), 0);
                assert_eq!(SendMessageW(hwnd, WM_TIMER, TRAY_TIMER, 0), 0);
            }
            RemoveWindowSubclass(hwnd, Some(probe), 1);
            assert_ne!(DestroyWindow(hwnd), 0);
        }
    }
}
