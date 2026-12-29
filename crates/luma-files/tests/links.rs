use luma_files::{Files, Library};
use serde_json::json;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
#[cfg(windows)]
use std::os::windows::fs::{symlink_dir, symlink_file};
use tempfile::tempdir;

#[tokio::test]
async fn no_folder_or_mounted_operation_follows_directory_or_leaf_links() {
    let tmp = tempdir().unwrap();
    let data = tmp.path();
    let root = data.join("music");
    let other = data.join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&other).unwrap();
    let source = other.join("track.wav");
    let nested = root.join("redirect");
    let link = root.join("link.wav");
    let cover = root.join("link.png");
    fs::write(&source, b"private").unwrap();
    symlink_dir(&other, &nested).unwrap();
    symlink_file(&source, &link).unwrap();
    symlink_file(&source, &cover).unwrap();
    let through = nested.join("track.wav");
    let files = Files::default();
    files
        .write()
        .unwrap()
        .extend([("a".into(), through.clone()), ("b".into(), link.clone())]);
    let lib = Library::new(data.into(), files);
    let list = lib
        .call(
            "__folder",
            &[json!("list"), json!({"root":root,"id":"x","known":[]})],
            None,
        )
        .await
        .unwrap();
    assert_eq!(list, json!({"paths":[],"skipped":3,"duplicates":0}));
    let list_link = lib
        .call(
            "__folder",
            &[json!("list"), json!({"root":nested,"id":"x","known":[]})],
            None,
        )
        .await;
    assert!(list_link.unwrap_err().contains("недоступна"));
    for mode in ["add", "repair"] {
        let work = json!({"root":root,"id":"x","paths":[through,link],"mode":mode});
        let scan = lib
            .call("__folder", &[json!("scan"), work], None)
            .await
            .unwrap();
        assert_eq!(scan, json!([null, null]));
    }
    for file in [through.clone(), link] {
        assert!(
            lib.call("pick", &[json!("files"), json!([file])], None)
                .await
                .is_err()
        );
    }
    assert!(
        lib.call("pick", &[json!("cover"), json!([cover])], None)
            .await
            .is_err()
    );
    let keys = json!(["a", "b"]);
    assert_eq!(
        lib.call("readCatalogTags", std::slice::from_ref(&keys), None)
            .await
            .unwrap(),
        json!([null, null])
    );
    assert_eq!(
        lib.call("offlineAvailability", &[json!("x"), keys.clone()], None)
            .await
            .unwrap(),
        keys
    );
    // A blocked directory cannot be mistaken for an unplugged source.
    let compare =
        json!({"id":"x","mode":"repair","known":[{"path":through,"key":"a"}],"candidates":[]});
    let result = lib
        .call("__folder", &[json!("compare"), compare], None)
        .await
        .unwrap();
    assert_eq!(result["missing"], 0);
}

#[tokio::test]
async fn no_profile_alias_or_cache_redirect_can_leak_or_delete_external_files() {
    let tmp = tempdir().unwrap();
    let data = tmp.path();
    let saved = data.join("cloud-v1");
    let user = saved.join("101");
    let other = saved.join("202");
    fs::create_dir_all(&user).unwrap();
    fs::create_dir(&other).unwrap();
    symlink_dir(&other, saved.join("303")).unwrap();
    let id = "b".repeat(64);
    let file = format!("{id}.flac");
    let external = other.join(&file);
    fs::write(&external, b"protected").unwrap();
    symlink_file(&external, user.join(&file)).unwrap();
    let lib = Library::new(data.into(), Files::default());
    for uid in ["101", "303"] {
        assert_eq!(
            lib.call("savedCopies", &[], Some(uid)).await.unwrap(),
            json!([])
        );
        assert!(lib.saved_copy(uid, &id).await.is_none());
    }
    assert!(lib.call("cacheReport", &[], Some("303")).await.is_err());
    assert_eq!(lib.saved_copy("202", &id).await, Some(external.clone()));
    let versions = data.join("versions.json");
    fs::write(&versions, b"catalog").unwrap();
    let report = lib
        .call("cacheReport", &[json!(false)], Some("101"))
        .await
        .unwrap();
    assert_eq!(report["reclaim"], 7);
    fs::remove_file(&versions).unwrap();
    symlink_file(&external, &versions).unwrap();
    let result = lib
        .call(
            "clearCache",
            &[report["token"].clone(), json!(false)],
            Some("101"),
        )
        .await
        .unwrap();
    assert_eq!(result["kept"], 1);
    assert_eq!(result["freed"], 0);
    assert_eq!(result["reclaim"], 0);
    assert_eq!(result["copies"], 0);
    assert_eq!(fs::read(&external).unwrap(), b"protected");
    assert!(fs::symlink_metadata(versions).unwrap().is_symlink());
    let alias = data.join("app-alias");
    symlink_dir(&saved, &alias).unwrap();
    let other_lib = Library::new(alias, Files::default());
    assert!(other_lib.call("cacheReport", &[], None).await.is_err());
}
