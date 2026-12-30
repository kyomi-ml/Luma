//! Private per-user publication. Never clobber unrelated files in the same folder.
use crate::{Reply, media};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
const ERROR: &str = "Не удалось обновить файлы виджетов Luma";
const FILES: [&str; 3] = ["lyrics.txt", "now-playing.txt", "now-playing.json"];
const MARKER: &str = ".luma-widget-v1.json";
const FORMAT: &str = "Luma widget v1";

fn snapshot(state: &Value) -> Option<Value> {
    let mut track = media::visible(state)?;
    let playing = match state["status"].as_str()? {
        "playing" => true,
        "paused" => false,
        _ => return None,
    };
    let (length, at, rate) = (
        state["duration"].as_f64()?,
        state["position"].as_f64()?,
        state["rate"].as_f64()?,
    );
    if length < 0. || at < 0. || rate <= 0. || rate > 8. {
        return None;
    }
    track.as_object_mut()?.remove("cover");
    if !playing {
        track["line"] = json!("")
    }
    track["player"] = json!("Luma");
    track["version"] = json!(1);
    track["status"] = state["status"].clone();
    track["rate"] = json!(rate);
    track["duration"] = json!(length);
    track["position"] = json!(if length > 0. { at.min(length) } else { at });
    track["updatedAt"] = json!(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis()
    );
    Some(track)
}

fn fail() -> io::Error {
    io::Error::other(ERROR)
}
fn digest(data: &[u8]) -> String {
    use std::fmt::Write;
    Sha256::digest(data)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

#[cfg(windows)]
fn single_file(file: &File) -> bool {
    use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, GetFileInformationByHandle,
    };
    let mut info = MaybeUninit::uninit();
    // SAFETY: File holds the handle for the duration of this call. The API
    // initializes the structure on success. No pointers survive this scope.
    unsafe {
        if GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) == 0 {
            return false;
        }
        let info = info.assume_init();
        info.nNumberOfLinks == 1 && info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
    }
}
#[cfg(unix)]
fn single_file(file: &File) -> bool {
    use std::os::unix::fs::MetadataExt;
    file.metadata().is_ok_and(|m| m.nlink() == 1)
}

fn read(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !meta.is_file() || meta.len() > limit {
        return Err(fail());
    }
    let mut opts = OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = opts.read(true).open(path)?;
    if !single_file(&file) {
        return Err(fail());
    }
    let mut b = Vec::new();
    file.take(limit + 1).read_to_end(&mut b)?;
    if b.len() as u64 > limit {
        return Err(fail());
    }
    Ok(Some(b))
}

fn atomic(dir: &Path, name: &str, content: &str, stamp: &str) -> io::Result<()> {
    let staged = dir.join(format!("{name}.{stamp}.tmp"));
    let mut opts = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.create_new(true).write(true).open(&staged)?;
    let result = file.write_all(content.as_bytes());
    drop(file);
    let result = result.and_then(|_| fs::rename(&staged, dir.join(name)));
    if result.is_err() {
        let _ = fs::remove_file(staged);
    }
    result
}

fn owned(path: &Path, hashes: &Value, publish: bool) -> io::Result<Option<String>> {
    let data = match read(path, 8192) {
        Ok(Some(data)) => data,
        Ok(None) => return Ok(None),
        Err(e) if !publish && e.kind() == io::ErrorKind::Other => return Ok(None),
        Err(e) => return Err(e),
    };
    let hash = digest(&data);
    if hashes
        .as_array()
        .is_some_and(|arr| arr.iter().any(|h| h == &hash))
    {
        Ok(Some(hash))
    } else if publish {
        Err(fail())
    } else {
        Ok(None)
    }
}

fn commit(
    dir: &Path,
    track: Option<&Value>,
    revoke_stamp: &mut Option<String>,
) -> io::Result<Value> {
    let publish = track.is_some();
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !publish {
                return Ok(Value::Null);
            }
            fs::create_dir(dir)?;
            fs::symlink_metadata(dir)?
        }
        Err(e) => return Err(e),
    };
    if !meta.is_dir() {
        return Err(fail());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(fail());
        }
    }
    let marker = dir.join(MARKER);
    let previous = match read(&marker, 2048)? {
        Some(data) => {
            let v: Value = serde_json::from_slice(&data)?;
            if v["format"] != FORMAT
                || !v["hashes"].is_object()
                || !v["stamp"]
                    .as_str()
                    .is_some_and(|s| s.len() == 36 && Uuid::parse_str(s).is_ok())
            {
                return Err(fail());
            }
            v
        }
        None if !publish => return Ok(Value::Null),
        None => Value::Null,
    };
    if !publish {
        // A new profile can own the same folder with a separate in-memory
        // revision. Retrying an old revocation must never retire that marker.
        if let Some(expected) = revoke_stamp.as_deref() {
            if previous["stamp"] != expected {
                return Ok(Value::Null);
            }
        } else {
            *revoke_stamp = previous["stamp"].as_str().map(str::to_owned);
        }
    }
    let mut old = json!({});
    let mut error = None;
    for name in FILES {
        let inspect = || -> io::Result<Option<String>> {
            let allowed = &previous["hashes"][name];
            if let Some(stamp) = previous["stamp"].as_str() {
                let staged = dir.join(format!("{name}.{stamp}.tmp"));
                if owned(&staged, allowed, publish)?.is_some() {
                    fs::remove_file(staged)?;
                }
            }
            let path = dir.join(name);
            let hash = owned(&path, allowed, publish)?;
            if hash.is_some() && !publish {
                fs::remove_file(path)?;
            }
            Ok(hash)
        };
        match inspect() {
            Ok(Some(h)) => old[name] = json!(h),
            Ok(None) => {}
            Err(e) => error = Some(e),
        }
    }
    if let Some(e) = error {
        return Err(e);
    }
    let Some(t) = track else {
        fs::remove_file(marker)?;
        return Ok(Value::Null);
    };
    let pair = [
        t["artist"].as_str().unwrap_or(""),
        t["title"].as_str().unwrap_or(""),
    ];
    let mut allowed = json!({});
    let mut pending = Vec::new();
    let contents = [
        t["line"].as_str().unwrap_or("").to_string(),
        pair.into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" — "),
        t.to_string(),
    ];
    for (name, content) in FILES.into_iter().zip(contents) {
        let hash = digest(content.as_bytes());
        allowed[name] = json!([hash]);
        if old[name] != hash {
            if !old[name].is_null() {
                allowed[name] = json!([old[name], hash]);
            }
            pending.push((name, content));
        }
    }
    let stamp = Uuid::new_v4().to_string();
    let record = json!({"format":FORMAT,"stamp":stamp,"hashes":allowed});
    atomic(
        dir,
        MARKER,
        &record.to_string(),
        &Uuid::new_v4().to_string(),
    )?;
    for (name, content) in pending {
        atomic(dir, name, &content, &stamp)?;
    }
    Ok(json!({"folder":dir}))
}

struct Target {
    path: PathBuf,
    revision: AtomicU64,
    busy: Mutex<()>,
}
impl Target {
    async fn attempt(
        self: Arc<Self>,
        revision: u64,
        value: Option<Value>,
        mut stamp: Option<String>,
    ) -> (Reply, Option<String>) {
        tokio::task::spawn_blocking(move || {
            let Ok(_guard) = self.busy.lock() else {
                return (Err(ERROR.into()), None);
            };
            if self.revision.load(Ordering::Acquire) != revision {
                return (Ok(Value::Null), None);
            }
            if let Some(track) = value.as_ref()
                && let Ok(data) = commit(&self.path, Some(track), &mut stamp)
            {
                return (Ok(data), None);
            }
            // A partial publication also needs cleanup. Never retry publishing
            // private data in the background, only revoke the observed stamp.
            match commit(&self.path, None, &mut stamp) {
                Ok(_) if value.is_none() => (Ok(Value::Null), None),
                Err(e)
                    if e.kind() == io::ErrorKind::PermissionDenied
                        || matches!(e.raw_os_error(), Some(32 | 33)) =>
                {
                    (Err(ERROR.into()), stamp)
                }
                _ => (Err(ERROR.into()), None),
            }
        })
        .await
        .unwrap_or_else(|_| (Err(ERROR.into()), None))
    }
    async fn save(self: Arc<Self>, revision: u64, value: Option<Value>) -> Reply {
        let (reply, retry) = self.clone().attempt(revision, value, None).await;
        if let Some(stamp) = retry {
            let target = Arc::downgrade(&self);
            tokio::spawn(async move {
                let mut delay = Duration::from_millis(250);
                loop {
                    tokio::time::sleep(delay).await;
                    let Some(owner) = target.upgrade() else { break };
                    let (_, retry) = owner.attempt(revision, None, Some(stamp.clone())).await;
                    if retry.is_none() {
                        break;
                    }
                    delay = (delay * 2).min(Duration::from_secs(12));
                }
            });
        }
        reply
    }
}

pub struct Widget {
    target: Option<Arc<Target>>,
    timer: Mutex<Option<tokio::task::JoinHandle<()>>>,
}
impl Widget {
    pub fn new(profile: &Path) -> Self {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        Self::scoped(profile, local.as_deref())
    }
    fn scoped(profile: &Path, local: Option<&Path>) -> Self {
        let target = local
            .filter(|p| p.is_absolute() && profile == p.join("nosociety-music/profile/v5"))
            .map(|p| {
                let target = Arc::new(Target {
                    path: p.join("Luma"),
                    revision: AtomicU64::new(0),
                    busy: Mutex::new(()),
                });
                tokio::spawn(target.clone().save(0, None));
                target
            });
        Self {
            target,
            timer: Mutex::new(None),
        }
    }
    pub async fn update(&self, value: &Value) -> Reply {
        let track = snapshot(value);
        let Some(target) = self.target.clone() else {
            return if track.is_some() {
                Err(ERROR.to_owned())
            } else {
                Ok(Value::Null)
            };
        };
        let revision = {
            let mut slot = self.timer.lock().unwrap();
            let revision = target.revision.fetch_add(1, Ordering::AcqRel) + 1;
            if let Some(task) = slot.take() {
                task.abort()
            }
            if track.is_some() {
                let expiry = target.clone();
                *slot = Some(tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(12)).await;
                    if expiry
                        .revision
                        .compare_exchange(
                            revision,
                            revision + 1,
                            Ordering::AcqRel,
                            Ordering::Relaxed,
                        )
                        .is_ok()
                    {
                        let _ = expiry.save(revision + 1, None).await;
                    }
                }));
            }
            revision
        };
        target.save(revision, track).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> Value {
        json!({"title":"Study","artist":"Luma","line":"light","duration":5,"rate":1,"position":6,"status":"playing"})
    }
    #[cfg(windows)]
    async fn locked_widget() -> (tempfile::TempDir, Widget, PathBuf, File) {
        use std::os::windows::fs::OpenOptionsExt;
        let base = tempfile::tempdir().unwrap();
        let data = base.path().join("nosociety-music/profile/v5");
        let widget = Widget::scoped(&data, Some(base.path()));
        widget.update(&state()).await.unwrap();
        let path = base.path().join("Luma").join(FILES[1]);
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(widget.update(&Value::Null).await.is_err());
        assert!(path.exists());
        (base, widget, path, guard)
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn revoke_retries_after_unlock_and_preserves_a_replacement() {
        for replace in [false, true] {
            let (_base, _widget, path, guard) = locked_widget().await;
            let marker = path.with_file_name(MARKER);
            tokio::time::sleep(Duration::from_secs(1)).await;
            drop(guard);
            if replace {
                fs::write(&path, "Someone else").unwrap();
            }
            tokio::time::timeout(Duration::from_secs(4), async {
                while marker.exists() {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            })
            .await
            .unwrap();
            if replace {
                assert_eq!(fs::read_to_string(path).unwrap(), "Someone else");
            } else {
                assert!(!path.exists());
            }
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn revoke_never_retires_a_new_publication() {
        for remount in [false, true] {
            let (_base, widget, path, guard) = locked_widget().await;
            drop(guard);
            let mut next = state();
            next["title"] = json!("Next");
            if remount {
                // A new owner writes a different marker, independent of the old revision.
                commit(path.parent().unwrap(), snapshot(&next).as_ref(), &mut None).unwrap();
            } else {
                widget.update(&next).await.unwrap();
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(fs::read_to_string(path).unwrap(), "Luma — Next");
        }
    }
    #[tokio::test]
    async fn isolate_and_revoke() {
        let base = tempfile::tempdir().unwrap();
        let data = base.path().join("nosociety-music/profile/v5");
        let other = Widget::scoped(&base.path().join("qa"), Some(base.path()));
        assert!(other.update(&state()).await.is_err());
        let w = Widget::scoped(&data, Some(base.path()));
        let path = base.path().join("Luma");
        w.update(&state()).await.unwrap();
        assert_eq!(fs::read_to_string(path.join(FILES[0])).unwrap(), "light");
        let mut st = state();
        st["status"] = json!("paused");
        w.update(&st).await.unwrap();
        assert_eq!(fs::read_to_string(path.join(FILES[0])).unwrap(), "");
        let t: Value = serde_json::from_slice(&fs::read(path.join(FILES[2])).unwrap()).unwrap();
        assert_eq!(t["position"], 5.);
        assert!(t.get("cover").is_none());
        fs::write(path.join(FILES[1]), "Someone else").unwrap();
        st["private"] = json!(true);
        w.update(&st).await.unwrap();
        assert_eq!(
            fs::read_to_string(path.join(FILES[1])).unwrap(),
            "Someone else"
        );
        assert!(!path.join(FILES[2]).exists());
        assert!(!path.join(MARKER).exists());
        assert!(w.update(&state()).await.is_err());
        assert!(!path.join(FILES[0]).exists());
    }
    #[test]
    fn no_update_of_hard_links() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let t = snapshot(&state()).unwrap();
        commit(path, Some(&t), &mut None).unwrap();
        let orig = path.join(FILES[0]);
        fs::hard_link(&orig, path.join("user")).unwrap();
        assert!(commit(path, Some(&t), &mut None).is_err());
        commit(path, None, &mut None).unwrap();
        assert_eq!(fs::read_to_string(orig).unwrap(), "light");
        assert!(!path.join(FILES[1]).exists());
    }
}
