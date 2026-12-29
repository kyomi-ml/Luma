//! Native import, metadata, offline files and guarded cache cleanup.
//!
//! Only the native picker and the SQLite scan manifest supply paths. The
//! desktop UI identifies mounted files by opaque key, never by arbitrary path.
mod cache;
mod folders;
mod io;
mod tags;

use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex, RwLock,
    atomic::{AtomicBool, Ordering},
};
use tokio::{sync::Semaphore, task::spawn_blocking};

pub type Files = Arc<RwLock<HashMap<String, PathBuf>>>;
type Reply = Result<Value, String>;
type Cancel = Arc<AtomicBool>;
const CANCELLED: &str = "Проверка отменена.";
const BUSY: &str = "Слишком много задач. Повторите попытку.";
const FILE_ERROR: &str = "Не удалось прочитать файл.";
const BAD_LIST: &str = "Проверьте список файлов.";

#[derive(Clone)]
pub struct Library {
    data: Arc<PathBuf>,
    files: Files,
    jobs: Arc<Mutex<Jobs>>,
    owner: Arc<Mutex<cache::Owner>>,
    pending: Arc<Semaphore>,
    workers: Arc<Semaphore>,
    playback: Arc<Semaphore>,
}

impl Library {
    pub fn new(data: PathBuf, files: Files) -> Self {
        Self {
            data: Arc::new(data),
            files,
            jobs: Arc::default(),
            owner: Arc::default(),
            pending: Arc::new(Semaphore::new(32)),
            workers: Arc::new(Semaphore::new(4)),
            playback: Arc::new(Semaphore::new(8)),
        }
    }

    /// The account observer calls this on login, logout and profile changes.
    pub fn set_account(&self, uid: Option<&str>) {
        self.owner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set(uid);
    }

    /// Resolve a previous download for a trusted account. A seek never scans
    /// the entire index or waits behind a large folder import.
    pub async fn saved_copy(&self, uid: &str, digest: &str) -> Option<PathBuf> {
        if !cache::valid_uid(uid) || !io::digest_id(digest) {
            return None;
        }
        let session = self.session(Some(uid)).ok()?;
        let permit = self.playback.clone().acquire_owned().await.ok()?;
        let digest = digest.to_owned();
        let data = self.data.clone();
        spawn_blocking(move || {
            let _permit = permit;
            session.current().ok()?;
            let path = cache::saved_copy(&data, &session.uid, &digest)?;
            session.current().ok()?;
            Some(path)
        })
        .await
        .ok()
        .flatten()
    }

    fn session(&self, uid: Option<&str>) -> Result<cache::Session, String> {
        cache::Session::new(self.owner.clone(), uid)
    }

    pub async fn call(&self, name: &str, args: &[Value], uid: Option<&str>) -> Reply {
        self.call_owned(name, args.to_vec(), uid).await
    }

    /// Move large folder manifests here to avoid cloning each JSON row.
    pub async fn call_owned(&self, name: &str, args: Vec<Value>, uid: Option<&str>) -> Reply {
        let first = args.first().and_then(Value::as_str);
        match name {
            "__cancelFolder" | "cancelAvailability" => {
                let jobs = self.jobs.lock().map_err(|_| BUSY)?;
                if let Some(id) = first {
                    jobs.cancel(name, id);
                }
                return Ok(Value::Null);
            }
            _ => {}
        }
        let pending = self.pending.clone().try_acquire_owned().map_err(|_| BUSY)?;
        let job = Job::register(&self.jobs, name, &args)?;
        let _on_drop = CancelOnDrop(job.cancel.clone());
        let session = match name {
            "savedCopies" | "cacheReport" | "clearCache" => match self.session(uid) {
                Ok(session) => Some(session),
                Err(_) if name == "savedCopies" => return Ok(Value::Array(Vec::new())),
                Err(e) => return Err(e),
            },
            _ => None,
        };
        let permit = self
            .workers
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| BUSY)?;
        let this = self.clone();
        let name = name.to_owned();
        spawn_blocking(move || {
            let _permits = (pending, permit);
            job.check()?;
            let result = this.dispatch(&name, args, session, &job);
            job.check()?;
            result
        })
        .await
        .map_err(|_| FILE_ERROR)?
    }

    fn dispatch(
        &self,
        name: &str,
        mut args: Vec<Value>,
        session: Option<cache::Session>,
        job: &Job,
    ) -> Reply {
        let arg = |i| args.get(i).unwrap_or(&Value::Null);
        match name {
            "__folder" if args.len() == 2 => {
                let work = args[1].take();
                folders::run(args[0].as_str().ok_or(BAD_LIST)?, work, &self.data, job)
            }
            "pick" => folders::pick(
                arg(0).as_str().ok_or(BAD_LIST)?,
                arg(1),
                &self.data,
                &self.files,
                job,
            ),
            "readCatalogTags" => folders::read_tags(arg(0), &self.files, job),
            "offlineAvailability" => availability(arg(1), &self.files, job),
            "savedCopies" => session.ok_or(FILE_ERROR)?.copies(&self.data, job),
            "cacheReport" => session
                .ok_or(FILE_ERROR)?
                .report(&self.data, arg(0) != false, job),
            "clearCache" => session.ok_or(FILE_ERROR)?.clear(
                &self.data,
                arg(0).as_str().unwrap_or_default(),
                arg(1) != false,
                job,
            ),
            _ => Err("Неизвестная файловая команда.".into()),
        }
    }
}

fn mounted(files: &Files, key: &str) -> Option<PathBuf> {
    files.read().ok()?.get(key).cloned()
}

fn availability(keys: &Value, files: &Files, job: &Job) -> Reply {
    let keys = keys.as_array().ok_or(BAD_LIST)?;
    let mut missing = Vec::new();
    for key in keys {
        job.check()?;
        let key = key.as_str().ok_or(BAD_LIST)?;
        let path = mounted(files, key);
        if !path
            .as_deref()
            .is_some_and(|p| io::regular(p).is_ok_and(|s| s.len() > 0))
        {
            missing.push(Value::from(key));
        }
    }
    Ok(Value::Array(missing))
}

#[derive(Default)]
struct Jobs {
    folders: HashMap<String, Cancel>,
    availability: Option<(String, Cancel)>,
}

impl Jobs {
    fn cancel(&self, name: &str, id: &str) {
        let active = if name == "__cancelFolder" {
            self.folders.get(id)
        } else {
            self.availability
                .as_ref()
                .filter(|(k, _)| k == id)
                .map(|(_, c)| c)
        };
        if let Some(active) = active {
            active.store(true, Ordering::Relaxed);
        }
    }
}

struct CancelOnDrop(Cancel);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct Job {
    jobs: Arc<Mutex<Jobs>>,
    folder: Option<String>,
    cancel: Cancel,
}

impl Job {
    fn register(jobs: &Arc<Mutex<Jobs>>, name: &str, args: &[Value]) -> Result<Self, String> {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut active = jobs.lock().map_err(|_| BUSY)?;
        let mut folder = None;
        if name == "__folder" {
            let id = args.get(1).and_then(|v| v["id"].as_str()).ok_or(BAD_LIST)?;
            if active.folders.contains_key(id) {
                return Err("Проверка уже запущена".into());
            }
            active.folders.insert(id.into(), cancel.clone());
            folder = Some(id.to_owned());
        } else if name == "offlineAvailability" {
            let id = args
                .first()
                .and_then(Value::as_str)
                .filter(|s| s.encode_utf16().count() <= 64)
                .ok_or(BAD_LIST)?;
            let keys = args.get(1).and_then(Value::as_array).ok_or(BAD_LIST)?;
            // Validate before replacing a pending check. The common ASCII
            // short-key case needs no Unicode scan.
            if keys.len() > 100_000
                || keys.iter().any(|v| {
                    v.as_str().is_none_or(|s| {
                        s.is_empty() || (s.len() > 256 && s.encode_utf16().count() > 256)
                    })
                })
            {
                return Err(BAD_LIST.into());
            }
            if let Some((_, previous)) = active.availability.replace((id.into(), cancel.clone())) {
                previous.store(true, Ordering::Relaxed);
            }
        }
        Ok(Self {
            jobs: jobs.clone(),
            folder,
            cancel,
        })
    }

    fn check(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }
}

// A replaced availability check must never unregister its successor.
impl Drop for Job {
    fn drop(&mut self) {
        let mut active = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(id) = self.folder.as_deref() {
            active.folders.remove(id);
        }
        if active
            .availability
            .as_ref()
            .is_some_and(|(_, c)| Arc::ptr_eq(c, &self.cancel))
        {
            active.availability = None;
        }
    }
}
