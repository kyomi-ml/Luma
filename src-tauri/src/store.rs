//! The UI imports a copy of the old WebView state once. Never downgrade a newer database.
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
#[cfg(test)]
use std::path::PathBuf;
use std::{fs, path::Path};

pub mod profiles;
#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SCHEMA: &str = include_str!("schema.sql");
const DB: &str = "library.sqlite3";
#[cfg(test)]
const BACKUP: &str = "library-import.sqlite3";
const COLLECTIONS: [&str; 4] = ["queue", "files", "likes", "history"];
const VALUES: &[&str] = &[
    "homeLayout",
    "fileRules",
    "fileTags",
    "fileMatches",
    "trackAppearance",
    "settings",
    "choices",
    "edits",
    "albumEdits",
    "folders",
    "rules",
    "following",
    "news",
    "journal",
    "counts",
    "volume",
    "beforeMute",
    "eq",
    "trackEq",
    "center",
    "repeat",
    "shuffle",
    "queueOrder",
    "searchHistory",
    "lyricEdits",
    "trackNotes",
    "discovery",
    "soundProfiles",
    "soundAnalysis",
];

#[cfg(test)]
#[derive(Default)]
pub struct Store {
    conn: Option<Connection>,
}

fn connect(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
    Ok(c)
}
fn verify(c: &Connection) -> Result<()> {
    let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version != 1
        || c.query_row("SELECT version FROM migrations WHERE version=1", [], |r| {
            r.get::<_, i64>(0)
        })? != 1
    {
        return Err("unsupported database".into());
    }
    let integrity: String = c.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if integrity != "ok" || c.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err("integrity check failed".into());
    }
    Ok(())
}

fn read_paths(c: &Connection) -> Result<Value> {
    let mut paths = json!({});
    let mut query = c.prepare("SELECT file_key,path FROM file_locations")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        paths[row.get::<_, String>(0)?] = Value::String(row.get(1)?);
    }
    Ok(paths)
}
#[cfg(test)]
fn add_paths(c: &Connection, paths: &Value) -> Result<()> {
    let mut stmt = c.prepare(
        "INSERT INTO file_locations(file_key,path) VALUES (?,?) ON CONFLICT(file_key) DO NOTHING",
    )?;
    for (key, value) in paths.as_object().ok_or("invalid file map")? {
        let path = value.as_str().ok_or("invalid file path")?;
        if stmt.execute(params![key, path])? == 0
            && c.query_row(
                "SELECT path FROM file_locations WHERE file_key=?",
                [key],
                |r| r.get::<_, String>(0),
            )? != path
        {
            return Err("conflicting file key".into());
        }
    }
    Ok(())
}

// Store each distinct representation once. Equal IDs may refer to different pinned edits.
fn replace_rows(c: &Connection, name: &str, metadata: &Value, tracks: &Value) -> Result<()> {
    let tracks = tracks.as_array().ok_or("missing track list")?;
    c.execute("INSERT INTO collections(name,metadata) VALUES(?,?) ON CONFLICT(name) DO UPDATE SET metadata=excluded.metadata",params![name,metadata.to_string()])?;
    // Keep occurrence IDs on reordering, even if a song appears more than once.
    let mut previous = std::collections::HashMap::<i64, Vec<i64>>::new();
    {
        let mut stmt =
            c.prepare("SELECT id,track FROM entries WHERE collection=? ORDER BY slot DESC")?;
        let mut rows = stmt.query([name])?;
        while let Some(row) = rows.next()? {
            previous.entry(row.get(1)?).or_default().push(row.get(0)?);
        }
    }
    let offset = i64::try_from(tracks.len() + previous.values().map(Vec::len).sum::<usize>())?;
    c.execute(
        "UPDATE entries SET slot=slot+? WHERE collection=?",
        params![offset, name],
    )?;
    write_rows(c, name, 0, tracks, &mut previous)?;
    c.execute(
        "DELETE FROM entries WHERE collection=? AND slot>=?",
        params![name, offset],
    )?;
    Ok(())
}

fn write_rows(
    c: &Connection,
    name: &str,
    start: usize,
    tracks: &[Value],
    previous: &mut std::collections::HashMap<i64, Vec<i64>>,
) -> Result<()> {
    let mut lookup = c.prepare_cached("SELECT id FROM tracks WHERE source_key=? AND payload=?")?;
    let mut save = c.prepare_cached("INSERT INTO tracks(source_key,payload) VALUES(?,?)")?;
    let mut insert =
        c.prepare_cached("INSERT INTO entries(collection,slot,track) VALUES(?,?,?)")?;
    let mut move_item = c.prepare_cached("UPDATE entries SET slot=? WHERE id=?")?;
    for (slot, t) in tracks.iter().enumerate() {
        let slot = i64::try_from(start + slot)?;
        if !t.is_object() {
            return Err("invalid track".into());
        }
        let key = t["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| t["id"].to_string());
        let payload = serde_json::to_string(t)?;
        let track: i64 = match lookup
            .query_row(params![key, payload], |r| r.get(0))
            .optional()?
        {
            Some(id) => id,
            None => save.insert(params![key, payload])?,
        };
        if let Some(id) = previous.get_mut(&track).and_then(Vec::pop) {
            move_item.execute(params![slot, id])?;
        } else {
            insert.execute(params![name, slot, track])?;
        }
    }
    Ok(())
}
fn get_rows(c: &Connection, name: &str) -> Result<Value> {
    let mut stmt=c.prepare_cached("SELECT t.payload FROM entries e JOIN tracks t ON e.track=t.id WHERE collection=? ORDER BY slot")?;
    let mut rows = stmt.query([name])?;
    let mut tracks = Vec::new();
    while let Some(row) = rows.next()? {
        tracks.push(serde_json::from_slice::<Value>(
            row.get_ref(0)?.as_bytes()?,
        )?);
    }
    Ok(Value::Array(tracks))
}

fn read_state(c: &Connection) -> Result<Value> {
    let mut result = json!({});
    // User artwork is served by key on demand, never reloaded as UI state.
    let mut stmt =
        c.prepare("SELECT key,value FROM profile_values WHERE key NOT GLOB 'cover:*'")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        // Keep retired fields on disk for backups without returning them to the UI.
        let key = r.get::<_, String>(0)?;
        if VALUES.contains(&key.as_str()) {
            result[key] = serde_json::from_slice(r.get_ref(1)?.as_bytes()?)?;
        }
    }
    for name in COLLECTIONS {
        result[name] = get_rows(c, name)?;
    }
    result["lists"] = read_playlists(c)?;
    let (slot,point):(Option<i64>,String)=c.query_row("SELECT e.slot,p.resume FROM playback p LEFT JOIN entries e ON p.current_id=e.id WHERE singleton=1",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    result["position"] = json!(slot.unwrap_or(0));
    result["resume"] = serde_json::from_str(&point)?;
    Ok(result)
}
fn read_playlists(c: &Connection) -> Result<Value> {
    let mut lists = Vec::new();
    let mut stmt =
        c.prepare("SELECT name,metadata FROM collections WHERE name LIKE 'list:%' ORDER BY name")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let mut meta: Value = serde_json::from_slice(row.get_ref(1)?.as_bytes()?)?;
        meta["tracks"] = get_rows(c, row.get_ref(0)?.as_str()?)?;
        lists.push(meta);
    }
    Ok(Value::Array(lists))
}
fn save_playback(c: &Connection, slot: i64, point: &Value) -> Result<()> {
    let entry: Option<i64> = c
        .query_row(
            "SELECT id FROM entries WHERE collection='queue' AND slot=?",
            [slot],
            |r| r.get(0),
        )
        .optional()?;
    if entry.is_none()
        && (slot != 0
            || !point.is_null()
            || c.prepare("SELECT 1 FROM entries WHERE collection='queue'")?
                .exists([])?)
    {
        return Err("invalid position".into());
    }
    if !point.is_null()
        && (!point["time"].as_f64().is_some_and(|s| s >= 0.) || point["id"].is_null())
    {
        return Err("invalid resume point".into());
    }
    c.execute("INSERT INTO playback(singleton,current_id,resume) VALUES(1,?,?) ON CONFLICT(singleton) DO UPDATE SET current_id=excluded.current_id,resume=excluded.resume",params![entry,point.to_string()])?;
    Ok(())
}
fn apply(c: &Connection, state: &Value) -> Result<()> {
    let fields = state.as_object().ok_or("invalid patch")?;
    apply_fields(c, &fields.iter().map(|(k, v)| (k.as_str(), v)).collect())
}
fn apply_fields(c: &Connection, fields: &std::collections::BTreeMap<&str, &Value>) -> Result<()> {
    let mut prune = false;
    if fields.get("clearListening").is_some_and(|v| **v == true) {
        c.execute("DELETE FROM play_events", [])?;
    }
    for (&key, &value) in fields {
        match key {
            "lists" => {
                c.execute("DELETE FROM collections WHERE name LIKE 'list:%'", [])?;
                for (n, item) in value
                    .as_array()
                    .ok_or("invalid playlists")?
                    .iter()
                    .enumerate()
                {
                    let obj = item.as_object().ok_or("invalid list")?;
                    let items = obj.get("tracks").ok_or("invalid list")?;
                    let meta = obj
                        .iter()
                        .filter(|(k, _)| k.as_str() != "tracks")
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    replace_rows(c, &format!("list:{n:012}"), &Value::Object(meta), items)?;
                }
                prune = true;
            }
            name if COLLECTIONS.contains(&name) => {
                replace_rows(c, name, &Value::Null, value)?;
                prune = true;
            }
            "position" | "resume" | "clearListening" => {}
            "listening" => {
                for (id, interval) in value.as_object().ok_or("invalid intervals")? {
                    let event = interval["id"].as_str().ok_or("missing event")?;
                    let track = interval["track"].as_str().ok_or("missing track")?;
                    let source = interval["source"].as_str().ok_or("missing source")?;
                    let started = interval["started"].as_i64().ok_or("invalid event time")?;
                    let at = interval["at"].as_i64().ok_or("invalid time")?;
                    let played = interval["played"].as_i64().ok_or("invalid duration")?;
                    c.execute(
                        "INSERT INTO play_events(id,track_key,source,started_ms)
                        VALUES(?,?,?,?) ON CONFLICT(id) DO NOTHING",
                        params![event, track, source, started],
                    )?;
                    c.execute("INSERT INTO listen_intervals(id,event_id,started_ms,played_ms)
                        VALUES(?,?,?,?) ON CONFLICT(id) DO UPDATE SET played_ms=max(played_ms,excluded.played_ms)
                        WHERE event_id=excluded.event_id", params![id,event,at,played])?;
                }
            }
            name if VALUES.contains(&name) => {
                c.execute("INSERT INTO profile_values(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,value.to_string()])?;
            }
            _ => return Err("unknown setting".into()),
        }
    }
    if ["queue", "position", "resume"]
        .iter()
        .any(|k| fields.contains_key(*k))
    {
        let slot = fields
            .get("position")
            .and_then(|v| v.as_u64())
            .ok_or("missing position")?;
        save_playback(
            c,
            i64::try_from(slot)?,
            fields.get("resume").copied().unwrap_or(&Value::Null),
        )?;
    }
    if prune {
        c.execute(
            "DELETE FROM tracks WHERE NOT EXISTS (SELECT 1 FROM entries WHERE track=tracks.id)",
            [],
        )?;
    }
    Ok(())
}

#[cfg(test)]
fn import(dir: &Path, mut state: Value) -> Result<Connection> {
    let legacy = dir.join("files.json");
    let paths: Value = if legacy.try_exists()? {
        serde_json::from_slice(&fs::read(legacy)?)?
    } else {
        json!({})
    };
    let staged = dir.join("library-staging.sqlite3");
    // Only this process writes the profile. SQLite recovers an interrupted batch on open.
    let mut c = connect(&staged)?;
    if !matches!(
        c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
        0 | 1
    ) {
        return Err("unsupported staging database".into());
    }
    for key in ["files", "queue", "history", "likes", "lists"] {
        if state.get(key).is_none() {
            state[key] = json!([]);
        }
    }
    if state.get("position").is_none() {
        state["position"] = json!(0);
    }
    if state.get("resume").is_none() {
        state["resume"] = Value::Null;
    }
    let tx = c.transaction()?;
    tx.execute_batch(SCHEMA)?;
    tx.execute_batch(
        "DELETE FROM migrations; DELETE FROM playback; DELETE FROM profile_values;
        DELETE FROM file_locations; DELETE FROM collections WHERE name LIKE 'list:%';",
    )?;
    for name in COLLECTIONS {
        tx.execute(
            "INSERT OR IGNORE INTO collections(name,metadata) VALUES(?, 'null')",
            [name],
        )?;
    }
    tx.commit()?;
    // Only the staging database is visible to the importer. Each contiguous prefix is a checkpoint.
    // If the previous version ran in between attempts, compare the prefix before reusing its slots.
    for name in COLLECTIONS {
        let items = state[name].as_array().ok_or("invalid collection")?;
        let completed = get_rows(&c, name)?;
        let prefix = completed.as_array().ok_or("invalid checkpoint")?;
        let mut start = if items.starts_with(prefix) {
            prefix.len()
        } else {
            c.execute("DELETE FROM entries WHERE collection=?", [name])?;
            0
        };
        for batch in items[start..].chunks(4096) {
            let tx = c.transaction()?;
            write_rows(&tx, name, start, batch, &mut Default::default())?;
            tx.commit()?;
            start += batch.len();
        }
    }
    let mut remainder = json!({});
    for (key, value) in state.as_object().ok_or("invalid import")? {
        if !COLLECTIONS.contains(&key.as_str()) {
            remainder[key] = value.clone();
        }
    }
    let tx = c.transaction()?;
    add_paths(&tx, &paths)?;
    apply(&tx, &remainder)?;
    tx.execute("INSERT INTO migrations(version) VALUES(1)", [])?;
    if read_state(&tx)? != state || read_paths(&tx)? != paths {
        return Err("migration comparison failed".into());
    }
    tx.commit()?;
    verify(&c)?;
    let backup = dir.join(BACKUP);
    if backup.try_exists()? {
        // A crash between publishing the backup and the database must never substitute older data.
        let check = connect(&backup)?;
        verify(&check)?;
        if read_state(&check)? != state || read_paths(&check)? != paths {
            return Err("previous backup differs".into());
        }
    } else {
        let pending = dir.join("library-import.tmp");
        if pending.try_exists()? {
            fs::remove_file(&pending)?;
        }
        c.execute(
            "VACUUM INTO ?",
            [pending.to_str().ok_or("bad backup path")?],
        )?;
        let check = connect(&pending)?;
        verify(&check)?;
        if read_state(&check)? != state || read_paths(&check)? != paths {
            return Err("backup comparison failed".into());
        }
        drop(check);
        fs::rename(pending, backup)?;
    }
    drop(c);
    fs::rename(staged, dir.join(DB))?;
    connect(&dir.join(DB))
}

#[cfg(test)]
impl Store {
    fn open(&mut self, dir: &Path) -> Result<Option<&mut Connection>> {
        let path: PathBuf = dir.join(DB);
        if self.conn.is_none() && path.try_exists()? {
            let c = connect(&path)?;
            verify(&c)?;
            self.conn = Some(c);
        }
        Ok(self.conn.as_mut())
    }
    pub fn run(&mut self, dir: &Path, cmd: &str, patch: Value) -> Result<Value> {
        if self.open(dir)?.is_none() {
            if cmd == "storageRead" {
                return Ok(Value::Null);
            }
            if cmd != "storageImport" || !patch.is_object() {
                return Err("missing database".into());
            }
            self.conn = Some(import(dir, patch)?);
            return read_state(self.conn.as_ref().ok_or("missing database")?);
        }
        let c = self.conn.as_mut().ok_or("missing database")?;
        match cmd {
            "storageImport" | "storageRead" => read_state(c),
            "mount" => read_paths(c),
            "bind" | "storageWrite" => {
                let tx = c.transaction()?;
                if cmd == "bind" {
                    add_paths(&tx, &patch)?
                } else {
                    apply(&tx, &patch)?;
                }
                tx.commit()?;
                Ok(Value::Null)
            }
            _ => Err("invalid operation".into()),
        }
    }
}
