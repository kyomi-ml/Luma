//! Host-independent adapters for user-mediated file selection, SQLite and
//! asynchronous services. No view is given an arbitrary path operation.
use super::{Reply, Service, database, native, send};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};
use serde_json::Value;
use std::num::NonZeroIsize;
use tauri::{Manager, WebviewWindow};

pub enum Desktop<'a> {
    Classic(&'a WebviewWindow),
    Native(&'a native::Core),
}

pub struct WindowId(pub NonZeroIsize);
impl HasWindowHandle for WindowId {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: The Windows host constructs this wrapper only for its
        // live HWND. File selection is parented to that same window.
        Ok(unsafe {
            WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(self.0)))
        })
    }
}
impl HasDisplayHandle for WindowId {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}
impl Desktop<'_> {
    pub fn dialog(&self) -> rfd::AsyncFileDialog {
        let d = rfd::AsyncFileDialog::new();
        match self {
            Self::Classic(window) => d.set_parent(*window),
            Self::Native(core) => d.set_parent(&core.window),
        }
    }
    pub async fn db(&self, op: &str, data: Value) -> Reply {
        match self {
            Self::Classic(window) => database(window.app_handle(), op, data).await,
            Self::Native(core) => core.db(op, data).await,
        }
    }
    pub async fn request(&self, op: &str, args: Value) -> Reply {
        match self {
            Self::Classic(window) => {
                window
                    .app_handle()
                    .state::<Service>()
                    .request(op, args)
                    .await
            }
            Self::Native(core) => core.service.request(op, args).await,
        }
    }
    pub fn notify(&self, event: &str, data: Value) {
        match self {
            Self::Classic(window) => send(window.app_handle(), event, data),
            Self::Native(core) => (core.notify)(event, data),
        }
    }
}
