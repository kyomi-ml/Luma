use luma_files::{Files, Library};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    time::{Duration, SystemTime},
};
use tempfile::tempdir;

#[tokio::test]
async fn copies_are_scoped_and_never_derived_from_index_paths() {
    let tmp = tempdir().unwrap();
    let data = tmp.path();
    let user = data.join("cloud-v1").join("123");
    let other = data.join("cloud-v1").join("654");
    fs::create_dir_all(&user).unwrap();
    fs::create_dir_all(&other).unwrap();
    let id = "a".repeat(64);
    let foreign = "b".repeat(64);
    let part = "c".repeat(64);
    let file = user.join(format!("{id}.flac"));
    let alt = user.join(format!("{id}.audio"));
    let partial = user.join(format!("{part}.part"));
    let index = user.join("index.json");
    fs::write(&file, b"fixture").unwrap();
    fs::write(&alt, b"fallback").unwrap();
    fs::write(&partial, b"unfinished").unwrap();
    fs::write(other.join(format!("{foreign}.mp3")), b"other").unwrap();
    fs::create_dir(user.join(format!("{}.wav", "d".repeat(64)))).unwrap();
    fs::write(
        user.join(format!("{}.mp3", id.to_uppercase())),
        b"wrong case",
    )
    .unwrap();
    let lib = Library::new(data.into(), Files::default());
    let copies = |uid| lib.call("savedCopies", &[], uid);
    let bare = json!([{"id":id}]);
    for uid in [
        "",
        "../654",
        "١٢٣",
        "+123",
        "1.2",
        "123456789012345678901234567890123",
    ] {
        assert_eq!(copies(Some(uid)).await.unwrap(), json!([]));
        assert!(lib.saved_copy(uid, &foreign).await.is_none());
    }
    assert_eq!(copies(None).await.unwrap(), json!([]));
    assert_eq!(copies(Some("123")).await.unwrap(), bare);
    assert_eq!(copies(Some("654")).await.unwrap(), json!([{"id":foreign}]));
    assert_eq!(lib.saved_copy("123", &id).await, Some(file.clone()));
    for invalid in [
        &foreign,
        &part,
        &id.to_uppercase(),
        &format!("../654/{foreign}"),
    ] {
        assert_eq!(lib.saved_copy("123", invalid).await, None);
    }

    let expected = json!([{"id":id,"title":"Saved","artist":"Example","seconds":3.5}]);
    let raw = json!([
        {"id":foreign,"title":"Other user","file":"ignore"},
        {"id":id,"title":"Saved","artist":"Example","seconds":3.5,"url":"ignore","file":"ignore"}
    ]);
    fs::write(&index, raw.to_string()).unwrap();
    assert_eq!(copies(Some("123")).await.unwrap(), expected);
    let alias = other.join("linked-index");
    fs::hard_link(&index, &alias).unwrap();
    assert_eq!(copies(Some("123")).await.unwrap(), bare);
    fs::remove_file(alias).unwrap();
    let invalid = json!([null,{"id":id,"title":42},{"id":id,"title":"  "},
        {"id":id,"title":"😀".repeat(257)},{"id":id,"title":"a","artist":"private\nnote"},
        {"id":id,"title":"a","seconds":"3"},{"id":id,"title":"a","seconds":-1},
        {"id":id,"title":"a","seconds":604801},{"id":id,"title":"a","artist":null}]);
    for broken in [
        "[".into(),
        "{}".into(),
        invalid.to_string(),
        format!("{raw} trailing"),
    ] {
        fs::write(&index, broken).unwrap();
        assert_eq!(copies(Some("123")).await.unwrap(), bare);
    }
    fs::write(&index, json!([{"id":id,"title":"OK"}]).to_string()).unwrap();
    assert_eq!(
        copies(Some("123")).await.unwrap(),
        json!([{"id":id,"title":"OK","artist":"","seconds":0}])
    );

    // A profile observer also prevents callers from resolving a stale uid.
    lib.set_account(Some("654"));
    assert_eq!(copies(Some("123")).await.unwrap(), json!([]));
    assert!(lib.saved_copy("123", &id).await.is_none());
    lib.set_account(Some("123"));
    assert_eq!(lib.saved_copy("123", &id).await, Some(file.clone()));
    fs::remove_file(&file).unwrap();
    assert_eq!(lib.saved_copy("123", &id).await, Some(alt.clone()));
    fs::remove_file(&alt).unwrap();
    assert_eq!(lib.saved_copy("123", &id).await, None);
    assert_eq!(copies(Some("123")).await.unwrap(), json!([]));
    lib.set_account(None);
    assert!(lib.saved_copy("654", &foreign).await.is_none());
}

#[tokio::test]
async fn cleanup_only_deletes_freshly_revalidated_catalog_files() {
    let tmp = tempdir().unwrap();
    let data = tmp.path();
    let uid = "101";
    let user = data.join("cloud-v1").join(uid);
    let uid = Some(uid);
    fs::create_dir_all(&user).unwrap();
    let id = "e".repeat(64);
    let cover = data.join(format!("art-{id}.jpeg"));
    let partial = user.join(format!("{id}.part"));
    let copy = user.join(format!("{id}.wav"));
    let versions = data.join("versions.json");
    let draft = data.join("versions.json.new");
    let unrelated = data.join("unrelated.tmp");
    fs::write(&cover, b"picture").unwrap();
    fs::write(&copy, b"sound").unwrap();
    fs::write(&partial, b"unfinished").unwrap();
    fs::write(&versions, b"test").unwrap();
    fs::write(&draft, b"temp").unwrap();
    fs::write(&unrelated, b"keep").unwrap();
    let lib = Library::new(data.into(), Files::default());
    lib.set_account(uid);
    let report = || lib.call_owned("cacheReport", vec![json!(false)], uid);
    let clear =
        |token: Value, pinned| lib.call_owned("clearCache", vec![token, json!(pinned)], uid);
    let first = lib.call("cacheReport", &[], uid).await.unwrap();
    for (field, value) in [
        ("copies", 5),
        ("partials", 10),
        ("copyCount", 1),
        ("partialCount", 1),
        ("coverCount", 1),
        ("catalog", 4),
        ("covers", 7),
        ("temp", 14),
        ("bytes", 30),
        ("reclaim", 0),
    ] {
        assert_eq!(first[field], value, "{field}");
    }
    assert_eq!(first["pinned"], true);
    let fresh = report().await.unwrap();
    assert_eq!(fresh["reclaim"], 4);
    let old = SystemTime::now() - Duration::from_secs(90_000);
    File::options()
        .write(true)
        .open(&draft)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let before = report().await.unwrap();
    assert_eq!(before["reclaim"], 8);
    let token = before["token"].clone();
    assert!(uuid::Uuid::parse_str(token.as_str().unwrap()).is_ok());
    fs::write(&versions, b"replacement").unwrap();
    let changed = clear(token.clone(), false).await.unwrap();
    assert_eq!(changed["kept"], 1);
    assert_eq!(changed["freed"], 4);
    assert_eq!(fs::read(&versions).unwrap(), b"replacement");
    assert!(!draft.exists());
    assert!(clear(token, false).await.is_err());
    let before = report().await.unwrap();
    lib.set_account(Some("202"));
    lib.set_account(uid);
    assert!(clear(before["token"].clone(), false).await.is_err());
    let before = report().await.unwrap();
    let pinned = clear(before["token"].clone(), true).await.unwrap();
    assert_eq!(pinned["freed"], 0);
    assert_eq!(pinned["kept"], 1);
    let before = report().await.unwrap();
    let original_time = fs::metadata(&versions).unwrap().modified().unwrap();
    fs::rename(&versions, data.join("moved")).unwrap();
    fs::write(&versions, b"eleven-byte").unwrap();
    File::options()
        .write(true)
        .open(&versions)
        .unwrap()
        .set_modified(original_time)
        .unwrap();
    let same_size = clear(before["token"].clone(), false).await.unwrap();
    assert_eq!(same_size["kept"], 1);
    assert_eq!(same_size["freed"], 0);
    let alias = data.join("linked");
    fs::hard_link(&versions, &alias).unwrap();
    assert_eq!(report().await.unwrap()["reclaim"], 0);
    fs::remove_file(&alias).unwrap();
    let allowed = report().await.unwrap();
    let after = clear(allowed["token"].clone(), false).await.unwrap();
    assert_eq!(after["freed"], 11);
    assert!(!versions.exists());
    fs::write(&draft, b"only-copy").unwrap();
    File::options()
        .write(true)
        .open(&draft)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert_eq!(report().await.unwrap()["reclaim"], 0);
    assert_eq!(fs::read(&cover).unwrap(), b"picture");
    assert_eq!(fs::read(&partial).unwrap(), b"unfinished");
    assert_eq!(fs::read(&copy).unwrap(), b"sound");
    assert_eq!(fs::read(&unrelated).unwrap(), b"keep");
}

#[tokio::test]
async fn availability_is_bounded_cancellable_and_preserves_input_order() {
    let tmp = tempdir().unwrap();
    let data = tmp.path();
    let files = Files::default();
    let path = data.join("a.wav");
    let empty = data.join("empty");
    fs::write(&path, b"fixture").unwrap();
    fs::write(&empty, []).unwrap();
    files.write().unwrap().extend([
        ("ok".into(), path.clone()),
        ("empty".into(), empty),
        ("dir".into(), data.to_owned()),
        ("gone".into(), data.join("gone.wav")),
    ]);
    let lib = Library::new(data.into(), files);
    let check =
        |id: &str, keys: Value| lib.call_owned("offlineAvailability", vec![json!(id), keys], None);
    let result = check(
        "one",
        json!(["gone", "ok", "other", "empty", "dir", "other", path]),
    )
    .await
    .unwrap();
    assert_eq!(
        result,
        json!(["gone", "other", "empty", "dir", "other", path])
    );
    for bad in [
        json!([1]),
        json!([""]),
        json!(["🙂".repeat(129)]),
        json!(false),
        json!(vec!["x"; 100_001]),
    ] {
        assert!(check("wrong", bad).await.is_err());
    }
    assert!(check(&"x".repeat(65), json!([])).await.is_err());
    let (a, b, cancel) = tokio::join!(
        biased;
        check("old",json!(vec!["ok";4096])),
        check("new",json!(vec!["ok";4096])),
        lib.call_owned("cancelAvailability",vec![json!("new")],None),
    );
    assert!(cancel.is_ok());
    assert!(a.unwrap_err().contains("отменена"));
    assert!(b.unwrap_err().contains("отменена"));
    assert_eq!(check("retry", json!(["ok"])).await.unwrap(), json!([]));
}
