//! Offline downloads from earlier releases remain read-only. Only the two
//! catalog files may ever be offered for deletion, after a one-use preview.
use crate::{
    FILE_ERROR, Job, Reply,
    io::{self, Stamp},
};
use serde::de::{Deserializer, SeqAccess, Visitor};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fmt, fs,
    io::{BufReader, ErrorKind, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime},
};
use uuid::Uuid;

const FORMATS: &[&str] = &["mp3", "flac", "m4a", "wav", "ogg", "aac", "webm", "audio"];
const OFFLINE_ERROR: &str = "Проверьте папку офлайн-копий.";
const DATA_ERROR: &str = "Проверьте папку приложения.";
const CHANGED: &str = "Сменился профиль.";
const RECALCULATE: &str = "Обновите расчёт перед очисткой.";
const CATALOG: &str = "versions.json";
const DRAFT: &str = "versions.json.new";
const MAX_AGE: Duration = Duration::from_secs(86_400);
type Allowed = BTreeMap<&'static str, Stamp>;

struct Preview {
    uid: String,
    token: String,
    expires: Instant,
    allowed: Allowed,
}

#[derive(Default)]
pub struct Owner {
    uid: String,
    generation: u64,
    preview: Option<Preview>,
}

impl Owner {
    pub fn set(&mut self, uid: Option<&str>) {
        let uid = uid.unwrap_or_default();
        if self.generation == 0 || self.uid != uid {
            self.uid = uid.to_owned();
            self.generation += 1;
            self.preview = None;
        }
    }
}

pub struct Session {
    owner: Arc<Mutex<Owner>>,
    generation: u64,
    pub uid: String,
}

impl Session {
    pub fn new(owner: Arc<Mutex<Owner>>, uid: Option<&str>) -> Result<Self, String> {
        let generation = owner.lock().map_err(|_| CHANGED)?.generation;
        let session = Self {
            owner,
            generation,
            uid: uid.unwrap_or_default().into(),
        };
        session.current()?;
        Ok(session)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Owner>, String> {
        let state = self.owner.lock().map_err(|_| CHANGED)?;
        if state.generation != self.generation || (state.generation != 0 && state.uid != self.uid) {
            return Err(CHANGED.into());
        }
        Ok(state)
    }

    pub fn current(&self) -> Result<(), String> {
        drop(self.lock()?);
        Ok(())
    }

    pub fn copies(&self, data: &Path, job: &Job) -> Reply {
        let Some(dir) = saved_folder(data, &self.uid).ok().flatten() else {
            return Ok(json!([]));
        };
        let mut copies = BTreeMap::new();
        visit(&dir, job, |name, _| {
            if let Some((id, _)) = copy_name(name) {
                copies.insert(id.to_owned(), json!({"id":id}));
            }
        })?;
        // Never allow a broken index to hide an actual download or invent one.
        if !copies.is_empty()
            && let Some(labels) = labels(&dir, &copies, job)
        {
            copies.extend(labels);
        }
        if self.current().is_err() {
            return Ok(json!([]));
        }
        Ok(Value::Array(copies.into_values().collect()))
    }

    pub fn report(&self, data: &Path, pinned: bool, job: &Job) -> Reply {
        let (allowed, mut report) = summary(data, &self.uid, pinned, job)?;
        let token = Uuid::new_v4().to_string();
        report["token"] = Value::String(token.clone());
        self.lock()?.preview = Some(Preview {
            uid: self.uid.clone(),
            token,
            allowed,
            expires: Instant::now() + Duration::from_secs(300),
        });
        Ok(report)
    }

    pub fn clear(&self, data: &Path, token: &str, pinned: bool, job: &Job) -> Reply {
        let preview = self
            .lock()?
            .preview
            .take()
            .filter(|p| p.uid == self.uid && p.token == token && p.expires >= Instant::now())
            .ok_or(RECALCULATE)?;
        let (allowed, _) = summary(data, &self.uid, pinned, job)?;
        let mut kept = 0;
        let mut freed = 0;
        for (name, stamp) in preview.allowed {
            job.check()?;
            // Hold the profile guard only for the final identity check and
            // deletion. There are at most two application-owned catalog files.
            let _guard = self.lock()?;
            if allowed.get(name) == Some(&stamp)
                && io::remove_if_same(&data.join(name), &stamp).is_ok()
            {
                freed += stamp.size;
            } else {
                kept += 1;
            }
        }
        let mut report = self.report(data, pinned, job)?;
        report["freed"] = Value::from(freed);
        report["kept"] = Value::from(kept);
        Ok(report)
    }
}

pub fn valid_uid(uid: &str) -> bool {
    (1..=32).contains(&uid.len()) && uid.bytes().all(|c| c.is_ascii_digit())
}

fn saved_folder(data: &Path, uid: &str) -> Result<Option<PathBuf>, String> {
    if !valid_uid(uid) {
        return Ok(None);
    }
    let dir = data.join("cloud-v1").join(uid);
    match io::directory(&dir) {
        Ok(()) => Ok(Some(dir)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(OFFLINE_ERROR.into()),
    }
}

fn copy_name(name: &str) -> Option<(&str, &str)> {
    let (digest, ext) = name.split_once('.')?;
    (io::digest_id(digest) && FORMATS.contains(&ext)).then_some((digest, ext))
}

pub fn saved_copy(data: &Path, uid: &str, digest: &str) -> Option<PathBuf> {
    let dir = saved_folder(data, uid).ok()??;
    for ext in FORMATS {
        let path = dir.join(format!("{digest}.{ext}"));
        if io::exact_name(&path) {
            return Some(path);
        }
    }
    None
}

// Enumerate only regular files in this directory. DirEntry::metadata does
// not follow symlinks. Junctions and other reparse points are excluded too.
fn visit(dir: &Path, job: &Job, mut f: impl FnMut(&str, u64)) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|_| FILE_ERROR)? {
        job.check()?;
        let entry = entry.map_err(|_| FILE_ERROR)?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let info = match entry.metadata() {
            Ok(info) => info,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => return Err(FILE_ERROR.into()),
        };
        if info.is_file() && !io::link(&info) {
            f(name, info.len());
        }
    }
    Ok(())
}

fn label(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| {
        s.len() <= 2048
            && s.encode_utf16().count() <= 512
            && !s.bytes().any(|b| b <= 0x1f || b == 0x7f)
    })
}

fn sanitized(row: &Value, copies: &BTreeMap<String, Value>) -> Option<(String, Value)> {
    let id = row
        .get("id")?
        .as_str()
        .filter(|id| copies.contains_key(*id))?;
    let title = label(row.get("title")?).filter(|s| !s.trim().is_empty())?;
    let artist = match row.get("artist") {
        Some(v) => label(v)?,
        None => "",
    };
    let seconds = row.get("seconds").cloned().unwrap_or(Value::from(0));
    if !(0.0..=604_800.0).contains(&seconds.as_f64()?) {
        return None;
    }
    Some((
        id.to_owned(),
        json!({ "id": id, "title": title, "artist": artist, "seconds": seconds }),
    ))
}

// Deserialize one row at a time. A legacy index can be 64 MiB with hundreds
// of thousands of remote-only tracks. Keep only labels for verified copies.
struct Labels<'a>(&'a BTreeMap<String, Value>, &'a Job);

impl<'de> Visitor<'de> for Labels<'_> {
    type Value = BTreeMap<String, Value>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("список записей")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        use serde::de::Error;
        let mut labels = BTreeMap::new();
        let mut count = 0;
        while let Some(row) = seq.next_element::<Value>()? {
            count += 1;
            if count > 300_000 || self.1.check().is_err() {
                return Err(A::Error::custom("Проверка прервана."));
            }
            if let Some((id, metadata)) = sanitized(&row, self.0) {
                labels.insert(id, metadata);
            }
        }
        Ok(labels)
    }
}

fn labels(
    dir: &Path,
    copies: &BTreeMap<String, Value>,
    job: &Job,
) -> Option<BTreeMap<String, Value>> {
    let path = dir.join("index.json");
    let file = io::open(&path).ok()?;
    let stamp = Stamp::from(&file).ok()?;
    if stamp.links != 1 || !(1..=64 * 1024 * 1024).contains(&stamp.size) {
        return None;
    }
    let mut de = serde_json::Deserializer::from_reader(BufReader::new(file.take(stamp.size)));
    let labels = de.deserialize_seq(Labels(copies, job)).ok()?;
    de.end().ok()?;
    stamp.matches(&path).then_some(labels)
}

fn summary(data: &Path, uid: &str, pinned: bool, job: &Job) -> Result<(Allowed, Value), String> {
    io::directory(data).map_err(|_| DATA_ERROR)?;
    let (mut copies, mut partials, mut copy_count, mut partial_count) = (0_u64, 0_u64, 0, 0);
    if let Some(dir) = saved_folder(data, uid)? {
        visit(&dir, job, |name, size| {
            if copy_name(name).is_some() {
                copies = copies.saturating_add(size);
                copy_count += 1;
            } else if name.strip_suffix(".part").is_some_and(io::digest_id) {
                partials = partials.saturating_add(size);
                partial_count += 1;
            }
        })?;
    }
    let (mut covers, mut cover_count) = (0_u64, 0);
    visit(data, job, |name, size| {
        if let Some((id, "jpeg" | "png" | "webp")) =
            name.strip_prefix("art-").and_then(|v| v.split_once('.'))
            && io::digest_id(id)
        {
            covers = covers.saturating_add(size);
            cover_count += 1;
        }
    })?;
    let candidate = |name| {
        io::open(&data.join(name))
            .and_then(|f| Stamp::from(&f))
            .ok()
    };
    let versions = candidate(CATALOG);
    let draft = candidate(DRAFT);
    let catalog = versions.as_ref().map_or(0, |s| s.size);
    let temp = partials.saturating_add(draft.as_ref().map_or(0, |s| s.size));
    let bytes = catalog
        .saturating_add(temp)
        .saturating_add(covers)
        .saturating_add(copies);
    let mut allowed = BTreeMap::new();
    if let Some(versions) = versions
        && !pinned
    {
        if let Some(draft) = draft
            && draft.links == 1
            && SystemTime::now()
                .duration_since(draft.modified)
                .is_ok_and(|age| age > MAX_AGE)
        {
            allowed.insert(DRAFT, draft);
        }
        if versions.links == 1 {
            allowed.insert(CATALOG, versions);
        }
    }
    let reclaim = allowed.values().map(|s| s.size).sum::<u64>();
    Ok((
        allowed,
        json!({
            "copies":copies, "partials":partials, "copyCount":copy_count, "partialCount":partial_count,
            "bytes":bytes, "reclaim":reclaim, "catalog":catalog, "covers":covers,
            "coverCount":cover_count, "temp":temp, "pinned":pinned,
        }),
    ))
}
