use luma_files::{Files, Library};
use serde_json::{Value, json};
use std::{
    fs::{self, File, FileTimes},
    path::Path,
    time::{Duration, UNIX_EPOCH},
};
use tempfile::tempdir;

const SILENCE: &str = "3fa20276d8a4131431490ed129d0b05fafa4e9c82d4339b5cf635512103d6615";

// Same single second of silence as scripts/fixture.mjs. No audio device.
fn wav() -> Vec<u8> {
    let mut wav = Vec::from(b"RIFF".as_slice());
    wav.extend(88_236_u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(44_100_u32.to_le_bytes());
    wav.extend(88_200_u32.to_le_bytes());
    wav.extend(2_u16.to_le_bytes());
    wav.extend(16_u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(88_200_u32.to_le_bytes());
    wav.resize(88_244, 0);
    wav
}

async fn stage(lib: &Library, root: &Path, name: &str, mut work: Value) -> Result<Value, String> {
    work["root"] = json!(root);
    work["id"] = json!("fixture");
    lib.call_owned("__folder", vec![json!(name), work], None)
        .await
}

#[tokio::test]
async fn stable_ids_names_stamps_and_repeated_folder_imports() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("Музыка");
    let album = root.join("Альбом");
    fs::create_dir_all(&album).unwrap();
    let first = album.join("Первая.WAV");
    let second = album.join("Вторая.wav");
    let outside = tmp.path().join("outside.wav");
    for name in [&first, &second, &outside] {
        fs::write(name, wav()).unwrap();
    }
    fs::write(album.join("readme.txt"), b"ignored").unwrap();
    let mtime = UNIX_EPOCH + Duration::from_secs(1_700_000_000) + Duration::from_nanos(123_456_700);
    File::options()
        .write(true)
        .open(&first)
        .unwrap()
        .set_times(FileTimes::new().set_modified(mtime))
        .unwrap();
    let files = Files::default();
    let lib = Library::new(tmp.path().into(), files.clone());
    let list = stage(&lib, &root, "list", json!({"known":[]}))
        .await
        .unwrap();
    assert_eq!(
        list,
        json!({"paths":[second,first],"skipped":0,"duplicates":0})
    );
    let rows = stage(
        &lib,
        &root,
        "scan",
        json!({"mode":"add","paths":list["paths"]}),
    )
    .await
    .unwrap();
    let row = &rows[1];
    let track = &row["track"];
    let key = track["file"].as_str().unwrap();
    assert!(uuid::Uuid::parse_str(key).is_ok());
    assert_eq!(track["id"], format!("local-{key}"));
    assert_eq!(track["title"], "Первая");
    assert_eq!(track["titleFromFile"], true);
    assert_eq!(track["artist"], "Локальный файл");
    assert_eq!(track["seconds"].as_f64(), Some(1.0));
    assert_eq!(track["cover"], "");
    assert_eq!(track["format"], "WAV · Lossless · 16 бит · 44,1 кГц");
    assert_eq!(track["digest"], SILENCE);
    assert_eq!(row["digest"], SILENCE);
    assert_eq!(row["bytes"], 88_244);
    assert_eq!(row["modified"], "1700000000123456700");
    assert_eq!(row["path"], json!(first));

    let added = stage(
        &lib,
        &root,
        "compare",
        json!({"mode":"add","known":[],"candidates":rows}),
    )
    .await
    .unwrap();
    assert_eq!(added["proposed"], rows);
    assert_eq!(stage(&lib, &root, "check", added).await.unwrap(), true);
    let known = json!([{"path":first,"key":key},{"path":second,"key":"other"}]);
    let repeat = stage(&lib, &root, "list", json!({"known":known}))
        .await
        .unwrap();
    assert_eq!(repeat, json!({"paths":[],"skipped":0,"duplicates":2}));
    let same = stage(
        &lib,
        &album,
        "compare",
        json!({"mode":"add","known":known,"candidates":rows}),
    )
    .await
    .unwrap();
    assert_eq!(same, json!({"proposed":[],"ambiguous":0,"missing":0}));

    // The crate never mounts a binding before its caller commits it.
    assert!(files.read().unwrap().is_empty());
    files.write().unwrap().insert(key.into(), first.clone());
    let picked = lib
        .call("pick", &[json!("files"), json!([first])], None)
        .await
        .unwrap();
    assert_eq!(picked["items"][0], *track);
    assert_eq!(picked["bindings"][key], json!(first));
    let lost = album.join("gone.wav");
    let escaped = root.join("..").join("outside.wav");
    let invalid = stage(
        &lib,
        &root,
        "scan",
        json!({"mode":"add","paths":[outside,escaped,lost,root]}),
    )
    .await
    .unwrap();
    assert_eq!(invalid, json!([null, null, null, null]));
    assert!(
        stage(&lib, &lost, "list", json!({"known":[]}))
            .await
            .unwrap_err()
            .contains("недоступна")
    );
    assert!(
        stage(&lib, &lost, "scan", json!({"paths":[]}))
            .await
            .unwrap_err()
            .contains("продолжите")
    );
}

#[tokio::test]
async fn verified_repair_and_legacy_ambiguities_never_choose_by_order() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let file = root.join("Переименованная.wav");
    let old = root.join("Первая.wav");
    let twin = root.join("Копия.wav");
    let legacy = root.join("отключена").join("Переименованная.wav");
    fs::write(&file, wav()).unwrap();
    let stamp = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let reset = || {
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(stamp)
            .unwrap()
    };
    reset();
    let lib = Library::new(root.into(), Files::default());
    let scan = stage(&lib, root, "scan", json!({"mode":"repair","paths":[file]}))
        .await
        .unwrap();
    let mut row = scan[0].clone();
    assert!(row.get("track").is_none());
    assert_eq!(row["digest"], SILENCE);
    row["slot"] = json!(17);
    let entry = json!({"key":"keep-id","path":old,"digest":SILENCE});
    let named = json!({"key":"legacy","path":legacy,"digest":null});
    let compare = |known, candidates| {
        stage(
            &lib,
            root,
            "compare",
            json!({"mode":"repair","known":known,"candidates":candidates}),
        )
    };
    let moved = compare(json!([entry]), json!([row])).await.unwrap();
    assert_eq!(moved["missing"], 1);
    let change = &moved["proposed"][0];
    assert_eq!(change["verified"], true);
    assert_eq!(change["old"], json!(old));
    assert_eq!(change["path"], json!(file));
    assert_eq!(change["key"], "keep-id");
    assert_eq!(change["slot"], 17);
    assert_eq!(change["from"], "Первая.wav");
    assert_eq!(change["to"], "Переименованная.wav");
    assert_eq!(
        stage(&lib, root, "check", moved.clone()).await.unwrap(),
        true
    );
    let mut another = row.clone();
    another["path"] = json!(twin);
    for choices in [json!([row, another]), json!([another, row])] {
        let r = compare(json!([entry]), choices).await.unwrap();
        assert_eq!(r, json!({"missing":1,"ambiguous":1,"proposed":[]}));
    }
    let missing_twice = json!([entry,{"key":"two","path":twin,"digest":SILENCE}]);
    let r = compare(missing_twice, json!([row])).await.unwrap();
    assert_eq!(r, json!({"missing":2,"ambiguous":2,"proposed":[]}));
    let r = compare(json!([named]), json!([row])).await.unwrap();
    assert_eq!(r["proposed"][0]["verified"], false);
    let r = compare(json!([named, entry]), json!([row])).await.unwrap();
    assert_eq!(r["proposed"].as_array().unwrap().len(), 1);
    assert_eq!(r["proposed"][0]["key"], "keep-id");
    assert_eq!(r["ambiguous"], 1);
    for known in [json!([entry]), json!([named])] {
        let add = stage(
            &lib,
            root,
            "compare",
            json!({"mode":"add","known":known,"candidates":[row]}),
        )
        .await
        .unwrap();
        assert_eq!(add["proposed"], json!([]));
        assert_eq!(add["ambiguous"], 1);
    }

    // Reappearing original and a different file of identical length & mtime
    // must both invalidate the approval.
    fs::write(&old, wav()).unwrap();
    assert!(stage(&lib, root, "check", moved.clone()).await.is_err());
    fs::remove_file(&old).unwrap();
    let mut changed = wav();
    *changed.last_mut().unwrap() = 1;
    fs::write(&file, changed).unwrap();
    reset();
    assert!(
        stage(&lib, root, "check", moved)
            .await
            .unwrap_err()
            .contains("изменились")
    );
}

#[tokio::test]
async fn relative_bindings_and_invalid_tags_use_the_3x_fallbacks() {
    let tmp = tempfile::tempdir_in(".").unwrap();
    let root = Path::new(".").join(tmp.path().file_name().unwrap());
    let file = root.join("Без альбома.wav");
    let bad = root.join("Повреждённая.flac");
    let empty = root.join("Пустая.mp3");
    let cover = root.join("Cover.PNG");
    fs::write(&file, wav()).unwrap();
    fs::write(&bad, b"invalid").unwrap();
    fs::write(&empty, []).unwrap();
    fs::write(&cover, b"image").unwrap();
    let files = Files::default();
    files
        .write()
        .unwrap()
        .insert("old-key".into(), file.clone());
    let lib = Library::new(root.clone(), files.clone());
    let pick = lib
        .call("pick", &[json!("files"), json!([file, bad])], None)
        .await
        .unwrap();
    assert_eq!(pick["items"][0]["file"], "old-key");
    assert_eq!(pick["items"][1]["title"], "Повреждённая");
    assert_eq!(pick["items"][1]["format"], "");
    let pic = lib
        .call("pick", &[json!("cover"), json!([cover])], None)
        .await
        .unwrap();
    let id = pic["items"][0]
        .as_str()
        .unwrap()
        .strip_prefix("nm://app/files/")
        .unwrap();
    assert_eq!(pic["bindings"][id], json!(cover));
    assert!(
        lib.call("pick", &[json!("cover"), json!([file])], None)
            .await
            .is_err()
    );
    assert!(
        lib.call("pick", &[json!("files"), json!([empty])], None)
            .await
            .is_err()
    );
    let rows = stage(
        &lib,
        &root,
        "scan",
        json!({"mode":"add","paths":[file,bad,empty,cover]}),
    )
    .await
    .unwrap();
    assert_eq!(rows[0]["digest"], SILENCE);
    assert_eq!(
        &rows.as_array().unwrap()[1..],
        &[Value::Null, Value::Null, Value::Null]
    );
    let tags = lib
        .call(
            "readCatalogTags",
            &[json!(["old-key", file, 1, null, "constructor"])],
            None,
        )
        .await
        .unwrap();
    assert_eq!(tags, json!([{}, null, null, null, null]));
    assert!(
        lib.call("readCatalogTags", &[json!(vec!["old-key"; 9])], None)
            .await
            .is_err()
    );
    assert!(
        lib.call("readCatalogTags", &[json!("old-key")], None)
            .await
            .is_err()
    );
    fs::remove_file(&file).unwrap();
    assert_eq!(
        lib.call("readCatalogTags", &[json!(["old-key"])], None)
            .await
            .unwrap(),
        json!([null])
    );
}

#[tokio::test]
async fn cancel_and_retry_exclusive_job() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let file = root.join("sample.wav");
    fs::write(&file, wav()).unwrap();
    let lib = Library::new(root.into(), Files::default());
    let paths = vec![file; 2_000];
    let id = [json!("fixture")];
    let (running, concurrent, cancel) = tokio::join!(
        biased;
        stage(&lib, root, "scan", json!({"mode":"add","paths":paths})),
        stage(&lib, root, "list", json!({"known":[]})),
        lib.call("__cancelFolder", &id, None),
    );
    assert!(cancel.is_ok());
    assert!(running.unwrap_err().contains("отменена"));
    assert!(concurrent.unwrap_err().contains("запущена"));
    let retry = stage(&lib, root, "list", json!({"known":[]}))
        .await
        .unwrap();
    assert_eq!(retry["paths"].as_array().unwrap().len(), 1);
}
