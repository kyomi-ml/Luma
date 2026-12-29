use super::super::tests::{fixture, ok, take};
use super::*;

fn complete(app: &mut Luma) {
    for _ in 0..5000 {
        app.tick_favorites();
        if !app.favorites_busy() {
            return;
        }
    }
    panic!("favorites never settled");
}

#[test]
fn mixed_order_borrows_tracks_and_respects_first_occurrence() {
    let mut app = fixture();
    app.nav.page = "likes".to_owned();
    app.data["likes"] =
        json!([{"id":"2","title":"old"},{"id":"personal","likedAt":501},{"id":"extra"}]);
    let remote: Vec<_> = (0..200)
        .map(|i| json!({"id":i.to_string(),"likedAt":i,"title":"fresh"}))
        .collect();
    app.start_incoming_favorites(remote.clone());
    complete(&mut app);
    let expected = provider::merge_favorites(remote, rows(&app.data["likes"]), &[], false);
    assert_eq!(rows(app.collection()).len(), expected.len());
    assert!(rows(app.collection()).iter().all(Value::is_number));
    for (i, t) in expected.iter().enumerate() {
        assert_eq!(app.track_at(i), t);
    }
    app.data["settings"]["oldestLikes"] = json!(true);
    app.catalog_favorite_view();
    complete(&mut app);
    for (i, t) in expected.iter().rev().enumerate() {
        assert_eq!(app.track_at(i), t);
    }
    assert_eq!(app.favorite_track(usize::MAX), &Value::Null);
}

#[test]
fn pending_edits_are_optimistic_and_roll_back_only_their_own_track() {
    let mut app = fixture();
    app.remote["account"] = json!({"uid":42});
    app.nav.page = "likes".into();
    let first = json!({"id":"1","title":"one"});
    let second = json!({"id":"2","title":"two"});
    app.toggle_like(first.clone());
    let a = take(&mut app, "like");
    app.toggle_like(first.clone());
    assert!(app.requests().is_empty());
    assert!(app.liked(&first));
    assert_eq!(app.track_at(0)["id"], "1");
    assert!(rows(&app.remote["favorites"]).is_empty());
    app.toggle_like(second.clone());
    let b = take(&mut app, "like");
    ok(&mut app, b.id, Value::Null);
    app.receive(crate::Event::Result(a.id, Err("Offline".into())));
    assert!(!app.liked(&first));
    assert!(app.liked(&second));
    assert_eq!(app.track_at(0)["id"], "2");
    assert_eq!(rows(app.collection()).len(), 1);
    assert_ne!(app.notice.as_ref().map(|n| n.0.as_str()), Some("Offline"));
    app.toggle_like(second.clone());
    let remove = take(&mut app, "like");
    assert!(!app.liked(&second));
    assert!(rows(app.collection()).is_empty());
    app.receive(crate::Event::Result(remove.id, Err("Offline".into())));
    assert!(app.liked(&second));
    assert_eq!(app.track_at(0)["id"], "2");
    assert_eq!(app.notice.as_ref().map(|n| n.0.as_str()), Some("Offline"));
}

#[test]
fn login_changes_while_like_write_pending_never_cross_accounts() {
    let mut app = fixture();
    app.remote["account"] = json!({"uid":42});
    app.refresh_yandex_library();
    app.requests();
    let t = json!({"id":"1"});
    app.toggle_like(t.clone());
    let a = take(&mut app, "like");
    assert!(app.liked(&t));
    app.remote["account"] = json!({"uid":43});
    app.refresh_yandex_library();
    app.requests();
    app.toggle_like(t.clone());
    let b = take(&mut app, "like");
    ok(&mut app, a.id, Value::Null);
    assert!(app.liked(&t));
    assert!(rows(&app.remote["favorites"]).is_empty());
    ok(&mut app, b.id, Value::Null);
    assert_eq!(app.remote["favorites"][0]["id"], "1");
}

#[test]
fn file_override_never_changes_the_yandex_id_or_enters_a_like_request() {
    let mut app = fixture();
    app.remote["account"] = json!({"uid":42});
    let raw = json!({"id":"123","title":"Source"});
    app.data["edits"] = json!({"123":{"file":"local-copy","title":"Edit"}});
    app.data["queue"] = json!([raw]);
    let display = app.resolve(&raw);
    assert_eq!(display["file"], "local-copy");
    app.toggle_like(display);
    let req = take(&mut app, "like");
    assert_eq!(req.args, json!(["123", true]));
    ok(&mut app, req.id, Value::Null);
    let stored = &app.remote["favorites"][0];
    assert!(stored["file"].is_null());
    assert_eq!(stored["title"], "Source");
    let file = app.data["files"][2].clone();
    app.toggle_like(file.clone());
    assert!(app.requests().is_empty());
    assert_eq!(app.data["likes"][0]["id"], file["id"]);
}

#[test]
fn hundred_thousand_tracks_under_concurrent_edits() {
    const N: usize = 100_000;
    let mut app = fixture();
    app.remote["account"] = json!({"uid":42});
    app.nav.page = "likes".into();
    app.refresh_yandex_library();
    let refresh = take(&mut app, "favorites");
    let rows0: Vec<_> = (0..N)
        .map(|i| json!({"id":(i+1).to_string(),"title":"Synthetic fixture","likedAt":N-i}))
        .collect();
    let fixture_addr = rows0[0]["title"].as_str().unwrap().as_ptr() as usize;
    let mut elapsed = Vec::new();
    let mut before = Instant::now();
    ok(&mut app, refresh.id, Value::Array(rows0));
    elapsed.push(before.elapsed());
    assert!(app.favorites_busy());
    assert!(rows(app.collection()).is_empty());
    app.toggle_like(json!({"id":"999999","title":"Confirmed while loading"}));
    let change = take(&mut app, "like");
    ok(&mut app, change.id, Value::Null);
    while app.favorites_busy() {
        before = Instant::now();
        app.tick_favorites();
        elapsed.push(before.elapsed());
        assert!(elapsed.len() < 5000);
    }
    assert_eq!(rows(app.collection()).len(), N + 1);
    assert_eq!(
        app.track_at(1)["title"].as_str().unwrap().as_ptr() as usize,
        fixture_addr
    );
    assert_eq!(app.track_at(0)["id"], "999999");
    assert!(app.temp["likes"].is_null());
    assert!(std::ptr::eq(app.collection(), &app.remote["favorites"]));
    let lookup = Instant::now();
    for i in (0..N).step_by(5) {
        assert!(app.catalog_liked(app.track_at(i)));
    }
    let read = lookup.elapsed();
    let mut writes = Vec::new();
    for i in 0..32 {
        let t = json!({"id":(777000+i).to_string(),"title":"Local fixture"});
        for add in [true, false] {
            let at = Instant::now();
            app.toggle_like(t.clone());
            let update = take(&mut app, "like");
            assert_eq!(update.args[1], add);
            ok(&mut app, update.id, Value::Null);
            assert_eq!(app.liked(&t), add);
            writes.push(at.elapsed());
        }
    }
    assert_eq!(rows(app.collection()).len(), N + 1);
    assert_eq!(app.catalog_state.favorites.remote.keys.len(), N + 1);
    assert!(app.temp["likes"].is_null());
    elapsed.sort();
    writes.sort();
    let total: Duration = elapsed.iter().sum();
    let string_bytes: usize = app
        .catalog_state
        .favorites
        .remote
        .keys
        .keys()
        .map(|id| id.len())
        .sum();
    println!(
        "100k favorites, synthetic only. {} slices, CPU elapsed {:?}, p95 {:?}, worst {:?}, 20000 lookups {:?}, 64 edits p50 {:?} p95 {:?} worst {:?}; 0 cloned rows in table; index {} set buckets, {} bytes of ID text.",
        elapsed.len(),
        total,
        elapsed[elapsed.len() * 95 / 100],
        elapsed[elapsed.len() - 1],
        read,
        writes[32],
        writes[60],
        writes[63],
        app.catalog_state.favorites.remote.keys.capacity(),
        string_bytes
    );
}

#[test]
fn replacing_large_favorites_with_local_owners_and_removed_rows() {
    let mut app = fixture();
    app.nav.page = "likes".to_owned();
    let mut worst = Duration::ZERO;
    let mut elapsed = Vec::new();
    let mut all = Vec::new();
    let mut reply = |app: &mut Luma, shift: usize| {
        let remote=(0..100_000).map(|id:usize|json!({
            "id":(id+shift).to_string(),"title":"Synthetic fixture","likedAt":(id*97)%100_001
        })).collect();
        let now = Instant::now();
        app.start_incoming_favorites(remote);
        elapsed.push(now.elapsed());
        while app.favorites_busy() {
            let now = Instant::now();
            app.tick_favorites();
            elapsed.push(now.elapsed());
            if app
                .catalog_state
                .favorites
                .build
                .as_ref()
                .is_some_and(|job| job.sorting.is_some())
            {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(elapsed.len() < 5000);
        }
        let total: Duration = elapsed.iter().sum();
        let slow = elapsed.iter().max().copied().unwrap();
        worst = worst.max(slow);
        all.push((total, slow));
        elapsed.clear();
    };
    reply(&mut app, 1);
    app.data["likes"] = json!([{"id":"local","title":"Device","likedAt":999999}]);
    reply(&mut app, 2);
    assert_eq!(app.track_at(0)["id"], "local");
    assert_eq!(rows(app.collection()).len(), 100_001);
    assert!(!app.liked(&json!({"id":"1"})));
    assert!(app.liked(&json!({"id":"100001"})));
    assert!(app.liked(&json!({"id":"local"})));
    println!(
        "100k favorites replaced in memory. (sum, worst slice) {:?}, overall worst {:?}",
        all, worst
    );
}
