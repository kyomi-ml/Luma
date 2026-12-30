use super::*;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn fixture() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nosociety-db-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn second_occurrence_and_checkpoint_are_atomic() -> Result<()> {
    let dir = fixture();
    let mut store = Store::default();
    let state = json!({"queue":[{"id":"a"},{"id":"b"},{"id":"a"}],"position":2,
        "resume":{"id":"a","time":80},"lists":[{"id":"p","tracks":[{"id":"b"},{"id":"b"}]}],
        "volume":0,"settings":{"updates":false}});
    let initial = store.run(&dir, "storageImport", state)?;
    let c = store.conn.as_mut().unwrap();
    assert_eq!(
        c.query_row("SELECT count(*) FROM tracks", [], |r| r.get::<_, i64>(0))?,
        2
    );
    let id = c.query_row("SELECT current_id FROM playback", [], |r| {
        r.get::<_, i64>(0)
    })?;
    {
        let tx = c.transaction()?;
        apply(&tx, &json!({"position":1,"queue":[{"id":"b"},{"id":"c"}]}))?;
        // Simulate cancellation before commit.
    }
    assert!(
        store
            .run(
                &dir,
                "storageWrite",
                json!({"queue":[{"id":"d"}],"position":4})
            )
            .is_err()
    );
    assert_eq!(
        Store::default().run(&dir, "storageRead", Value::Null)?,
        initial
    );
    store.run(
        &dir,
        "storageWrite",
        json!({"position":2,"resume":{"id":"a","time":81}}),
    )?;
    let c = store.conn.as_ref().unwrap();
    assert_eq!(
        id,
        c.query_row("SELECT current_id FROM playback", [], |r| r
            .get::<_, i64>(0))?
    );
    drop(store);
    let new = Store::default().run(&dir, "storageImport", json!({}))?;
    assert_eq!(new["resume"]["time"], 81);
    assert_eq!(new["position"], 2);
    let restored = fixture();
    fs::copy(dir.join(BACKUP), restored.join(DB))?;
    assert_eq!(
        Store::default().run(&restored, "storageRead", Value::Null)?,
        initial
    );
    Ok(())
}

#[test]
fn retired_profile_values_remain_on_disk_only() -> Result<()> {
    let dir = fixture();
    let mut store = Store::default();
    store.run(&dir, "storageImport", json!({"volume":0.2}))?;
    store.conn.as_ref().unwrap().execute(
        "INSERT INTO profile_values(key,value) VALUES('retiredLinks','[1,2]')",
        [],
    )?;
    store.run(&dir, "storageWrite", json!({"volume":0.4}))?;
    let state = store.run(&dir, "storageRead", Value::Null)?;
    assert_eq!(state["volume"], 0.4);
    assert!(state.get("retiredLinks").is_none());
    assert!(
        store
            .run(&dir, "storageWrite", json!({"retiredLinks":[]}))
            .is_err()
    );
    let old: String = store.conn.as_ref().unwrap().query_row(
        "SELECT value FROM profile_values WHERE key='retiredLinks'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(old, "[1,2]");
    Ok(())
}

#[test]
fn staging_and_path_recovery() -> Result<()> {
    let dir = fixture();
    let legacy = dir.join("files.json");
    fs::write(&legacy, b"{")?;
    let mut db = Store::default();
    assert!(db.run(&dir, "storageImport", json!({})).is_err());
    assert!(!dir.join(DB).exists());
    fs::write(&legacy, br#"{"clip":"track.wav"}"#)?;
    assert!(
        db.run(&dir, "storageImport", json!({"lists":[{"tracks":42}]}))
            .is_err()
    );
    assert!(!dir.join(DB).exists());
    db.run(&dir, "storageImport", json!({}))?;
    db.run(&dir, "bind", json!({"other":"B.wav"}))?;
    assert!(db.run(&dir, "bind", json!({"clip":"C.wav"})).is_err());
    assert_eq!(
        db.run(&dir, "mount", Value::Null)?,
        json!({"clip":"track.wav","other":"B.wav"})
    );
    assert_eq!(fs::read_to_string(legacy)?, r#"{"clip":"track.wav"}"#);
    Ok(())
}

#[test]
fn rollback_if_disk_full() -> Result<()> {
    let dir = fixture();
    let mut db = Store::default();
    let old = db.run(&dir, "storageImport", json!({"queue":[{"id":"a"}]}))?;
    let c = db.conn.as_mut().unwrap();
    let pages: i64 = c.query_row("PRAGMA page_count", [], |r| r.get(0))?;
    c.pragma_update(None, "max_page_count", pages)?;
    let large = json!({"position":0,"queue":[{"id":"b","lyrics":"x".repeat(1024*1024)}]});
    let error = db.run(&dir, "storageWrite", large).unwrap_err();
    assert!(error.to_string().contains("full"), "{error}");
    drop(db);
    assert_eq!(Store::default().run(&dir, "storageRead", Value::Null)?, old);
    Ok(())
}

#[test]
#[ignore = "large synthetic profile"]
fn capacity() -> Result<()> {
    for size in [1900, 10_000, 100_000, 150_000] {
        let dir = fixture();
        let data:Vec<_>=(0..size).map(|i|json!({"id":i.to_string(),"title":format!("Трек {i}"),"artist":"Тест","seconds":120})).collect();
        let t = Instant::now();
        let mut initial = Store::default().run(&dir, "storageImport", json!({"files":data}))?;
        let migration = t.elapsed();
        assert_eq!(initial["files"], Value::Array(data));
        let files = initial["files"].take();
        let t = Instant::now();
        let recovered = Store::default().run(&dir, "storageRead", Value::Null)?;
        let reopen = t.elapsed();
        assert_eq!(recovered["files"], files);
        println!(
            "{size} tracks: migration+backup {migration:?}, reopen {reopen:?}, {} bytes",
            fs::metadata(dir.join(DB))?.len()
        );
    }
    Ok(())
}

#[test]
fn resume_staging_only_with_matching_prefix() -> Result<()> {
    let dir = fixture();
    let mut db = Store::default();
    let mut files: Vec<_> = (0..4097).map(|id| json!({"id":id})).collect();
    files[4096] = Value::Null;
    assert!(
        db.run(&dir, "storageImport", json!({"files":files}))
            .is_err()
    );
    let stage = dir.join("library-staging.sqlite3");
    let staged = connect(&stage)?;
    assert_eq!(get_rows(&staged, "files")?.as_array().unwrap().len(), 4096);
    drop(staged);
    assert!(!dir.join(DB).exists());
    files[4096] = json!({"id":"last"});
    assert_eq!(
        db.run(&dir, "storageImport", json!({"files":files}))?["files"],
        json!(files)
    );
    let c = db.conn.as_ref().unwrap();
    assert_eq!(
        c.query_row(
            "SELECT min(id) FROM entries WHERE collection='files'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    let dir = fixture();
    let mut db = Store::default();
    assert!(
        db.run(&dir, "storageImport", json!({"files":files,"lists":false}))
            .is_err()
    );
    let revised = json!([{"id":"updated"}]);
    assert_eq!(
        db.run(&dir, "storageImport", json!({"files":revised}))?["files"],
        revised
    );
    Ok(())
}

#[test]
fn separate_starts_and_intervals() -> Result<()> {
    let dir = fixture();
    let mut db = Store::default();
    db.run(&dir, "storageImport", json!({"counts":{"played":12}}))?;
    let event = json!({"id":"one","track":"a","source":"file","started":1,"at":1,"played":1200});
    db.run(&dir, "storageWrite", json!({"listening":{"x":event}}))?;
    db.run(
        &dir,
        "storageWrite",
        json!({"listening":{"x":event,"y":event}}),
    )?;
    let c = db.conn.as_ref().unwrap();
    let stats = || {
        c.query_row(
            "SELECT count(DISTINCT event_id),sum(played_ms) FROM listen_intervals",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
    };
    assert_eq!(stats()?, (1, 2400));
    db.run(&dir, "storageWrite", json!({"clearListening":true}))?;
    assert_eq!(
        db.conn
            .as_ref()
            .unwrap()
            .query_row("SELECT count(*) FROM listen_intervals", [], |r| r
                .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn file_matches_are_profile_local_and_do_not_replace_shared_tags() -> Result<()> {
    let root = fixture().join("v5");
    fs::create_dir(&root)?;
    let mut hub = profiles::Hub::default();
    let identity = json!({"account":{"uid":307},"snapshot":{}});
    let first = hub.run(&root, "profileOpen", identity.clone())?;
    let files = json!([{"id":"local-K","file":"K","title":"Sample","digest":"bytes"}]);
    let matches = json!({"uid":"307","entries":{"K":{"match":{"id":"547","album":"Album"}}}});
    let patch = json!({"epoch":first["epoch"],"value":{"files":files,"fileMatches":matches}});
    hub.run(&root, "storageWrite", patch.clone())?;
    hub.run(&root, "profileOpen", json!({"account":{"uid":308}}))?;
    assert!(hub.run(&root, "storageWrite", patch).is_err());
    let other = hub.run(&root, "storageRead", Value::Null)?;
    assert_eq!(other["files"], files);
    assert!(other.get("fileMatches").is_none());
    drop(hub);
    let mut reopened = profiles::Hub::default();
    reopened.run(&root, "profileOpen", identity)?;
    let state = reopened.run(&root, "storageRead", Value::Null)?;
    assert_eq!(state["fileMatches"], matches);
    assert_eq!(state["files"], files);
    Ok(())
}

#[test]
fn recording_exports_require_active_owner_mounted_recording_and_epoch() -> Result<()> {
    let root = fixture().join("v5");
    fs::create_dir(&root)?;
    let mut hub = profiles::Hub::default();
    let first = hub.run(
        &root,
        "profileOpen",
        json!({"account":{"uid":301},"snapshot":{}}),
    )?;
    let epoch = &first["epoch"];
    hub.run(
        &root,
        "bind",
        json!({"epoch":epoch,"value":{"K":"fake.wav","unused":"old.wav"}}),
    )?;
    hub.run(
        &root,
        "storageWrite",
        json!({"epoch":epoch,"value":{
            "files":[{"file":"K","id":"local-K","artist":"old","digest":"sample"}],
            "fileTags":{"K":{"patch":{"artist":"new"},"digest":"sample"}},
        }}),
    )?;
    let request = json!({"epoch":epoch,"value":{"file":"K","path":"invalid.wav"}});
    let owned = hub.run(&root, "ownedRecording", request.clone())?;
    assert_eq!(owned["path"], "fake.wav");
    assert_eq!(owned["tags"]["artist"], "new");
    assert!(
        hub.run(
            &root,
            "ownedRecording",
            json!({"epoch":epoch,"value":{"file":"unused"}})
        )
        .is_err()
    );
    let second = hub.run(&root, "profileOpen", json!({"account":{"uid":302}}))?;
    assert!(hub.run(&root, "ownedRecording", request).is_err());
    assert!(
        hub.run(
            &root,
            "ownedRecording",
            json!({"epoch":second["epoch"],"value":{"file":"K"}})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn imported_list_persists_versions_and_repeated_slots() -> Result<()> {
    let root = fixture().join("v5");
    fs::create_dir(&root)?;
    let profile = json!({"account":{"uid":303},"snapshot":{}});
    let mut hub = profiles::Hub::default();
    let first = hub.run(&root, "profileOpen", profile.clone())?;
    let rows: Vec<_>=(0..50_000).map(|i|json!({"id":format!("{}",i%5),"version":if i%2==0 {"Live"} else {"Mix"},"artist":"Sample","seconds":180})).collect();
    let lists = json!([{"id":"demo","title":"Sample","shared":false,"tracks":rows}]);
    hub.run(
        &root,
        "storageWrite",
        json!({"epoch":first["epoch"],"value":{"lists":lists}}),
    )?;
    drop(hub);
    let mut hub = profiles::Hub::default();
    hub.run(&root, "profileOpen", profile)?;
    let result = hub.run(&root, "storageRead", Value::Null)?;
    assert_eq!(
        result["lists"][0]["tracks"].as_array().map(Vec::len),
        Some(50_000)
    );
    assert!(
        result["lists"] == lists,
        "row order, identity or track versions changed"
    );
    Ok(())
}

#[test]
fn file_tags_stay_with_the_current_profile() -> Result<()> {
    let v5 = fixture().join("v5");
    fs::create_dir(&v5)?;
    let mut hub = profiles::Hub::default();
    let a = json!({"account":{"uid":71},"snapshot":{}});
    let first = hub.run(&v5, "profileOpen", a.clone())?;
    let tracks = json!([{"id":"local-a","file":"a","album":"Base"}]);
    let tags = json!({"a":{"patch":{"album":"Personal","discNumber":2}}});
    hub.run(
        &v5,
        "storageWrite",
        json!({"epoch":first["epoch"],"value":{"files":tracks}}),
    )?;
    hub.run(
        &v5,
        "storageWrite",
        json!({"epoch":first["epoch"],"value":{"fileTags":tags}}),
    )?;
    hub.run(&v5, "profileOpen", json!({"account":{"uid":72}}))?;
    let other = hub.run(&v5, "storageRead", Value::Null)?;
    assert!(other["fileTags"].is_null());
    assert_eq!(other["files"], tracks);
    hub.run(&v5, "profileOpen", a)?;
    let initial = hub.run(&v5, "storageRead", Value::Null)?;
    assert_eq!(initial["fileTags"], tags);
    assert_eq!(initial["files"], tracks);
    Ok(())
}

#[test]
fn endpoint_level_and_eq_stay_personal_after_restart() -> Result<()> {
    let root = fixture().join("v5");
    fs::create_dir(&root)?;
    let mut hub = profiles::Hub::default();
    let open = |uid| json!({"account":{"uid":uid},"snapshot":{}});
    for (uid, level, bass) in [(711, 0.76, 3), (712, 0.12, -2)] {
        let profile = hub.run(&root, "profileOpen", open(uid))?;
        let initial = hub.run(&root, "storageRead", Value::Null)?;
        assert!(initial["settings"]["outputSound"]["dev"].is_null());
        if uid == 712 {
            assert_eq!(initial["settings"]["outputs"]["dev"], "headphones");
            assert_eq!(initial["settings"]["keysOn"], true);
        }
        hub.run(
            &root,
            "storageWrite",
            json!({"epoch":profile["epoch"],"value":{"settings":{
                "keysOn":true,"outputs":{"dev":"headphones"},"lastSoundOutput":"dev",
                "outputSound":{"dev":{"volume":level,"eq":{"bass":bass}}}
            }}}),
        )?;
    }
    drop(hub);
    let mut hub = profiles::Hub::default();
    for (uid, level, bass) in [(711, 0.76, 3), (712, 0.12, -2)] {
        hub.run(&root, "profileOpen", open(uid))?;
        let state = hub.run(&root, "storageRead", Value::Null)?;
        assert_eq!(
            state["settings"]["outputSound"]["dev"],
            json!({"volume":level,"eq":{"bass":bass}})
        );
    }
    Ok(())
}

#[test]
fn old_shared_output_can_only_lower_the_level_once_and_preserves_mute() -> Result<()> {
    let root = fixture().join("v5");
    fs::create_dir(&root)?;
    let mut hub = profiles::Hub::default();
    let profile = hub.run(&root, "profileOpen", json!({"snapshot":{}}))?;
    hub.run(
        &root,
        "storageWrite",
        json!({"epoch":profile["epoch"],"value":{
            "volume":0,"beforeMute":0.9,"settings":{"lastSoundOutput":"dev"}
        }}),
    )?;
    drop(hub);
    let db = connect(&root.with_file_name("v6").join("device.sqlite3"))?;
    db.execute("INSERT INTO device_values VALUES('common',?)",
        [json!({"outputs":{"dev":"headphones"},"outputSound":{"dev":{"volume":0.12,"eq":{"bass":8}}}}).to_string()])?;
    drop(db);
    let mut hub = profiles::Hub::default();
    let profile = hub.run(&root, "profileOpen", json!({}))?;
    let state = hub.run(&root, "storageRead", Value::Null)?;
    assert_eq!(state["volume"], 0);
    assert_eq!(state["beforeMute"], 0.12);
    assert_eq!(state["settings"]["outputs"]["dev"], "headphones");
    assert!(state["settings"]["outputSound"]["dev"].is_null());
    hub.run(
        &root,
        "storageWrite",
        json!({"epoch":profile["epoch"],"value":{"volume":0.5}}),
    )?;
    hub.run(&root, "profileOpen", json!({}))?;
    assert_eq!(hub.run(&root, "storageRead", Value::Null)?["volume"], 0.5);
    Ok(())
}

#[test]
fn bad_legacy_playlist_rejects_the_whole_selection_and_keeps_the_offer() -> Result<()> {
    let root = fixture().join("v5");
    fs::create_dir(&root)?;
    let mut hub = profiles::Hub::default();
    let profile = hub.run(
        &root,
        "profileOpen",
        json!({"snapshot":{
            "lists":[{"id":"ok","tracks":[]},42],"history":[{"id":"a"}]
        }}),
    )?;
    let request = json!({"epoch":profile["epoch"],"value":{"groups":["history","collections"]}});
    for _ in 0..2 {
        assert!(hub.run(&root, "importSelected", request.clone()).is_err());
        assert_eq!(hub.run(&root, "profileInfo", Value::Null)?, profile);
        let state = hub.run(&root, "storageRead", Value::Null)?;
        assert_eq!(state["history"], json!([]));
        assert_eq!(state["lists"], json!([]));
    }
    hub.run(
        &root,
        "importSelected",
        json!({"epoch":profile["epoch"],"value":{"groups":["history"]}}),
    )?;
    assert_eq!(
        hub.run(&root, "storageRead", Value::Null)?["history"][0]["id"],
        "a"
    );
    Ok(())
}

#[test]
fn partial_legacy_import_and_later_expire_on_restart_even_after_upgrade() -> Result<()> {
    let root = fixture().join("v5");
    fs::create_dir(&root)?;
    let mut hub = profiles::Hub::default();
    let profile = hub.run(
        &root,
        "profileOpen",
        json!({"snapshot":{
            "queue":[{"id":"b"}],"position":0,"history":[{"id":"a"}],"journal":[],
            "counts":{"played":0,"failed":3,"replaced":0}
        }}),
    )?;
    hub.run(
        &root,
        "importSelected",
        json!({"epoch":profile["epoch"],"value":{"groups":["history"]}}),
    )?;
    assert_eq!(hub.run(&root, "profileOpen", json!({}))?["deferred"], true);
    drop(hub);
    let db = connect(&root.with_file_name("v6").join("device.sqlite3"))?;
    db.execute_batch(
        "DELETE FROM device_values WHERE key='groupsV2';
        INSERT INTO device_values VALUES('deferred','true'),('groups','{\"queue\":1}');",
    )?;
    drop(db);
    let mut again = profiles::Hub::default();
    let remaining = json!({"queue":1,"statistics":3});
    let profile = again.run(&root, "profileOpen", json!({}))?;
    assert_eq!(profile["groups"], remaining);
    assert_eq!(profile["deferred"], false);
    again.run(&root, "deferImport", profile)?;
    assert_eq!(
        again.run(&root, "profileInfo", Value::Null)?["deferred"],
        true
    );
    drop(again);
    let mut again = profiles::Hub::default();
    let profile = again.run(&root, "profileOpen", json!({}))?;
    assert_eq!(profile["groups"], remaining);
    assert_eq!(profile["deferred"], false);
    again.run(
        &root,
        "importSelected",
        json!({"epoch":profile["epoch"],
        "value":{"groups":["queue","history","statistics"]}}),
    )?;
    let state = again.run(&root, "storageRead", Value::Null)?;
    assert_eq!(state["history"], json!([{"id":"a"}]));
    assert_eq!(state["queue"], json!([{"id":"b"}]));
    assert_eq!(state["counts"]["failed"], 3);
    assert_eq!(
        again.run(&root, "profileInfo", Value::Null)?["groups"],
        json!({})
    );
    Ok(())
}

#[test]
fn separate_profiles_share_files_and_only_published_lists() -> Result<()> {
    let v5 = fixture().join("v5");
    fs::create_dir(&v5)?;
    let old = json!({"queue":[{"id":"a"},{"id":"b"},{"id":"a"}],"position":2,
        "resume":{"id":"a","time":80},"lists":[{"id":"p","title":"Old","tracks":[{"id":"a"}]}],
        "history":[{"id":"a"}],"journal":[{"title":"A"}],"counts":{"played":1},
        "files":[{"id":"x","file":"x"}]});
    let mut store = Store::default();
    let source = store.run(&v5, "storageImport", old)?;
    drop(store);
    let mut hub = profiles::Hub::default();
    let a = json!({"account":{"uid":71,"name":"A"}});
    let b = json!({"account":{"uid":72,"name":"B"}});
    let one = hub.run(&v5, "profileOpen", a.clone())?;
    assert_eq!(one["groups"]["queue"], 3);
    let req = |p: &Value, v: Value| json!({"epoch":p["epoch"],"value":v});
    hub.run(&v5,"storageWrite",req(&one,json!({"settings":{"updates":false,"autoInstall":false,"privateMode":true},"homeLayout":{"start":"files"},"queue":[{"id":"new"}],"position":0})))?;
    assert!(
        hub.run(
            &v5,
            "importSelected",
            req(&one, json!({"groups":["history","queue"]}))
        )
        .is_err()
    );
    hub.run(
        &v5,
        "importSelected",
        req(&one, json!({"groups":["history"]})),
    )?;
    let partial = hub.run(&v5, "storageRead", Value::Null)?;
    assert_eq!(partial["journal"], json!([]));
    assert_eq!(partial["history"], source["history"]);
    assert_eq!(partial["queue"][0]["id"], "new");
    let all = req(
        &one,
        json!({"groups":["queue","statistics","collections","history"],"replace":true}),
    );
    hub.run(&v5, "importSelected", all.clone())?;
    hub.run(&v5, "importSelected", all)?;
    let after = hub.run(&v5, "storageRead", Value::Null)?;
    assert_eq!(after["counts"]["played"], 1);
    assert_eq!(after["position"], 2);
    assert_eq!(after["resume"]["time"], 80);
    let two = hub.run(&v5, "profileOpen", b.clone())?;
    assert_eq!(two["shared"], json!([]));
    assert!(
        hub.run(&v5, "storageWrite", req(&one, json!({"volume":1})))
            .is_err()
    );
    assert!(hub.run(&v5, "chooseLocal", req(&two, json!(1))).is_err());
    let other = hub.run(&v5, "storageRead", Value::Null)?;
    assert_eq!(other["files"], source["files"]);
    assert_eq!(
        other["settings"],
        json!({"updates":false,"autoInstall":false})
    );
    for key in ["queue", "history", "lists"] {
        assert_eq!(other[key], json!([]));
    }
    assert!(other["homeLayout"].is_null());
    let again = hub.run(&v5, "profileOpen", a.clone())?;
    let mut lists = after["lists"].clone();
    lists[0]["shared"] = json!(true);
    hub.run(&v5, "storageWrite", req(&again, json!({"lists":lists})))?;
    let shared = hub.run(&v5, "profileOpen", b.clone())?;
    assert_eq!(shared["shared"][0]["by"], "A");
    let again = hub.run(&v5, "profileOpen", a)?;
    hub.run(&v5, "storageWrite", req(&again, json!({"lists":[]})))?;
    assert_eq!(hub.run(&v5, "profileOpen", b)?["shared"], json!([]));
    assert_eq!(
        Store::default().run(&v5, "storageRead", Value::Null)?,
        source
    );
    Ok(())
}

#[test]
fn rejected_late_file_import_and_timed_listening() -> Result<()> {
    let v5 = fixture().join("v5");
    let mut hub = profiles::Hub::default();
    let guest = hub.run(&v5, "profileOpen", json!({"snapshot":{}}))?;
    let req = |p: &Value, v: Value| json!({"epoch":p["epoch"],"value":v});
    let event = json!({"id":"track-start","track":"a","source":"file","started":1000,"at":1000,"played":1200});
    hub.run(
        &v5,
        "storageWrite",
        req(&guest, json!({"listening":{"x":event}})),
    )?;
    let period = json!({"from":1500,"to":2000});
    assert_eq!(hub.run(&v5, "listenSummary", period.clone())?["ms"], 500);
    hub.run(&v5, "chooseLocal", req(&guest, json!("Луна")))?;
    let next = hub.run(&v5, "profileOpen", json!({}))?;
    assert_eq!(next["name"], "Луна");
    assert!(
        hub.run(&v5, "chooseLocal", req(&next, json!("ЛУНА")))
            .is_err()
    );
    assert!(
        hub.run(&v5, "bind", req(&guest, json!({"a":"A.wav"})))
            .is_err()
    );
    assert_eq!(hub.run(&v5, "mount", Value::Null)?, json!({}));
    assert_eq!(hub.run(&v5, "listenSummary", period)?["ms"], 0);
    Ok(())
}

#[test]
fn playlist_bindings_match_device_files_and_current_session() -> Result<()> {
    let dir = fixture();
    let v5 = dir.join("v5");
    fs::create_dir(&v5)?;
    let mut hub = profiles::Hub::default();
    let user = hub.run(&v5, "profileOpen", json!({"snapshot":{}}))?;
    let request = json!({"epoch":user["epoch"]});
    hub.run(
        &v5,
        "bind",
        json!({"epoch":user["epoch"],"value":{"x":"track.wav","old":"gone.wav","cover":"art.png"}}),
    )?;
    hub.run(
        &v5,
        "storageWrite",
        json!({"epoch":user["epoch"],"value":{"files":[{"file":"x"},{"file":"missing"}]}}),
    )?;
    assert_eq!(
        hub.run(&v5, "playlistBindings", request.clone())?,
        json!({"x":"track.wav"})
    );
    assert_eq!(hub.run(&v5, "mount", Value::Null)?["old"], "gone.wav");
    hub.run(&v5, "profileOpen", json!({}))?;
    assert!(hub.run(&v5, "playlistBindings", request).is_err());
    drop(hub);
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn yandex_sources_belong_to_current_verified_profile() -> Result<()> {
    let dir = fixture();
    let v5 = dir.join("v5");
    fs::create_dir(&v5)?;
    let mut hub = profiles::Hub::default();
    let open = |id: u64| json!({"account":{"uid":id,"name":"Owner"},"snapshot":{}});
    let a = hub.run(&v5, "profileOpen", open(77))?;
    hub.run(
        &v5,
        "bind",
        json!({"epoch":a["epoch"],"value":{"x":"track.wav"}}),
    )?;
    let request = |profile: &Value| json!({"epoch":profile["epoch"],"op":"upload","key":"x"});
    let owned = |profile: &Value| json!({"epoch":profile["epoch"],"op":"owned"});
    let batch =
        |profile: &Value, keys: Value| json!({"epoch":profile["epoch"],"op":"owned","keys":keys});
    // A binding may outlive removal from the device library. Mounting it for
    // playback alone must not make it an approved upload source.
    assert!(hub.run(&v5, "yandexContext", request(&a)).is_err());
    assert_eq!(hub.run(&v5, "yandexContext", owned(&a))?["keys"], json!([]));
    hub.run(
        &v5,
        "storageWrite",
        json!({"epoch":a["epoch"],"value":{"files":[{"file":"x"}]}}),
    )?;
    let legacy = hub.run(&v5, "yandexContext", request(&a))?;
    assert_eq!(legacy["source"]["path"], "track.wav");
    assert!(legacy["source"]["digest"].is_null());
    let mut automatic = request(&a);
    automatic["automatic"] = json!(true);
    let settings = |value: Value| json!({"epoch":a["epoch"],"value":{"settings":value}});
    hub.run(&v5, "storageWrite", settings(json!({"personalAuto":true})))?;
    assert!(hub.run(&v5, "yandexContext", automatic.clone()).is_err());
    hub.run(
        &v5,
        "storageWrite",
        settings(json!({"yandexFilesAuto":true})),
    )?;
    assert!(hub.run(&v5, "yandexContext", automatic.clone()).is_ok());
    hub.run(
        &v5,
        "storageWrite",
        settings(json!({"yandexFilesAuto":true,"privateMode":true})),
    )?;
    assert!(hub.run(&v5, "yandexContext", automatic).is_err());
    assert!(hub.run(&v5, "yandexContext", request(&a)).is_err());
    hub.run(&v5, "storageWrite", settings(json!({})))?;
    assert_eq!(
        hub.run(&v5, "yandexContext", owned(&a))?["keys"],
        json!(["x"])
    );
    hub.run(
        &v5,
        "storageWrite",
        json!({"epoch":a["epoch"],"value":{"files":[]}}),
    )?;
    assert!(hub.run(&v5, "yandexContext", request(&a)).is_err());
    assert_eq!(hub.run(&v5, "yandexContext", owned(&a))?["keys"], json!([]));
    assert_eq!(hub.run(&v5, "mount", Value::Null)?["x"], "track.wav");
    let lists = json!([{"id":"private","title":"Synthetic","tracks":[{"id":"1"}]}]);
    hub.run(
        &v5,
        "storageWrite",
        json!({"epoch":a["epoch"],"value":{"lists":lists,"files":[
            {"file":"x","digest":"mine"},{"file":"missing","digest":"unknown"}
        ]}}),
    )?;
    assert_eq!(
        hub.run(&v5, "yandexContext", request(&a))?["source"]["digest"],
        "mine"
    );
    for op in [
        "syncQueue",
        "syncPlaylists",
        "circle",
        "download",
        "state",
        "start",
    ] {
        assert!(
            hub.run(&v5, "yandexContext", json!({"epoch":a["epoch"], "op":op}))
                .is_err()
        );
    }
    let context = hub.run(&v5, "yandexContext", owned(&a))?;
    assert_eq!(context["keys"], json!(["x"]));
    for (keys, expected) in [
        (json!([]), json!([])),
        (json!(["unknown", "missing"]), json!([])),
        (json!(["missing", "x", "x"]), json!(["x"])),
    ] {
        let filtered = hub.run(&v5, "yandexContext", batch(&a, keys))?;
        assert_eq!(filtered["keys"], expected);
        assert!(!filtered.to_string().contains("track.wav"));
    }
    for invalid in [Value::Null, json!("x"), json!([1]), json!([""]), json!({})] {
        assert!(hub.run(&v5, "yandexContext", batch(&a, invalid)).is_err());
    }
    assert!(!context.to_string().contains("track.wav"));
    for key in ["queue", "playlists", "source", "position", "resume"] {
        assert!(context.get(key).is_none());
    }
    let b = hub.run(&v5, "profileOpen", open(78))?;
    assert_eq!(hub.run(&v5, "yandexContext", owned(&b))?["keys"], json!([]));
    assert_eq!(
        hub.run(&v5, "yandexContext", batch(&b, json!(["x"])))?["keys"],
        json!([])
    );
    assert!(
        hub.run(&v5, "yandexContext", batch(&a, json!(["x"])))
            .is_err()
    );
    assert!(hub.run(&v5, "yandexContext", request(&a)).is_err());
    assert!(hub.run(&v5, "yandexContext", request(&b)).is_err());
    let local = hub.run(&v5, "profileOpen", json!({}))?;
    assert!(hub.run(&v5, "yandexContext", owned(&local)).is_err());
    assert!(hub.run(&v5, "yandexContext", request(&local)).is_err());
    drop(hub);
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn shared_snapshot_is_atomic_even_across_a_profile_change() -> Result<()> {
    use std::sync::Arc;
    let root = fixture().join("v5");
    fs::create_dir(&root)?;
    let mut hub = profiles::Hub::default();
    let a = json!({"account":{"uid":301},"snapshot":{}});
    let active = hub.run(&root, "profileOpen", a.clone())?;
    let epoch = active["epoch"].as_u64().unwrap();
    let tracks = Value::Array(
        (0..2511)
            .map(|i| json!({"id":i,"title":"fixture"}))
            .collect(),
    );
    let lists = json!([{"id":"q","shared":true,"title":"test","tracks":tracks}]);
    let fields = luma_ui::SharedFields::from([
        ("files".to_owned(), Arc::new(tracks.clone())),
        ("likes".to_owned(), Arc::new(tracks.clone())),
        ("lists".to_owned(), Arc::new(lists.clone())),
        ("queue".to_owned(), Arc::new(tracks.clone())),
    ]);
    // Failed writes roll back both the profile DB and the attached device DB.
    let bad = json!({"position":9000,"resume":null});
    assert!(hub.write_snapshot(epoch, bad, &fields).is_err());
    let state = hub.run(&root, "storageRead", Value::Null)?;
    assert_ne!(state["files"], tracks);
    assert_ne!(state["lists"], lists);
    let point =
        json!({"position":1234,"resume":{"id":"1234","time":9.2},"settings":{"sounds":false}});
    hub.write_snapshot(epoch, point.clone(), &fields)?;
    let read = hub.run(&root, "storageRead", Value::Null)?;
    for (key, value) in &fields {
        assert_eq!(read[key], **value);
    }
    assert_eq!(read["position"], 1234);
    assert_eq!(read["resume"], point["resume"]);
    assert_eq!(read["settings"]["sounds"], false);
    assert!(
        hub.write_snapshot(epoch, json!({"queue":[],"position":0}), &fields)
            .is_err()
    );
    hub.run(&root, "profileOpen", json!({"account":{"uid":302}}))?;
    assert!(hub.write_snapshot(epoch, point, &fields).is_err());
    let other = hub.run(&root, "storageRead", Value::Null)?;
    assert_eq!(other["files"], tracks);
    assert_ne!(other["likes"], tracks);
    assert_ne!(other["queue"], tracks);
    assert_ne!(other["lists"], lists);
    hub.run(&root, "profileOpen", a)?;
    let reopened = hub.run(&root, "storageRead", Value::Null)?;
    assert_eq!(reopened["lists"], lists);
    assert_eq!(reopened["position"], 1234);
    Ok(())
}
