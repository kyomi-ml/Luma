//! Paths may be absolute native selections or legacy relative database entries.
//! Check every component, including Windows junctions. Never canonicalize an
//! untrusted path by following a link to discover where it leads.
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{Error, ErrorKind, Result},
    path::{Component, Path},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn digest_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub fn path_key(name: &str) -> String {
    if cfg!(windows) {
        name.to_lowercase()
    } else {
        name.to_owned()
    }
}

pub fn link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

pub fn checked(path: &Path) -> Result<Metadata> {
    if path.as_os_str().is_empty() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut parts = path.components().peekable();
    let mut prefix = std::path::PathBuf::new();
    while let Some(part) = parts.next() {
        if part == Component::ParentDir {
            return Err(ErrorKind::PermissionDenied.into());
        }
        #[cfg(windows)]
        if let Component::Normal(name) = part
            && name.as_encoded_bytes().contains(&b':')
        {
            return Err(ErrorKind::PermissionDenied.into());
        }
        prefix.push(part.as_os_str());
        if matches!(part, Component::Prefix(_)) {
            continue;
        }
        let info = fs::symlink_metadata(&prefix)?;
        if link(&info) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        if parts.peek().is_none() {
            return Ok(info);
        }
        if !info.is_dir() {
            return Err(ErrorKind::NotADirectory.into());
        }
    }
    Err(ErrorKind::InvalidInput.into())
}

pub fn directory(path: &Path) -> Result<()> {
    if !checked(path)?.is_dir() {
        return Err(ErrorKind::NotADirectory.into());
    }
    Ok(())
}

pub fn regular(path: &Path) -> Result<Metadata> {
    let info = checked(path)?;
    if !info.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(info)
}

// On Windows a lookup of "<lowercase digest>.mp3" can open a different
// spelling that was excluded by savedCopies. Validate the actual entry name
// without listing the entire profile for each Range request.
#[cfg(windows)]
pub fn exact_name(path: &Path) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW, VOLUME_NAME_DOS,
    };
    let Ok(file) = open(path) else { return false };
    let mut buffer = vec![0_u16; 512];
    loop {
        // SAFETY: the live file handle and writable UTF-16 buffer are valid
        // for the synchronous call. The capacity argument counts code units.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
            )
        } as usize;
        if len == 0 || len > 32_768 {
            return false;
        }
        if len >= buffer.len() {
            buffer.resize(len + 1, 0);
            continue;
        }
        let actual = String::from_utf16_lossy(&buffer[..len]);
        return Path::new(&actual).file_name() == path.file_name();
    }
}

#[cfg(unix)]
pub fn exact_name(path: &Path) -> bool {
    regular(path).is_ok()
}

pub fn missing(path: &Path) -> bool {
    checked(path).is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
}

pub fn open(path: &Path) -> Result<File> {
    regular(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    require_regular(&file)?;
    Ok(file)
}

fn require_regular(file: &File) -> Result<Metadata> {
    let info = file.metadata()?;
    if !info.is_file() || link(&info) {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(info)
}

// 3.x stores a decimal bigint mtimeNs. Do not round it through f64 milliseconds.
pub fn modified(time: SystemTime) -> String {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos().to_string(),
        Err(e) => format!("-{}", e.duration().as_nanos()),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stamp {
    pub size: u64,
    pub modified: SystemTime,
    pub links: u64,
    volume: u64,
    index: u64,
    changed: i128,
}

impl Stamp {
    pub fn from(file: &File) -> Result<Self> {
        let info = require_regular(file)?;
        let (volume, index, links, changed) = identity(file, &info)?;
        Ok(Self {
            size: info.len(),
            modified: info.modified()?,
            links,
            volume,
            index,
            changed,
        })
    }

    pub fn matches(&self, path: &Path) -> bool {
        open(path)
            .and_then(|f| Self::from(&f))
            .is_ok_and(|stamp| stamp == *self)
    }
}

#[cfg(windows)]
fn identity(file: &File, _: &Metadata) -> Result<(u64, u64, u64, i128)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx,
    };

    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let mut basic = FILE_BASIC_INFO::default();
    // SAFETY: the File owns the live handle for both synchronous calls. Each
    // output points to initialized, writable storage of the requested type.
    let ok = unsafe {
        GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0
            && GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&raw mut basic).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            ) != 0
    };
    if !ok {
        return Err(Error::last_os_error());
    }
    Ok((
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        u64::from(info.nNumberOfLinks),
        i128::from(basic.ChangeTime),
    ))
}

#[cfg(unix)]
fn identity(_: &File, info: &Metadata) -> Result<(u64, u64, u64, i128)> {
    use std::os::unix::fs::MetadataExt;
    let changed = i128::from(info.ctime()) * 1_000_000_000 + i128::from(info.ctime_nsec());
    Ok((info.dev(), info.ino(), info.nlink(), changed))
}

#[cfg(windows)]
pub fn remove_if_same(path: &Path, expected: &Stamp) -> Result<()> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ, FileDispositionInfo, SetFileInformationByHandle,
    };
    regular(path)?;
    let file = OpenOptions::new()
        .access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if expected.links != 1 || Stamp::from(&file)? != *expected {
        return Err(ErrorKind::PermissionDenied.into());
    }
    // Delete by the verified handle. A rename or replacement cannot redirect
    // the operation to another file after the identity comparison.
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: file and disposition live until this synchronous call returns.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(unix)]
pub fn remove_if_same(path: &Path, expected: &Stamp) -> Result<()> {
    if expected.links != 1 || !expected.matches(path) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    fs::remove_file(path)
}
