//! One immutable SQLite file per snapshot. Only personal tables and the owner's
//! local bindings enter it. All calls run on the same blocking writer as Hub.
use super::*;
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

const TABLES: &[&str] = &[
    "profile_values",
    "tracks",
    "collections",
    "entries",
    "playback",
    "play_events",
    "listen_intervals",
];

fn digest(path: &Path) -> Result<String> {
    let mut input = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 128 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    let mut id = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(&mut id, "{byte:02x}")?;
    }
    Ok(id)
}

fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|n| n.is_ascii_digit() || (b'a'..=b'f').contains(&n))
}

fn open_read(path: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.execute_batch("PRAGMA trusted_schema=OFF;")?;
    Ok(c)
}

fn description(c: &Connection, owner: i64) -> Result<Value> {
    Ok(c.query_row(
        "SELECT created, automatic, lists, files, queue, likes FROM snapshot
         WHERE version=1 AND owner=?",
        [owner],
        |r| {
            Ok(json!({
                "createdAt":r.get::<_,i64>(0)?, "automatic":r.get::<_,bool>(1)?,
                "lists":r.get::<_,i64>(2)?, "files":r.get::<_,i64>(3)?,
                "queue":r.get::<_,i64>(4)?, "likes":r.get::<_,i64>(5)?, "damaged":false
            }))
        },
    )?)
}

fn check(c: &Connection, owner: i64) -> Result<Value> {
    verify(c)?;
    let info = description(c, owner)?;
    if !c
        .prepare(
            "SELECT 1 FROM snapshot WHERE
         lists=(SELECT count(*) FROM collections WHERE name LIKE 'list:%')
         AND files=(SELECT count(*) FROM media)
         AND queue=(SELECT count(*) FROM entries WHERE collection='queue')
         AND likes=(SELECT count(*) FROM entries WHERE collection='likes')
         AND (SELECT count(*) FROM playback)=1
         AND NOT EXISTS (SELECT 1 FROM entries GROUP BY collection HAVING max(slot)+1<>count(*))
         AND NOT EXISTS (SELECT 1 FROM playback p JOIN entries e ON p.current_id=e.id
                         WHERE e.collection<>'queue')
         AND NOT EXISTS (SELECT 1 FROM collections WHERE name LIKE 'list:%'
                         AND json_type(metadata)<>'object')
         AND NOT EXISTS (SELECT 1 FROM tracks WHERE json_type(payload)<>'object')",
        )?
        .exists([])?
    {
        return Err("invalid snapshot contents".into());
    }
    Ok(info)
}

fn list(dir: &Path, owner: i64) -> Result<Value> {
    let mut items = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let Some(id) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| valid_id(s))
        else {
            continue;
        };
        if !entry.file_type()?.is_file() || path.extension().is_none_or(|s| s != "sqlite3") {
            continue;
        }
        // The large integrity check is reserved for creation and restore.
        let mut info = open_read(&path).and_then(|c|description(&c,owner)).unwrap_or_else(|_|json!({
            "createdAt":0, "automatic":false, "lists":0, "files":0, "queue":0, "likes":0, "damaged":true
        }));
        info["id"] = json!(id);
        info["bytes"] = json!(entry.metadata()?.len());
        items.push(info);
    }
    items.sort_by_key(|x| std::cmp::Reverse(x["createdAt"].as_i64()));
    Ok(Value::Array(items))
}

fn attach(c: &Connection, name: &str, path: &Path) -> Result<()> {
    // All schema names and table names below are internal constants.
    if !path.is_file() {
        return Err("database missing".into());
    }
    c.execute(
        &format!("ATTACH DATABASE ? AS {name}"),
        [path.to_str().ok_or("bad database path")?],
    )?;
    Ok(())
}

fn write_copy(path: &Path, root: &Path, owner: i64, automatic: bool) -> Result<Value> {
    let created = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    let mut c = connect(path)?;
    attach(&c, "source", &root.join(format!("profile-{owner}.sqlite3")))?;
    attach(&c, "device", &root.join("device.sqlite3"))?;
    let tx = c.transaction()?;
    tx.execute_batch(SCHEMA)?;
    tx.execute_batch(
        "INSERT INTO migrations(version) VALUES(1);
         CREATE TABLE snapshot(version INTEGER, owner INTEGER, created INTEGER, automatic INTEGER,
                               lists INTEGER, files INTEGER, queue INTEGER, likes INTEGER);
         CREATE TABLE media(slot INTEGER PRIMARY KEY, payload TEXT NOT NULL CHECK(json_valid(payload)));",
    )?;
    for table in TABLES {
        tx.execute(
            &format!("INSERT INTO main.{table} SELECT * FROM source.{table}"),
            [],
        )?;
    }
    tx.execute(
        "INSERT INTO file_locations(file_key,path)
         SELECT key,path FROM device.locations WHERE owner=?",
        [owner],
    )?;
    tx.execute(
        "INSERT INTO media SELECT j.key,j.value FROM device.device_values d, json_each(d.data) j
         JOIN file_locations l ON l.file_key=json_extract(j.value,'$.file')
         WHERE d.key='files' AND j.type='object'",
        [],
    )?;
    tx.execute(
        "INSERT INTO snapshot SELECT 1,?,?,?,
            (SELECT count(*) FROM collections WHERE name LIKE 'list:%'),(SELECT count(*) FROM media),
            (SELECT count(*) FROM entries WHERE collection='queue'),
            (SELECT count(*) FROM entries WHERE collection='likes')",
        params![owner,created,automatic],
    )?;
    tx.commit()?;
    drop(c);
    check(&open_read(path)?, owner)
}

fn create(root: &Path, dir: &Path, owner: i64, automatic: bool) -> Result<Value> {
    // A killed process leaves an unpublished partial file. Clean it only in
    // this owner's folder under the single writer lock.
    let draft = dir.join("creating.tmp");
    for temp in [&draft, &dir.join("creating.tmp-journal")] {
        if temp.try_exists()? {
            fs::remove_file(temp)?;
        }
    }
    fs::File::create_new(&draft)?;
    let result = (|| {
        let mut info = write_copy(&draft, root, owner, automatic)?;
        let id = digest(&draft)?;
        let target = dir.join(format!("{id}.sqlite3"));
        info["bytes"] = json!(fs::metadata(&draft)?.len());
        info["id"] = json!(id);
        if target.try_exists()? {
            return Err("duplicate backup".into());
        }
        fs::rename(&draft, target)?;
        Ok(info)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&draft);
    }
    result
}

// Device rows are shared. Never replace a newer binding or another profile's
// record. Only add an absent file and its original key if still unclaimed.
fn merge_media(c: &Connection, owner: i64) -> Result<()> {
    c.execute(
        "INSERT OR IGNORE INTO device.locations(key,path,owner)
         SELECT file_key,path,? FROM archive.file_locations
         WHERE path COLLATE NOCASE NOT IN (SELECT path FROM device.locations)",
        [owner],
    )?;
    c.execute(
        "CREATE TEMP TABLE additions AS SELECT a.slot,a.payload FROM archive.media a
         JOIN device.locations l ON l.key=json_extract(a.payload,'$.file')
         WHERE l.owner=? AND l.key NOT IN (
           SELECT json_extract(j.value,'$.file') FROM device.device_values d, json_each(d.data) j
           WHERE d.key='files' AND j.type='object' AND json_extract(j.value,'$.file') IS NOT NULL
         ) AND json_extract(a.payload,'$.id') NOT IN (
           SELECT json_extract(j.value,'$.id') FROM device.device_values d, json_each(d.data) j
           WHERE d.key='files' AND j.type='object' AND json_extract(j.value,'$.id') IS NOT NULL
         )",
        [owner],
    )?;
    if c.prepare("SELECT 1 FROM additions")?.exists([])? {
        c.execute(
            "INSERT INTO device.device_values(key,data)
             SELECT 'files',json_group_array(json(payload)) FROM (
               SELECT 0 AS source,j.key AS slot,j.value AS payload
               FROM device.device_values d,json_each(d.data) j WHERE d.key='files' AND j.type='object'
               UNION ALL SELECT 1,slot,payload FROM additions ORDER BY source,slot
             ) WHERE true ON CONFLICT(key) DO UPDATE SET data=excluded.data", [],
        )?;
    }
    Ok(())
}

fn preferences(c: &Connection) -> Result<Value> {
    let text: Option<String> = c
        .query_row(
            "SELECT value FROM main.profile_values WHERE key='settings'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let value: Value = serde_json::from_str(text.as_deref().unwrap_or("{}"))?;
    if !value.is_object() {
        return Err("invalid snapshot preferences".into());
    }
    Ok(value)
}

fn restore(root: &Path, path: &Path, owner: i64) -> Result<()> {
    // Restore in the existing rollback-journal pair, leaving backup files and
    // unrelated device tables out of the transaction. This connection owns
    // the temporary tables/attachment, even on early return or disk errors.
    let mut c = connect(&root.join(format!("profile-{owner}.sqlite3")))?;
    c.execute_batch("PRAGMA trusted_schema=OFF;")?;
    attach(&c, "device", &root.join("device.sqlite3"))?;
    attach(&c, "archive", path)?;
    let tx = c.transaction()?;
    let current = preferences(&tx)?;
    tx.execute_batch(
        "DELETE FROM main.playback;
         DELETE FROM main.collections;
         DELETE FROM main.tracks;
         DELETE FROM main.profile_values;
         DELETE FROM main.play_events;",
    )?;
    for table in TABLES {
        tx.execute(
            &format!("INSERT INTO main.{table} SELECT * FROM archive.{table}"),
            [],
        )?;
    }
    // Permission to share activity, receive commands or transfer files belongs
    // to the live profile. Missing keys retain the app's opt-in defaults.
    let mut restored = preferences(&tx)?;
    if let Value::Object(ref mut map) = restored {
        for key in [
            "personalAuto",
            "personalRemote",
            "personalList",
            "privateMode",
            "discord",
            "clientId",
        ] {
            if let Some(value) = current.get(key) {
                map.insert(key.into(), value.clone());
            } else {
                map.remove(key);
            }
        }
    }
    apply(&tx, &json!({"settings":restored}))?;
    // Restoring an old playlist must never reinstate revoked access.
    tx.execute("DELETE FROM device.published WHERE owner=?", [owner])?;
    tx.execute(
        "UPDATE main.collections SET metadata=json_set(metadata,'$.shared',json('false'))
         WHERE name LIKE 'list:%' AND json_extract(metadata,'$.shared')=1",
        [],
    )?;
    merge_media(&tx, owner)?;
    verify(&tx)?;
    tx.commit()?;
    Ok(())
}

impl Hub {
    pub(super) fn backup(&mut self, legacy: &Path, cmd: &str, request: &Value) -> Result<Value> {
        if self.db.is_none() || request["epoch"].as_u64() != Some(self.epoch) {
            return Err("obsolete writer".into());
        }
        let root = legacy.with_file_name("v6");
        let dir = root.join("backups").join(self.owner.to_string());
        for folder in [&root.join("backups"), &dir] {
            if !folder.try_exists()? {
                fs::create_dir(folder)?;
            }
            if !folder.symlink_metadata()?.file_type().is_dir() {
                return Err("invalid snapshot directory".into());
            }
        }
        match cmd {
            "backupList" => list(&dir, self.owner),
            "backupCreate" => create(&root, &dir, self.owner, false),
            "backupDelete" | "backupRestore" => {
                let id = request["id"]
                    .as_str()
                    .filter(|s| valid_id(s))
                    .ok_or("invalid backup id")?;
                let path = dir.join(format!("{id}.sqlite3"));
                if !path.symlink_metadata()?.file_type().is_file() {
                    return Err("invalid snapshot path".into());
                }
                if cmd == "backupDelete" {
                    fs::remove_file(path)?;
                    return Ok(json!(true));
                }
                if digest(&path)? != id {
                    return Err("snapshot checksum failed".into());
                }
                check(&open_read(&path)?, self.owner)?;
                let safety = create(&root, &dir, self.owner, true)?;
                restore(&root, &path, self.owner)?;
                // Fence off writes queued before the required UI reload.
                self.epoch += 1;
                Ok(json!({"safety":safety["id"]}))
            }
            _ => Err("invalid backup command".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    fn fixture() -> Result<(Hub, PathBuf, Value)> {
        let v5 = std::env::temp_dir()
            .join(format!(
                "noctlume-snapshot-{}-{}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
            ))
            .join("v5");
        fs::create_dir_all(&v5)?;
        let mut hub = Hub::default();
        let profile = hub.run(&v5, "profileOpen", json!({"snapshot":{}}))?;
        Ok((hub, v5, profile))
    }
    fn req(p: &Value, v: Value) -> Value {
        json!({"epoch":p["epoch"],"value":v})
    }

    #[test]
    fn restore_keeps_current_privacy_and_transfer_choices() -> Result<()> {
        let (mut hub, dir, _) = fixture()?;
        let account = json!({"account":{"uid":815}});
        let profile = hub.run(&dir, "profileOpen", account.clone())?;
        let old = json!({"settings":{"personalAuto":true,"personalRemote":true,
            "personalList":"p1","privateMode":false,"motion":false}});
        hub.run(&dir, "storageWrite", req(&profile, old))?;
        let copy = hub.run(&dir, "backupCreate", profile.clone())?;
        let current = json!({"settings":{"personalAuto":false,"personalRemote":false,
            "personalList":"","privateMode":true,"motion":true}});
        hub.run(&dir, "storageWrite", req(&profile, current))?;
        hub.run(
            &dir,
            "backupRestore",
            json!({"epoch":profile["epoch"],"id":copy["id"]}),
        )?;
        hub.run(&dir, "profileOpen", account)?;
        let state = hub.run(&dir, "storageRead", Value::Null)?;
        assert_eq!(
            state["settings"],
            json!({"personalAuto":false,"personalRemote":false,
            "personalList":"","privateMode":true,"motion":false})
        );
        Ok(())
    }

    #[test]
    fn backup_roundtrip_owner_scope_and_safety() -> Result<()> {
        let (mut h, dir, a) = fixture()?;
        let own = json!({"id":"local-x","file":"x","title":"A"});
        let second = json!({"id":"local-y","file":"y","title":"B"});
        let q = json!([own, second, own]);
        let lists =
            json!([{"id":"a","title":"First","shared":true,"tracks":q},{"id":"b","tracks":[own]}]);
        h.run(&dir, "bind", req(&a, json!({"x":"X.wav"})))?;
        h.run(&dir,"storageWrite",req(&a,json!({
            "files":[own], "queue":q,"position":2, "resume":{"id":"local-x","time":80},
            "lists":lists, "likes":[own], "settings":{"updates":false,"motion":false},
            "listening":{"x":{"id":"play","track":"local-x","source":"file","started":1000,"at":1000,"played":1200}}
        })))?;
        let b = h.run(&dir, "profileOpen", json!({"account":{"uid":777}}))?;
        h.run(&dir, "bind", req(&b, json!({"y":"Y.wav"})))?;
        h.run(
            &dir,
            "storageWrite",
            req(
                &b,
                json!({"files":[own,second],"lists":[{"id":"b","tracks":[second]}]}),
            ),
        )?;
        assert!(h.run(&dir, "backupCreate", a).is_err());
        let a = h.run(&dir, "profileOpen", json!({}))?;
        let snapshot = h.run(&dir, "backupCreate", a.clone())?;
        assert_eq!(snapshot["files"], 1);
        assert_eq!(snapshot["queue"], 3);
        assert_eq!(snapshot["lists"], 2);
        assert!(snapshot["bytes"].as_u64().unwrap() > 0);
        let id = snapshot["id"].as_str().unwrap();
        let path = dir
            .with_file_name("v6")
            .join("backups/1")
            .join(format!("{id}.sqlite3"));
        assert_eq!(read_paths(&open_read(&path)?)?, json!({"x":"X.wav"}));
        assert_eq!(h.run(&dir, "backupList", a.clone())?, json!([snapshot]));
        let b = h.run(&dir, "profileOpen", json!({"account":{"uid":777}}))?;
        let request = |p: &Value| json!({"epoch":p["epoch"],"id":id});
        assert_eq!(h.run(&dir, "backupList", b.clone())?, json!([]));
        assert!(h.run(&dir, "backupRestore", request(&b)).is_err());
        assert!(h.run(&dir, "backupDelete", request(&b)).is_err());
        h.run(
            &dir,
            "storageWrite",
            req(&b, json!({"settings":{"updates":true},"files":[second]})),
        )?;
        let a = h.run(&dir, "profileOpen", json!({}))?;
        h.run(
            &dir,
            "storageWrite",
            req(
                &a,
                json!({"queue":[],"position":0,"lists":[],"clearListening":true}),
            ),
        )?;
        h.db.as_ref().unwrap().execute(
            "UPDATE device.locations SET path='moved.wav' WHERE key='x'",
            [],
        )?;
        let safety = h.run(&dir, "backupRestore", request(&a))?;
        assert!(
            h.run(&dir, "storageWrite", req(&a, json!({"lists":[]})))
                .is_err()
        );
        let a = h.run(&dir, "profileOpen", json!({}))?;
        let all = h.run(&dir, "backupList", a.clone())?;
        assert_eq!(all.as_array().unwrap().len(), 2);
        assert_eq!(all[0]["id"], safety["safety"]);
        assert_eq!(all[0]["automatic"], true);
        let restored = h.run(&dir, "storageRead", Value::Null)?;
        assert_eq!(restored["lists"][0]["shared"], false);
        assert_eq!(restored["lists"][0]["tracks"], q);
        assert_eq!(restored["lists"][1]["id"], "b");
        assert_eq!(restored["settings"]["updates"], true);
        assert_eq!(restored["files"], json!([second, own]));
        assert_eq!(restored["position"], 2);
        assert_eq!(restored["resume"]["time"], 80);
        assert_eq!(
            h.run(&dir, "mount", Value::Null)?,
            json!({"x":"moved.wav","y":"Y.wav"})
        );
        assert_eq!(
            h.run(&dir, "listenSummary", json!({"from":1000,"to":2200}))?["ms"],
            1200
        );
        h.run(
            &dir,
            "backupRestore",
            json!({"epoch":a["epoch"],"id":safety["safety"]}),
        )?;
        let a = h.run(&dir, "profileOpen", json!({}))?;
        assert_eq!(h.run(&dir, "storageRead", Value::Null)?["queue"], json!([]));
        assert_eq!(
            h.run(&dir, "storageRead", Value::Null)?["files"],
            json!([second, own])
        );
        h.run(&dir, "backupDelete", request(&a))?;
        assert!(!path.exists());
        assert!(
            h.run(&dir, "profileOpen", json!({"account":{"uid":777}}))?["shared"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            h.run(&dir, "storageRead", Value::Null)?["lists"][0]["tracks"],
            json!([second])
        );
        Ok(())
    }

    #[test]
    #[ignore = "large synthetic profile"]
    fn backup_large_library() -> Result<()> {
        let (mut h, dir, a) = fixture()?;
        h.db.as_ref().unwrap().execute_batch(
            "WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<100000)
             INSERT INTO device.locations SELECT 'x'||n, 'track'||n||'.wav', 1 FROM seq;
             UPDATE device.device_values SET data=(
              SELECT json_group_array(json_object('id','local-'||key,'file',key,'title',path))
              FROM device.locations
             ) WHERE key='files';",
        )?;
        let start = std::time::Instant::now();
        let snapshot = h.run(&dir, "backupCreate", a.clone())?;
        assert_eq!(snapshot["files"], 100000);
        let save = start.elapsed();
        h.db.as_ref().unwrap().execute_batch("DELETE FROM device.locations; UPDATE device.device_values SET data='[]' WHERE key='files';")?;
        let start = std::time::Instant::now();
        h.run(
            &dir,
            "backupRestore",
            json!({"epoch":a["epoch"],"id":snapshot["id"]}),
        )?;
        println!(
            "100000 files, create {save:?}, restore {:?}, {} bytes",
            start.elapsed(),
            snapshot["bytes"]
        );
        let totals=h.db.as_ref().unwrap().query_row(
            "SELECT json_array_length(data),(SELECT count(*) FROM device.locations) FROM device.device_values WHERE key='files'",
            [],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))
        )?;
        assert_eq!(totals, (100000, 100000));
        Ok(())
    }

    #[test]
    fn backup_rejects_bad_ids_damage_and_interrupted_restore() -> Result<()> {
        let (mut h, dir, a) = fixture()?;
        let snapshot = h.run(&dir, "backupCreate", a.clone())?;
        let id = snapshot["id"].as_str().unwrap();
        let root = dir.with_file_name("v6").join("backups/1");
        let path = root.join(format!("{id}.sqlite3"));
        let req_id = |id: &str| json!({"epoch":a["epoch"],"id":id});
        assert!(h.run(&dir, "backupDelete", req_id("../../device")).is_err());
        h.run(
            &dir,
            "storageWrite",
            req(
                &a,
                json!({"likes":[{"id":"y"}],"queue":[{"id":"z"}],"position":0}),
            ),
        )?;
        let current = h.run(&dir, "storageRead", Value::Null)?;
        h.db.as_ref().unwrap().execute_batch("CREATE TRIGGER reject_restore BEFORE INSERT ON playback BEGIN SELECT RAISE(ABORT,'interrupted'); END;")?;
        assert!(
            h.run(&dir, "backupRestore", req_id(id))
                .unwrap_err()
                .to_string()
                .contains("interrupted")
        );
        assert_eq!(h.run(&dir, "storageRead", Value::Null)?, current);
        h.db.as_ref()
            .unwrap()
            .execute_batch("DROP TRIGGER reject_restore;")?;
        connect(&path)?.execute("UPDATE snapshot SET automatic=1", [])?;
        assert!(
            h.run(&dir, "backupRestore", req_id(id))
                .unwrap_err()
                .to_string()
                .contains("checksum")
        );
        fs::write(&path, b"broken")?;
        assert!(h.run(&dir, "backupRestore", req_id(id)).is_err());
        let items = h.run(&dir, "backupList", a.clone())?;
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["damaged"] == true)
        );
        assert_eq!(h.run(&dir, "storageRead", Value::Null)?, current);
        h.run(&dir, "backupDelete", req_id(id))?;
        Ok(())
    }
}
