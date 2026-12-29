//! One-way import of a previously displayed WebView background. Only a
//! matching, current SQLite preference can authorize the fixed destination.
//! Neither filenames nor paths are accepted from the renderer.
use super::{
    FORMATS, Kind, MAX_IMAGE, MAX_VIDEO, SAVE_ERROR, UNSUPPORTED, directory, prepare_file, valid_id,
};
use crate::{Database, Reply, store::profiles::Hub};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{Seek, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;

const PART: u64 = 192 * 1024;
const TTL: Duration = Duration::from_secs(120);
const REJECTED: &str = "Фон из прежней версии недоступен. Исходная копия сохранена.";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum Request {
    Begin {
        epoch: u64,
        owner: i64,
        marker: String,
        mime: String,
        size: u64,
    },
    Chunk {
        ticket: String,
        offset: u64,
        data: String,
    },
    Finish {
        ticket: String,
    },
    Cancel {
        ticket: String,
    },
}

struct Transfer {
    epoch: u64,
    owner: i64,
    marker: String,
    size: u64,
    kind: Kind,
    ticket: String,
    started: Instant,
    offset: u64,
    file: File,
}
fn authorize<'a>(
    db: &'a Database,
    epoch: u64,
    owner: i64,
    marker: &str,
) -> Result<MutexGuard<'a, Hub>, String> {
    let guard = db.lock().map_err(|_| REJECTED)?;
    if !guard.matches_material(epoch, owner, marker) {
        return Err(REJECTED.into());
    }
    Ok(guard)
}
fn occupied(folder: &Path, marker: &str) -> Result<bool, String> {
    for ext in FORMATS {
        match fs::symlink_metadata(folder.join(format!("{marker}.{ext}"))) {
            Ok(_) => return Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(REJECTED.into()),
        }
    }
    Ok(false)
}

impl Transfer {
    fn append(&mut self, offset: u64, data: String) -> Result<(), String> {
        let len = PART.min(self.size - self.offset) as usize;
        if offset != self.offset || len == 0 || data.len() != len.div_ceil(3) * 4 {
            return Err(REJECTED.into());
        }
        let bytes = STANDARD.decode(data).map_err(|_| UNSUPPORTED)?;
        if bytes.len() != len {
            return Err(REJECTED.into());
        }
        if offset == 0 {
            Kind::sniff(self.kind.suffix(), &bytes, self.size)?;
        }
        self.file.write_all(&bytes).map_err(|_| SAVE_ERROR)?;
        self.offset += len as u64;
        Ok(())
    }
    fn finish(mut self, root: &Path, db: &Database) -> Reply {
        if self.size != self.offset {
            return Err(REJECTED.into());
        }
        self.file.rewind().map_err(|_| SAVE_ERROR)?;
        // Fully decode and sanitize via the native picker's validation path.
        // No SQLite lock is held during the decoder or full-size file copy.
        let prepared = prepare_file(root, self.owner, self.file, self.kind, self.size)?;
        let folder = directory(root, self.owner, false)?;
        if prepared.asset.path.parent() != Some(folder.as_path()) {
            return Err(REJECTED.into());
        }
        // Serialize with profile changes and settings writes. Creating a link
        // is atomic on the same volume and can never overwrite another file.
        // The staged name goes away with 'prepared', including on failure.
        let _authorized = authorize(db, self.epoch, self.owner, &self.marker)?;
        if occupied(&folder, &self.marker)? {
            return Err(REJECTED.into());
        }
        let target = folder.join(format!("{}.{}", self.marker, self.kind.suffix()));
        fs::hard_link(&prepared.asset.path, target).map_err(|_| SAVE_ERROR)?;
        Ok(json!(true))
    }
}
#[derive(Default)]
struct Receiver(Option<Transfer>);
impl Receiver {
    fn expire(&mut self) {
        if self.0.as_ref().is_some_and(|t| t.started.elapsed() >= TTL) {
            self.0 = None;
        }
    }
    fn receive(&mut self, root: &Path, db: &Database, value: Value) -> Reply {
        use Request::*;
        self.expire();
        let request: Request = serde_json::from_value(value).map_err(|_| REJECTED)?;
        let ticket = match &request {
            Chunk { ticket, .. } | Finish { ticket } | Cancel { ticket } => ticket,
            Begin { .. } => {
                let Begin {
                    epoch,
                    owner,
                    marker,
                    mime,
                    size,
                } = request
                else {
                    return Err(REJECTED.into());
                };
                if epoch == 0 || owner <= 0 || !valid_id(&marker) || size < 16 {
                    return Err(REJECTED.into());
                }
                let kind = match mime.as_str() {
                    "image/webp" if size <= MAX_IMAGE => Kind::Photo,
                    "video/mp4" if size <= MAX_VIDEO => Kind::Mp4,
                    "video/webm" if size <= MAX_VIDEO => Kind::WebM,
                    _ => return Err(UNSUPPORTED.into()),
                };
                drop(authorize(db, epoch, owner, &marker)?);
                if let Some(active) = self.0.as_ref() {
                    if active.epoch == epoch && active.owner == owner && active.marker == marker {
                        return Ok(Value::Null);
                    }
                    // A change of profile or saved background cancels the old copy.
                    self.0 = None;
                }
                let folder = directory(root, owner, true)?;
                if occupied(&folder, &marker)? {
                    return Ok(Value::Null);
                }
                let ticket = Uuid::new_v4().to_string();
                // Windows closes the handle even if the UI dies halfway through.
                let file = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .read(true)
                    .share_mode(0)
                    .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
                    .open(folder.join(format!(".{ticket}.partial")))
                    .map_err(|_| SAVE_ERROR)?;
                let response = json!(ticket);
                self.0 = Some(Transfer {
                    epoch,
                    owner,
                    marker,
                    size,
                    kind,
                    ticket,
                    started: Instant::now(),
                    offset: 0,
                    file,
                });
                return Ok(response);
            }
        };
        // A bad operation for the current ticket invalidates that copy. A
        // stale ticket must never tear down the next profile's transfer.
        let mut active = self.0.take_if(|t| &t.ticket == ticket).ok_or(REJECTED)?;
        if matches!(request, Cancel { .. }) {
            return Ok(Value::Null);
        }
        drop(authorize(db, active.epoch, active.owner, &active.marker)?);
        if let Chunk { offset, data, .. } = request {
            active.append(offset, data)?;
            let accepted = active.offset;
            self.0 = Some(active);
            return Ok(json!(accepted));
        }
        active.finish(root, db)
    }
}

/// One classic app instance owns a single temporary upload. Ignore concurrent
/// callers before they can queue expensive decodes or unbounded file writes.
pub(crate) async fn migrate_background(db: Database, root: PathBuf, args: Value) -> Reply {
    static ACTIVE: Mutex<Receiver> = Mutex::new(Receiver(None));
    static AVAILABLE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let permit = AVAILABLE.try_acquire().map_err(|_| REJECTED)?;
    let result = tokio::task::spawn_blocking(move || {
        let _owned = permit;
        ACTIVE
            .lock()
            .map_err(|_| REJECTED)?
            .receive(&root, &db, args)
    })
    .await
    .map_err(|_| REJECTED)??;
    if result.is_string() {
        tokio::spawn(async {
            tokio::time::sleep(TTL).await;
            if let Ok(mut active) = ACTIVE.try_lock() {
                active.expire();
            }
        });
    }
    Ok(result)
}
