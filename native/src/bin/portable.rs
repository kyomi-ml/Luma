#![windows_subsystem = "windows"]
use sha2::{Digest, Sha256};
use std::{env, fs, io, path::Path, process::Command};
fn valid(dir: &Path, entries: &[(std::path::PathBuf, u64)]) -> bool {
    entries.iter().all(|(rel, size)| {
        dir.join(rel)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == *size)
    })
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("AppData")?)
        .join("nosociety-music")
        .join("runtime");
    fs::create_dir_all(&root)?;
    let mut zip = zip::ZipArchive::new(fs::File::open(env::current_exe()?)?)?;
    let mut id = Sha256::new();
    let mut entries = Vec::new();
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i)?;
        id.update(f.name_raw());
        id.update(f.crc32().to_le_bytes());
        entries.push((f.enclosed_name().ok_or("Invalid path")?, f.size()));
    }
    let digest = format!("{:x}", id.finalize());
    let dest = root.join(format!("{}-{}", env!("CARGO_PKG_VERSION"), &digest[..16]));
    if !valid(&dest, &entries) {
        let temp = root.join(format!(
            "tmp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis()
        ));
        fs::create_dir(&temp)?;
        for (i, (path, size)) in entries.iter().enumerate() {
            let target = temp.join(path);
            fs::create_dir_all(target.parent().ok_or("Parent")?)?;
            let mut file = fs::File::create_new(&target)?;
            if io::copy(&mut zip.by_index(i)?, &mut file)? != *size {
                return Err("Incomplete file".into());
            }
        }
        if dest.exists() && !valid(&dest, &entries) {
            fs::rename(&dest, temp.with_extension("old"))?;
        }
        if let Err(e) = fs::rename(&temp, &dest)
            && !valid(&dest, &entries)
        {
            return Err(e.into());
        }
    }
    Command::new(dest.join("noctlume.exe"))
        .env("NOSOCIETY_PORTABLE", env::current_exe()?)
        .current_dir(&dest)
        .spawn()?;
    Ok(())
}
fn main() {
    if run().is_err() {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(hwnd: usize, msg: *const u16, title: *const u16, flags: u32) -> i32;
        }
        let message: Vec<u16> = "Не удалось запустить noctlume. Проверьте свободное место на системном диске и повторите запуск. Если ошибка повторится, запустите MSI той же версии и выберите восстановление.\0"
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "noctlume\0".encode_utf16().collect();
        // Both UTF-16 buffers are NUL-terminated and remain alive for the synchronous dialog.
        unsafe {
            MessageBoxW(0, message.as_ptr(), title.as_ptr(), 16);
        }
    }
}
