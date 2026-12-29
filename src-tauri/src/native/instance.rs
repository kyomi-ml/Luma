//! One session per profile directory. Both renderers honour this gate.
use sha2::{Digest, Sha256};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
};

pub struct Instance {
    event: Arc<OwnedHandle>,
    done: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Instance {
    pub fn first(profile: &Path) -> std::io::Result<Option<Self>> {
        let hash = Sha256::digest(
            profile
                .as_os_str()
                .to_string_lossy()
                .to_lowercase()
                .as_bytes(),
        );
        let name = format!("Local\\Luma-{}", crate::hex(&hash))
            .encode_utf16()
            .chain([0])
            .collect::<Vec<_>>();
        // SAFETY: NUL-terminated name and default non-inheritable security.
        // On success the reference is owned by this process, including when
        // the named event was initially created by an earlier process.
        unsafe {
            let handle = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
            if handle.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let existing = GetLastError() == ERROR_ALREADY_EXISTS;
            let event = OwnedHandle::from_raw_handle(handle);
            if existing {
                SetEvent(event.as_raw_handle());
                return Ok(None);
            }
            Ok(Some(Self {
                event: Arc::new(event),
                done: Arc::default(),
                worker: None,
            }))
        }
    }
    pub fn listen(&mut self, open: impl Fn() + Send + 'static) {
        let event = self.event.clone();
        let done = self.done.clone();
        self.worker = std::thread::Builder::new()
            .name("luma-activate".into())
            .spawn(move || {
                // SAFETY: the event stays open until this thread releases its Arc.
                while unsafe { WaitForSingleObject(event.as_raw_handle(), INFINITE) }
                    == WAIT_OBJECT_0
                {
                    if done.load(Ordering::Acquire) {
                        break;
                    }
                    open()
                }
            })
            .ok();
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.done.store(true, Ordering::Release);
            // SAFETY: wake the listener once before dropping the shared handle.
            unsafe {
                SetEvent(self.event.as_raw_handle());
            }
            let _ = worker.join();
        }
    }
}
