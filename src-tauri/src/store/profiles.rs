//! Personal SQLite databases share a device index. All cross-database writes use an
//! attached rollback-journal database on the same volume, under the host's single writer.
use super::*;

#[path = "backups.rs"]
mod backups;
#[path = "covers.rs"]
mod covers;
#[path = "library.rs"]
mod library;
#[path = "replay_stats.rs"]
mod replay_stats;
#[path = "search.rs"]
mod search;
pub(crate) use search::SearchJobs;

const DEVICE: &str = "
CREATE TABLE IF NOT EXISTS people(id INTEGER PRIMARY KEY, identity TEXT UNIQUE, name TEXT NOT NULL);
INSERT OR IGNORE INTO people VALUES(1,NULL,'Гость');
CREATE TABLE IF NOT EXISTS device_values(key TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS locations(key TEXT PRIMARY KEY,path TEXT NOT NULL,owner INTEGER REFERENCES people);
CREATE TABLE IF NOT EXISTS published(owner INTEGER REFERENCES people, list TEXT, data TEXT NOT NULL, PRIMARY KEY(owner,list));
CREATE TABLE IF NOT EXISTS transferred(category TEXT PRIMARY KEY, owner INTEGER REFERENCES people);
PRAGMA user_version=1;";
const GROUPS: &[(&str, &[&str])] = &[
    (
        "queue",
        &["queue", "position", "resume", "repeat", "shuffle"],
    ),
    ("history", &["history"]),
    ("statistics", &["journal", "counts"]),
    (
        "collections",
        &["likes", "lists", "folders", "rules", "following", "news"],
    ),
    ("versions", &["choices", "edits", "albumEdits"]),
    (
        "preferences",
        &[
            "settings",
            "eq",
            "trackEq",
            "volume",
            "beforeMute",
            "center",
        ],
    ),
];
const COMMON: &[&str] = &[
    "outputs",
    "pauseDisconnect",
    "keys",
    "keysOn",
    "tray",
    "eco",
    "updates",
    "autoInstall",
    "repo",
    "exclusive",
];
const COUNTERS: [&str; 3] = ["played", "failed", "replaced"];
// Recompute the cached offer once on older installations. The original source
// and the transferred table remain authoritative across application restarts.
const OFFER: &str = "groupsV2";

#[derive(Default)]
pub struct Hub {
    db: Option<Connection>,
    owner: i64,
    epoch: u64,
    online: bool,
    deferred: bool,
}
fn device_value(c: &Connection, key: &str) -> Result<Value> {
    let s: Option<String> = c
        .query_row(
            "SELECT data FROM device.device_values WHERE key=?",
            [key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(serde_json::from_str(s.as_deref().unwrap_or("null"))?)
}
fn put(c: &Connection, key: &str, value: &Value) -> Result<()> {
    if key == "files" {
        search::invalidate(c)?;
    }
    c.execute("INSERT INTO device.device_values(key,data) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET data=excluded.data",params![key,value.to_string()])?;
    Ok(())
}
fn bind(c: &Connection, paths: &Value, owner: Option<i64>) -> Result<()> {
    let mut stmt=c.prepare("INSERT INTO device.locations(key,path,owner) VALUES(?,?,?) ON CONFLICT(key) DO UPDATE SET path=excluded.path WHERE path=excluded.path")?;
    for (key, value) in paths.as_object().ok_or("invalid file map")? {
        if stmt.execute(params![key, value.as_str().ok_or("invalid path")?, owner])? == 0 {
            return Err("conflicting media key".into());
        }
    }
    Ok(())
}
fn state(c: &Connection) -> Result<Value> {
    let mut result = read_state(c)?;
    let files = device_value(c, "files")?;
    if files.is_array() {
        result["files"] = files;
    }
    if let Value::Object(mut common) = device_value(c, "common")? {
        for key in COMMON {
            if let Some(value) = common.remove(*key) {
                result["settings"][*key] = value;
            }
        }
    }
    Ok(result)
}
// Older versions saved endpoint EQ and levels without an owner. Leave that
// data on disk, but never assign it to whichever profile happens to open first.
// The old last output can only lower this profile's initial volume, once.
fn isolate_output_sound(c: &mut Connection) -> Result<()> {
    let tx = c.transaction()?;
    let settings: Option<String> = tx
        .query_row(
            "SELECT value FROM profile_values WHERE key='settings'
         AND json_type(value,'$.outputSound') IS NULL
         AND json_type(value,'$.lastSoundOutput')='text'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(settings) = settings else {
        return Ok(());
    };
    let mut settings: Value = serde_json::from_str(&settings)?;
    let common = device_value(&tx, "common")?;
    if !common["outputSound"].is_object() {
        return Ok(());
    }
    let id = settings["lastSoundOutput"]
        .as_str()
        .ok_or("invalid output")?;
    let mut patch = json!({});
    if let Some(limit) = common["outputSound"][id]["volume"]
        .as_f64()
        .filter(|v| *v > 0. && *v <= 1.)
    {
        for field in ["volume", "beforeMute"] {
            let level: Option<String> = tx
                .query_row(
                    "SELECT value FROM profile_values WHERE key=?",
                    [field],
                    |row| row.get(0),
                )
                .optional()?;
            if level
                .as_deref()
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.25)
                > limit
            {
                patch[field] = json!(limit);
            }
        }
    }
    settings["outputSound"] = json!({});
    patch["settings"] = settings;
    apply(&tx, &patch)?;
    tx.commit()?;
    Ok(())
}
fn update(c: &Connection, owner: i64, patch: Value) -> Result<()> {
    update_shared(c, owner, patch, &Default::default())
}
fn update_shared(
    c: &Connection,
    owner: i64,
    mut patch: Value,
    shared: &luma_ui::SharedFields,
) -> Result<()> {
    let map = patch.as_object_mut().ok_or("invalid patch")?;
    if shared.keys().any(|k| {
        map.contains_key(k)
            || matches!(
                k.as_str(),
                "settings" | "position" | "resume" | "clearListening" | "listening"
            )
    }) {
        return Err("duplicate or invalid column".into());
    }
    let inline_files = map.remove("files");
    if let Some(files) = inline_files
        .as_ref()
        .or_else(|| shared.get("files").map(AsRef::as_ref))
    {
        if !files.is_array() {
            return Err("invalid files".into());
        }
        put(c, "files", files)?;
    }
    if let Some(settings) = map.get_mut("settings") {
        let options = settings.as_object_mut().ok_or("invalid preferences")?;
        let mut common = device_value(c, "common")?;
        for key in COMMON {
            if let Some(v) = options.remove(*key) {
                common[*key] = v;
            }
        }
        if !common.is_null() {
            put(c, "common", &common)?;
        }
    }
    let mut fields = map
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect::<std::collections::BTreeMap<_, _>>();
    fields.extend(
        shared
            .iter()
            .filter(|(k, _)| k.as_str() != "files")
            .map(|(k, v)| (k.as_str(), v.as_ref())),
    );
    if let Some(lists) = fields.get("lists") {
        c.execute("DELETE FROM device.published WHERE owner=?", [owner])?;
        for l in lists.as_array().ok_or("invalid lists")? {
            if l["shared"] == true {
                let key = l["id"].as_str().ok_or("invalid list id")?;
                let item = std::collections::BTreeMap::from([
                    ("id", &l["id"]),
                    ("title", &l["title"]),
                    ("cover", &l["cover"]),
                    ("tracks", &l["tracks"]),
                ]);
                c.execute(
                    "INSERT INTO device.published(owner,list,data) VALUES(?,?,?)",
                    params![owner, key, serde_json::to_string(&item)?],
                )?;
            }
        }
    }
    apply_fields(c, &fields)?;
    if let Some(appearance) = fields.get("trackAppearance") {
        covers::commit(c, appearance)?;
    }
    Ok(())
}
fn available(c: &Connection, old: &Value) -> Result<Value> {
    let mut result = json!({});
    for (group, keys) in GROUPS {
        if c.prepare("SELECT 1 FROM device.transferred WHERE category=?")?
            .exists([group])?
        {
            continue;
        }
        let count = keys
            .iter()
            .map(|k| match &old[*k] {
                Value::Array(a) => a.len(),
                Value::Object(o) => o.len(),
                Value::Null => 0,
                _ => 1,
            })
            .sum::<usize>();
        let total = match *group {
            "queue" => old["queue"].as_array().map_or(0, Vec::len),
            "statistics" => old["journal"].as_array().map_or(0, Vec::len).max(
                COUNTERS
                    .iter()
                    .map(|k| old["counts"][*k].as_u64().unwrap_or(0))
                    .max()
                    .unwrap_or_default() as usize,
            ),
            _ => count,
        };
        if total > 0 {
            result[*group] = json!(total);
        }
    }
    Ok(result)
}
fn transfer(c: &Connection, owner: i64, request: &Value) -> Result<()> {
    let old = device_value(c, "source")?;
    let mut patch = json!({});
    let current = read_state(c)?;
    let groups = request["groups"].as_array().ok_or("select categories")?;
    if groups.iter().any(|g| g == "collections")
        && let Some(lists) = old.get("lists")
        && !lists
            .as_array()
            .is_some_and(|items| items.iter().all(|l| l["tracks"].is_array()))
    {
        return Err("invalid playlist in legacy collections".into());
    }
    if groups.iter().any(|g| g == "statistics")
        && old.get("counts").is_some_and(|counts| !counts.is_object())
    {
        return Err("invalid legacy statistics".into());
    }
    for (group, keys) in GROUPS {
        if !groups.iter().any(|g| g == group) {
            continue;
        }
        if c.execute(
            "INSERT OR IGNORE INTO device.transferred(category,owner) VALUES(?,?)",
            params![group, owner],
        )? == 0
        {
            continue;
        }
        if *group == "queue"
            && current["queue"].as_array().is_some_and(|q| !q.is_empty())
            && request["replace"] != true
        {
            return Err("queue conflict".into());
        }
        for k in *keys {
            let Some(value) = old.get(*k) else { continue };
            let mut merged = value.clone();
            if let Some(extra) = merged.as_array_mut() {
                if *k == "lists" {
                    for item in extra.iter_mut() {
                        item["shared"] = json!(false);
                    }
                }
                if *k != "queue" {
                    let mut items = current[*k].as_array().cloned().unwrap_or_default();
                    if matches!(*k, "likes" | "lists" | "rules" | "folders") {
                        let key = |v: &Value| {
                            if *k == "folders" {
                                v.clone()
                            } else {
                                v["id"].clone()
                            }
                        };
                        let mut seen: std::collections::HashSet<_> =
                            items.iter().map(key).collect();
                        items.extend(extra.drain(..).filter(|v| {
                            let id = key(v);
                            id.is_null() || seen.insert(id)
                        }));
                    } else {
                        items.append(extra);
                    }
                    *extra = items;
                }
            } else if *k == "counts" {
                for key in COUNTERS {
                    merged[key] = json!(
                        merged[key]
                            .as_u64()
                            .unwrap_or(0)
                            .saturating_add(current[*k][key].as_u64().unwrap_or(0))
                    );
                }
            } else if matches!(
                *k,
                "following" | "choices" | "edits" | "albumEdits" | "trackEq"
            ) && let (Some(a), Some(b)) =
                (merged.as_object_mut(), current[*k].as_object())
            {
                a.extend(b.clone());
            }
            patch[*k] = merged;
        }
        if *group == "statistics" {
            c.execute("INSERT OR IGNORE INTO play_events SELECT id,?,track_key,source,started_ms FROM device.old_events",[owner])?;
            c.execute(
                "INSERT OR IGNORE INTO listen_intervals SELECT * FROM device.old_intervals",
                [],
            )?;
        }
        if *group == "history" && current.get("journal").is_none() && patch.get("journal").is_none()
        {
            patch["journal"] = json!([]);
        }
    }
    if request["files"] == true {
        c.execute(
            "UPDATE device.locations SET owner=? WHERE owner IS NULL",
            [owner],
        )?;
    } else if let Some(selected) = request["files"].as_array() {
        for key in selected {
            c.execute(
                "UPDATE device.locations SET owner=? WHERE key=? AND owner IS NULL",
                params![owner, key.as_str().ok_or("bad key")?],
            )?;
        }
    }
    if !patch.as_object().is_some_and(|o| o.is_empty()) {
        update(c, owner, patch)?;
    }
    put(c, OFFER, &available(c, &old)?)
}

fn cased_name_exists(c: &Connection, name: &str) -> Result<bool> {
    let mut q = c.prepare("SELECT name FROM device.people WHERE identity IS NULL")?;
    let key = name.to_lowercase();
    for row in q.query_map([], |r| r.get::<_, String>(0))? {
        if row?.to_lowercase() == key {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Hub {
    fn open(&mut self, legacy: &Path, info: Value) -> Result<Value> {
        let dir = legacy.with_file_name("v6");
        fs::create_dir_all(&dir)?;
        let device = dir.join("device.sqlite3");
        let mut registry = connect(&device)?;
        if registry.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? > 1 {
            return Err("device version".into());
        }
        registry.execute_batch(DEVICE)?;
        let tx = registry.transaction()?;
        let account = &info["account"];
        let uid = account["uid"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| account["uid"].as_u64().map(|v| v.to_string()));
        let online = uid.is_some();
        let owner = if let Some(uid) = uid {
            let name = account["name"].as_str().unwrap_or("Яндекс");
            tx.query_row("INSERT INTO people(identity,name) VALUES(?,?) ON CONFLICT(identity) DO UPDATE SET name=excluded.name RETURNING id",params![uid,name],|r|r.get::<_,i64>(0))?
        } else {
            tx.query_row("SELECT id FROM people WHERE identity IS NULL AND id=CAST((SELECT data FROM device_values WHERE key='local') AS INTEGER)",[],|r|r.get(0)).optional()?.unwrap_or(1)
        };
        tx.commit()?;
        drop(registry);
        let path = dir.join(format!("profile-{owner}.sqlite3"));
        let exists = path.try_exists()?;
        let mut c = connect(&path)?;
        if !exists || c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 0 {
            let tx = c.transaction()?;
            tx.execute_batch(SCHEMA)?;
            tx.execute("INSERT INTO migrations(version) VALUES(1)", [])?;
            save_playback(&tx, 0, &Value::Null)?;
            tx.commit()?;
        }
        verify(&c)?;
        c.execute(
            "ATTACH DATABASE ? AS device",
            [device.to_str().ok_or("bad device path")?],
        )?;
        let fresh = device_value(&c, "prepared")?.is_null();
        let sql = legacy.join(DB);
        let from_sql = fresh && sql.try_exists()?;
        if fresh && !from_sql && !info["snapshot"].is_object() {
            return Ok(json!({"needSnapshot":true}));
        }
        if from_sql {
            let source =
                Connection::open_with_flags(&sql, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            verify(&source)?;
            c.execute(
                "ATTACH DATABASE ? AS prior",
                [sql.to_str().ok_or("legacy path")?],
            )?;
        }
        if fresh {
            let tx = c.transaction()?;
            let (mut original, paths) = if from_sql {
                let source =
                    Connection::open_with_flags(&sql, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                (read_state(&source)?, read_paths(&source)?)
            } else {
                let path = legacy.join("files.json");
                let bindings = if path.try_exists()? {
                    serde_json::from_slice(&fs::read(path)?)?
                } else {
                    json!({})
                };
                (info["snapshot"].clone(), bindings)
            };
            tx.execute_batch(
                "CREATE TABLE device.old_events AS SELECT * FROM main.play_events WHERE 0;
                CREATE TABLE device.old_intervals AS SELECT * FROM main.listen_intervals WHERE 0;",
            )?;
            if from_sql {
                tx.execute_batch(
                    "INSERT INTO device.old_events SELECT * FROM prior.play_events;
                INSERT INTO device.old_intervals SELECT * FROM prior.listen_intervals;",
                )?;
            }
            bind(&tx, &paths, None)?;
            put(&tx, "files", &original["files"].take())?;
            put(&tx, "source", &original)?;
            if device_value(&tx, "source")? != original {
                return Err("import mismatch".into());
            }
            put(&tx, OFFER, &available(&tx, &original)?)?;
            put(&tx, "prepared", &json!(true))?;
            tx.commit()?;
            if from_sql {
                c.execute("DETACH DATABASE prior", [])?;
            }
        }
        isolate_output_sound(&mut c)?;
        self.epoch += 1;
        self.db = Some(c);
        self.owner = owner;
        self.online = online;
        self.summary()
    }

    /// Validate one classic background transfer without materializing the
    /// library. The caller holds the Hub lock until the final file is linked.
    pub(crate) fn matches_material(&self, epoch: u64, owner: i64, marker: &str) -> bool {
        epoch > 0
            && owner > 0
            && self.epoch == epoch
            && self.owner == owner
            && self.db.as_ref().is_some_and(|db| {
                db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM profile_values WHERE key='settings'
                    AND json_type(value,'$.materialId')='text'
                    AND json_extract(value,'$.materialId')=?1)",
                    [marker],
                    |row| row.get::<_, bool>(0),
                )
                .unwrap_or(false)
            })
    }

    fn summary(&self) -> Result<Value> {
        let c = self.db.as_ref().ok_or("closed")?;
        let name: String = c.query_row(
            "SELECT name FROM device.people WHERE id=?",
            [self.owner],
            |r| r.get(0),
        )?;
        let mut people = Vec::new();
        let mut q =
            c.prepare("SELECT id,name FROM device.people WHERE identity IS NULL ORDER BY id")?;
        for row in q.query_map([], |r| {
            Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?}))
        })? {
            people.push(row?)
        }
        let mut shared = Vec::new();
        let mut q=c.prepare("SELECT p.owner,u.name,p.data FROM device.published p JOIN device.people u ON p.owner=u.id WHERE p.owner<>? ORDER BY p.rowid DESC")?;
        let mut rows = q.query([self.owner])?;
        while let Some(row) = rows.next()? {
            let mut item: Value = serde_json::from_str(row.get_ref(2)?.as_str()?)?;
            item["owner"] = json!(row.get::<_, i64>(0)?);
            item["by"] = json!(row.get::<_, String>(1)?);
            shared.push(item);
        }
        let mut unowned = Vec::new();
        let mut q = c.prepare("SELECT key FROM device.locations WHERE owner IS NULL")?;
        for row in q.query_map([], |r| r.get::<_, String>(0))? {
            unowned.push(row?)
        }
        let mut groups = device_value(c, OFFER)?;
        if groups.is_null() {
            groups = available(c, &device_value(c, "source")?)?;
            put(c, OFFER, &groups)?;
        }
        Ok(
            json!({"owner":self.owner,"online":self.online,"name":name,"epoch":self.epoch,
         "people":people,"shared":shared,"groups":groups,"unowned":unowned,"deferred":self.deferred}),
        )
    }
    pub(crate) fn write_snapshot(
        &mut self,
        epoch: u64,
        inline: Value,
        fields: &luma_ui::SharedFields,
    ) -> Result<Value> {
        if self.epoch != epoch || epoch == 0 {
            return Err("obsolete snapshot".into());
        }
        let c = self.db.as_mut().ok_or("profile is closed")?;
        let tx = c.transaction()?;
        update_shared(&tx, self.owner, inline, fields)?;
        tx.commit()?;
        Ok(Value::Null)
    }
    pub fn run(&mut self, legacy: &Path, cmd: &str, mut request: Value) -> Result<Value> {
        if cmd == "profileOpen" {
            return self.open(legacy, request);
        }
        if cmd == "profileInfo" {
            return self.summary();
        }
        if cmd.starts_with("library") {
            return self.library(cmd, &request);
        }
        if cmd.starts_with("backup") {
            return self.backup(legacy, cmd, &request);
        }
        let owner = self.owner;
        let c = self.db.as_mut().ok_or("profile is closed")?;
        let tx = c.transaction()?;
        let result = match cmd {
            "storageRead" => state(&tx)?,
            "ownedRecording" => {
                if request["epoch"].as_u64() != Some(self.epoch) {
                    return Err("obsolete recording request".into());
                }
                let key = request["value"]["file"].as_str().ok_or("missing file")?;
                let (path, entry): (String, String) = tx.query_row(
                    "SELECT location.path, entry.value
                    FROM json_each((SELECT data FROM device.device_values WHERE key='files')) AS entry
                    JOIN device.locations AS location ON location.key=json_extract(entry.value,'$.file')
                    WHERE entry.type='object' AND location.owner=? AND location.key=?
                    AND json_type(entry.value,'$.digest')='text' LIMIT 1",
                    params![owner,key],
                    |row| Ok((row.get(0)?,row.get(1)?)),
                )?;
                let track: Value = serde_json::from_str(&entry)?;
                let edit: Option<String> = tx.query_row(
                    "SELECT e.value FROM json_each((SELECT value FROM profile_values WHERE key='fileTags')) AS e
                    WHERE e.key=? AND json_extract(e.value,'$.digest')=?",
                    params![key,track["digest"].as_str().ok_or("missing digest")?],
                    |row| row.get(0)
                ).optional()?;
                let tags: Value = match edit {
                    Some(raw) => serde_json::from_str(&raw)?,
                    None => Value::Null,
                };
                let art = if let Some(key) = track["cover"]
                    .as_str()
                    .and_then(|u| u.strip_prefix("nm://app/files/art-"))
                {
                    tx.query_row(
                        "SELECT path FROM device.locations WHERE key=?",
                        [format!("art-{key}")],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?
                } else {
                    None
                };
                json!({"path":path, "track":track, "tags":tags["patch"], "art":art})
            }
            "yandexContext" => {
                if !self.online || request["epoch"].as_u64() != Some(self.epoch) {
                    return Err("unavailable account".into());
                }
                let uid: String = tx.query_row(
                    "SELECT identity FROM device.people WHERE id=?",
                    [owner],
                    |r| r.get(0),
                )?;
                let mut context = json!({"uid":uid});
                match request["op"].as_str() {
                    Some("owned" | "upload") => search::index_files(&tx)?,
                    Some("files" | "cancel") => (),
                    _ => return Err("unsupported file operation".into()),
                }
                if request["op"] == "owned" {
                    if request["export"] == true
                        && tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM profile_values WHERE key='settings'
                            AND COALESCE(json_extract(value,'$.privateMode'),0)<>0)",
                            [],
                            |r| r.get::<_, bool>(0),
                        )?
                    {
                        return Err("upload disabled".into());
                    }
                    // Batch requests can only narrow the same ownership
                    // check. An empty or malformed batch must never fall
                    // back to enumerating the account's entire library.
                    let keys = if let Some(keys) = request.get("keys") {
                        let requested = keys.as_array().ok_or("invalid key batch")?;
                        if requested.len() > 100_000
                            || requested
                                .iter()
                                .any(|k| k.as_str().is_none_or(|s| s.is_empty() || s.len() > 512))
                        {
                            return Err("invalid key batch".into());
                        }
                        let mut q = tx.prepare_cached(
                            "SELECT key FROM device.locations JOIN temp.library_files USING(key)
                             WHERE owner=?1 AND key IN (SELECT value FROM json_each(?2))",
                        )?;
                        q.query_map(params![owner, keys.to_string()], |r| {
                            r.get::<_, String>(0).map(Value::String)
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                    } else {
                        let mut q = tx.prepare_cached(
                            "SELECT key FROM device.locations JOIN temp.library_files USING(key)
                             WHERE owner=?",
                        )?;
                        q.query_map([owner], |r| r.get::<_, String>(0).map(Value::String))?
                            .collect::<rusqlite::Result<Vec<_>>>()?
                    };
                    context["keys"] = Value::Array(keys);
                }
                if request["op"] == "upload" {
                    // Recheck the live profile on every transfer, including after a
                    // scan or a settings change while the queue was running.
                    let (private, automatic): (bool, bool) = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM profile_values WHERE key='settings'
                           AND COALESCE(json_extract(value,'$.privateMode'),0)<>0),
                         EXISTS(SELECT 1 FROM profile_values WHERE key='settings'
                           AND json_type(value,'$.yandexFilesAuto')='true')",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    if private || (request["automatic"] == true && !automatic) {
                        return Err("upload disabled".into());
                    }
                    let key = request["key"].as_str().ok_or("missing key")?;
                    let (path, digest): (String, Option<String>) = tx.query_row(
                        "SELECT path,digest FROM device.locations JOIN temp.library_files USING(key)
                         WHERE owner=? AND key=?",
                        params![owner, key],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    context["source"] = json!({"key":key,"path":path,"digest":digest});
                }
                context
            }
            "mount" | "playlistBindings" => {
                let query = if cmd == "playlistBindings" {
                    if request["epoch"].as_u64() != Some(self.epoch) {
                        return Err("obsolete playlist request".into());
                    }
                    // Exclude covers, removed files and bindings outside the current device library.
                    "SELECT key,path FROM device.locations WHERE key IN (
                        SELECT json_extract(entry.value,'$.file')
                        FROM json_each((SELECT data FROM device.device_values WHERE key='files')) AS entry
                        WHERE entry.type='object')"
                } else {
                    "SELECT key,path FROM device.locations"
                };
                let mut paths = json!({});
                let mut q = tx.prepare(query)?;
                let mut rows = q.query([])?;
                while let Some(row) = rows.next()? {
                    paths[row.get::<_, String>(0)?] = json!(row.get::<_, String>(1)?);
                }
                paths
            }
            "listenSummary" => replay_stats::summary(&tx, &request, self.epoch)?,
            _ => {
                if request["epoch"].as_u64() != Some(self.epoch) {
                    return Err("obsolete writer".into());
                }
                let value = request["value"].take();
                match cmd {
                    "bind" => bind(&tx, &value, Some(owner))?,
                    "storageWrite" => update(&tx, owner, value)?,
                    "deferImport" => (),
                    "importSelected" => transfer(&tx, owner, &value)?,
                    "chooseLocal" => {
                        if self.online {
                            return Err("logout required".into());
                        }
                        let id = if let Some(name) = value.as_str() {
                            let name = name.trim();
                            if name.is_empty() || name.chars().count() > 36 {
                                return Err("profile name".into());
                            }
                            if cased_name_exists(&tx, name)? {
                                return Err("duplicate profile".into());
                            }
                            tx.execute("INSERT INTO device.people(name) VALUES(?)", [name])?;
                            tx.last_insert_rowid()
                        } else {
                            tx.query_row(
                                "SELECT id FROM device.people WHERE id=? AND identity IS NULL",
                                [value.as_i64().ok_or("invalid local")?],
                                |r| r.get::<_, i64>(0),
                            )?
                        };
                        put(&tx, "local", &json!(id))?;
                    }
                    _ => return Err("invalid command".into()),
                }
                Value::Null
            }
        };
        tx.commit()?;
        // A successful partial import or dismissal hides the offer for this
        // process only. Ignore the permanent deferred bit from older builds.
        if matches!(cmd, "deferImport" | "importSelected") {
            self.deferred = true;
        }
        Ok(result)
    }
}
