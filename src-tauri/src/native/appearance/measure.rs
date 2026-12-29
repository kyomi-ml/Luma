//! Counters for Luma's process and the current application window only.
use serde_json::{Value, json};
use std::cell::RefCell;
use windows_sys::Win32::{
    System::{
        ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
        },
        SystemInformation::GetTickCount64,
        Threading::GetCurrentProcess,
    },
    UI::WindowsAndMessaging::{
        GetMessageTime, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEWHEEL,
        WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_XBUTTONDOWN,
    },
};

pub(super) fn memory() -> Value {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: the pseudo-handle is borrowed, not owned. The output structure
    // and cb refer to this stack frame, and the query is synchronous.
    if unsafe {
        K32GetProcessMemoryInfo(GetCurrentProcess(), std::ptr::from_mut(&mut m).cast(), m.cb)
    } != 0
    {
        return json!({"workingSetBytes":m.WorkingSetSize,"privateWorkingSetBytes":m.PrivateWorkingSetSize,
            "privateBytes":m.PrivateUsage,"peakWorkingSetBytes":m.PeakWorkingSetSize});
    }
    let mut old = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: same invariants, requesting the structure supported by older Windows.
    if unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut old).cast(),
            old.cb,
        )
    } != 0
    {
        return json!({"workingSetBytes":old.WorkingSetSize,"privateBytes":old.PrivateUsage,
            "peakWorkingSetBytes":old.PeakWorkingSetSize});
    }
    Value::Null
}

#[derive(Default)]
struct Delays {
    active: bool,
    values: Vec<u32>,
}
thread_local! {
    static DELAYS:RefCell<Delays>=const{RefCell::new(Delays{active:false,values:Vec::new()})};
}

fn latency(then: u32, now: u32) -> Option<u32> {
    let elapsed = now.wrapping_sub(then);
    (elapsed <= 60_000).then_some(elapsed)
}
/// Called from the existing window procedure. Neither wParam nor lParam
/// cross this boundary, so the recorder cannot recover keys or coordinates.
pub(in crate::native) fn input_message(message: u32) {
    if !matches!(
        message,
        WM_KEYDOWN
            | WM_SYSKEYDOWN
            | WM_LBUTTONDOWN
            | WM_MBUTTONDOWN
            | WM_RBUTTONDOWN
            | WM_XBUTTONDOWN
            | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL
    ) {
        return;
    }
    let _ = DELAYS.try_with(|cell| {
        let Ok(mut queue) = cell.try_borrow_mut() else {
            return;
        };
        if !queue.active || queue.values.len() >= 256 {
            return;
        }
        // SAFETY: both calls take no pointers and run on this window's UI
        // thread. They use the same boot-time millisecond clock (32-bit wrap).
        if let Some(ms) = unsafe { latency(GetMessageTime() as u32, GetTickCount64() as u32) } {
            queue.values.push(ms);
        }
    });
}
pub(in crate::native) fn input_delays(app: &mut luma_ui::Luma) {
    DELAYS.with(|cell| {
        let mut queue = cell.borrow_mut();
        queue.active = app.recording();
        if queue.active {
            for ms in queue.values.drain(..) {
                app.input_delay(ms as f64);
            }
        } else {
            queue.values.clear();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_clock_wrap_and_ignored_messages() {
        assert_eq!(latency(u32::MAX - 4, 10), Some(15));
        assert_eq!(latency(500, 400), None);
        assert_eq!(latency(1, 60002), None);
        input_message(WM_KEYDOWN);
        DELAYS.with(|c| assert!(c.borrow().values.is_empty()));
    }
    #[test]
    fn real_process_memory_is_positive_and_has_no_profile_metadata() {
        let m = memory();
        assert!(m["workingSetBytes"].as_u64().unwrap() > 0);
        assert!(
            m["peakWorkingSetBytes"].as_u64().unwrap() >= m["workingSetBytes"].as_u64().unwrap()
        );
        assert!(m.as_object().unwrap().values().all(Value::is_number));
    }
}
