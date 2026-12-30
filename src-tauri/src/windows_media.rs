//! Windows projects one transport state onto SMTC and the taskbar. All UI
//! objects and shell handles remain on the owning HWND's thread.
#[cfg(feature = "qa")]
pub(crate) mod probe;
mod smtc;
#[cfg(test)]
mod tests;
mod thumbbar;

pub(crate) use smtc::USE_NATIVE_TRANSPORT;

use crate::{Reply, send};
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, WebviewWindow};
use windows::Win32::Foundation::HWND;
use windows_sys::Win32::{
    Foundation::{HWND as RawWindow, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{WM_COMMAND, WM_NCDESTROY},
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    #[default]
    Stopped,
    Loading,
    Playing,
    Paused,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Snapshot {
    epoch: u64,
    serial: u64,
    revision: u64,
    en: bool,
    private: bool,
    status: Status,
    title: String,
    artist: String,
    line: String,
    album: String,
    duration: f64,
    position: f64,
    #[serde(default = "normal_rate")]
    rate: f64,
    can_play: bool,
    can_pause: bool,
    can_previous: bool,
    can_next: bool,
    can_seek: bool,
}
fn normal_rate() -> f64 {
    1.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Command {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek(f64),
}

fn label(raw: &str) -> String {
    let value = raw.trim();
    if value.len() > 720
        || value.contains(['\\', '?', '#', '@', '='])
        || value
            .to_ascii_lowercase()
            .replace("ac/dc", "")
            .contains('/')
        || value.chars().any(|c| c.is_control())
    {
        return String::new();
    }
    value.chars().take(180).collect()
}

impl Snapshot {
    fn parse(value: Value) -> Option<Self> {
        let mut state: Self = serde_json::from_value(value).ok()?;
        if state.epoch == 0
            || state.revision == 0
            || state.serial == 0
            || !(0.05..=8.0).contains(&state.rate)
            || !(0.0..=604800.0).contains(&state.duration)
            || !state.position.is_finite()
        {
            return None;
        }
        state.position = state.position.clamp(0.0, state.duration);
        state.can_seek &=
            state.duration > 0.0 && !matches!(state.status, Status::Stopped | Status::Loading);
        state.title = label(&state.title);
        if state.private
            || state.title.is_empty()
            || state.status != Status::Playing
            || state.line.len() > 960
            || state.line.contains(['\\', '/', '@', '='])
            || state.line.chars().any(|c| c.is_control())
        {
            state.line.clear();
        } else {
            state.line = state.line.trim().chars().take(240).collect();
        }
        if state.private || state.title.is_empty() || state.status == Status::Stopped {
            state.title = "Luma".into();
            state.artist.clear();
            state.album.clear();
        } else {
            state.artist = label(&state.artist);
            state.album = label(&state.album);
        }
        Some(state)
    }
    fn display_artist(&self) -> &str {
        if self.line.is_empty() {
            &self.artist
        } else {
            &self.line
        }
    }
    fn accepts(&self, next: &Self) -> bool {
        self.epoch == next.epoch && self.revision < next.revision && self.serial <= next.serial
    }
    fn accepts_art(&self, epoch: u64, serial: u64) -> bool {
        self.epoch == epoch
            && self.serial == serial
            && !self.private
            && self.status != Status::Stopped
    }
    fn action(&self, command: Command) -> Option<(&'static str, Option<f64>)> {
        match command {
            Command::Play if self.can_play => Some(("play", None)),
            Command::Pause if self.can_pause => Some(("pause", None)),
            Command::Toggle if self.can_play || self.can_pause => Some(("toggle", None)),
            Command::Previous if self.can_previous => Some(("previous", None)),
            Command::Next if self.can_next => Some(("next", None)),
            Command::Seek(n) if self.can_seek && n.is_finite() => {
                Some(("seek", Some(n.clamp(0.0, self.duration))))
            }
            _ => None,
        }
    }
}

// SMTC can call from any apartment. Copy only the command and its numeric
// occurrence identifiers across the WebView boundary. Never hold a lock while emitting.
struct Events {
    notify: luma_runtime::Notify,
    target: Mutex<(Snapshot, u64)>,
}
impl Events {
    fn update(&self, view: &Snapshot) {
        if let Ok(mut target) = self.target.lock() {
            target.0 = view.clone();
        }
    }
    fn request(&self, command: Command) {
        let message = {
            let Ok(mut target) = self.target.lock() else {
                return;
            };
            let Some((action, position)) = target.0.action(command) else {
                return;
            };
            target.1 += 1;
            json!({"epoch":target.0.epoch,"serial":target.0.serial,"sequence":target.1,
                "action":action,"position":position})
        };
        (self.notify)("media-control", message);
    }
}

struct Session {
    hwnd: HWND,
    events: Arc<Events>,
    taskbar: Option<thumbbar::Toolbar>,
    controls: Option<smtc::Controls>,
    last: Snapshot,
}
impl Session {
    fn replace(&mut self, view: Snapshot) -> Value {
        #[cfg(feature = "qa")]
        probe::state(&self.last, &view);
        self.events.update(&view);
        if let Some(toolbar) = self.taskbar.as_mut() {
            toolbar.update(&view);
        }
        // The shell or WinRT activation factory may still be starting when
        // the hidden HWND is first created. Retry once per new playback.
        if self.controls.is_none()
            && view.status == Status::Playing
            && self.last.status != Status::Playing
        {
            self.controls = smtc::Controls::open(self.hwnd, &self.events);
        }
        let smtc = self.controls.as_mut().is_some_and(|controls| {
            let update = controls.update(&self.last, &view);
            #[cfg(feature = "qa")]
            probe::result("transportHr", &update);
            if update.is_ok() {
                true
            } else {
                // In particular, do not leave the old cover displayed if a
                // privacy transition fails partway through an update.
                controls.clear();
                false
            }
        });
        if !smtc {
            self.controls = None;
        }
        self.last = view;
        json!({"smtc":smtc, "active": self.controls.as_ref().is_some_and(|s|s.active),
            "thumbbar": self.taskbar.as_ref().is_some_and(|bar|bar.added())})
    }
}
thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

const SUBCLASS: usize = 0x5d1;
unsafe extern "system" fn taskbar_proc(
    hwnd: RawWindow,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // Do not retain a borrowed pointer through a nested Explorer/COM callback.
    let handled = SESSION
        .try_with(|slot| {
            let Ok(mut guard) = slot.try_borrow_mut() else {
                return false;
            };
            let Some(session) = guard.as_mut().filter(|s| s.hwnd.0 == hwnd) else {
                return false;
            };
            if message == WM_NCDESTROY {
                // SAFETY: this is our own subclass, removed on its window thread.
                unsafe {
                    RemoveWindowSubclass(hwnd, Some(taskbar_proc), SUBCLASS);
                }
                *guard = None;
            } else if let Some(bar) = session.taskbar.as_mut() {
                if message == bar.created {
                    bar.created(&session.last);
                } else if message == WM_COMMAND
                    && let Some(command) = thumbbar::command(wparam)
                {
                    session.events.request(command);
                    return true;
                }
            }
            false
        })
        .unwrap_or(false);
    if handled {
        return 0;
    }
    // SAFETY: synchronous forwarding with the exact message and parameters.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

// Called from setup after building the hidden main window, before the first
// taskbar button can be created. Neither feature is required to start audio.
pub fn install(window: &WebviewWindow) {
    let Ok(hwnd) = window.hwnd() else { return };
    let app = window.app_handle().clone();
    install_native(hwnd, Arc::new(move |event, data| send(&app, event, data)));
}
pub fn install_native(hwnd: HWND, notify: luma_runtime::Notify) {
    // SAFETY: Both initializers run on the HWND owner thread. The subclass
    // stores no pointers into Rust data and removes itself on WM_NCDESTROY.
    if unsafe { SetWindowSubclass(hwnd.0, Some(taskbar_proc), SUBCLASS, 0) } == 0 {
        return;
    }
    let events = Arc::new(Events {
        notify,
        target: Mutex::new((Snapshot::default(), 0)),
    });
    let controls = smtc::Controls::open(hwnd, &events);
    let taskbar = thumbbar::Toolbar::new(hwnd).ok();
    SESSION.with(|slot| {
        *slot.borrow_mut() = Some(Session {
            hwnd,
            events,
            taskbar,
            controls,
            last: Snapshot::default(),
        });
    });
}

pub fn reset(app: &AppHandle, epoch: u64) {
    let _ = app.run_on_main_thread(move || {
        SESSION.with(|slot| {
            if let Ok(mut state) = slot.try_borrow_mut()
                && let Some(session) = state.as_mut()
                && epoch > session.last.epoch
            {
                session.replace(Snapshot {
                    epoch,
                    private: true,
                    rate: 1.0,
                    ..Default::default()
                });
            }
        })
    });
}

async fn on_ui(
    window: &WebviewWindow,
    apply: impl FnOnce(&mut Session) -> Value + Send + 'static,
) -> Reply {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if window
        .run_on_main_thread(move || {
            let value = SESSION.with(|slot| {
                let Ok(mut state) = slot.try_borrow_mut() else {
                    return Value::Null;
                };
                state.as_mut().map(apply).unwrap_or_default()
            });
            let _ = tx.send(value);
        })
        .is_err()
    {
        return Ok(Value::Null);
    }
    Ok(rx.await.unwrap_or_default())
}

pub async fn sync(window: &WebviewWindow, value: Value) -> Reply {
    let Some(next) = Snapshot::parse(value) else {
        return Ok(Value::Null);
    };
    on_ui(window, move |session| {
        if !session.last.accepts(&next) {
            return Value::Null;
        }
        session.replace(next)
    })
    .await
}

pub async fn art(window: &WebviewWindow, value: Value) -> Reply {
    let (Some(epoch), Some(serial), Some(png)) = (
        value["epoch"].as_u64(),
        value["serial"].as_u64(),
        value["png"].as_str(),
    ) else {
        return Ok(Value::Bool(false));
    };
    let Some(image) = smtc::image(png).await else {
        return Ok(Value::Bool(false));
    };
    on_ui(window, move |session| {
        let valid = session.last.accepts_art(epoch, serial)
            && session.controls.as_ref().is_some_and(|s| s.active);
        Value::Bool(
            valid
                && session
                    .controls
                    .as_ref()
                    .is_some_and(|s| s.art(&image).is_ok()),
        )
    })
    .await
}

/// Called on the native window thread. A profile change invalidates every
/// outstanding artwork request and all controls from the previous profile.
pub fn sync_native(data: Value) -> Value {
    let Some(next) = Snapshot::parse(data) else {
        return Value::Null;
    };
    SESSION.with(|slot| {
        let Ok(mut state) = slot.try_borrow_mut() else {
            return Value::Null;
        };
        let Some(session) = state.as_mut() else {
            return Value::Null;
        };
        if next.epoch > session.last.epoch {
            session.replace(Snapshot {
                epoch: next.epoch,
                private: true,
                rate: 1.0,
                ..Default::default()
            });
        }
        if session.last.accepts(&next) {
            session.replace(next)
        } else {
            Value::Null
        }
    })
}
pub type Thumbnail = windows::Storage::Streams::RandomAccessStreamReference;
pub async fn thumbnail(data: &[u8]) -> Option<Thumbnail> {
    #[cfg(feature = "qa")]
    {
        probe::flag("coverPng", !data.is_empty());
        let thumb = smtc::from_png(data).await;
        probe::flag("coverStream", thumb.is_some());
        thumb
    }
    #[cfg(not(feature = "qa"))]
    {
        smtc::from_png(data).await
    }
}
pub fn native_art(epoch: u64, serial: u64, thumb: &Thumbnail) -> bool {
    SESSION.with(|slot| {
        if let Ok(state) = slot.try_borrow()
            && let Some(s) = state.as_ref()
            && s.last.accepts_art(epoch, serial)
            && let Some(c) = s.controls.as_ref().filter(|s| s.active)
        {
            let result = c.art(thumb);
            #[cfg(feature = "qa")]
            probe::result("coverHr", &result);
            return result.is_ok();
        }
        false
    })
}
