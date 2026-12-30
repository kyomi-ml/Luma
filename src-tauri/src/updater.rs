//! Windows per-user MSI updater. The webview can name a version, never a URL,
//! hash, installer path or command. Network and disk operations run off the UI.
use crate::{Reply, distribution};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::{OsString, c_void},
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    ptr::{null, null_mut},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_INSTALL_USEREXIT, ERROR_SUCCESS_REBOOT_INITIATED, ERROR_SUCCESS_REBOOT_REQUIRED,
        },
        Networking::WinHttp::*,
        System::{
            ApplicationInstallationAndServicing::*, Pipes::GetNamedPipeServerProcessId,
            SystemInformation::GetSystemDirectoryW, Threading::*,
        },
    },
    core::w,
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

#[cfg(not(test))]
const VERSION: &str = env!("CARGO_PKG_VERSION");
// The disposable migration test exercises this updater against the registered
// previous version. Unit tests use a fixed older baseline for receipt fixtures.
#[cfg(test)]
const VERSION: &str = match option_env!("NOCTLUME_TEST_BASELINE") {
    Some(value) => value,
    None => "3.0.2",
};
const LATEST: &str = "https://api.github.com/repos/kyomi-ml/Luma/releases/latest";
const MAX: u64 = 512 * 1024 * 1024;
const HELPER: &str = "--noctlume-apply-update";
const KEY: &str = r"Software\kyomi-ml\noctlume\MSI";
const REPARSE: u32 = 0x400;
type Result<T> = std::result::Result<T, &'static str>;

fn valid_version(v: &str) -> Option<[u32; 3]> {
    distribution::url("msi", Some(v))?;
    v.split('.')
        .map(str::parse)
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?
        .try_into()
        .ok()
}
fn newer(v: &str, current: &str) -> bool {
    matches!((valid_version(v),valid_version(current)), (Some(a),Some(b)) if a>b)
}
fn filename(version: &str) -> String {
    format!("Luma-{version}-x64.msi")
}
fn ordinary(path: &Path, dir: bool) -> bool {
    path.symlink_metadata().is_ok_and(|m| {
        m.file_attributes() & REPARSE == 0 && if dir { m.is_dir() } else { m.is_file() }
    })
}
fn local() -> Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && ordinary(p, true))
        .ok_or("unsupported")
}
fn installed_path() -> Result<PathBuf> {
    let programs = local()?.join("Programs");
    let folder = programs.join("noctlume MSI");
    let file = folder.join("noctlume.exe");
    if env::var_os("NOSOCIETY_PORTABLE").as_deref() != Some(file.as_os_str())
        || !ordinary(&programs, true)
        || !ordinary(&folder, true)
        || !ordinary(&file, false)
    {
        return Err("unsupported");
    }
    Ok(file)
}
pub(super) fn launcher(version: &str) -> Result<PathBuf> {
    let file = installed_path()?;
    let value: String = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(KEY)
        .and_then(|k| k.get_value("Version"))
        .map_err(|_| "unsupported")?;
    if value != version {
        return Err("unsupported");
    }
    let mut product = [0u16; 39];
    let mut installed = [0u16; 48];
    let mut count = installed.len() as u32;
    // SAFETY: the MSI APIs receive NUL-terminated constants and sized UTF-16 buffers.
    let ok = unsafe {
        MsiEnumRelatedProductsW(
            w!("{1104BF22-FD48-461F-9369-9BD1D4B2887C}"),
            0,
            0,
            product.as_mut_ptr(),
        ) == 0
            && MsiGetProductInfoW(
                product.as_ptr(),
                w!("VersionString"),
                installed.as_mut_ptr(),
                &mut count,
            ) == 0
    };
    if !ok
        || !installed[..count as usize]
            .iter()
            .copied()
            .eq(version.encode_utf16())
    {
        return Err("unsupported");
    }
    Ok(file)
}

fn folder() -> Result<PathBuf> {
    update_folder(true)
}
fn update_folder(create: bool) -> Result<PathBuf> {
    let base = local()?.join("nosociety-music");
    let dir = base.join("updates");
    if !ordinary(&base, true) {
        return Err("storage");
    }
    if create
        && let Err(e) = fs::create_dir(&dir)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err("storage");
    }
    ordinary(&dir, true).then_some(dir).ok_or("storage")
}
fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn allowed(url: &url::Url, redirect: bool) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && if redirect {
            matches!(
                url.host_str(),
                Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
            )
        } else {
            matches!(url.host_str(), Some("api.github.com" | "github.com"))
        }
}
struct Internet(*mut c_void);
impl Internet {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            Err("network")
        } else {
            Ok(Self(raw))
        }
    }
    fn header(&self, which: u32) -> Result<String> {
        let mut buf = [0u16; 8192];
        let mut bytes = size_of_val(&buf) as u32;
        // SAFETY: fixed response buffer, synchronous request, byte length supplied to WinHTTP.
        if unsafe {
            WinHttpQueryHeaders(
                self.0,
                which,
                null(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
                null_mut(),
            )
        } == 0
        {
            return Err("network");
        }
        String::from_utf16(&buf[..bytes as usize / 2]).map_err(|_| "network")
    }
}
impl Drop for Internet {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns one non-null WinHTTP handle and closes it once.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
// A GitHub API quota response is not a transient network failure. In
// particular, do not immediately retry it or relax the MSI verification.
fn follow_redirect(address: &str, status: &str) -> Result<bool> {
    match status {
        "200" => Ok(false),
        "403" | "429" if address == LATEST => Err("rateLimited"),
        "301" | "302" | "303" | "307" | "308" if address != LATEST => Ok(true),
        _ => Err("network"),
    }
}
// Retry a transient handshake or redirect failure once, before the first byte
// reaches the sink. Never replay a partial MSI into the same file.
fn get(
    address: &str,
    limit: u64,
    job: u64,
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<u64> {
    let mut started = false;
    let first = get_once(address, limit, job, |chunk| {
        started = true;
        write(chunk)
    });
    if first != Err("network") || started {
        return first;
    }
    active(job)?;
    std::thread::sleep(Duration::from_millis(750));
    get_once(address, limit, job, write)
}
// No automatic redirects, login credentials, cookies, custom certificates or TLS overrides.
fn get_once(
    address: &str,
    limit: u64,
    job: u64,
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<u64> {
    let mut url = url::Url::parse(address).map_err(|_| "metadata")?;
    let start = Instant::now();
    for hops in 0..=3 {
        active(job)?;
        if !allowed(&url, hops > 0) {
            return Err("metadata");
        }
        let host = utf16(url.host_str().ok_or("metadata")?);
        let path = utf16(&url[url::Position::BeforePath..]);
        let flags =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        // SAFETY: synchronous handles stay alive in reverse order of acquisition. Names are
        // NUL-terminated, optional request buffers are null with zero byte counts.
        let (_session, _conn, req) = unsafe {
            let session = Internet::new(WinHttpOpen(
                w!("noctlume-windows"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            ))?;
            if WinHttpSetTimeouts(session.0, 10000, 10000, 15000, 15000) == 0 {
                return Err("network");
            }
            let conn = Internet::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
            let req = Internet::new(WinHttpOpenRequest(
                conn.0,
                w!("GET"),
                path.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
            ))?;
            if WinHttpSetOption(
                req.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&flags as *const u32).cast(),
                4,
            ) == 0
                || WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) == 0
                || WinHttpReceiveResponse(req.0, null_mut()) == 0
            {
                return Err("network");
            }
            (session, conn, req)
        };
        if follow_redirect(address, &req.header(WINHTTP_QUERY_STATUS_CODE)?)? {
            url = url::Url::parse(&req.header(WINHTTP_QUERY_LOCATION)?).map_err(|_| "metadata")?;
            continue;
        }
        let mut buf = vec![0u8; 64 * 1024];
        let mut total = 0;
        loop {
            active(job)?;
            if start.elapsed() > Duration::from_secs(900) {
                return Err("network");
            }
            let mut n = 0;
            // SAFETY: read never exceeds the writable buffer, n is set on synchronous return.
            if unsafe { WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) }
                == 0
            {
                return Err("network");
            }
            if n == 0 {
                return Ok(total);
            }
            total += n as u64;
            if total > limit {
                return Err("integrity");
            }
            write(&buf[..n as usize])?;
        }
    }
    Err("network")
}
fn small(url: &str, limit: u64, job: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    get(url, limit, job, |chunk| {
        bytes.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(bytes)
}
use crate::hex;
fn digest(asset: &Value) -> Result<String> {
    asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .ok_or("metadata")
}
fn release<'a>(data: &'a Value, v: &str) -> Result<(&'a Value, Option<&'a Value>)> {
    if !newer(v, VERSION) {
        return Err("version");
    }
    assets(data, v)
}
fn assets<'a>(data: &'a Value, v: &str) -> Result<(&'a Value, Option<&'a Value>)> {
    if data["tag_name"] != format!("v{v}") || data["draft"] != false || data["prerelease"] != false
    {
        return Err("version");
    }
    let mut msi = None;
    let mut sums = None;
    for a in data["assets"].as_array().ok_or("metadata")? {
        let name = a["name"].as_str().ok_or("metadata")?;
        let (field, max) = if name == filename(v) {
            (&mut msi, MAX)
        } else if name == "SHA256SUMS.txt" {
            (&mut sums, 65536)
        } else {
            continue;
        };
        if field.replace(a).is_some()
            || a["state"] != "uploaded"
            || !a["size"].as_u64().is_some_and(|s| s > 0 && s <= max)
            || a["browser_download_url"]
                != format!("https://github.com/kyomi-ml/Luma/releases/download/v{v}/{name}")
        {
            return Err("metadata");
        }
    }
    Ok((msi.ok_or("metadata")?, sums))
}
fn inspect_latest(data: &Value) -> Result<Value> {
    let tag = data["tag_name"]
        .as_str()
        .and_then(|s| s.strip_prefix('v'))
        .ok_or("metadata")?;
    if valid_version(tag).is_none() || data["draft"] != false || data["prerelease"] != false {
        return Err("metadata");
    }
    if newer(VERSION, tag) {
        return Ok(json!({"latest":VERSION, "update":false}));
    }
    let (msi, _) = assets(data, tag).map_err(|_| "incomplete")?;
    let hash = digest(msi).map_err(|_| "incomplete")?;
    Ok(json!({"latest":tag, "update":tag != VERSION, "size":msi["size"], "sha256":hash}))
}
pub async fn latest() -> Reply {
    use std::time::Instant;
    type Recent = tokio::sync::Mutex<Option<(Instant, Reply)>>;
    static RECENT: OnceLock<Recent> = OnceLock::new();
    const FAILED: &str =
        "Не удалось проверить обновления. Проверьте подключение к GitHub и повторите попытку.";
    let mut slot = RECENT.get_or_init(Recent::default).lock().await;
    if let Some((at, result)) = &*slot
        && at.elapsed().as_secs() < 3
    {
        return result.clone();
    }
    let result = tokio::task::spawn_blocking(|| {
        small(LATEST, 2 * 1024 * 1024, JOB.load(Ordering::Acquire))
            .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|_| "metadata"))
            .and_then(|data| inspect_latest(&data))
            .map_err(|e| match e {
                "rateLimited" => {
                    "Сервис GitHub временно ограничил запросы. Проверьте обновления позже."
                        .to_string()
                }
                "incomplete" => {
                    "Установщик MSI ещё недоступен. Повторите проверку позже.".to_string()
                }
                _ => FAILED.to_string(),
            })
    })
    .await
    .map_err(|_| FAILED.to_string())?;
    *slot = Some((Instant::now(), result.clone()));
    result
}
fn check_sums(bytes: &[u8], name: &str, hash: &str) -> Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| "integrity")?;
    let mut rows = text.lines().filter_map(|line| {
        let mut cols = line.split_ascii_whitespace();
        let sha = cols.next()?;
        (cols.next()?.trim_start_matches('*') == name && cols.next().is_none()).then_some(sha)
    });
    if !rows.next().is_some_and(|s| s.eq_ignore_ascii_case(hash)) || rows.next().is_some() {
        return Err("integrity");
    }
    Ok(())
}

static JOB: AtomicU64 = AtomicU64::new(0);
fn active(id: u64) -> Result<()> {
    if JOB.load(Ordering::Acquire) == id {
        Ok(())
    } else {
        Err("cancelled")
    }
}
struct State {
    status: Value,
    armed: Option<ChildStdin>,
}
fn status(supported: bool, phase: &str, v: &str, error: &str) -> Value {
    json!({"supported":supported,"phase":phase,"version":v,"received":0,"total":0,"sha256":"","error":error})
}
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
fn save_result(dir: &Path, v: &str, code: &str) -> Result<()> {
    let dest = dir.join("result");
    let tmp = dir.join(format!("result.{}.part", std::process::id()));
    let mut file = File::create_new(&tmp).map_err(|_| "storage")?;
    let result = write!(file, "{v} {code}").and_then(|_| file.sync_all());
    drop(file);
    if result.is_err()
        || (dest.symlink_metadata().is_ok() && !ordinary(&dest, false))
        || fs::rename(&tmp, &dest).is_err()
    {
        let _ = fs::remove_file(tmp);
        return Err("storage");
    }
    Ok(())
}
fn clear_result() {
    if let Ok(dir) = folder() {
        let path = dir.join("result");
        if ordinary(&path, false) {
            let _ = fs::remove_file(path);
        }
    }
}
fn previous_result(v: &str, result: &str) -> Value {
    // The target stays first for compatibility with the original "version ok"
    // receipt. Never attach a previous-version claim to a later installation.
    if let Some((code @ ("previous" | "cancelledPrevious"), previous)) = result.split_once(' ') {
        let error = if previous == VERSION && newer(v, VERSION) {
            code
        } else if code == "cancelledPrevious" {
            "installCancelled"
        } else {
            "installer"
        };
        return status(true, "error", v, error);
    }
    match result {
        "ok" if v == VERSION => status(true, "updated", v, ""),
        "relaunch" if v == VERSION => {
            let mut updated = status(true, "updated", v, "");
            updated["restartFailed"] = json!(true);
            updated
        }
        "network" | "rateLimited" | "metadata" | "integrity" | "storage" | "version"
        | "restart" | "unsupported" | "busy" | "handoff" | "installCancelled" | "reboot" => {
            status(true, "error", v, result)
        }
        _ => status(true, "error", v, "installer"),
    }
}
fn pending_result(supported: bool, v: &str, result: &str) -> Value {
    let mut pending = previous_result(v, result);
    if !supported {
        // A missing product registration can still leave the installed launcher
        // usable. Surface repair instructions without enabling MSI operations.
        let error = match pending["error"].as_str() {
            Some("cancelledPrevious") => "installCancelled",
            Some("" | "previous") | None => "installer",
            Some(error) => error,
        };
        return status(false, "error", v, error);
    }
    if pending["phase"] == "updated" {
        pending["phase"] = json!("confirming");
    }
    pending
}

fn confirm_profile(value: &mut Value) -> bool {
    if value["phase"] == "confirming" && value["version"] == VERSION {
        value["phase"] = json!("updated");
        value["profileVerified"] = json!(true);
        return true;
    }
    false
}

// A terminated process cannot run the download worker's finalizer. Only
// consider the updater's own numeric PID.job.part files in its private folder.
fn clean_partials(dir: &Path) {
    let Ok(_pin) = pin_directory(dir) else { return };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((pid, job)) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".part"))
            .and_then(|s| s.split_once('.'))
        else {
            continue;
        };
        if !pid
            .parse::<u32>()
            .is_ok_and(|n| n > 0 && n.to_string() == pid)
            || !job
                .parse::<u64>()
                .is_ok_and(|n| n > 0 && n.to_string() == job)
            || !ordinary(&entry.path(), false)
        {
            continue;
        }
        // Exclusive, no reparse traversal, delete on close. A live worker's
        // handle prevents this open even if it is in another process.
        let _ = File::options()
            .read(true)
            .share_mode(0)
            .custom_flags(0x0020_0000 | 0x0400_0000)
            .open(entry.path());
    }
}

fn cancel_ready(dir: Result<PathBuf>, version: &str) -> Value {
    let removed = dir.is_ok_and(|folder| {
        let path = folder.join(filename(version));
        match path.symlink_metadata() {
            Err(e) => e.kind() == io::ErrorKind::NotFound,
            Ok(_) => ordinary(&path, false) && fs::remove_file(path).is_ok(),
        }
    });
    if removed {
        status(true, "cancelled", "", "")
    } else {
        // A failed delete must never leave the installer eligible to run.
        status(true, "cleanup", version, "cleanup")
    }
}
fn state() -> &'static Mutex<State> {
    STATE.get_or_init(|| {
        let supported = launcher(VERSION).is_ok();
        if supported && let Ok(dir) = update_folder(false) {
            clean_partials(&dir);
        }
        let mut initial = status(supported, "idle", "", "");
        if (supported || installed_path().is_ok())
            && let Ok(path) = update_folder(false).map(|p| p.join("result"))
            && ordinary(&path, false)
        {
            let mut s = String::new();
            if File::open(&path)
                .and_then(|f| f.take(80).read_to_string(&mut s))
                .is_ok()
                && let Some((v, result)) = s.split_once(' ')
                && valid_version(v).is_some()
            {
                initial = pending_result(supported, v, result);
            }
            // A successful MSI exit alone does not confirm the user's library.
            // Keep the marker available across failed starts until the renderer
            // has mounted after the database and bindings have both loaded.
            if supported && initial["phase"] != "confirming" {
                let _ = fs::remove_file(path);
            }
        }
        Mutex::new(State {
            status: initial,
            armed: None,
        })
    })
}
fn change(job: u64, f: impl FnOnce(&mut Value)) -> Result<()> {
    let mut s = state().lock().map_err(|_| "busy")?;
    active(job)?;
    f(&mut s.status);
    Ok(())
}
fn locked_hash(path: &Path, size: Option<u64>) -> Result<(File, String)> {
    // Reject links and deny writes and deletion while the caller owns the handle.
    let mut file = File::options()
        .read(true)
        .share_mode(1)
        .custom_flags(0x0020_0000)
        .open(path)
        .map_err(|_| "storage")?;
    let info = file.metadata().map_err(|_| "storage")?;
    if !info.is_file()
        || info.file_attributes() & REPARSE != 0
        || !(1..=MAX).contains(&info.len())
        || size.is_some_and(|expected| info.len() != expected)
    {
        return Err("integrity");
    }
    let mut sha = Sha256::new();
    let mut bytes = vec![0u8; 131072];
    loop {
        let n = file.read(&mut bytes).map_err(|_| "storage")?;
        if n == 0 {
            break;
        }
        sha.update(&bytes[..n]);
    }
    Ok((file, hex(&sha.finalize())))
}
fn verify(path: &Path, size: u64, hash: &str) -> Result<File> {
    if size == 0 || size > MAX {
        return Err("integrity");
    }
    let (file, actual) = locked_hash(path, Some(size))?;
    if actual != hash {
        return Err("integrity");
    }
    Ok(file)
}
fn download(job: u64, v: &str) -> Result<()> {
    let data: Value =
        serde_json::from_slice(&small(LATEST, 2 * 1024 * 1024, job)?).map_err(|_| "metadata")?;
    let (msi, sums) = release(&data, v)?;
    let hash = digest(msi)?;
    let total = msi["size"].as_u64().ok_or("metadata")?;
    let name = filename(v);
    if let Some(sum) = sums {
        let bytes = small(
            sum["browser_download_url"].as_str().ok_or("metadata")?,
            65536,
            job,
        )?;
        if sum["size"] != bytes.len()
            || (!sum["digest"].is_null() && hex(&Sha256::digest(&bytes)) != digest(sum)?)
        {
            return Err("integrity");
        }
        check_sums(&bytes, &name, &hash)?;
    }
    change(job, |s| {
        s["phase"] = json!("downloading");
        s["total"] = json!(total);
        s["sha256"] = json!(hash)
    })?;
    let dir = folder()?;
    let part = dir.join(format!("{}.{}.part", std::process::id(), job));
    let target = dir.join(name);
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .share_mode(1)
        .open(&part)
        .map_err(|_| "storage")?;
    let result = (|| {
        let n = get(
            msi["browser_download_url"].as_str().ok_or("metadata")?,
            total,
            job,
            |chunk| {
                file.write_all(chunk).map_err(|_| "storage")?;
                change(job, |s| {
                    s["received"] =
                        json!(s["received"].as_u64().unwrap_or_default() + chunk.len() as u64)
                })
            },
        )?;
        if n != total {
            return Err("integrity");
        }
        file.sync_all().map_err(|_| "storage")?;
        drop(file);
        change(job, |s| s["phase"] = json!("verifying"))?;
        drop(verify(&part, total, &hash)?);
        change(job, |s| {
            if (target.symlink_metadata().is_err() || ordinary(&target, false))
                && fs::rename(&part, &target).is_ok()
            {
                s["phase"] = json!("ready");
            } else {
                s["phase"] = json!("error");
                s["error"] = json!("storage");
            }
        })
    })();
    let _ = fs::remove_file(part);
    result
}

fn command(name: &str, v: &str, restart: bool) -> Result<Value> {
    let mut state = state().lock().map_err(|_| "busy")?;
    if name == "updateStatus" {
        if v == "profileReady" && confirm_profile(&mut state.status) {
            clear_result();
        }
        return Ok(state.status.clone());
    }
    if state.status["supported"] != true {
        return Ok(status(false, "error", v, "unsupported"));
    }
    let phase = state.status["phase"].as_str().unwrap_or("");
    if matches!(phase, "installing" | "confirming") {
        return Ok(state.status.clone());
    }
    if name == "updateCancel" {
        clear_result();
        JOB.fetch_add(1, Ordering::AcqRel);
        state.status = if matches!(phase, "ready" | "cleanup")
            && let Some(version) = state.status["version"].as_str()
        {
            cancel_ready(folder(), version)
        } else {
            status(true, "cancelled", "", "")
        };
        return Ok(state.status.clone());
    }
    if phase == "cleanup" {
        return Ok(state.status.clone());
    }
    if !newer(v, VERSION) {
        return Ok(status(true, "error", "", "version"));
    }
    if name == "updateDownload" {
        if matches!(phase, "checking" | "downloading" | "verifying")
            || (phase == "ready" && state.status["version"] == v)
        {
            return Ok(state.status.clone());
        }
        let job = JOB.fetch_add(1, Ordering::AcqRel) + 1;
        clear_result();
        state.status = status(true, "checking", v, "");
        let v = v.to_owned();
        if std::thread::Builder::new()
            .name("msi-download".into())
            .spawn(move || {
                if let Err(e) = download(job, &v) {
                    let _ = change(job, |s| {
                        if let Ok(dir) = folder() {
                            let _ = save_result(&dir, &v, e);
                        }
                        s["phase"] = json!("error");
                        s["error"] = json!(e)
                    });
                }
            })
            .is_err()
        {
            state.status = status(true, "error", "", "busy")
        }
    } else if name == "updateInstall" {
        if phase != "ready" || state.status["version"] != v {
            return Ok(status(true, "error", v, "version"));
        }
        match arm(&state.status, restart) {
            Ok(pipe) => {
                // Unless the helper confirms completion, interrupted hand-offs are errors.
                save_result(&folder()?, v, "installer")?;
                state.armed = Some(pipe);
                state.status["phase"] = json!("installing")
            }
            Err(e) => {
                // The helper has not received authorization to run msiexec.
                let e = if e == "installer" { "handoff" } else { e };
                if let Ok(dir) = folder() {
                    let _ = save_result(&dir, v, e);
                }
                state.status = status(true, "error", v, e)
            }
        }
    } else {
        return Err("unsupported");
    }
    Ok(state.status.clone())
}
pub async fn call(name: String, v: String, restart: bool) -> Reply {
    tokio::task::spawn_blocking(move || command(&name, &v, restart))
        .await
        .map_err(|_| "busy".to_string())?
        .map_err(str::to_string)
}

fn arm(s: &Value, restart: bool) -> Result<ChildStdin> {
    launcher(VERSION)?;
    let mut command = Command::new(env::current_exe().map_err(|_| "installer")?);
    #[cfg(not(test))]
    command.arg(HELPER);
    #[cfg(test)]
    command
        .args([
            "--exact",
            "updater::tests::live_helper",
            "--ignored",
            "--nocapture",
        ])
        .env("NOCTLUME_CI_CHILD", "1");
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "installer")?;
    let mut input = child.stdin.take().ok_or("installer")?;
    let mut output = child.stderr.take().ok_or("installer")?;
    let mut request = s.clone();
    request["restart"] = json!(restart);
    let msg = serde_json::to_vec(&request).map_err(|_| "installer")?;
    input
        .write_all(&(msg.len() as u32).to_le_bytes())
        .and_then(|_| input.write_all(&msg))
        .map_err(|_| "installer")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut ack = [0u8];
        if output.read_exact(&mut ack).is_ok() {
            let _ = tx.send(ack[0]);
        }
    });
    match rx.recv_timeout(Duration::from_secs(30)) {
        Ok(1) => Ok(input),
        Ok(2) => Err("integrity"),
        _ => Err("installer"),
    }
}
// The helper requires an explicit save-complete byte and a successful process exit.
// Closing stdin (including after a crash) cannot authorize an installation.
pub fn after_save() {
    if let Some(state) = STATE.get()
        && let Ok(mut s) = state.lock()
        && let Some(mut pipe) = s.armed.take()
    {
        let _ = pipe.write_all(&[1]);
    }
}
fn parent() -> Result<OwnedHandle> {
    let mut pid = 0;
    let mut buf = vec![0u16; 32768];
    let mut n = buf.len() as u32;
    // SAFETY: the inherited pipe belongs to stdin, OpenProcess yields a new owned
    // handle. QueryFullProcessImageNameW writes at most n UTF-16 code units.
    unsafe {
        if GetNamedPipeServerProcessId(io::stdin().as_raw_handle(), &mut pid) == 0
            || pid == std::process::id()
        {
            return Err("installer");
        }
        let raw = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if raw.is_null() {
            return Err("installer");
        }
        let process = OwnedHandle::from_raw_handle(raw);
        if QueryFullProcessImageNameW(raw, 0, buf.as_mut_ptr(), &mut n) == 0
            || Path::new(&OsString::from_wide(&buf[..n as usize]))
                != env::current_exe().map_err(|_| "installer")?
        {
            return Err("installer");
        }
        Ok(process)
    }
}
fn closed(process: &OwnedHandle) -> bool {
    let mut code = 1;
    // SAFETY: the owning process handle remains valid through the wait and exit query.
    unsafe {
        WaitForSingleObject(process.as_raw_handle(), 90000) == 0
            && GetExitCodeProcess(process.as_raw_handle(), &mut code) != 0
            && code == 0
    }
}
fn install(path: &Path) -> Option<u32> {
    let mut buf = [0u16; 1024];
    // SAFETY: Windows receives the actual writable UTF-16 capacity.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    let exe = PathBuf::from(OsString::from_wide(&buf[..n])).join("msiexec.exe");
    Command::new(exe)
        .arg("/i")
        .arg(path)
        .args(["/passive", "/norestart", "MSIRESTARTMANAGERCONTROL=Disable"])
        .status()
        .ok()?
        .code()?
        .try_into()
        .ok()
}

// Keep the verified file and its two installation directories pinned until
// CreateProcess returns. The pre-install snapshot must release all three first.
struct LauncherSnapshot {
    hash: String,
    _file: File,
    _folder: File,
    _programs: File,
}
impl LauncherSnapshot {
    fn open(path: &Path) -> Result<Self> {
        let folder = path.parent().ok_or("storage")?;
        let programs = pin_directory(folder.parent().ok_or("storage")?)?;
        let directory = pin_directory(folder)?;
        let (file, hash) = locked_hash(path, None)?;
        Ok(Self {
            hash,
            _file: file,
            _folder: directory,
            _programs: programs,
        })
    }
}

struct InstallReport {
    result: Result<()>,
    previous: Option<LauncherSnapshot>,
}
impl InstallReport {
    fn may_restart(&self, requested: bool) -> bool {
        requested && (self.result.is_ok() || self.previous.is_some())
    }
    fn receipt(&self) -> String {
        let code = self.result.err().unwrap_or("ok");
        if self.previous.is_some() {
            format!("{code} {VERSION}")
        } else {
            code.to_owned()
        }
    }
}

fn assess_install(
    exit: Option<u32>,
    target: &str,
    old: &Path,
    before: Option<&str>,
    registered: impl Fn(&str) -> Result<PathBuf>,
) -> InstallReport {
    if matches!(
        exit,
        Some(ERROR_SUCCESS_REBOOT_REQUIRED | ERROR_SUCCESS_REBOOT_INITIATED)
    ) {
        return InstallReport {
            result: Err("reboot"),
            previous: None,
        };
    }
    if exit == Some(0) && registered(target).as_deref() == Ok(old) {
        return InstallReport {
            result: Ok(()),
            previous: None,
        };
    }
    // An installer error alone cannot tell us whether the old version survived.
    // An unavailable snapshot is also inconclusive, even if the registry matches.
    let previous = before.and_then(|expected| {
        let snapshot = LauncherSnapshot::open(old).ok()?;
        (snapshot.hash == expected && registered(VERSION).as_deref() == Ok(old)).then_some(snapshot)
    });
    let code = match (exit == Some(ERROR_INSTALL_USEREXIT), previous.is_some()) {
        (true, true) => "cancelledPrevious",
        (true, false) => "installCancelled",
        (false, true) => "previous",
        (false, false) => "installer",
    };
    InstallReport {
        result: Err(code),
        previous,
    }
}
fn run_helper() -> Result<()> {
    let process = parent()?;
    let mut input = io::stdin().lock();
    let mut size = [0; 4];
    input.read_exact(&mut size).map_err(|_| "installer")?;
    let len = u32::from_le_bytes(size);
    if len > 1024 {
        return Err("installer");
    }
    let mut message = vec![0; len as usize];
    input.read_exact(&mut message).map_err(|_| "installer")?;
    let data: Value = serde_json::from_slice(&message).map_err(|_| "installer")?;
    let v = data["version"]
        .as_str()
        .filter(|v| newer(v, VERSION))
        .ok_or("version")?;
    let dir = folder()?;
    // Keep both parent directories in place while Windows Installer reopens the verified file.
    let _root = pin_directory(dir.parent().ok_or("storage")?)?;
    let _dir = pin_directory(&dir)?;
    let path = dir.join(filename(v));
    let old = launcher(VERSION)?;
    let lock = verify(
        &path,
        data["total"].as_u64().ok_or("metadata")?,
        data["sha256"].as_str().ok_or("metadata")?,
    )
    .inspect_err(|_| {
        let _ = io::stderr().write_all(&[2]);
        let _ = io::stderr().flush();
    })?;
    io::stderr()
        .write_all(&[1])
        .and_then(|_| io::stderr().flush())
        .map_err(|_| "installer")?;
    let mut ack = [0];
    if input.read_exact(&mut ack).is_err() || ack != [1] || !closed(&process) {
        return Err("installer");
    }
    let before = LauncherSnapshot::open(&old)
        .ok()
        .map(|snapshot| snapshot.hash);
    launcher(VERSION)?;
    let report = assess_install(install(&path), v, &old, before.as_deref(), launcher);
    drop(lock);
    let _ = fs::remove_file(&path);
    let _ = save_result(&dir, v, &report.receipt());
    if report.may_restart(data["restart"] == true)
        && ordinary(&old, false)
        && Command::new(old)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .is_err()
    {
        // A failed player launch is not a request to reboot Windows. Preserve
        // the first failure if the user was returning to the previous version.
        if report.result.is_ok() {
            let _ = save_result(&dir, v, "relaunch");
        }
        return Err("relaunch");
    }
    report.result
}
fn pin_directory(path: &Path) -> Result<File> {
    // FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, no FILE_SHARE_DELETE.
    let file = File::options()
        .read(true)
        .share_mode(3)
        .custom_flags(0x0220_0000)
        .open(path)
        .map_err(|_| "storage")?;
    let m = file.metadata().map_err(|_| "storage")?;
    if !m.is_dir() || m.file_attributes() & REPARSE != 0 {
        return Err("storage");
    }
    Ok(file)
}
pub fn helper() -> bool {
    if env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(HELPER)) {
        return false;
    }
    let _ = run_helper();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_and_partial_cleanup_preserve_locked_files() {
        let dir = env::temp_dir().join(format!("luma-cleanup-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join(filename("4.0.5"));
        let open = |p: &Path| {
            File::options()
                .write(true)
                .create_new(true)
                .share_mode(1)
                .open(p)
                .unwrap()
        };
        let lock = open(&path);
        let pending = cancel_ready(Ok(dir.clone()), "4.0.5");
        assert_eq!(pending["phase"], "cleanup");
        assert_eq!(pending["version"], "4.0.5");
        drop(lock);
        assert_eq!(cancel_ready(Ok(dir.clone()), "4.0.5")["phase"], "cancelled");
        assert!(!path.exists());
        let active = dir.join("21.2.part");
        let live = open(&active);
        let stale = dir.join("12.7.part");
        let other = dir.join("other.5.part");
        fs::write(&stale, b"unfinished").unwrap();
        fs::write(&other, b"unrelated").unwrap();
        clean_partials(&dir);
        assert!(active.exists() && other.exists() && !stale.exists());
        drop(live);
        clean_partials(&dir);
        assert!(!active.exists());
        fs::remove_file(other).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn windows_shell_profile_confirmation_requires_matching_installed_version() {
        let mut pending = pending_result(true, VERSION, "ok");
        assert_eq!(pending["phase"], "confirming");
        assert!(confirm_profile(&mut pending));
        assert_eq!(pending["profileVerified"], true);
        assert!(!confirm_profile(&mut pending));
        for mut failed in [
            pending_result(true, "3.1.0", "ok"),
            pending_result(true, VERSION, "installer"),
        ] {
            assert!(!confirm_profile(&mut failed));
            assert_eq!(failed["phase"], "error");
        }
    }
    #[test]
    fn installer_failure_requires_both_registration_and_unchanged_bytes() {
        let dir = env::temp_dir().join(format!("noctlume-previous-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("synthetic.bin");
        fs::write(&path, b"before").unwrap();
        let hash = LauncherSnapshot::open(&path).unwrap().hash;
        // The helper releases the old image before Windows Installer runs.
        fs::write(&path, b"before").unwrap();
        let old_registration = |version: &str| {
            if version == VERSION {
                Ok(path.clone())
            } else {
                Err("unsupported")
            }
        };
        let target = "3.2.1";
        for (exit, code) in [
            (Some(1603), "previous"),
            (Some(1602), "cancelledPrevious"),
            (Some(0), "previous"), // target product did not register
            (None, "previous"),
        ] {
            let report = assess_install(exit, target, &path, Some(&hash), old_registration);
            assert_eq!(report.result, Err(code));
            assert!(report.may_restart(true));
            assert!(!report.may_restart(false));
            assert!(File::options().write(true).open(&path).is_err());
            assert!(fs::remove_file(&path).is_err());
            let receipt = report.receipt();
            assert_eq!(receipt, format!("{code} {VERSION}"));
            let status = pending_result(true, target, &receipt);
            assert_eq!(status["phase"], "error");
            assert_eq!(status["error"], code);
            assert_ne!(pending_result(false, target, &receipt)["error"], code);
        }
        for missing in [None, Some("unreadable")] {
            let report = assess_install(Some(1603), target, &path, missing, old_registration);
            assert_eq!(report.result, Err("installer"));
            assert!(!report.may_restart(true));
        }
        for registration in [Err("unsupported"), Ok(dir.join("other.bin"))] {
            let report = assess_install(Some(1603), target, &path, Some(&hash), |_| {
                registration.clone()
            });
            assert_eq!(report.result, Err("installer"));
            assert!(!report.may_restart(true));
        }
        fs::write(&path, b"edited").unwrap();
        for (exit, code) in [(1603, "installer"), (1602, "installCancelled")] {
            let report = assess_install(Some(exit), target, &path, Some(&hash), old_registration);
            assert_eq!(report.receipt(), code);
            assert!(!report.may_restart(true));
        }
        fs::remove_file(&path).unwrap();
        let missing = assess_install(Some(1603), target, &path, Some(&hash), old_registration);
        assert_eq!(missing.result, Err("installer"));
        assert!(!missing.may_restart(true));
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn metadata_limits_do_not_trigger_immediate_network_retries_or_redirects() {
        for code in ["403", "429"] {
            assert_eq!(follow_redirect(LATEST, code), Err("rateLimited"));
        }
        assert_eq!(follow_redirect(LATEST, "200"), Ok(false));
        assert_eq!(follow_redirect(LATEST, "302"), Err("network"));
        assert_eq!(follow_redirect(LATEST, "503"), Err("network"));
        assert_eq!(follow_redirect("https://github.com/x", "302"), Ok(true));
        assert_eq!(
            follow_redirect("https://github.com/x", "403"),
            Err("network")
        );
    }
    #[test]
    fn reboot_cancel_and_old_receipts_do_not_confirm_a_new_install() {
        let path = Path::new("synthetic.bin");
        for code in [3010, 1641] {
            let report = assess_install(Some(code), VERSION, path, None, |_| unreachable!());
            assert_eq!(report.receipt(), "reboot");
            assert!(!report.may_restart(true));
        }
        let updated = assess_install(Some(0), VERSION, path, None, |_| Ok(path.to_owned()));
        assert_eq!(updated.receipt(), "ok");
        assert!(updated.may_restart(true));
        assert!(!updated.may_restart(false));
        let mut manual = pending_result(true, VERSION, "relaunch");
        assert_eq!(manual["restartFailed"], true);
        assert!(confirm_profile(&mut manual));
        assert_eq!(manual["profileVerified"], true);
        for code in [
            "network",
            "rateLimited",
            "metadata",
            "integrity",
            "storage",
            "version",
            "restart",
            "unsupported",
            "busy",
            "handoff",
            "installer",
            "reboot",
            "installCancelled",
        ] {
            let mut failed = pending_result(true, VERSION, code);
            assert_eq!(failed["error"], code);
            assert_eq!(failed["phase"], "error");
            assert!(!confirm_profile(&mut failed));
        }
        for result in ["ok", "relaunch", "previous 3.1.1", "previous", "unknown"] {
            let unsupported = pending_result(false, VERSION, result);
            assert_eq!(unsupported["supported"], false);
            assert_eq!(unsupported["error"], "installer");
            assert_eq!(unsupported["phase"], "error");
        }
        assert_eq!(
            pending_result(true, "3.2.1", "previous 3.0.1")["error"],
            "installer"
        );
        assert_eq!(
            pending_result(true, "3.2.1", "cancelledPrevious 3.0.1")["error"],
            "installCancelled"
        );
    }
    #[test]
    fn stable_newer_only() {
        for old in [
            "3.0.2",
            "3.0.1",
            "3.0.3-beta",
            "03.2.1",
            "3.1.0/..",
            "3.1.65536",
        ] {
            assert!(!newer(old, "3.0.2"))
        }
        assert!(newer("3.10.0", "3.9.9"));
        let v = "3.2.2";
        let hash = "a".repeat(64);
        let mut data = json!({"tag_name":"v3.2.2","draft":false,"prerelease":false,
          "assets":[{"name":filename(v),"state":"uploaded","size":100,"digest":format!("sha256:{hash}"),
          "browser_download_url":distribution::url("msi",Some(v))}]});
        assert_eq!(digest(release(&data, v).unwrap().0).unwrap(), hash);
        for key in ["draft", "prerelease"] {
            data[key] = json!(true);
            assert!(release(&data, v).is_err());
            data[key] = json!(false);
        }
        for (key, value) in [
            ("size", json!(0)),
            ("size", json!(MAX + 1)),
            ("state", json!("new")),
            (
                "browser_download_url",
                json!("https://github.com/user/download.msi"),
            ),
        ] {
            let mut bad = data.clone();
            bad["assets"][0][key] = value;
            assert!(release(&bad, v).is_err());
        }
        let asset = data["assets"][0].clone();
        data["assets"] = json!([asset, asset]);
        assert!(release(&data, v).is_err());
    }
    #[test]
    fn redirect_and_checksum_policy() {
        for bad in [
            "http://objects.githubusercontent.com/",
            "https://objects.githubusercontent.com.example.org/",
            "https://github.com/",
            "https://user@release-assets.githubusercontent.com/",
            "https://release-assets.githubusercontent.com:8443/",
        ] {
            assert!(!allowed(&url::Url::parse(bad).unwrap(), true));
        }
        assert!(allowed(
            &url::Url::parse("https://release-assets.githubusercontent.com/a?file=sample").unwrap(),
            true
        ));
        let hash = "a".repeat(64);
        let name = filename("3.1.0");
        let sum = format!("{hash}  {name}\r\n");
        assert!(check_sums(sum.as_bytes(), &name, &hash).is_ok());
        assert!(check_sums(sum.repeat(2).as_bytes(), &name, &hash).is_err());
        assert!(check_sums(sum.as_bytes(), &name, &"b".repeat(64)).is_err());
        assert!(check_sums(sum.as_bytes(), "other.msi", &hash).is_err());
    }
    #[test]
    fn deny_changed_or_partial_file() {
        let path = env::temp_dir().join(format!("noctlume-test-{}.msi", std::process::id()));
        File::create_new(&path)
            .unwrap()
            .write_all(b"sample")
            .unwrap();
        let hash = hex(&Sha256::digest(b"sample"));
        assert!(verify(&path, 7, &hash).is_err());
        assert!(verify(&path, 6, &"a".repeat(64)).is_err());
        let lock = verify(&path, 6, &hash).unwrap();
        assert!(File::options().write(true).open(&path).is_err());
        assert!(fs::remove_file(&path).is_err());
        drop(lock);
        fs::remove_file(path).unwrap();
        assert_eq!(active(u64::MAX), Err("cancelled"));
    }
    #[test]
    fn pinned_parent_and_result_after_restart() {
        let dir = env::temp_dir().join(format!("noctlume-result-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let pin = pin_directory(&dir).unwrap();
        save_result(&dir, "3.1.0", "installer").unwrap();
        let path = dir.join("result");
        assert_eq!(fs::read_to_string(&path).unwrap(), "3.1.0 installer");
        save_result(&dir, "3.1.0", "ok").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "3.1.0 ok");
        assert_eq!(previous_result("3.1.0", "integrity")["error"], "integrity");
        assert_eq!(previous_result("3.1.0", "ok")["error"], "installer");
        assert_eq!(previous_result(VERSION, "ok")["phase"], "updated");
        fs::remove_file(path).unwrap();
        assert!(fs::remove_dir(&dir).is_err());
        drop(pin);
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn helper_pipe_identity() {
        if env::var_os("NOCTLUME_PIPE_TEST").is_some() {
            let _guard = parent().unwrap();
            io::stderr().write_all(&[1]).unwrap();
            return;
        }
        let mut child = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "updater::tests::helper_pipe_identity",
                "--nocapture",
            ])
            .env("NOCTLUME_PIPE_TEST", "yes")
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut ack = [0u8];
        child.stderr.take().unwrap().read_exact(&mut ack).unwrap();
        assert_eq!(ack, [1]);
        assert!(child.wait().unwrap().success());
    }
    #[test]
    #[ignore = "Explicit read-only WinHTTP check of public release metadata and checksum list"]
    fn public_metadata() {
        if env::var("NOCTLUME_TEST_RELEASE_METADATA").as_deref() != Ok("1") {
            return;
        }
        let bytes = small(LATEST, 2 * 1024 * 1024, 0).unwrap();
        let release: Value = serde_json::from_slice(&bytes).unwrap();
        let v = release["tag_name"]
            .as_str()
            .unwrap()
            .strip_prefix('v')
            .unwrap();
        assert!(valid_version(v).is_some());
        let url = format!("https://github.com/kyomi-ml/Luma/releases/download/v{v}/SHA256SUMS.txt");
        let sums = small(&url, 65536, 0).unwrap();
        let msi = release["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == filename(v))
            .unwrap();
        check_sums(&sums, &filename(v), &digest(msi).unwrap()).unwrap();
    }
    fn disposable() -> bool {
        env::var("NOCTLUME_UPDATER_CI").as_deref() == Ok("registered-msi")
            && env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
            && env::var("RUNNER_OS").as_deref() == Ok("Windows")
            && env::var("RUNNER_ARCH").as_deref() == Ok("X64")
            && env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
    }
    #[test]
    #[ignore = "Only the disposable Windows updater workflow can install an MSI"]
    fn live_helper() {
        if !disposable() || env::var("NOCTLUME_CI_CHILD").as_deref() != Ok("1") {
            return;
        }
        run_helper().unwrap();
    }
    #[test]
    #[ignore = "Only the disposable Windows updater workflow can install an MSI"]
    fn live_msi_upgrade() {
        if !disposable() {
            return;
        }
        let target = env!("CARGO_PKG_VERSION");
        assert!(newer(target, VERSION));
        assert!(launcher(VERSION).is_ok());
        assert_eq!(
            command("updateDownload", target, false).unwrap()["phase"],
            "checking"
        );
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < Duration::from_secs(930));
            let s = command("updateStatus", "", false).unwrap();
            assert_ne!(s["phase"], "error", "{s}");
            if s["phase"] == "ready" {
                assert_eq!(
                    s["sha256"],
                    env::var("NOCTLUME_MSI_HASH").unwrap().to_ascii_lowercase()
                );
                assert_eq!(s["received"], s["total"]);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let armed = command("updateInstall", target, false).unwrap();
        assert_eq!(armed["phase"], "installing", "{armed}");
        after_save();
        std::thread::sleep(Duration::from_millis(1000));
        assert!(
            launcher(VERSION).is_ok(),
            "replacement started before process exit"
        );
    }
}
