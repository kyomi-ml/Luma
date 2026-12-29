//! QA-only transport diagnostics. The process owning the tagged synthetic
//! profile keeps one writer. No titles, lines, identifiers or paths enter it.
use super::Snapshot;
use std::{
    fs::File,
    io::Write,
    path::Path,
    sync::{Mutex, OnceLock},
};

static TRACE: OnceLock<Mutex<File>> = OnceLock::new();

pub(crate) fn start(root: &Path) {
    if let Ok(file) = File::create(root.join("smtc-qa.txt")) {
        let _ = TRACE.set(Mutex::new(file));
    }
}

fn record(field: &'static str, number: u32) {
    if let Some(log) = TRACE.get()
        && let Ok(mut file) = log.lock()
    {
        let _ = writeln!(file, "{field}={number:08X}");
    }
}

pub(super) fn flag(field: &'static str, value: bool) {
    record(field, u32::from(value));
}

pub(super) fn result<T>(field: &'static str, value: &windows::core::Result<T>) {
    record(field, value.as_ref().err().map_or(0, |e| e.code().0 as u32));
}

pub(super) fn state(old: &Snapshot, view: &Snapshot) {
    if old.epoch != view.epoch || old.serial != view.serial {
        flag("recording", true);
    }
    flag("private", view.private);
    flag("title", !view.title.is_empty() && view.title != "Luma");
    flag("artist", !view.artist.is_empty());
    flag("album", !view.album.is_empty());
    flag("line", !view.line.is_empty());
    flag("next", view.can_next);
    flag("previous", view.can_previous);
    flag("seek", view.can_seek);
    flag("duration60", (view.duration - 60.).abs() <= 0.5);
}
