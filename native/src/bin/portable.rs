#![windows_subsystem = "windows"]
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Seek},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    process::Command,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const REPARSE_POINT: u32 = 0x400;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

struct Entry {
    path: PathBuf,
    size: u64,
    crc: u32,
}

fn directory(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE_POINT == 0)
}

fn ensure_dir(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && directory(path) => Ok(()),
        Err(e) => Err(e),
    }
}

// CRC32 detects damaged cache files. It does not authenticate a downloaded launcher.
fn valid(dir: &Path, entries: &[Entry]) -> bool {
    if !directory(dir) {
        return false;
    }
    let mut buffer = vec![0; 256 * 1024];
    entries.iter().all(|entry| {
        let path = dir.join(&entry.path);
        let mut parent = dir.to_owned();
        for part in entry.path.parent().unwrap_or(Path::new("")).iter() {
            parent.push(part);
            if !directory(&parent) {
                return false;
            }
        }
        let Ok(mut file) = fs::File::options()
            .read(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(path)
        else {
            return false;
        };
        if !file.metadata().is_ok_and(|m| {
            m.is_file() && m.file_attributes() & REPARSE_POINT == 0 && m.len() == entry.size
        }) {
            return false;
        }
        let mut crc = crc32fast::Hasher::new();
        let mut left = entry.size;
        while left > 0 {
            let count = left.min(buffer.len() as u64) as usize;
            if file.read_exact(&mut buffer[..count]).is_err() {
                return false;
            }
            crc.update(&buffer[..count]);
            left -= count as u64;
        }
        crc.finalize() == entry.crc
    })
}

fn runtime<R: Read + Seek>(root: &Path, archive: R) -> Result<PathBuf> {
    ensure_dir(root)?;
    let mut zip = zip::ZipArchive::new(archive)?;
    let mut id = Sha256::new();
    let mut entries = Vec::new();
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i)?;
        let path = f.enclosed_name().ok_or("Invalid path")?;
        if !f.is_file()
            || path.as_os_str().is_empty()
            || !path.components().all(|c| matches!(c, Component::Normal(_)))
            || f.name().contains(':')
        {
            return Err("Invalid archive entry".into());
        }
        id.update(f.name_raw());
        id.update(f.crc32().to_le_bytes());
        entries.push(Entry {
            path,
            size: f.size(),
            crc: f.crc32(),
        });
    }
    if !entries.iter().any(|e| e.path == Path::new("noctlume.exe")) {
        return Err("Missing application".into());
    }
    let digest = format!("{:x}", id.finalize());
    let name = format!("{}-{}", env!("CARGO_PKG_VERSION"), &digest[..16]);
    // Never rename, replace or delete an existing cache, even when it is a
    // junction. Check the newest repair first to avoid rescanning bad copies.
    let prefix = format!("{name}-repair-");
    let mut generation = 0u64;
    for item in fs::read_dir(root)? {
        let name = item?.file_name();
        if let Some(n) = name
            .to_str()
            .and_then(|s| s.strip_prefix(&prefix))
            .and_then(|s| s.parse::<u64>().ok())
        {
            generation = generation.max(n);
        }
    }
    let mut dest = if generation == 0 {
        root.join(&name)
    } else {
        root.join(format!("{prefix}{generation}"))
    };
    match dest.symlink_metadata() {
        Ok(_) if valid(&dest, &entries) => return Ok(dest),
        Ok(_) => {
            dest = root.join(format!(
                "{prefix}{}",
                generation.checked_add(1).ok_or("Cache full")?
            ))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let temp = root.join(format!(
        "tmp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&temp)?;
    let result = (|| -> Result<()> {
        for (i, entry) in entries.iter().enumerate() {
            let target = temp.join(&entry.path);
            let mut parent = temp.clone();
            for part in entry.path.parent().ok_or("Parent")?.iter() {
                parent.push(part);
                ensure_dir(&parent)?;
            }
            let mut file = fs::File::create_new(&target)?;
            if io::copy(&mut zip.by_index(i)?, &mut file)? != entry.size {
                return Err("Incomplete file".into());
            }
        }
        if !valid(&temp, &entries) {
            return Err("Damaged extraction".into());
        }
        fs::rename(&temp, &dest)?;
        Ok(())
    })();
    if let Err(e) = result {
        // Only this process's newly-created staging directory is disposable.
        if directory(&temp) {
            let _ = fs::remove_dir_all(&temp);
        }
        // Another launcher can publish the same version while we unpack it.
        if !valid(&dest, &entries) {
            return Err(e);
        }
    }
    Ok(dest)
}

fn run() -> Result<()> {
    let base = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("AppData")?).join("nosociety-music");
    ensure_dir(&base)?;
    let dest = runtime(&base.join("runtime"), fs::File::open(env::current_exe()?)?)?;
    Command::new(dest.join("noctlume.exe"))
        .args(env::args_os().skip(1).filter(|v| v == "--classic"))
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
        let message: Vec<u16> = "Не удалось запустить Luma. Проверьте свободное место на системном диске и повторите запуск. Если ошибка повторится, запустите MSI той же версии и выберите восстановление.\0"
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "Luma\0".encode_utf16().collect();
        // Both UTF-16 buffers are NUL-terminated and remain alive for the synchronous dialog.
        unsafe {
            MessageBoxW(0, message.as_ptr(), title.as_ptr(), 16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Cursor, Write},
        process::Stdio,
        sync::atomic::{AtomicUsize, Ordering},
        time::{Instant, SystemTime, UNIX_EPOCH},
    };
    use zip::write::SimpleFileOptions;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            // Windows runners can start several tests in one clock tick.
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = env::temp_dir().join(format!(
                "noctlume-test-{}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            assert!(directory(&self.0));
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    fn archive(extra: &str) -> Cursor<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for path in ["noctlume.exe", extra] {
            zip.start_file(path, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"sample").unwrap();
        }
        zip.finish().unwrap()
    }
    #[test]
    fn same_length_damage_gets_a_new_reusable_copy() {
        let test = Scratch::new();
        let launch = || runtime(&test.0, archive("nested/app.dll")).unwrap();
        let first = launch();
        assert_eq!(launch(), first);
        fs::write(first.join("nested/app.dll"), b"samplE").unwrap();
        let fixed = launch();
        assert_ne!(fixed, first);
        assert_eq!(fs::read(first.join("nested/app.dll")).unwrap(), b"samplE");
        assert_eq!(fs::read(fixed.join("nested/app.dll")).unwrap(), b"sample");
        assert_eq!(launch(), fixed);
        fs::write(fixed.join("noctlume.exe"), b"").unwrap();
        let third = launch();
        assert_ne!(third, fixed);
        assert_eq!(launch(), third);
        assert_eq!(fs::read_dir(&test.0).unwrap().count(), 3);
    }
    #[test]
    fn refuses_directories_as_files_and_unexpected_archive_paths() {
        let test = Scratch::new();
        let first = runtime(&test.0, archive("app.dll")).unwrap();
        fs::rename(first.join("app.dll"), first.join("saved")).unwrap();
        fs::create_dir(first.join("app.dll")).unwrap();
        assert_ne!(runtime(&test.0, archive("app.dll")).unwrap(), first);
        assert!(first.join("app.dll").is_dir());
        assert!(runtime(&test.0, archive("app.dll:stream")).is_err());
        assert!(runtime(&test.0, archive("../outside")).is_err());
        assert!(runtime(&test.0, archive("noctlume.exe/child")).is_err());
        assert_eq!(fs::read_dir(&test.0).unwrap().count(), 2);
    }
    #[test]
    fn refuses_junction_even_with_matching_contents() {
        let test = Scratch::new();
        let launch = || runtime(&test.0, archive("nested/app.dll")).unwrap();
        let first = launch();
        let original = first.join("nested");
        let target = test.0.join("target");
        fs::rename(&original, &target).unwrap();
        let junction = "New-Item -ItemType Junction -Path $env:QA_LINK -Target $env:QA_TARGET -ErrorAction Stop | Out-Null";
        let status = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", junction])
            .env("QA_LINK", &original)
            .env("QA_TARGET", &target)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(!directory(&original));
        assert!(runtime(&original, archive("app.dll")).is_err());
        assert_ne!(launch(), first);
        assert_eq!(fs::read(target.join("app.dll")).unwrap(), b"sample");
        assert_eq!(fs::read_dir(target).unwrap().count(), 1);
    }
    #[test]
    fn concurrent_extractions_share_one_complete_cache() {
        // The shipping launcher extracts once per process. Use two real
        // processes so even simultaneous starts have independent staging paths.
        const CHILD: &str = "NOCTLUME_TEST_EXTRACTION_CHILD";
        if env::var_os(CHILD).is_some() {
            let root = env::current_dir().unwrap();
            assert!(
                root.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("noctlume-test-")
            );
            let zip = archive("nested/app.dll");
            io::stdin().read_exact(&mut [0]).unwrap();
            let path = runtime(&root, zip).unwrap();
            assert_eq!(fs::read(path.join("nested/app.dll")).unwrap(), b"sample");
            return;
        }
        let test = Scratch::new();
        let mut children = [0, 1].map(|_| {
            Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::concurrent_extractions_share_one_complete_cache",
                ])
                .env(CHILD, "1")
                .current_dir(&test.0)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap()
        });
        for child in &mut children {
            child.stdin.take().unwrap().write_all(&[1]).unwrap();
        }
        for mut child in children {
            assert!(child.wait().unwrap().success());
        }
        assert_eq!(fs::read_dir(&test.0).unwrap().count(), 1);
        let path = runtime(&test.0, archive("nested/app.dll")).unwrap();
        assert_eq!(fs::read(path.join("nested/app.dll")).unwrap(), b"sample");
        assert_eq!(fs::read_dir(&test.0).unwrap().count(), 1);
    }
    #[test]
    #[ignore = "Set NOCTLUME_TEST_ARCHIVE to a local bundled ZIP/EXE. Never runs it."]
    fn measure_packaged_cache() {
        let path = env::var_os("NOCTLUME_TEST_ARCHIVE").unwrap();
        let test = Scratch::new();
        let launch = || runtime(&test.0, fs::File::open(&path).unwrap()).unwrap();
        let start = Instant::now();
        let first = launch();
        println!("Extraction + verification: {:?}", start.elapsed());
        for _ in 0..5 {
            let start = Instant::now();
            assert_eq!(launch(), first);
            println!("Cache verification: {:?}", start.elapsed());
        }
    }
}
