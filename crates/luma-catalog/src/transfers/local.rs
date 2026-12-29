//! Resolve opaque mounted keys. A request never supplies an upload path.
//! On Windows, the same deny-write handle spans hashing and transmission.
use super::{CHANGED_FILE, OWNER, PARAMS};
use crate::{
    Api, Result,
    model::{id_text, present, text},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, Metadata, OpenOptions},
    io::{Read, Seek},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

const MAX_SIZE: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 50_000;
const LIMIT: &str = "Выберите плейлист до 50 000 записей";
const CONTEXT: &str = "Для экспорта войдите в Яндекс и выберите свои записи";
const MISSING: &str = "Файл потерян";

pub(super) fn allowed(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "mp3" | "wav" | "flac" | "m4a" | "ogg" | "opus" | "aac" | "webm"
    )
}
fn regular(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    meta.file_type().is_file()
}
fn nanos(value: std::io::Result<SystemTime>) -> u128 {
    value
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or_default()
}
#[derive(Clone)]
struct Info {
    len: u64,
    modified: u128,
    created: u128,
}
impl Info {
    fn new(meta: &Metadata) -> std::result::Result<Self, &'static str> {
        if !regular(meta) {
            return Err("missing");
        }
        if !(1..=MAX_SIZE).contains(&meta.len()) {
            return Err("format");
        }
        Ok(Self {
            len: meta.len(),
            modified: nanos(meta.modified()),
            created: nanos(meta.created()),
        })
    }
    fn check(path: &Path) -> std::result::Result<Self, &'static str> {
        if !allowed(path) {
            return Err("format");
        }
        Self::new(&fs::symlink_metadata(path).map_err(|_| "missing")?)
    }
    fn ms(&self) -> f64 {
        self.modified as f64 / 1_000_000.0
    }
    fn stamp(&self, path: &Path) -> String {
        let mut hash = Sha256::new();
        hash.update(path.as_os_str().as_encoded_bytes());
        hash.update(self.len.to_be_bytes());
        hash.update(self.modified.to_be_bytes());
        hash.update(self.created.to_be_bytes());
        crate::hex(&hash.finalize())
    }
}

pub(super) struct Source {
    pub key: String,
    pub path: PathBuf,
    pub file: tokio::fs::File,
    pub size: u64,
    pub modified: f64,
    pub stamp: String,
    pub digest: String,
}
impl Source {
    fn open(key: String, path: PathBuf, hash: bool, cancel: CancellationToken) -> Result<Self> {
        if !path.is_absolute() || !allowed(&path) || cancel.is_cancelled() {
            return Err(OWNER.into());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
            options
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let mut file = options.open(&path).map_err(|_| MISSING)?;
        let info = Info::new(&file.metadata().map_err(|_| MISSING)?)
            .map_err(|_| "Размер файла должен быть не больше 1 ГиБ.")?;
        let stamp = info.stamp(&path);
        if Info::check(&path).map_err(|_| MISSING)?.stamp(&path) != stamp {
            return Err(CHANGED_FILE.into());
        }
        let digest = if hash {
            let mut sha = Sha256::new();
            let mut bytes = vec![0u8; 256 * 1024];
            let mut total = 0u64;
            loop {
                if cancel.is_cancelled() {
                    return Err(CHANGED_FILE.into());
                }
                let n = file.read(&mut bytes).map_err(|_| MISSING)?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                if total > info.len {
                    return Err(CHANGED_FILE.into());
                }
                sha.update(&bytes[..n]);
            }
            if total != info.len || Info::check(&path).map_err(|_| MISSING)?.stamp(&path) != stamp {
                return Err(CHANGED_FILE.into());
            }
            file.rewind().map_err(|_| MISSING)?;
            crate::hex(&sha.finalize())
        } else {
            String::new()
        };
        Ok(Self {
            key,
            path,
            file: tokio::fs::File::from_std(file),
            size: info.len,
            modified: info.ms(),
            stamp,
            digest,
        })
    }
}

#[derive(Default)]
pub(super) struct Plan {
    pub ready: Vec<usize>,
    pub local: Vec<usize>,
    pub stamps: HashMap<usize, String>,
    excluded: HashMap<&'static str, usize>,
    bytes: u64,
}
impl Plan {
    fn skip(&mut self, issue: &'static str) {
        *self.excluded.entry(issue).or_default() += 1;
    }
}
impl Api<'_> {
    pub(super) fn path(&self, key: &str) -> Option<PathBuf> {
        self.core
            .files
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
    }
    pub(super) async fn source(
        &self,
        key: &str,
        path: PathBuf,
        hash: bool,
        cancel: CancellationToken,
    ) -> Result<Source> {
        let key = key.to_owned();
        spawn_blocking(move || Source::open(key, path, hash, cancel))
            .await
            .map_err(|_| MISSING)?
    }
    pub(super) async fn sizes(
        &self,
        context: &Value,
        q: &Value,
        stop: CancellationToken,
    ) -> Result<Value> {
        let owned: HashSet<_> = context["keys"]
            .as_array()
            .ok_or(PARAMS)?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let keys = q["keys"]
            .as_array()
            .filter(|v| v.len() <= 100_000)
            .ok_or(PARAMS)?;
        let mut seen = HashSet::new();
        let files = keys
            .iter()
            .filter_map(Value::as_str)
            .filter(|k| owned.contains(k) && seen.insert(*k))
            .map(|k| (k.to_owned(), self.path(k)))
            .collect::<Vec<_>>();
        spawn_blocking(move || {
            let mut out = Vec::with_capacity(files.len());
            for (key, path) in files {
                if stop.is_cancelled() {
                    return Err(PARAMS.into());
                }
                let info = path.as_deref().ok_or("missing").and_then(Info::check);
                out.push(match info {
                    Ok(i) => json!({"key":key,"size":i.len,"modified":i.ms()}),
                    Err(issue) => json!({"key":key,"issue":issue}),
                });
            }
            Ok(Value::Array(out))
        })
        .await
        .map_err(|_| PARAMS)?
    }

    pub(super) async fn plan(&self, items: &Value, context: &Value) -> Result<Plan> {
        let who = self.session.uid().map_err(|_| CONTEXT)?;
        if context["uid"] != who {
            return Err(CONTEXT.into());
        }
        let owned: HashSet<_> = context["keys"]
            .as_array()
            .ok_or(CONTEXT)?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let items = items
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= MAX_ENTRIES)
            .ok_or(LIMIT)?;
        let mut plan = Plan::default();
        let mut pending = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if !item.is_object() || present(&item["unavailable"]) {
                plan.skip("unavailable");
            } else if present(&item["external"])
                || present(&item["audio"])
                || text(&item["file"]).starts_with("cloud-")
            {
                plan.skip("external");
            } else if !present(&item["file"]) {
                let numeric = |id: &Value| crate::model::digits(&id_text(id), 18);
                if numeric(&item["id"]) && numeric(&item["albumId"]) {
                    plan.ready.push(index);
                } else {
                    plan.skip("invalid");
                }
            } else if let Some(key) = item["file"].as_str().filter(|k| owned.contains(k)) {
                if let Some(path) = self.path(key) {
                    pending.push((index, path));
                } else {
                    plan.skip("missing");
                }
            } else {
                plan.skip("owner");
            }
        }
        if pending.is_empty() {
            return Ok(plan);
        }
        let stop = self.session.stop.child_token();
        let _guard = stop.clone().drop_guard();
        spawn_blocking(move || {
            let mut cache = HashMap::new();
            for (index, path) in pending {
                if stop.is_cancelled() {
                    return Err(CONTEXT.into());
                }
                let info = cache
                    .entry(path.clone())
                    .or_insert_with(|| Info::check(&path));
                match info {
                    Ok(i) => {
                        plan.local.push(index);
                        plan.bytes += i.len;
                        plan.stamps.insert(index, i.stamp(&path));
                    }
                    Err(reason) => plan.skip(reason),
                }
            }
            Ok(plan)
        })
        .await
        .map_err(|_| PARAMS)?
    }
    pub async fn preview(&self, items: &Value, context: &Value) -> Result<Value> {
        let p = self.plan(items, context).await?;
        Ok(
            json!({"ready":p.ready,"local":p.local,"stamps":p.stamps,"bytes":p.bytes,"excluded":p.excluded}),
        )
    }
}
