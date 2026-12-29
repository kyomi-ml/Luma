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

const EDGE: usize = 0x4c554d41;
unsafe extern "system" fn edges(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    super::appearance::input_message(msg);
    // SAFETY: this subclass is installed for the lifetime of the given top
    // level HWND. All calls are synchronous on its own message loop.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(edges), EDGE);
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
    pub hidden: bool,
    pending_exit: bool,
    transitions: Option<bool>,
    zoomed: bool,
    restore_normal: bool,
    saved_placement: Option<WINDOWPLACEMENT>,
    previous_style: Option<isize>,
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
        Self {
            hwnd,
            placement: Placement::new(hwnd, dir),
            fullscreen: false,
            hidden,
            pending_exit: false,
            transitions: None,
            zoomed: false,
            restore_normal: false,
            saved_placement: None,
            previous_style: None,
        }
    }
    pub fn visible(&self) -> bool {
        // SAFETY: the owner holds the window throughout the eframe callback.
        !self.hidden && unsafe { IsIconic(self.hwnd) == 0 && IsWindowVisible(self.hwnd) != 0 }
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
    // A hidden HWND stops receiving redraws on Windows. Use a taskbar-less
    // iconic window instead, so the UI owner continues consuming audio events.
    fn set_tray(&mut self, hidden: bool) {
        // SAFETY: style and visibility are changed synchronously on the native
        // window thread. Keep an exact copy to restore winit-specific bits.
        unsafe {
            if hidden && self.previous_style.is_none() {
                let old = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
                self.previous_style = Some(old);
                ShowWindow(self.hwnd, SW_HIDE);
                SetWindowLongPtrW(
                    self.hwnd,
                    GWL_EXSTYLE,
                    (old | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize),
                );
                ShowWindow(self.hwnd, SW_SHOWMINNOACTIVE);
            } else if !hidden && let Some(old) = self.previous_style.take() {
                ShowWindow(self.hwnd, SW_HIDE);
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, old);
                ShowWindow(self.hwnd, SW_RESTORE);
            }
        }
        self.hidden = hidden;
    }
    pub fn tick(&mut self, ctx: &Context, closing: bool) {
        if self.hidden && self.previous_style.is_none() {
            self.set_tray(true);
        }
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
            self.set_tray(false);
            send(Cmd::Visible(true));
            send(Cmd::Minimized(false));
            send(Cmd::Focus);
            ctx.request_repaint();
            return;
        }
        if !self.visible() {
            self.pending_exit |= op == "exitFullscreen";
            return;
        }
        if !self.maximized() && self.saved_placement.is_none() {
            self.placement.tick(self.hwnd, true);
        }
        self.pending_exit = false;
        match op {
            "min" => send(Cmd::Minimized(true)),
            "tray" => self.set_tray(true),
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
