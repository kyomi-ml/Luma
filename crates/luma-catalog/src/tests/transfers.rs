use super::*;
use sha2::{Digest, Sha256};
use std::fs;

fn mount(f: &Fixture, bytes: &[u8]) -> (Value, Value) {
    let path = f.dir.path().join("local-private-name.wav");
    fs::write(&path, bytes).unwrap();
    f.catalog
        .core
        .files
        .write()
        .unwrap()
        .insert("mine".into(), path.clone());
    let digest = crate::hex(&Sha256::digest(bytes));
    let context =
        json!({"uid":"321","keys":["mine"],"source":{"path":path,"key":"mine","digest":digest}});
    let q = json!({"op":"upload","key":"mine","digest":digest,"destination":"yandex",
        "expectedSize":bytes.len(),"automatic":true,"title":"B","artist":"A"});
    (context, q)
}
fn destination() -> Value {
    json!({"uid":321,"kind":1200,"trackCount":1,"visibility":"private"})
}
fn launch(r: &Request) -> Reply {
    assert_eq!(r.method, "POST");
    assert!(r.authorized);
    assert_eq!(r.form("visibility"), ["private"]);
    Reply::result(destination())
}
fn target(id: &str) -> Reply {
    Reply::result(json!({"ugc-track-id":id,"post-target":"https://loader.music.yandex.net/post"}))
}
async fn files(f: &Fixture, context: &Value, req: &Value) -> Result<Value> {
    f.call("__yandexFiles", &[context.clone(), req.clone()])
        .await
}

#[tokio::test]
async fn preview_verifies_ownership_and_stale_file_before_creating_playlist() {
    let f = Fixture::logged(|_| panic!("validation should occur before HTTP")).await;
    let (context, mut q) = mount(&f, b"fixture");
    let keys = files(
        &f,
        &context,
        &json!({"op":"owned","sizes":true,"keys":["mine","other","mine"]}),
    )
    .await
    .unwrap();
    assert_eq!(keys.as_array().unwrap().len(), 1);
    assert_eq!(keys[0]["size"], 7);
    q["modified"] = keys[0]["modified"].clone();
    assert_eq!(
        files(&f, &context, &json!({"op":"owned"})).await.unwrap(),
        json!(["mine"])
    );
    let mut items = json!([
        {"id":"1","albumId":2},{"file":"mine"},{"file":"other"},{"external":true},{"audio":true},
        {"file":"cloud-demo"},null,{"id":"invalid","albumId":2},{"unavailable":true}
    ]);
    let plan = f
        .call(
            "catalogPreview",
            &[json!("List"), items.clone(), context.clone()],
        )
        .await
        .unwrap();
    assert_eq!(plan["ready"], json!([0]));
    assert_eq!(plan["local"], json!([1]));
    assert_eq!(plan["bytes"], 7);
    assert_eq!(
        plan["excluded"],
        json!({"external":3,"owner":1,"unavailable":2,"invalid":1})
    );
    assert_eq!(plan["stamps"]["1"].as_str().unwrap().len(), 64);
    assert!(!plan.to_string().contains("local-private-name"));
    items[1]["stamp"] = plan["stamps"]["1"].clone();
    let input = json!([items[0], items[1]]);
    for (field, invalid) in [
        ("expectedSize", json!(6)),
        ("digest", Value::Null),
        ("digest", json!("f".repeat(64))),
        ("key", json!("other")),
        ("destination", Value::Null),
        ("modified", json!(3)),
    ] {
        let mut bad = q.clone();
        bad[field] = invalid;
        assert!(files(&f, &context, &bad).await.is_err());
    }
    assert!(files(&f, &json!({"uid":"other"}), &q).await.is_err());
    fs::write(
        context["source"]["path"].as_str().unwrap(),
        b"changed content",
    )
    .unwrap();
    assert!(files(&f, &context, &q).await.is_err());
    assert!(
        f.call("upload", &[json!("List"), input, context])
            .await
            .is_err()
    );
}

#[tokio::test]
async fn upload_uses_private_target_and_ledger_without_repeating_post() {
    let posts = Arc::<AtomicUsize>::default();
    let calls = posts.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/create" => {
            assert_eq!(r.form("title"), ["Luma · Мои файлы"]);
            launch(&r)
        }
        "/loader/upload-url" => {
            assert!(r.authorized);
            assert_eq!(r.param("uid"), ["321"]);
            assert_eq!(r.param("playlist-id"), ["321:1200"]);
            assert_eq!(r.param("path"), ["A - B.wav"]);
            target("1")
        }
        "/post" => {
            calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(r.host, "loader.music.yandex.net");
            assert!(!r.authorized && !r.client);
            let body = String::from_utf8_lossy(&r.body);
            assert!(body.contains("filename=\"A - B.wav\"") && body.contains("fixture-bytes"));
            assert!(!body.contains("local-private-name"));
            Reply::bytes(Vec::new())
        }
        "/ugc/tracks/1/change" => {
            assert!(r.authorized);
            let value: Value = serde_json::from_slice(&r.body).unwrap();
            assert_eq!(value, json!({"title":"B","artist":"A"}));
            Reply::bad(500, "metadata rejected")
        }
        _ => panic!("unexpected route"),
    })
    .await;
    let (context, q) = mount(&f, b"fixture-bytes");
    let first = files(&f, &context, &q).await.unwrap();
    assert_eq!(first["id"], q["digest"]);
    assert_eq!(first["track"], "1");
    let second = files(&f, &context, &q).await.unwrap();
    assert_eq!(second["existing"], true);
    assert_eq!(second["track"], first["track"]);
    assert_eq!(seen(&posts), 1);
    let list = files(&f, &context, &json!({"op":"files","destination":"yandex"}))
        .await
        .unwrap();
    assert_eq!(
        list,
        json!({"uncertain":0,"files":[{"id":q["digest"],"accepted":1,"track":"1"}]})
    );
}
#[tokio::test]
async fn public_foreign_and_untrusted_upload_destinations_fail_closed() {
    for case in ["public", "foreign", "host", "bad-track"] {
        let f = Fixture::logged(move |r| match r.path.as_str() {
            "/users/321/playlists/create" => {
                let mut p = destination();
                if case == "public" {
                    p["visibility"] = json!("public");
                }
                if case == "foreign" {
                    p["uid"] = json!(999);
                }
                Reply::result(p)
            }
            "/loader/upload-url" if case == "host" => Reply::result(
                json!({"ugc-track-id":"1","post-target":"https://untrusted.invalid/"}),
            ),
            "/loader/upload-url" if case == "bad-track" => target("../invalid"),
            _ => panic!("no file may be sent"),
        })
        .await;
        let (context, q) = mount(&f, b"metadata-only");
        assert!(files(&f, &context, &q).await.is_err());
        let inventory = files(
            &f,
            &context,
            &json!({"op":"files","destination":"yandex","automatic":true}),
        )
        .await
        .unwrap();
        assert_eq!(inventory, json!({"uncertain":0,"files":[]}));
    }
}

#[tokio::test]
async fn ambiguous_network_failure_requires_explicit_manual_retry() {
    let creates = Arc::<AtomicUsize>::default();
    let made = creates.clone();
    let posts = Arc::<AtomicUsize>::default();
    let calls = posts.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/create" => {
            made.fetch_add(1, Ordering::SeqCst);
            launch(&r)
        }
        "/users/321/playlists/list" => {
            Reply::result(json!([{"kind":6,"visibility":"public"},destination()]))
        }
        "/loader/upload-url" => target("17"),
        "/post" if calls.fetch_add(1, Ordering::SeqCst) == 0 => Reply::bad(503, "unknown"),
        "/post" => Reply::bytes(Vec::new()),
        "/ugc/tracks/17/change" => Reply::result(json!({})),
        _ => panic!("unexpected route"),
    })
    .await;
    let (context, mut q) = mount(&f, b"synthetic");
    assert!(files(&f, &context, &q).await.is_err());
    assert!(
        files(&f, &context, &q)
            .await
            .unwrap_err()
            .contains("незавершённую")
    );
    let inventory = files(&f, &context, &json!({"op":"files","destination":"yandex"}))
        .await
        .unwrap();
    assert_eq!(inventory, json!({"uncertain":1,"files":[]}));
    q["retryUnconfirmed"] = json!(true);
    assert!(files(&f, &context, &q).await.is_err());
    q["automatic"] = json!(false);
    assert!(files(&f, &context, &q).await.is_ok());
    assert_eq!(seen(&posts), 2);
    assert_eq!(seen(&creates), 1);
}
#[tokio::test]
async fn targeted_cancel_and_parallel_upload_guard() {
    let posts = Arc::<AtomicUsize>::default();
    let sent = posts.clone();
    let writing = Arc::new(tokio::sync::Notify::new());
    let gate = writing.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/create" => launch(&r),
        "/loader/upload-url" => target("22"),
        "/post" => {
            sent.fetch_add(1, Ordering::SeqCst);
            gate.notify_one();
            Reply::slow()
        }
        _ => panic!("unexpected route"),
    })
    .await;
    let (context, q) = mount(&f, b"payload");
    // Measure cancellation separately from disk sync / DPAPI fixture setup.
    let transfer = files(&f, &context, &q);
    tokio::pin!(transfer);
    tokio::select! {
        _=&mut transfer=>panic!("transfer finished before reaching the fixture"),
        started=timeout(Duration::from_secs(20),writing.notified())=>started.expect("upload did not reach fixture"),
    }
    files(&f, &context, &json!({"op":"cancel","uploadKey":"stale"}))
        .await
        .unwrap();
    assert_eq!(files(&f, &context, &q).await.unwrap_err(), BUSY);
    files(&f, &context, &json!({"op":"cancel","uploadKey":"mine"}))
        .await
        .unwrap();
    let result = timeout(Duration::from_secs(2), transfer)
        .await
        .expect("cancel must not wait for HTTP");
    assert!(result.unwrap_err().contains("отменена"));
    assert_eq!(seen(&posts), 1);
    let automatic = files(
        &f,
        &context,
        &json!({"op":"files","destination":"yandex","automatic":true}),
    )
    .await
    .unwrap();
    assert_eq!(automatic["uncertain"], 1);
    assert_eq!(automatic["files"][0]["accepted"], 0);
}

#[tokio::test]
async fn privacy_cancels_playlist_export_before_the_next_file() {
    let posts = Arc::<AtomicUsize>::default();
    let sent = posts.clone();
    let writing = Arc::new(tokio::sync::Notify::new());
    let gate = writing.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/create" => launch(&r),
        "/loader/upload-url" => target("22"),
        "/post" => {
            sent.fetch_add(1, Ordering::SeqCst);
            gate.notify_one();
            Reply::slow()
        }
        _ => panic!("unexpected route during cancelled export"),
    })
    .await;
    let (context, _) = mount(&f, b"fixture");
    let mut args = [
        json!("List"),
        json!([{"file":"mine"},{"file":"mine"}]),
        context,
    ];
    let preview = f.call("catalogPreview", &args).await.unwrap();
    for (i, entry) in args[1].as_array_mut().unwrap().iter_mut().enumerate() {
        entry["stamp"] = preview["stamps"][i.to_string()].clone();
    }
    let transfer = f.call("upload", &args);
    tokio::pin!(transfer);
    tokio::select! {
        _ = &mut transfer => panic!("export ended before first upload"),
        started = timeout(Duration::from_secs(10), writing.notified()) => started.unwrap(),
    }
    f.call("cancelExport", &[]).await.unwrap();
    assert_eq!(
        timeout(Duration::from_secs(2), transfer)
            .await
            .unwrap()
            .unwrap_err(),
        CANCELLED
    );
    assert_eq!(seen(&posts), 1);
}

#[tokio::test]
async fn mixed_playlist_preserves_order_progress_and_revision_batches() {
    let batches = Arc::<AtomicUsize>::default();
    let count = batches.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/create" => {
            assert_eq!(r.form("title"), ["Export"]);
            launch(&r)
        }
        "/loader/upload-url" => target("7777"),
        "/post" => Reply::bytes(Vec::new()),
        "/ugc/tracks/7777/change" => Reply::result(json!({})),
        "/users/321/playlists/1200" => {
            let mut list = destination();
            list["revision"] = json!(5);
            list["tracks"] = json!([{"id":"7777"}]);
            Reply::result(list)
        }
        "/users/321/playlists/1200/change-relative" => {
            let batch = count.fetch_add(1, Ordering::SeqCst);
            let fields = r.form("diff");
            let diff: Value = serde_json::from_str(&fields[0]).unwrap();
            if batch == 0 {
                assert_eq!(r.form("revision"), ["5"]);
                assert_eq!(diff[0]["op"], "delete");
                assert_eq!(diff[1]["tracks"].as_array().unwrap().len(), 200);
                assert_eq!(diff[1]["tracks"][1], json!({"id":"7777"}));
            } else {
                assert_eq!(r.form("revision"), ["6"]);
                assert_eq!(diff[0]["at"], 200);
                assert_eq!(diff[0]["tracks"].as_array().unwrap().len(), 2);
            }
            Reply::result(json!({"revision":6+batch}))
        }
        _ => panic!("unexpected route"),
    })
    .await;
    let (context, _) = mount(&f, b"demo");
    let mut rows: Vec<_> = (1..=201).map(|id| json!({"id":id,"albumId":12})).collect();
    rows.insert(1, json!({"file":"mine","title":"B","artist":"A"}));
    let preview = f
        .call(
            "catalogPreview",
            &[json!("Export"), json!(rows), context.clone()],
        )
        .await
        .unwrap();
    rows[1]["stamp"] = preview["stamps"]["1"].clone();
    let result = f
        .call("upload", &[json!("Export"), json!(rows), context])
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({"added":202,"skipped":0,"uploaded":[
            {"track":"7777","key":"mine","id":crate::hex(&Sha256::digest(b"demo"))}
        ]})
    );
    assert_eq!(seen(&batches), 2);
    let events = f.events.lock().unwrap();
    let progress = events
        .iter()
        .filter(|(k, _)| k == "progress")
        .map(|(_, v)| v.as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(progress, ["Загрузка · 2 из 202", ""]);
}
