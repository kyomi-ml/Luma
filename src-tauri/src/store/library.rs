//! A scan is private to the initiating profile until the final transaction.
//! Folder names and absolute paths never travel through the WebView.
use super::*;
use std::collections::{HashMap, HashSet};

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS device.scans(
 owner INTEGER PRIMARY KEY REFERENCES people, root TEXT NOT NULL, state TEXT NOT NULL, proposed TEXT);
CREATE TABLE IF NOT EXISTS device.scan_entries(
 owner INTEGER NOT NULL REFERENCES scans ON DELETE CASCADE,
 slot INTEGER NOT NULL, path TEXT NOT NULL, record TEXT, PRIMARY KEY(owner,slot));
CREATE TABLE IF NOT EXISTS device.music_folders(
 path TEXT PRIMARY KEY, owner INTEGER NOT NULL REFERENCES people);
";

fn locations(c: &Connection, adding: bool, with_digest: bool) -> Result<Vec<Value>> {
    // A binding may outlive its library row for playback in a saved list.
    // Repair still needs those bindings. Add only skips current recordings.
    search::index_files(c)?;
    let mut q = c.prepare(
        "SELECT l.key,l.path,CASE WHEN ?2 THEN f.digest END
         FROM device.locations l LEFT JOIN temp.library_files f ON f.key=l.key
         WHERE NOT ?1 OR f.key IS NOT NULL OR l.key GLOB 'art-*' OR l.key GLOB 'cloud-*'",
    )?;
    let rows = q.query_map(params![adding, with_digest], |r| {
        Ok(
            json!({"key":r.get::<_,String>(0)?,"path":r.get::<_,String>(1)?,
            "digest":r.get::<_,Option<String>>(2)?}),
        )
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn str_field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().ok_or_else(|| "invalid scan field".into())
}
fn count(v: &Value, key: &str) -> Result<u64> {
    v[key].as_u64().ok_or_else(|| "invalid scan count".into())
}

fn selected(c: &Connection, owner: i64, request: &Value) -> Result<Vec<Value>> {
    let json: String = c.query_row(
        "SELECT proposed FROM device.scans WHERE owner=?",
        [owner],
        |r| r.get(0),
    )?;
    let mut rows: Vec<Value> = serde_json::from_str(&json)?;
    let allowed: HashSet<_> = request["allow"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    rows.retain(|row| {
        row["verified"] != false || row["key"].as_str().is_some_and(|k| allowed.contains(k))
    });
    Ok(rows)
}

fn folder_owner(c: &Connection, root: &str, owner: i64) -> Result<i64> {
    let mut q =
        c.prepare("SELECT path,owner FROM device.music_folders ORDER BY length(path) DESC")?;
    let mut rows = q.query([])?;
    let path = Path::new(root);
    while let Some(row) = rows.next()? {
        let dir: String = row.get(0)?;
        if path.starts_with(dir) {
            return Ok(row.get(1)?);
        }
    }
    Ok(owner)
}

fn commit(c: &Connection, owner: i64, root: &str, state: &Value, request: &Value) -> Result<Value> {
    let rows = selected(c, owner, request)?;
    let mut files = match device_value(c, "files")? {
        Value::Array(files) => files,
        Value::Null => vec![],
        _ => return Err("invalid device library".into()),
    };
    let mut ids: HashMap<_, _> = files
        .iter()
        .enumerate()
        .filter_map(|(i, f)| f["file"].as_str().map(|k| (k.to_owned(), i)))
        .collect();
    let adding = state["mode"] == "add";
    let mut paths = HashSet::new();
    let mut retained = HashMap::new();
    {
        let mut q = c.prepare("SELECT key,path,owner FROM device.locations ORDER BY rowid")?;
        let mut bindings = q.query([])?;
        while let Some(row) = bindings.next()? {
            let key = row.get_ref(0)?.as_str()?;
            let path = row.get_ref(1)?.as_str()?.to_lowercase();
            if adding
                && !ids.contains_key(key)
                && !key.starts_with("art-")
                && !key.starts_with("cloud-")
            {
                retained
                    .entry(path)
                    .or_insert((key.to_owned(), row.get::<_, Option<i64>>(2)?));
            } else {
                paths.insert(path);
            }
        }
    }
    let key = root.to_lowercase();
    let inherited = folder_owner(c, &key, owner)?;
    if adding {
        c.execute(
            "INSERT OR IGNORE INTO device.music_folders VALUES(?,?)",
            params![key, inherited],
        )?;
    }
    let mut roots = Vec::new();
    let mut q =
        c.prepare("SELECT path,owner FROM device.music_folders ORDER BY length(path) DESC")?;
    for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        roots.push(row?)
    }
    let mut changed = 0;
    let mut conflicts = 0;
    let mut edits = false;
    let mut fetch =
        c.prepare("SELECT record FROM device.scan_entries WHERE owner=? AND slot=? AND path=?")?;
    for row in rows {
        let path = str_field(&row, "path")?;
        let normalized = path.to_lowercase();
        if !Path::new(path).starts_with(root) || !paths.insert(normalized.clone()) {
            return Err("stale location".into());
        }
        if adding {
            // The full tags, lyrics and artwork stay in SQLite until the atomic commit.
            let slot = row["slot"].as_i64().ok_or("missing scan slot")?;
            let payload: String = fetch.query_row(params![owner, slot, path], |r| r.get(0))?;
            let mut original: Value = serde_json::from_str(&payload)?;
            let item = &mut original["track"];
            let scanned = str_field(item, "file")?;
            if item["id"] != format!("local-{scanned}") {
                return Err("conflicting media id".into());
            }
            let actual = if let Some((id, previous)) = retained.remove(&normalized) {
                // Preserve both the key used by playlists and the original
                // owner, including an unclaimed binding from a legacy profile.
                item["id"] = json!(format!("local-{id}"));
                item["file"] = Value::String(id);
                previous
            } else {
                let actual = roots
                    .iter()
                    .find(|(p, _)| Path::new(&normalized).starts_with(p))
                    .map_or(inherited, |(_, o)| *o);
                c.execute(
                    "INSERT INTO device.locations VALUES(?,?,?)",
                    params![scanned, path, actual],
                )?;
                Some(actual)
            };
            if ids
                .insert(str_field(item, "file")?.to_owned(), files.len())
                .is_some()
            {
                return Err("conflicting media id".into());
            }
            if actual != Some(owner) {
                conflicts += 1
            }
            if let Some(art) = original.get("art") {
                bind(
                    c,
                    &json!({(str_field(art,"key")?):str_field(art,"path")?}),
                    actual,
                )?;
            }
            files.push(original["track"].take());
            edits = true;
        } else {
            let id = str_field(&row, "key")?;
            let old = str_field(&row, "old")?;
            if c.execute(
                "UPDATE device.locations SET path=? WHERE key=? AND path=?",
                params![path, id, old],
            )? != 1
            {
                return Err("stale binding".into());
            }
            if let Some(index) = ids.get(id) {
                files[*index]["digest"] = row["digest"].clone();
                edits = true;
            }
        }
        changed += 1;
    }
    if edits {
        put(c, "files", &Value::Array(files))?
    }
    c.execute("DELETE FROM device.scans WHERE owner=?", [owner])?;
    Ok(json!({"changed":changed,"conflicts":conflicts}))
}

impl Hub {
    pub(super) fn library(&mut self, cmd: &str, request: &Value) -> Result<Value> {
        if request["epoch"].as_u64() != Some(self.epoch) {
            return Err("obsolete writer".into());
        }
        let owner = self.owner;
        let c = self.db.as_mut().ok_or("profile closed")?;
        let tx = c.transaction()?;
        tx.execute_batch(TABLES)?;
        if cmd == "libraryFiles" {
            return Ok(match device_value(&tx, "files")? {
                Value::Array(files) => Value::Array(files),
                _ => json!([]),
            });
        }
        let current: Option<(String, String)> = tx
            .query_row(
                "SELECT root,state FROM device.scans WHERE owner=?",
                [owner],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if cmd == "libraryBegin" {
            if current.is_some() {
                return Err("scan in progress".into());
            }
            let root = str_field(request, "root")?;
            let mode = str_field(request, "mode")?;
            if !matches!(mode, "add" | "repair") || !Path::new(root).is_absolute() {
                return Err("invalid scan".into());
            }
            let id: String = tx.query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0))?;
            let label = Path::new(root)
                .file_name()
                .and_then(|v| v.to_str())
                .unwrap_or("Музыка");
            let state = json!({"id":id,"mode":mode,"folder":label,"stage":"list","paused":false,"total":0,"done":0,"skipped":0,
                "inherited":folder_owner(&tx,&root.to_lowercase(),owner)?!=owner});
            tx.execute(
                "INSERT INTO device.scans(owner,root,state) VALUES(?,?,?)",
                params![owner, root, state.to_string()],
            )?;
            tx.commit()?;
            return Ok(state);
        }
        let Some((root, json)) = current else {
            tx.commit()?;
            return if cmd == "libraryStatus" {
                Ok(Value::Null)
            } else {
                Err("no scan".into())
            };
        };
        let mut state: Value = serde_json::from_str(&json)?;
        if cmd == "libraryStatus" {
            return Ok(state);
        }
        if state["id"] != request["id"] {
            return Err("stale scan".into());
        }
        let stage = str_field(&state, "stage")?.to_owned();
        let done = count(&state, "done")?;
        match cmd {
            "libraryCancel" => {
                tx.execute("DELETE FROM device.scans WHERE owner=?", [owner])?;
                tx.commit()?;
                return Ok(Value::Null);
            }
            "libraryPause" => {
                state["paused"] = json!(request["paused"] == true);
            }
            "libraryWork" => {
                if state["paused"] == true {
                    return Err("paused".into());
                }
                let mut work = json!({"root":root,"id":state["id"],"mode":state["mode"],"done":done,"stage":stage});
                match stage.as_str() {
                    "list" => {
                        work["known"] = Value::Array(locations(&tx, state["mode"] == "add", false)?)
                    }
                    "scan" => {
                        let mut q=tx.prepare("SELECT path FROM device.scan_entries WHERE owner=? AND slot>=? ORDER BY slot LIMIT 12")?;
                        let paths = q
                            .query_map(params![owner, i64::try_from(done)?], |r| {
                                r.get::<_, String>(0)
                            })?
                            .collect::<rusqlite::Result<Vec<_>>>()?;
                        work["paths"] = json!(paths);
                    }
                    "compare" => {
                        work["known"] = Value::Array(locations(&tx, state["mode"] == "add", true)?);
                        let mut q=tx.prepare("SELECT slot, json_remove(record,'$.art','$.track') FROM device.scan_entries
                              WHERE owner=? AND record IS NOT NULL ORDER BY slot")?;
                        let mut entries = q.query([owner])?;
                        let mut rows = Vec::new();
                        while let Some(row) = entries.next()? {
                            let mut candidate: Value =
                                serde_json::from_str(row.get_ref(1)?.as_str()?)?;
                            candidate["slot"] = json!(row.get::<_, i64>(0)?);
                            rows.push(candidate);
                        }
                        work["candidates"] = Value::Array(rows);
                    }
                    "review" => work["proposed"] = Value::Array(selected(&tx, owner, request)?),
                    _ => return Err("invalid phase".into()),
                }
                return Ok(work);
            }
            "libraryCommit" if stage == "review" => {
                let result = commit(&tx, owner, &root, &state, request)?;
                tx.commit()?;
                return Ok(result);
            }
            "libraryRecord" => {
                if state["paused"] == true
                    || state["stage"] != request["stage"]
                    || state["done"] != request["done"]
                {
                    return Ok(state);
                }
                let result = &request["result"];
                match stage.as_str() {
                    "list" => {
                        let paths = result["paths"].as_array().ok_or("invalid manifest")?;
                        if paths.len() > 250_000 {
                            return Err("scan too large".into());
                        }
                        let mut add = tx.prepare(
                            "INSERT INTO device.scan_entries(owner,slot,path) VALUES(?,?,?)",
                        )?;
                        for (i, p) in paths.iter().enumerate() {
                            let path = p.as_str().ok_or("invalid media path")?;
                            if !Path::new(path).starts_with(&root) {
                                return Err("outside selected root".into());
                            }
                            add.execute(params![owner, i64::try_from(i)?, path])?;
                        }
                        state["skipped"] = result["skipped"].clone();
                        state["duplicates"] = result["duplicates"].clone();
                        state["total"] = json!(paths.len());
                        state["stage"] = json!(if paths.is_empty() { "compare" } else { "scan" });
                    }
                    "scan" => {
                        let rows = result.as_array().ok_or("invalid chunk")?;
                        if rows.is_empty()
                            || rows.len() as u64
                                != count(&state, "total")?.saturating_sub(done).min(12)
                        {
                            return Err("incomplete chunk".into());
                        }
                        let mut add=tx.prepare("UPDATE device.scan_entries SET record=? WHERE owner=? AND slot=? AND path=?")?;
                        for (i, row) in rows.iter().enumerate() {
                            if row.is_null() {
                                state["skipped"] = json!(count(&state, "skipped")? + 1);
                                continue;
                            }
                            if add.execute(params![
                                row.to_string(),
                                owner,
                                i64::try_from(done + i as u64)?,
                                str_field(row, "path")?
                            ])? != 1
                            {
                                return Err("wrong input".into());
                            }
                        }
                        state["done"] = json!(done + rows.len() as u64);
                        if state["done"] == state["total"] {
                            state["stage"] = json!("compare")
                        }
                    }
                    "compare" => {
                        let rows = result["proposed"].as_array().ok_or("invalid proposals")?;
                        state["missing"] = result["missing"].clone();
                        state["ambiguous"] = result["ambiguous"].clone();
                        state["matched"] = json!(rows.len());
                        state["matches"]=Value::Array(rows.iter().filter(|x|x["verified"].is_boolean()).map(|x|json!({
                            "key":x["key"],"from":x["from"],"to":x["to"],"verified":x["verified"]
                        })).collect());
                        state["stage"] = json!("review");
                        tx.execute(
                            "UPDATE device.scans SET proposed=? WHERE owner=?",
                            params![result["proposed"].to_string(), owner],
                        )?;
                        // Rows are removed by ON DELETE CASCADE after confirmation or cancellation.
                    }
                    _ => return Err("invalid phase".into()),
                }
            }
            _ => return Err("invalid command".into()),
        }
        tx.execute(
            "UPDATE device.scans SET state=? WHERE owner=?",
            params![state.to_string(), owner],
        )?;
        tx.commit()?;
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Supply the same descriptors the Node service sends, but control the time
    // of each commit and restart independently of the machine's file system.
    #[test]
    fn restart_rebind_and_prevent_stale_or_cross_profile_writes() -> Result<()> {
        let base = std::env::temp_dir().join(format!(
            "scan-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let legacy = base.join("v5");
        let root = base.join("Первый альбом");
        let path = root.join("Запись.wav");
        let moved = base.join("Другой диск");
        let new_path = moved.join("Ночь.wav");
        fs::create_dir_all(&legacy)?;
        let mut hub = Hub::default();
        let open = |h: &mut Hub| h.run(&legacy, "profileOpen", json!({"snapshot":{}}));
        let profile = open(&mut hub)?;
        let epoch = profile["epoch"].clone();
        let job = hub.library(
            "libraryBegin",
            &json!({"epoch":epoch,"mode":"add","root":root}),
        )?;
        let mut args = json!({"id":job["id"],"epoch":epoch,"stage":"list","done":0,
        "result":{"paths":[path],"skipped":0,"duplicates":0}});
        hub.library("libraryRecord", &args)?;
        assert_eq!(hub.library("libraryWork", &args)?["paths"], json!([path]));
        let t = json!({"file":"f","id":"local-f","digest":"abc","lyrics":"own notes"});
        let input = json!({"path":path,"track":t,"digest":"abc"});
        args["result"] = json!([input]);
        args["stage"] = json!("scan");
        args["paused"] = json!(true);
        hub.library("libraryPause", &args)?;
        assert_eq!(hub.library("libraryRecord", &args)?["done"], 0);
        drop(hub);
        let mut hub = Hub::default();
        args["epoch"] = open(&mut hub)?["epoch"].clone();
        assert_eq!(hub.library("libraryStatus", &args)?["paused"], true);
        args["paused"] = json!(false);
        hub.library("libraryPause", &args)?;
        hub.library("libraryRecord", &args)?;
        assert_eq!(hub.library("libraryRecord", &args)?["done"], 1);
        let candidates = hub.library("libraryWork", &args)?["candidates"].clone();
        assert!(candidates[0].get("track").is_none());
        args["stage"] = json!("compare");
        args["done"] = json!(1);
        args["result"] = json!({"proposed":candidates,"ambiguous":0,"missing":0});
        hub.library("libraryRecord", &args)?;
        assert_eq!(hub.library("libraryCommit", &args)?["changed"], 1);
        assert!(hub.library("libraryCommit", &args).is_err());
        assert_eq!(hub.library("libraryFiles", &args)?, json!([t]));
        hub.run(
            &legacy,
            "storageWrite",
            json!({"epoch":args["epoch"],"value":{"queue":[t,t],"position":1,
        "resume":{"id":"local-f","time":14},"lists":[{"id":"a","tracks":[t,t]}]}}),
        )?;
        let before = hub.run(&legacy, "storageRead", Value::Null)?;
        let job = hub.library(
            "libraryBegin",
            &json!({"epoch":args["epoch"],"mode":"repair","root":moved}),
        )?;
        args["id"] = job["id"].clone();
        args["stage"] = json!("list");
        args["done"] = json!(0);
        args["result"] = json!({"paths":[new_path],"duplicates":0,"skipped":0});
        hub.library("libraryRecord", &args)?;
        args["stage"] = json!("scan");
        args["result"] = json!([{"path":new_path,"digest":"abc"}]);
        hub.library("libraryRecord", &args)?;
        args["stage"] = json!("compare");
        args["done"] = json!(1);
        args["result"] = json!({"missing":1,"ambiguous":0,"proposed":[{"key":"f","old":path,"path":new_path,
         "digest":"abc","verified":true,"from":"Запись.wav","to":"Ночь.wav"}]});
        hub.library("libraryRecord", &args)?;
        hub.run(
            &legacy,
            "chooseLocal",
            json!({"epoch":args["epoch"],"value":"Второй"}),
        )?;
        let alt = open(&mut hub)?;
        assert!(hub.library("libraryCommit", &args).is_err());
        assert!(hub.library("libraryStatus", &alt)?.is_null());
        let other = hub.library(
            "libraryBegin",
            &json!({"epoch":alt["epoch"],"mode":"add","root":root.join("Nested")}),
        )?;
        assert_eq!(other["inherited"], true);
        hub.library(
            "libraryCancel",
            &json!({"id":other["id"],"epoch":alt["epoch"]}),
        )?;
        hub.run(
            &legacy,
            "chooseLocal",
            json!({"epoch":alt["epoch"],"value":profile["owner"]}),
        )?;
        args["epoch"] = open(&mut hub)?["epoch"].clone();
        assert_eq!(hub.library("libraryCommit", &args)?["changed"], 1);
        assert_eq!(hub.run(&legacy, "storageRead", Value::Null)?, before);
        assert_eq!(
            hub.run(&legacy, "mount", Value::Null)?["f"],
            json!(new_path)
        );

        // Removing the library row leaves the playlist binding in place.
        // A second profile can scan that path, without claiming the recording.
        hub.run(
            &legacy,
            "storageWrite",
            json!({"epoch":args["epoch"],"value":{"files":[]}}),
        )?;
        hub.run(
            &legacy,
            "chooseLocal",
            json!({"epoch":args["epoch"],"value":alt["owner"]}),
        )?;
        let epoch = open(&mut hub)?["epoch"].clone();
        let job = hub.library(
            "libraryBegin",
            &json!({"epoch":epoch,"mode":"add","root":moved}),
        )?;
        let mut args = json!({"id":job["id"],"epoch":epoch,"stage":"list","done":0,
            "result":{"paths":[new_path],"duplicates":0,"skipped":0}});
        assert_eq!(hub.library("libraryWork", &args)?["known"], json!([]));
        hub.library("libraryRecord", &args)?;
        args["stage"] = json!("scan");
        args["result"] = json!([{"path":new_path,"digest":"abc",
            "track":{"id":"local-new","file":"new","digest":"abc","title":"Rescanned"}}]);
        hub.library("libraryRecord", &args)?;
        args["stage"] = json!("compare");
        args["done"] = json!(1);
        let work = hub.library("libraryWork", &args)?;
        assert_eq!(work["known"], json!([]));
        args["result"] = json!({"proposed":work["candidates"],"missing":0,"ambiguous":0});
        hub.library("libraryRecord", &args)?;
        assert_eq!(
            hub.library("libraryCommit", &args)?,
            json!({"changed":1,"conflicts":1})
        );
        assert_eq!(
            hub.library("libraryFiles", &args)?,
            json!([
                {"id":"local-f","file":"f","digest":"abc","title":"Rescanned"}
            ])
        );
        let bindings = hub.run(&legacy, "mount", Value::Null)?;
        assert_eq!(bindings, json!({"f":new_path}));
        let job = hub.library(
            "libraryBegin",
            &json!({"epoch":epoch,"mode":"add","root":moved}),
        )?;
        let scan = json!({"epoch":epoch,"id":job["id"]});
        assert_eq!(
            hub.library("libraryWork", &scan)?["known"][0]["path"],
            json!(new_path)
        );
        hub.library("libraryCancel", &scan)?;
        let ownership = json!({"epoch":epoch,"value":{"file":"f"}});
        assert!(hub.run(&legacy, "ownedRecording", ownership).is_err());
        hub.run(
            &legacy,
            "chooseLocal",
            json!({"epoch":epoch,"value":profile["owner"]}),
        )?;
        let epoch = open(&mut hub)?["epoch"].clone();
        let ownership = json!({"epoch":epoch,"value":{"file":"f"}});
        assert_eq!(
            hub.run(&legacy, "ownedRecording", ownership)?["path"],
            json!(new_path)
        );
        assert_eq!(
            hub.run(&legacy, "storageRead", Value::Null)?["lists"],
            before["lists"]
        );
        Ok(())
    }
}
