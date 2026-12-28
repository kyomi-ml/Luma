use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
};
use windows::core::w;

// HANDLE is thread-affine here. Revert on the registering thread, even on an
// early return from the WASAPI event loop. This does not change system policy.
pub(super) struct AudioTask(HANDLE, std::marker::PhantomData<*mut ()>);
impl AudioTask {
    pub(super) fn enter() -> Option<Self> {
        let mut index = 0;
        // SAFETY: static, NUL-terminated task name and a valid writable task index.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) }.ok()?;
        Some(Self(handle, std::marker::PhantomData))
    }
}
impl Drop for AudioTask {
    fn drop(&mut self) {
        // SAFETY: only created from a successful call on this thread. Non-Send
        // and non-Clone ensure that a single guard owns the registration.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}
