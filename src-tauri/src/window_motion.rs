//! Resize the hosted WebView once per window command. Windows animates the
//! outer window on the desktop compositor, independently of the JS event loop.
use crate::{Reply, Ui, send};
use serde_json::{Value, json};
use std::cell::Cell;
use std::sync::atomic::Ordering;
use tauri::{Manager, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            ANIMATIONINFO, SIZE_MINIMIZED, SPI_GETANIMATION, SendMessageW, SystemParametersInfoW,
            WM_SIZE,
        },
    },
};

const FAILED: &str = "Не удалось изменить окно";

// Changing decorations and monitor bounds generates successive WM_SIZEs.
// Only batch this HWND on its UI thread, never the interactive resize loop.
thread_local! {
    static BATCH: Cell<Option<HWND>> = const { Cell::new(None) };
    static LAST: Cell<Option<(WPARAM, LPARAM)>> = const { Cell::new(None) };
}

unsafe extern "system" fn resize(
    hwnd: HWND,
    message: u32,
    kind: WPARAM,
    size: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_SIZE && kind != SIZE_MINIMIZED as usize && BATCH.get() == Some(hwnd) {
        LAST.set(Some((kind, size)));
        return 0;
    }
    // SAFETY: this is a synchronous subclass callback for this exact window/message.
    unsafe { DefSubclassProc(hwnd, message, kind, size) }
}

struct Batch(HWND);
impl Batch {
    fn start(w: &WebviewWindow) -> Option<Self> {
        let hwnd = w.hwnd().ok()?.0;
        // SAFETY: change_on_ui is called on this window's UI thread. No pointer
        // to Rust data is retained in the subclass and nested commands pass through.
        if BATCH.get().is_none() && unsafe { SetWindowSubclass(hwnd, Some(resize), 1, 0) } != 0 {
            BATCH.set(Some(hwnd));
            Some(Self(hwnd))
        } else {
            None
        }
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        BATCH.set(None);
        let last = LAST.take();
        // SAFETY: the guard stays on the owning thread. Flush the last numeric
        // dimensions after removal so WebView2 and Tao receive one normal WM_SIZE.
        unsafe {
            RemoveWindowSubclass(self.0, Some(resize), 1);
            if let Some((kind, size)) = last {
                SendMessageW(self.0, WM_SIZE, kind, size);
            }
        }
    }
}

pub(crate) fn system_motion() -> bool {
    let n = size_of::<ANIMATIONINFO>() as u32;
    let mut info = ANIMATIONINFO {
        cbSize: n,
        iMinAnimate: 0,
    };
    // SAFETY: SPI_GETANIMATION writes to this initialized structure for this call only.
    unsafe {
        SystemParametersInfoW(
            SPI_GETANIMATION,
            n,
            (&mut info as *mut ANIMATIONINFO).cast(),
            0,
        ) != 0
            && info.iMinAnimate != 0
    }
}

// A minimized WebView can keep a nonzero client area. A window hidden to
// the tray can keep document.visibilityState == "visible" indefinitely.
pub fn sync_visibility(w: &WebviewWindow) {
    let (Ok(minimized), Ok(visible)) = (w.is_minimized(), w.is_visible()) else {
        return;
    };
    let suspended = minimized || !visible;
    let app = w.app_handle();
    let ui = app.state::<Ui>();
    if ui.suspended.swap(suspended, Ordering::Relaxed) != suspended {
        if !suspended && ui.exit_on_restore.swap(false, Ordering::Relaxed) {
            // Finish the WM_SIZE / focus callback first. Changing placement from
            // inside it can re-enter Tao before the restored bounds are known.
            let window = w.clone();
            tauri::async_runtime::spawn(async move {
                let _ = change(&window, "exitFullscreen", false).await;
            });
        }
        send(app, "window-suspended", json!(suspended));
    }
}

fn change_on_ui(w: &WebviewWindow, op: &str, animate: bool) -> tauri::Result<Value> {
    match op {
        "close" => return w.close().map(|_| Value::Null),
        "tray" | "min" => {
            if op == "tray" {
                w.hide()?;
            } else {
                w.minimize()?;
            }
            sync_visibility(w);
            return Ok(Value::Null);
        }
        _ => {}
    }
    let app = w.app_handle();
    let ui = app.state::<Ui>();
    let full = w.is_fullscreen()?;
    if w.is_minimized()? || !w.is_visible()? {
        // A session change can request exitFullscreen while in the background.
        // Even removing the style can restore a minimized HWND and steal focus.
        if full && op == "exitFullscreen" {
            ui.exit_on_restore.store(true, Ordering::Relaxed);
            sync_visibility(w);
        }
        return Ok(json!({"changed":false}));
    }
    let native = animate && system_motion();
    match op {
        "max" if !full => {
            if w.is_maximized()? {
                w.unmaximize()?
            } else {
                w.maximize()?
            }
        }
        "max" | "toggleFullscreen" | "exitFullscreen" | "fullscreen" => {
            let enter = match op {
                "toggleFullscreen" => !full,
                "fullscreen" => true,
                _ => false,
            };
            if enter == full {
                return Ok(json!({"changed":false}));
            }
            let batch = Batch::start(w);
            // SW_MAXIMIZE / SW_RESTORE are animated by DWM. Tao's borderless
            // fullscreen alone only changes styles and calls SetWindowPos.
            if enter {
                let zoom = batch.is_some() && native && !w.is_maximized()?;
                if zoom {
                    w.maximize()?;
                }
                if let Err(e) = w.set_fullscreen(true) {
                    if zoom {
                        let _ = w.unmaximize();
                    }
                    return Err(e);
                }
                ui.return_to_normal.store(zoom, Ordering::Relaxed);
            } else {
                w.set_fullscreen(false)?;
                if ui.return_to_normal.swap(false, Ordering::Relaxed) {
                    w.unmaximize()?;
                }
            }
            drop(batch);
            send(app, "fullscreen", json!(enter));
        }
        _ => return Ok(Value::Null),
    }
    Ok(json!({"changed":true,"native":native}))
}

pub async fn change(w: &WebviewWindow, op: &str, animate: bool) -> Reply {
    let target = w.clone();
    let op = op.to_owned();
    let (tx, rx) = tokio::sync::oneshot::channel();
    w.run_on_main_thread(move || {
        let _ = tx.send(change_on_ui(&target, &op, animate));
    })
    .map_err(|_| FAILED)?;
    rx.await.map_err(|_| FAILED)?.map_err(|_| FAILED.into())
}
