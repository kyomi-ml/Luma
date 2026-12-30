use super::*;
use crate::catalog::tests::{fixture, frame, ok, take};

fn signed(offline: bool) -> Luma {
    let mut app = fixture();
    app.ready = true;
    app.profile["account"] = json!({"uid":321,"offline":offline});
    app.remote["account"] = app.profile["account"].clone();
    app
}
fn roster(cached: bool) -> Value {
    json!({"cached":cached,"partial":false,"items":[
        {"id":"7","uid":321,"kind":"playlist","title":"QA"},
        {"id":"7","uid":222,"kind":"playlist","title":"Saved"}
    ]})
}

#[test]
fn restricted_favorites_drop_stale_service_rows_and_late_acks_but_keep_local_likes() {
    let mut app = signed(false);
    app.data["likes"] = json!([{"id":"local-0","file":"a"}]);
    app.remote["favorites"] = json!([{"id":"12","title":"Fixture"}]);
    app.refresh_yandex_library();
    let read = take(&mut app, "favorites");
    app.toggle_like(json!({"id":"13","title":"Pending"}));
    let pending = take(&mut app, "like");
    ok(&mut app, read.id, json!({"items":[],"restricted":true}));
    ok(&mut app, pending.id, Value::Null);
    assert_eq!(app.data["likes"][0]["id"], "local-0");
    assert!(rows(&app.remote["favorites"]).is_empty());
    assert!(app.temp["errors"]["favorites"].is_string());
    assert!(app.temp["pendingLikes"].is_null());
    assert!(!app.catalog_state.network.likes_cached);
    assert!(app.requests().iter().all(|r| r.name != "cacheFavorite"));
}

#[test]
fn restricted_index_clears_an_early_disk_snapshot_and_invalidates_late_playlist_reads() {
    for keep_own in [false, true] {
        let mut app = signed(false);
        app.refresh_yandex_library();
        let calls = app.requests();
        let snapshot = calls.iter().find(|r| r.name == "playlistSnapshot").unwrap();
        let live = calls.iter().find(|r| r.name == "playlists").unwrap();
        ok(&mut app, snapshot.id, roster(true));
        app.go("playlist", "222:7");
        let old = take(&mut app, "playlist");
        assert_ne!(old.args[2]["preferCache"], true);
        let mut cached = collection(true);
        cached["uid"] = json!(222);
        if keep_own {
            ok(&mut app, old.id, cached.clone());
            assert_eq!(app.remote["collection"]["cached"], true);
        }
        let allowed = if keep_own {
            json!([roster(false)["items"][0]])
        } else {
            json!([])
        };
        ok(
            &mut app,
            live.id,
            json!({"items":allowed,"partial":true,"restricted":true}),
        );
        if !keep_own {
            ok(&mut app, old.id, cached);
        }
        assert_eq!(app.remote["playlists"], allowed);
        assert!(app.remote["collection"].is_null());
        assert!(app.temp["errors"]["collection"].is_string());
        assert!(!app.catalog_state.network.index_cached);
        assert!(app.catalog_state.provider.restricted);
        app.retry_catalog_page();
        let retry = take(&mut app, "playlist");
        assert_ne!(retry.args[2]["preferCache"], true);
        app.refresh_catalog_lists();
        let fresh = take(&mut app, "playlists");
        ok(&mut app, fresh.id, roster(false));
        assert!(!app.catalog_state.provider.restricted);
    }
}
fn collection(cached: bool) -> Value {
    json!({"cached":cached,"uid":321,"id":"7","kind":"playlist","title":"QA","tracks":[
        {"title":"Track","id":"12","artist":"Demo","seconds":120},
        {"title":"Track B","id":"13","artist":"Demo","seconds":120}
    ]})
}
fn receive_index(app: &mut Luma, cached: bool) {
    let requests = app.requests();
    let favorites = requests.iter().find(|r| r.name == "favorites").unwrap();
    let playlist_index = requests.iter().find(|r| r.name == "playlists").unwrap();
    assert_eq!(playlist_index.args[0]["owner"], "321");
    assert!(playlist_index.args[0]["cache"].is_u64());
    assert_eq!(favorites.args[0]["owner"], "321");
    let likes = json!([{"id":"12","title":"Track"}]);
    ok(
        app,
        favorites.id,
        if cached {
            json!({"cached":true,"items":likes})
        } else {
            likes
        },
    );
    ok(app, playlist_index.id, roster(cached));
}
#[test]
fn cold_offline_library_displays_locally_bound_tracks_and_recovers_in_the_same_view() {
    let mut app = signed(true);
    app.data["edits"] = json!({"12":{"file":"localA","title":"Replacement"}});
    app.refresh_yandex_library();
    receive_index(&mut app, true);
    assert_eq!(rows(&app.remote["playlists"]).len(), 2);
    assert_eq!(app.remote["favorites"][0]["id"], "12");
    let item = app.remote["playlists"][0].clone();
    app.open_catalog_card(&item);
    let request = take(&mut app, "playlist");
    assert_eq!(request.args[2]["localOnly"], true);
    assert_eq!(request.args[2]["owner"], "321");
    ok(&mut app, request.id, collection(true));
    let local = app.resolve(&app.remote["collection"]["tracks"][0]);
    let other = app.resolve(&app.remote["collection"]["tracks"][1]);
    assert_eq!(local["file"], "localA");
    assert_eq!(
        app.saved_song_label(&local),
        Some(say("На устройстве", "On this device"))
    );
    assert_eq!(
        app.saved_song_label(&other),
        Some(say("Нужна сеть", "Internet required"))
    );
    for width in [340., 688.] {
        assert!(frame(&mut app, width, vec![]) <= width + 1.);
    }
    app.catalog_state.network.next = Some(Instant::now());
    app.tick_catalog_network();
    let reconnect = take(&mut app, "reconnect");
    assert_eq!(reconnect.args, json!(["321"]));
    ok(&mut app, reconnect.id, json!({"uid":321,"name":"Fixture"}));
    assert_ne!(app.remote["account"]["offline"], true);
    receive_index(&mut app, false);
    let refresh = take(&mut app, "playlist");
    assert_ne!(refresh.args[2]["localOnly"], true);
    ok(&mut app, refresh.id, collection(false));
    app.tick_catalog_network();
    assert!(app.catalog_state.network.next.is_none());
    assert_eq!(app.nav.target, "321:7");
    assert!(app.saved_song_label(&other).is_none());
}

#[test]
fn only_one_changed_playlist_warms_at_a_time_and_private_mode_cancels_the_rest() {
    let mut app = signed(false);
    app.refresh_yandex_library();
    let calls = app.requests();
    let lists = calls.iter().find(|r| r.name == "playlists").unwrap();
    let mut data = roster(false);
    data["pendingCache"] = json!([["7", 321], ["7", 222]]);
    ok(&mut app, lists.id, data);
    app.tick_catalog_network();
    let first = take(&mut app, "playlistWarm");
    assert_eq!(first.args[1], 321);
    app.tick_catalog_network();
    assert!(app.requests().is_empty());
    app.data["settings"]["privateMode"] = json!(true);
    app.tick_catalog_network();
    let cancel = take(&mut app, "cancelCatalogCache");
    assert_eq!(cancel.args[0], first.args[2]["cache"]);
    assert_eq!(cancel.args[1], 321);
    ok(&mut app, first.id, json!(true));
    app.tick_catalog_network();
    assert!(app.requests().is_empty());
    assert!(app.cache_options().is_none());
    app.data["settings"]["privateMode"] = json!(false);
    app.tick_catalog_network();
    let new = take(&mut app, "playlists");
    assert!(new.args[0]["cache"].as_u64() > first.args[2]["cache"].as_u64());
}

#[test]
fn offline_recovery_is_bounded_and_manual_retry_stays_available() {
    let mut app = signed(true);
    app.reset_catalog_network();
    app.schedule_catalog_recovery();
    for _ in BACKOFF {
        assert!(app.catalog_state.network.next.is_some());
        app.catalog_state.network.next = Some(Instant::now());
        app.tick_catalog_network();
        let reconnect = take(&mut app, "reconnect");
        app.tick_catalog_network();
        assert!(app.requests().is_empty());
        app.receive(crate::Event::Result(reconnect.id, Err("Offline".into())));
    }
    assert!(app.catalog_state.network.next.is_none());
    app.request_library_retry(true);
    let reconnect = take(&mut app, "reconnect");
    app.remote["account"] = json!({"uid":90});
    ok(&mut app, reconnect.id, json!({"uid":321}));
    assert_eq!(app.remote["account"]["uid"], 90);
    assert!(app.requests().is_empty());
}

#[test]
fn failed_warm_before_success_still_schedules_recovery() {
    let mut a = signed(false);
    a.refresh_yandex_library();
    let calls = a.requests();
    let lists = calls.iter().find(|r| r.name == "playlists").unwrap();
    let mut data = roster(false);
    data["pendingCache"] = json!([["7", 321], ["7", 222]]);
    ok(&mut a, lists.id, data);
    a.tick_catalog_network();
    let first = take(&mut a, "playlistWarm");
    a.receive(crate::Event::Result(first.id, Err("Offline".into())));
    a.catalog_state.network.due = None;
    a.tick_catalog_network();
    let second = take(&mut a, "playlistWarm");
    ok(&mut a, second.id, json!(true));
    a.tick_catalog_network();
    let n = &a.catalog_state.network;
    assert!(n.not_saved);
    assert!(
        n.next.is_some() || !n.queue.is_empty(),
        "Unsaved list, no retry after a transient error followed by success"
    );
}
