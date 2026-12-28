//! Optional, read-only inspection from the failure dialog. Never scheduled in
//! the install/execute sequences. Only the two private MSI properties change.
use std::{
    env, fs,
    io::ErrorKind,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Component, PathBuf, Prefix},
};
const UPGRADE: &str = "{1104BF22-FD48-461F-9369-9BD1D4B2887C}";
const NO_MORE_ITEMS: u32 = 259;
const INSTALLED: i32 = 5;

#[link(name = "msi")]
unsafe extern "system" {
    fn MsiGetPropertyW(session: u32, key: *const u16, value: *mut u16, size: *mut u32) -> u32;
    fn MsiSetPropertyW(session: u32, key: *const u16, value: *const u16) -> u32;
    fn MsiEnumRelatedProductsW(
        upgrade: *const u16,
        reserved: u32,
        index: u32,
        product: *mut u16,
    ) -> u32;
    fn MsiQueryProductStateW(product: *const u16) -> i32;
    fn MsiGetProductInfoW(
        product: *const u16,
        key: *const u16,
        value: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn MsiGetFileVersionW(
        path: *const u16,
        version: *mut u16,
        size: *mut u32,
        language: *mut u16,
        lang_size: *mut u32,
    ) -> u32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn read_version(read: impl FnOnce(*mut u16, *mut u32) -> u32) -> Option<String> {
    let mut buffer = [0u16; 48];
    let mut len = buffer.len() as u32;
    if read(buffer.as_mut_ptr(), &mut len) != 0 {
        return None;
    }
    let text = String::from_utf16(buffer.get(..len as usize)?).ok()?;
    version(&text).map(str::to_owned)
}

fn version(text: &str) -> Option<&str> {
    let text = if text.matches('.').count() == 3 {
        text.strip_suffix(".0")?
    } else {
        text
    };
    (text.split('.').count() == 3
        && text.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_digit())
                && part.parse::<u16>().is_ok()
        }))
    .then_some(text)
}

// Only inspect this user's fixed launcher. Do not follow a junction, use a
// path supplied as an MSI property, or start a repair while another MSI runs.
fn launcher(root: PathBuf) -> Result<Option<PathBuf>, ()> {
    if !root.is_absolute()
        || !matches!(root.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
    {
        return Err(());
    }
    let mut path = root;
    for segment in ["", "Programs", "noctlume MSI", "noctlume.exe"] {
        if !segment.is_empty() {
            path.push(segment);
        }
        match fs::symlink_metadata(&path) {
            Ok(m)
                if m.file_attributes() & 0x400 == 0
                    && if segment == "noctlume.exe" {
                        m.is_file()
                    } else {
                        m.is_dir()
                    } => {}
            Err(e) if e.kind() == ErrorKind::NotFound && !segment.is_empty() => return Ok(None),
            _ => return Err(()),
        }
    }
    Ok(Some(path))
}

fn outcome(session: u32) -> Option<(&'static str, String)> {
    let file = launcher(env::var_os("LOCALAPPDATA")?.into()).ok()?;
    let mut code = [0u16; 39];
    let mut extra = [0u16; 39];
    let upgrade = wide(UPGRADE);
    // SAFETY: MSI receives NUL-terminated inputs, 39-unit product buffers,
    // a live UI session and output buffers using their actual UTF-16 lengths.
    unsafe {
        match MsiEnumRelatedProductsW(upgrade.as_ptr(), 0, 0, code.as_mut_ptr()) {
            NO_MORE_ITEMS if file.is_none() => return Some(("empty", String::new())),
            0 => {}
            _ => return None,
        }
        if MsiEnumRelatedProductsW(upgrade.as_ptr(), 0, 1, extra.as_mut_ptr()) != NO_MORE_ITEMS
            || MsiQueryProductStateW(code.as_ptr()) != INSTALLED
        {
            return None;
        }
        let installed = read_version(|buffer, size| {
            MsiGetProductInfoW(code.as_ptr(), wide("VersionString").as_ptr(), buffer, size)
        })?;
        let previous = read_version(|buffer, size| {
            MsiGetPropertyW(session, wide("SAVED_VERSION").as_ptr(), buffer, size)
        });
        let actual = file.and_then(|path| {
            let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            read_version(|buffer, size| {
                let mut language = [0u16; 128];
                let mut capacity = language.len() as u32;
                MsiGetFileVersionW(
                    path.as_ptr(),
                    buffer,
                    size,
                    language.as_mut_ptr(),
                    &mut capacity,
                )
            })
        });
        let status = if actual.as_ref() != Some(&installed) {
            "repair"
        } else if previous.as_ref() == Some(&installed) {
            "kept"
        } else {
            "present"
        };
        Some((status, installed))
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CheckInstalledState(session: u32) -> u32 {
    // The dialog starts at "unknown". A failure here must never supersede
    // the original installer result or claim that all changes were undone.
    let _ = std::panic::catch_unwind(|| {
        if let Some((status, found)) = outcome(session) {
            // SAFETY: called synchronously with a handle owned by Windows
            // Installer. Neither the handle nor the buffers leave this call.
            unsafe {
                if MsiSetPropertyW(
                    session,
                    wide("NoctlumeDetectedVersion").as_ptr(),
                    wide(&found).as_ptr(),
                ) == 0
                {
                    MsiSetPropertyW(
                        session,
                        wide("NoctlumeOutcome").as_ptr(),
                        wide(status).as_ptr(),
                    );
                }
            }
        }
    });
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_three_component_version_or_zero_revision_is_valid() {
        for s in ["3.2.1", "3.2.1.0"] {
            assert_eq!(version(s), Some("3.2.1"));
        }
        for s in [
            "",
            "3",
            "3.1.",
            "3.2.1.2",
            "[path]",
            "1.65536.0",
            "1.+2.3",
            "1.0.x",
        ] {
            assert_eq!(version(s), None);
        }
        assert!(launcher(PathBuf::from(r"\\unc\path")).is_err());
        assert!(launcher(PathBuf::from("relative")).is_err());
    }
}
