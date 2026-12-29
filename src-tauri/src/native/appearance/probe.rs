//! Device-local graphics recovery. A controlled early close restores the
//! previous count. A process killed during startup leaves the count on disk.
use std::{
    fs,
    io::Read,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

#[derive(Default)]
pub(super) struct Probe {
    open: Option<(PathBuf, u8)>,
}
fn count(file: &Path) -> u8 {
    let mut byte = [0];
    if fs::File::open(file)
        .and_then(|mut f| f.read_exact(&mut byte))
        .is_ok()
    {
        byte[0].min(2)
    } else {
        0
    }
}
fn write(file: &Path, n: u8) {
    if n == 0 {
        let _ = fs::remove_file(file);
    } else {
        let _ = fs::write(file, [n]);
    }
}
impl Probe {
    pub fn run(&mut self, root: &Path, mode: &str) -> bool {
        if !fs::symlink_metadata(root)
            .is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
        {
            return false;
        }
        let file = root.join(".luma-native-fabric-start");
        if fs::symlink_metadata(&file)
            .is_ok_and(|m| !m.is_file() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
        {
            return false;
        }
        match mode {
            "begin" => {
                let before = count(&file);
                if self.open.is_some() {
                    return false;
                }
                if before >= 2 {
                    return true;
                }
                write(&file, before + 1);
                self.open = Some((file, before));
                false
            }
            "clear" => {
                self.open = None;
                write(&file, 0);
                false
            }
            "failed" => {
                self.open = None;
                count(&file) >= 2
            }
            _ => false,
        }
    }
}
impl Drop for Probe {
    fn drop(&mut self) {
        if let Some((file, before)) = self.open.take() {
            write(&file, before);
        }
    }
}
