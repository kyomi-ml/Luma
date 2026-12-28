//! Windows startup is a device preference, never imported from a playlist,
//! profile or backup. The renderer cannot supply a path or command line.
use crate::{Reply, updater};
use serde_json::{Value, json};
use std::io;
use std::sync::Mutex;
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const ENTRY: &str = "noctlume (MSI)";
const PREFERENCES: &str = r"Software\kyomi-ml\noctlume\Window";
const PREFERENCE: &str = "StartHidden";
const FAILED: &str = "Не удалось изменить параметры запуска";
static GATE: Mutex<()> = Mutex::new(());

#[derive(Debug, PartialEq, Eq)]
enum Change {
    None,
    Register,
    Remove,
    Tray(bool),
}

fn decide(
    key: &str,
    desired: bool,
    actual: Option<&str>,
    command: Option<&str>,
    tray: bool,
) -> Option<Change> {
    match key {
        "enabled" => {
            if actual.is_some() && actual != command {
                return None;
            }
            match (desired, actual.is_some(), command.is_some()) {
                (true, false, true) => Some(Change::Register),
                (false, true, true) => Some(Change::Remove),
                (true, _, false) => None,
                _ => Some(Change::None),
            }
        }
        "hidden" if !desired || tray => Some(Change::Tray(desired)),
        _ => None,
    }
}

fn current() -> io::Result<Option<String>> {
    let key = match RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN) {
        Ok(key) => key,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    match key.get_raw_value(ENTRY) {
        // A non-string or expandable entry is not ours, even if it happens
        // to resolve to the same executable.
        Ok(value) if value.vtype != REG_SZ => Ok(Some(String::new())),
        Ok(_) => key.get_value::<String, _>(ENTRY).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn hidden() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(PREFERENCES)
        .and_then(|k| k.get_value::<u32, _>(PREFERENCE))
        .is_ok_and(|v| v == 1)
}

fn quoted(path: &str) -> Option<String> {
    let value = format!("\"{path}\"");
    (!path.contains('"') && value.encode_utf16().count() <= 260).then_some(value)
}

fn change(data: Option<Value>, tray: bool) -> Reply {
    let _guard = GATE.lock().map_err(|_| FAILED)?;
    let executable = updater::launcher(env!("CARGO_PKG_VERSION")).ok();
    let command = executable
        .as_ref()
        .and_then(|p| p.to_str())
        .and_then(quoted);
    let account = RegKey::predef(HKEY_CURRENT_USER);
    if let Some(request) = data {
        let key = request["key"].as_str().ok_or(FAILED)?;
        let value = request["value"].as_bool().ok_or(FAILED)?;
        let actual = current().map_err(|_| FAILED)?;
        match decide(key, value, actual.as_deref(), command.as_deref(), tray).ok_or(FAILED)? {
            Change::Register => {
                let (run, _) = account
                    .create_subkey_with_flags(RUN, KEY_READ | KEY_SET_VALUE)
                    .map_err(|_| FAILED)?;
                if current().map_err(|_| FAILED)?.is_some() {
                    return Err(FAILED.into());
                }
                run.set_value(ENTRY, &command.as_deref().ok_or(FAILED)?)
                    .map_err(|_| FAILED)?;
            }
            Change::Remove => {
                let run = account
                    .open_subkey_with_flags(RUN, KEY_READ | KEY_SET_VALUE)
                    .map_err(|_| FAILED)?;
                if current().map_err(|_| FAILED)? != command {
                    return Err(FAILED.into());
                }
                run.delete_value(ENTRY).map_err(|_| FAILED)?;
            }
            Change::Tray(value) => {
                let (window, _) = account
                    .create_subkey_with_flags(PREFERENCES, KEY_SET_VALUE)
                    .map_err(|_| FAILED)?;
                window
                    .set_value(PREFERENCE, &u32::from(value))
                    .map_err(|_| FAILED)?;
            }
            Change::None => {}
        }
    }
    let actual = current().map_err(|_| FAILED)?;
    Ok(json!({
        "supported":command.is_some(),
        "enabled":actual.is_some() && actual==command,
        "conflict":actual.is_some() && actual!=command,
        "hidden":hidden(),"tray":tray,
    }))
}
pub async fn call(data: Option<Value>, tray: bool) -> Reply {
    tauri::async_runtime::spawn_blocking(move || change(data, tray))
        .await
        .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_shell_startup_changes_are_explicit_and_never_own_a_foreign_value() {
        let path = quoted(r"C:\User folder\Programs\noctlume MSI\noctlume.exe").unwrap();
        assert_eq!(
            path,
            r#""C:\User folder\Programs\noctlume MSI\noctlume.exe""#
        );
        let ours = Some(path.as_str());
        assert_eq!(
            decide("enabled", true, None, ours, true),
            Some(Change::Register)
        );
        assert_eq!(
            decide("enabled", true, ours, ours, true),
            Some(Change::None)
        );
        assert_eq!(
            decide("enabled", false, ours, ours, true),
            Some(Change::Remove)
        );
        assert_eq!(
            decide("enabled", false, None, ours, true),
            Some(Change::None)
        );
        assert_eq!(decide("enabled", true, None, None, true), None);
        for enabled in [true, false] {
            assert_eq!(decide("enabled", enabled, Some("other"), ours, true), None);
            assert_eq!(decide("path", enabled, None, ours, true), None);
            assert_eq!(
                decide("hidden", enabled, None, None, true),
                Some(Change::Tray(enabled))
            );
        }
        assert_eq!(decide("hidden", true, None, ours, false), None);
        assert_eq!(
            decide("hidden", false, None, ours, false),
            Some(Change::Tray(false))
        );
        assert!(quoted(&"x".repeat(259)).is_none());
        assert!(quoted("x\" extra").is_none());
    }
}
