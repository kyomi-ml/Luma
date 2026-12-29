//! The native picker produces bindings; SQLite owns the only persistent
//! manifest. Never mount a file until that transaction has been committed.
use crate::{
    BAD_LIST, FILE_ERROR, Files, Job, Reply,
    io::{self, Stamp, path_key},
    mounted, tags,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{ErrorKind, Read, Result as IoResult, Seek, Write},
    path::{Component, Path},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const ROOT_UNAVAILABLE: &str = "Папка недоступна. Подключите диск и повторите проверку.";
const ROOT_LOST: &str = "Папка недоступна. Подключите диск и продолжите проверку.";
const NO_SPACE: &str = "Освободите место для обложек и продолжите проверку.";
const CHANGED: &str =
    "Файлы изменились после проверки. Отмените задачу и просканируйте папку заново.";
const MAX_TRACKS: usize = 250_000;
const MAX_ENTRIES: usize = 1_000_000;

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn music(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "mp3" | "m4a" | "aac" | "wav" | "ogg" | "opus" | "flac" | "webm" | "aif" | "aiff"
    )
}

fn basename(name: &str) -> &str {
    Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
}

fn inside(dir: &Path, path: &Path) -> bool {
    if path.components().any(|c| c == Component::ParentDir) {
        return false;
    }
    let (Ok(dir), Ok(path)) = (std::path::absolute(dir), std::path::absolute(path)) else {
        return false;
    };
    let dir = path_key(&dir.to_string_lossy());
    let path = path_key(&path.to_string_lossy());
    path != dir && Path::new(&path).starts_with(dir)
}

fn audio(path: &Path, root: Option<&Path>) -> IoResult<(File, Stamp)> {
    if !music(path) || root.is_some_and(|root| !inside(root, path)) {
        return Err(ErrorKind::InvalidInput.into());
    }
    let file = io::open(path)?;
    let stamp = Stamp::from(&file)?;
    if stamp.size == 0 {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok((file, stamp))
}

fn hex_digest(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 15)]));
    }
    output
}

fn fingerprint(file: &mut File, job: &Job) -> IoResult<String> {
    let mut sha = Sha256::new();
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        job.check().map_err(|_| ErrorKind::Interrupted)?;
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n]);
    }
    Ok(hex_digest(&sha.finalize()))
}

fn artwork(data: &Path, picture: tags::Picture, job: &Job) -> IoResult<(String, Value)> {
    io::directory(data)?;
    let digest = hex_digest(&Sha256::digest(&picture.data));
    let key = format!("art-{digest}");
    let target = data.join(format!("{key}.{}", picture.ext));
    if io::missing(&target) {
        // Publish a complete file even if two imports extract the same cover.
        let mut part = NamedTempFile::new_in(data)?;
        part.write_all(&picture.data)?;
        part.flush()?;
        job.check().map_err(|_| ErrorKind::Interrupted)?;
        match part.persist_noclobber(&target) {
            Ok(_) => {}
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.error),
        }
    }
    if io::regular(&target)?.len() != picture.data.len() as u64
        || fingerprint(&mut io::open(&target)?, job)? != digest
    {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok((
        format!("nm://app/files/{key}"),
        json!({"key":key, "path":target}),
    ))
}

fn inspect(
    path: &Path,
    root: Option<&Path>,
    data: &Path,
    key: &str,
    repair: bool,
    job: &Job,
) -> IoResult<Value> {
    let (mut file, stamp) = audio(path, root)?;
    let digest = fingerprint(&mut file, job)?;
    let mut record = json!({
        "path":path, "bytes":stamp.size, "modified":io::modified(stamp.modified), "digest":digest
    });
    if !repair {
        file.rewind()?;
        // A manually selected track may have unreadable tags. During a folder
        // import, skip malformed files instead of adding a broken library row.
        let meta = match tags::read(file, path, false, job) {
            Some(m) => m,
            None if root.is_none() => tags::Metadata::default(),
            None => return Err(ErrorKind::InvalidData.into()),
        };
        job.check().map_err(|_| ErrorKind::Interrupted)?;
        let mut fields = meta.fields;
        let cover = if let Some(pic) = meta.picture {
            let (cover, binding) = artwork(data, pic, job)?;
            record["art"] = binding;
            cover
        } else {
            String::new()
        };
        let from_file = !fields.contains_key("title");
        let title = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        fields.entry("title").or_insert_with(|| Value::from(title));
        fields
            .entry("artist")
            .or_insert_with(|| Value::from("Локальный файл"));
        fields.insert("titleFromFile".into(), Value::from(from_file));
        fields.insert("id".into(), Value::from(format!("local-{key}")));
        fields.insert("file".into(), Value::from(key));
        fields.insert("digest".into(), Value::from(digest));
        fields.insert("cover".into(), Value::from(cover));
        fields.insert("format".into(), Value::from(meta.format));
        fields.insert("seconds".into(), Value::from(meta.seconds));
        record["track"] = Value::Object(fields);
    }
    if !stamp.matches(path) {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(record)
}

pub fn pick(kind: &str, paths: &Value, data: &Path, files: &Files, job: &Job) -> Reply {
    let paths = paths
        .as_array()
        .filter(|v| v.len() <= MAX_TRACKS)
        .ok_or(BAD_LIST)?;
    let mut items = Vec::with_capacity(paths.len());
    let mut bindings = Map::new();
    // Build the reverse map only for this selection. Do not retain duplicate
    // path strings for every track throughout the lifetime of the app.
    let mut existing = HashMap::new();
    for path in paths {
        existing.insert(path_key(path.as_str().ok_or(BAD_LIST)?), None);
    }
    {
        let map = files.read().map_err(|_| FILE_ERROR)?;
        for (key, path) in map.iter() {
            if let Some(slot) = existing.get_mut(&path_key(&path.to_string_lossy())) {
                *slot = Some((key.clone(), path.clone()));
            }
        }
    }
    for value in paths {
        job.check()?;
        let name = value.as_str().ok_or(BAD_LIST)?;
        let path = Path::new(name);
        let (key, binding) = existing
            .get(&path_key(name))
            .cloned()
            .flatten()
            .unwrap_or_else(|| (Uuid::new_v4().to_string(), path.to_owned()));
        bindings.insert(key.clone(), json!(binding));
        if kind == "cover" {
            if !matches!(extension(path).as_str(), "png" | "jpg" | "jpeg" | "webp")
                || !io::regular(path).is_ok_and(|s| s.len() > 0)
            {
                return Err(FILE_ERROR.into());
            }
            items.push(Value::from(format!("nm://app/files/{key}")));
            continue;
        }
        let mut record = inspect(path, None, data, &key, false, job).map_err(|e| {
            if e.kind() == ErrorKind::StorageFull {
                NO_SPACE
            } else {
                FILE_ERROR
            }
        })?;
        if let Some(id) = record["art"]["key"].as_str() {
            bindings.insert(id.to_owned(), record["art"]["path"].clone());
        }
        items.push(record["track"].take());
    }
    let mut result = Value::Object(Map::new());
    result["items"] = Value::Array(items);
    result["bindings"] = Value::Object(bindings);
    Ok(result)
}

pub fn read_tags(keys: &Value, files: &Files, job: &Job) -> Reply {
    let keys = keys
        .as_array()
        .filter(|v| v.len() <= 8)
        .ok_or("Некорректный размер группы файлов")?;
    let read = |key: &Value| -> Option<Value> {
        let key = key.as_str()?;
        let path = mounted(files, key)?;
        let (file, before) = audio(&path, None).ok()?;
        let tags = tags::read(file, &path, true, job)?;
        if !before.matches(&path) || mounted(files, key).as_ref() != Some(&path) {
            return None;
        }
        Some(Value::Object(tags.fields))
    };
    let mut result = Vec::with_capacity(keys.len());
    for key in keys {
        job.check()?;
        result.push(read(key).unwrap_or(Value::Null));
    }
    Ok(Value::Array(result))
}

pub fn run(action: &str, work: Value, data: &Path, job: &Job) -> Reply {
    let root = || {
        work["root"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(Path::new)
            .ok_or(BAD_LIST)
    };
    match action {
        "list" => list(root()?, &work["known"], job),
        "scan" => scan(root()?, &work["paths"], work["mode"] == "repair", data, job),
        "compare" => compare(work, job),
        "check" => check(root()?, &work["proposed"], job),
        _ => Err("Неизвестный этап проверки".into()),
    }
}

fn list(root: &Path, known: &Value, job: &Job) -> Reply {
    let mut paths = Vec::new();
    let mut stack = vec![root.to_owned()];
    let mut seen: HashSet<_> = known
        .as_array()
        .ok_or(BAD_LIST)?
        .iter()
        .filter_map(|row| row["path"].as_str().map(path_key))
        .collect();
    let (mut skipped, mut duplicates, mut visited) = (0, 0, 0_usize);
    let mut supplementary = false;
    while let Some(dir) = stack.pop() {
        job.check()?;
        let entries = match io::directory(&dir).and_then(|_| fs::read_dir(&dir)) {
            Ok(entries) => entries,
            Err(_) if dir == root => return Err(ROOT_UNAVAILABLE.into()),
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        for entry in entries {
            job.check()?;
            visited += 1;
            if visited > MAX_ENTRIES {
                return Err("Слишком много объектов. Выберите папку меньшего размера.".into());
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) if dir == root => return Err(ROOT_UNAVAILABLE.into()),
                Err(_) => {
                    skipped += 1;
                    continue;
                }
            };
            let Some(info) = entry.metadata().ok().filter(|info| !io::link(info)) else {
                skipped += 1;
                continue;
            };
            let path = entry.path();
            if info.is_dir() {
                stack.push(path);
            } else if info.is_file() && music(&path) {
                let Ok(path) = path.into_os_string().into_string() else {
                    skipped += 1;
                    continue;
                };
                if !seen.insert(path_key(&path)) {
                    duplicates += 1;
                    continue;
                }
                supplementary |= path.bytes().any(|b| b >= 0xf0);
                paths.push(path);
                if paths.len() > MAX_TRACKS {
                    return Err("Более 250 000 треков. Выберите вложенную папку.".into());
                }
            }
        }
    }
    // Array.sort() in 3.x compares UTF-16 code units, including surrogate pairs.
    drop(seen);
    if supplementary {
        paths.sort_unstable_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    } else {
        paths.sort_unstable();
    }
    let mut report = json!({"skipped":skipped, "duplicates":duplicates});
    report["paths"] = Value::Array(paths.into_iter().map(Value::String).collect());
    Ok(report)
}

fn scan(root: &Path, paths: &Value, repair: bool, data: &Path, job: &Job) -> Reply {
    io::directory(root).map_err(|_| ROOT_LOST)?;
    let paths = paths
        .as_array()
        .filter(|p| p.len() <= MAX_TRACKS)
        .ok_or(BAD_LIST)?;
    let mut records = Vec::with_capacity(paths.len());
    let mut failed = false;
    for name in paths {
        job.check()?;
        let path = Path::new(name.as_str().ok_or(BAD_LIST)?);
        let record = inspect(
            path,
            Some(root),
            data,
            &Uuid::new_v4().to_string(),
            repair,
            job,
        );
        match record {
            Ok(row) => records.push(row),
            Err(e) if e.kind() == ErrorKind::StorageFull => return Err(NO_SPACE.into()),
            Err(_) => {
                job.check()?;
                failed = true;
                records.push(Value::Null);
            }
        }
    }
    if failed {
        io::directory(root).map_err(|_| ROOT_LOST)?;
    }
    Ok(Value::Array(records))
}

fn check(root: &Path, proposed: &Value, job: &Job) -> Reply {
    let verify = |row: &Value| -> Option<bool> {
        let path = Path::new(row["path"].as_str()?);
        let (mut file, stamp) = audio(path, Some(root)).ok()?;
        if row["bytes"] != stamp.size || row["modified"] != io::modified(stamp.modified) {
            return Some(false);
        }
        if let Some(old) = row["old"].as_str().filter(|name| !name.is_empty()) {
            let old = Path::new(old);
            // A moved file must still have the proposed content, even if a
            // replacement preserved both size and modification time.
            return Some(
                io::missing(old)
                    && row["digest"] == fingerprint(&mut file, job).ok()?
                    && stamp.matches(path)
                    && io::missing(old),
            );
        }
        Some(true)
    };
    for row in proposed.as_array().ok_or(BAD_LIST)? {
        job.check()?;
        if verify(row) != Some(true) {
            return Err(CHANGED.into());
        }
    }
    Ok(Value::Bool(true))
}

// Keep only the first slot and a marker for repeated values. This makes the
// matching cost linear, even with 100,000 identical legacy file names.
type Groups = HashMap<String, Option<usize>>;

fn group(groups: &mut Groups, name: String, slot: usize) {
    groups
        .entry(name)
        .and_modify(|s| *s = None)
        .or_insert(Some(slot));
}

fn digest(row: &Value) -> Option<&str> {
    row["digest"].as_str().filter(|s| !s.is_empty())
}

fn compare(mut work: Value, job: &Job) -> Reply {
    let Value::Array(known) = work["known"].take() else {
        return Err(BAD_LIST.into());
    };
    let Value::Array(candidates) = work["candidates"].take() else {
        return Err(BAD_LIST.into());
    };
    let mut on_disk = HashSet::with_capacity(known.len());
    let mut old = Vec::new();
    let (mut old_hashes, mut old_names, mut legacy) =
        (Groups::new(), Groups::new(), HashSet::new());
    for row in known {
        job.check()?;
        let path = row["path"].as_str().ok_or(BAD_LIST)?;
        on_disk.insert(path_key(path));
        if !music(Path::new(path)) || !io::missing(Path::new(path)) {
            continue;
        }
        let name = path_key(basename(path));
        if let Some(hash) = digest(&row) {
            group(&mut old_hashes, hash.to_owned(), old.len());
        } else {
            legacy.insert(name.clone());
        }
        group(&mut old_names, name, old.len());
        old.push(row);
    }
    let mut ambiguous = 0;
    let mut proposed = Vec::new();
    let add = work["mode"] == "add";
    let (mut hashes, mut names, mut available) = (Groups::new(), Groups::new(), Vec::new());
    for row in candidates {
        job.check()?;
        let path = row["path"].as_str().ok_or(BAD_LIST)?;
        if on_disk.contains(&path_key(path)) {
            continue;
        }
        let name = path_key(basename(path));
        if add {
            if digest(&row).is_some_and(|h| old_hashes.contains_key(h)) || legacy.contains(&name) {
                ambiguous += 1;
            } else {
                proposed.push(row);
            }
        } else {
            if let Some(hash) = digest(&row) {
                group(&mut hashes, hash.to_owned(), available.len());
            }
            group(&mut names, name, available.len());
            available.push(row);
        }
    }
    if !add {
        let mut claimed = HashSet::new();
        // Verified hashes take precedence. A legacy name-only match still
        // requires individual confirmation in the UI.
        for verified in [true, false] {
            for row in &old {
                job.check()?;
                if digest(row).is_some() != verified {
                    continue;
                }
                let old_path = row["path"].as_str().ok_or(BAD_LIST)?;
                let from = basename(old_path);
                let (matches, unique) = if let Some(hash) = digest(row) {
                    (hashes.get(hash), old_hashes.get(hash))
                } else {
                    let name = path_key(from);
                    (names.get(&name), old_names.get(&name))
                };
                let Some(slot) = matches else { continue };
                let (Some(slot), Some(Some(_))) = (slot, unique) else {
                    ambiguous += 1;
                    continue;
                };
                let candidate = &mut available[*slot];
                let Some(path) = candidate["path"].as_str() else {
                    ambiguous += 1;
                    continue;
                };
                if !claimed.insert(path.to_owned()) {
                    ambiguous += 1;
                    continue;
                }
                let to = basename(path).to_owned();
                let mut suggestion = candidate.take();
                suggestion["key"] = row["key"].clone();
                suggestion["old"] = Value::from(old_path);
                suggestion["verified"] = Value::from(verified);
                suggestion["from"] = Value::from(from);
                suggestion["to"] = Value::from(to);
                proposed.push(suggestion);
            }
        }
    }
    let mut result = json!({"ambiguous":ambiguous, "missing":old.len()});
    result["proposed"] = Value::Array(proposed);
    Ok(result)
}
