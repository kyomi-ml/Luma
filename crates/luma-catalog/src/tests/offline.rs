use super::*;
use crate::credentials::Credentials;

fn options() -> Value {
    json!({"cache":1,"owner":"321"})
}

#[tokio::test]
async fn final_playlist_denial_clears_cached_data_but_an_outage_does_not() {
    for status in [401, 403, 404, 410] {
        let mode = Arc::<AtomicUsize>::default();
        let state = mode.clone();
        let f = Fixture::logged(move |r| match r.path.as_str() {
            "/users/321/playlists/list" => roster(),
            "/users/321/likes/playlists" => Reply::result(json!([])),
            "/users/321/playlists/7" => match seen(&state) {
                0 => list(321, "Test", 3),
                1 => Reply::bad(status, "revoked"),
                _ => Reply::bad(503, "offline"),
            },
            _ => panic!("unexpected endpoint"),
        })
        .await;
        let args = [json!(7), json!(321), options()];
        f.call("playlists", &[options()]).await.unwrap();
        assert_eq!(f.call("playlistWarm", &args).await.unwrap(), true);
        mode.store(2, Ordering::SeqCst);
        f.call("playlist", &args).await.unwrap();
        mode.store(1, Ordering::SeqCst);
        assert!(f.call("playlist", &args).await.is_err());
        mode.store(2, Ordering::SeqCst);
        assert!(f.call("playlist", &args).await.is_err());
        let mut local = args.clone();
        local[2]["localOnly"] = json!(true);
        assert!(f.call("playlist", &local).await.is_err());
    }
}
#[tokio::test]
async fn explicit_likes_denial_invalidates_the_snapshot_and_patches_until_success() {
    let mode = Arc::<AtomicUsize>::default();
    let kind = mode.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/likes/tracks" if seen(&kind) == 1 => Reply::bad(503, "offline"),
        "/users/321/likes/tracks" if seen(&kind) == 2 => Reply::bad(403, "revoked"),
        "/users/321/likes/tracks" => Reply::result(json!({"library":{"tracks":[{"id":"11"}]}})),
        "/tracks" => Reply::result(json!([{"id":11,"title":"Fixture"}])),
        "/users/321/likes/tracks/add-multiple" => Reply::result(json!({"revision":4})),
        _ => panic!("unexpected endpoint"),
    })
    .await;
    let ticket = [options()];
    let first = f.call("favorites", &ticket).await.unwrap();
    f.call("like", &[json!(12), json!(true)]).await.unwrap();
    f.call(
        "cacheFavorite",
        &[
            options(),
            json!(true),
            json!({"id":"12","title":"Confirmed"}),
        ],
    )
    .await
    .unwrap();
    mode.store(1, Ordering::SeqCst);
    let old = f.call("favorites", &ticket).await.unwrap();
    assert_eq!(old["items"].as_array().unwrap().len(), 2);
    mode.store(2, Ordering::SeqCst);
    assert_eq!(
        f.call("favorites", &ticket).await.unwrap(),
        json!({"items":[],"restricted":true})
    );
    let restart = Fixture::catalog(&f.dir, &Events::default());
    restart.restore().await;
    assert!(restart.call("favorites", &ticket).await.is_err());
    mode.store(0, Ordering::SeqCst);
    assert_eq!(f.call("favorites", &ticket).await.unwrap(), first);
    assert_eq!(
        restart.call("favorites", &ticket).await.unwrap()["items"],
        first
    );
}
#[tokio::test]
async fn denial_removes_revoked_memberships_even_after_restart_and_does_not_break_offline_fallback()
{
    let mode = Arc::<AtomicUsize>::default();
    let kind = mode.clone();
    let f=Fixture::logged(move |r|match r.path.as_str(){
        "/users/321/playlists/list" if seen(&kind)==1=>Reply::bad(503,"offline"),
        "/users/321/likes/playlists" if seen(&kind)==1=>Reply::bad(503,"offline"),
        "/users/321/playlists/list" if seen(&kind)==3=>Reply::bad(403,"revoked"),
        "/users/321/likes/playlists" if matches!(seen(&kind),2|3)=>Reply::bad(403,"revoked"),
        "/users/321/playlists/list"=>roster(),
        "/users/321/likes/playlists"=>Reply::result(json!([{"playlist":{"owner":{"uid":222},"kind":7,"title":"Saved","revision":4,"trackCount":2}}])),
        "/users/321/playlists/7"=>list(321,"Owned",3),
        "/users/222/playlists/7"=>list(222,"Saved",4),
        _=>panic!("unexpected endpoint")
    }).await;
    let idx = [options()];
    let own = [json!(7), json!(321), options()];
    let saved = [json!(7), json!(222), options()];
    f.call("playlists", &idx).await.unwrap();
    f.call("playlistWarm", &own).await.unwrap();
    f.call("playlistWarm", &saved).await.unwrap();
    let mut quick_own = own.clone();
    quick_own[2]["preferCache"] = json!(true);
    let mut quick_other = saved.clone();
    quick_other[2]["preferCache"] = json!(true);
    mode.store(1, Ordering::SeqCst);
    assert_eq!(f.call("playlists", &idx).await.unwrap()["cached"], true);
    assert_eq!(
        f.call("playlist", &quick_other).await.unwrap()["cached"],
        true
    );
    mode.store(2, Ordering::SeqCst);
    let subset = f.call("playlists", &idx).await.unwrap();
    assert_eq!(subset["partial"], true);
    assert_eq!(subset["restricted"], true);
    assert_eq!(subset["items"].as_array().unwrap().len(), 1);
    assert_eq!(subset["items"][0]["uid"], 321);
    assert!(f.call("playlist", &quick_other).await.is_err());
    assert!(f.call("playlistSnapshot", &idx).await.is_err());
    let restart = Fixture::catalog(&f.dir, &Events::default());
    restart.restore().await;
    assert_eq!(
        restart.call("playlists", &idx).await.unwrap()["items"],
        subset["items"]
    );
    assert!(restart.call("playlist", &saved).await.is_err());
    assert_eq!(
        restart.call("playlist", &own).await.unwrap()["title"],
        "Owned"
    );
    mode.store(3, Ordering::SeqCst);
    let blocked = f.call("playlists", &idx).await.unwrap();
    assert_eq!(
        blocked,
        json!({"items":[],"partial":true,"restricted":true})
    );
    assert!(f.call("playlist", &quick_own).await.is_err());
    assert!(f.call("playlist", &quick_other).await.is_err());
    assert!(restart.call("playlist", &own).await.is_err());
    assert_eq!(
        restart.call("playlists", &idx).await.unwrap()["items"],
        json!([])
    );
    mode.store(4, Ordering::SeqCst);
    let restored = f.call("playlists", &idx).await.unwrap();
    assert_eq!(restored["pendingCache"].as_array().unwrap().len(), 2);
    assert_eq!(
        f.call("playlist", &quick_other).await.unwrap()["title"],
        "Saved"
    );
}
fn roster() -> Reply {
    Reply::result(json!([{"uid":321,"kind":7,"revision":3,"trackCount":2,"title":"QA"}]))
}
fn list(owner: u64, title: &str, rev: u64) -> Reply {
    Reply::result(
        json!({"uid":owner,"kind":7,"revision":rev,"title":title,"trackCount":2,
       "tracks":[{"track":{"id":12,"title":"First","coverUri":"music-avatars.music.yandex.net/get-music-content/123/fixture/%%",
            "file":"not metadata","url":"not metadata","downloadInfo":"not metadata"}},
                 {"track":{"id":12,"title":"First"}}]}),
    )
}
fn stage(dir: &TempDir, owner: u64, expires: i64) {
    let mut credentials =
        Credentials::from_payload(serde_json::from_slice(&token(expires).body).unwrap(), None)
            .unwrap();
    credentials.identity = json!({"uid":owner,"name":"Fixture"});
    credentials.stage(dir.path()).unwrap().commit().unwrap();
}

#[tokio::test]
async fn cache_restores_after_restart_without_serving_another_account_or_deleted_subscription() {
    let removed = Arc::<AtomicBool>::default();
    let hide = removed.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/list" => roster(),
        "/users/321/likes/playlists" if hide.load(Ordering::Acquire) => Reply::result(json!([])),
        "/users/321/likes/playlists" => Reply::result(json!([
            {"playlist":{"owner":{"uid":222},"kind":7,"revision":4,"title":"Saved","trackCount":2}}
        ])),
        "/users/321/playlists/7" => list(321, "Owned", 3),
        "/users/222/playlists/7" => list(222, "Saved", 4),
        _ => panic!("unexpected endpoint"),
    })
    .await;
    let opts = options();
    let response = f
        .call("playlists", std::slice::from_ref(&opts))
        .await
        .unwrap();
    assert_eq!(response["pendingCache"], json!([["7", 321], ["7", 222]]));
    for args in response["pendingCache"].as_array().unwrap() {
        let warm = [args[0].clone(), args[1].clone(), opts.clone()];
        assert_eq!(f.call("playlistWarm", &warm).await.unwrap(), true);
    }
    let current = f.call("playlists", &[options()]).await.unwrap();
    assert_eq!(current["pendingCache"], json!([]));
    let other = Fixture::catalog(&f.dir, &Events::default());
    other.restore().await;
    assert_eq!(other.account()["offline"], true);
    let cached = other.call("playlists", &[options()]).await.unwrap();
    assert_eq!(cached["items"], response["items"]);
    assert_eq!(cached["cached"], true);
    assert!(cached["savedAt"].is_i64());
    for (uid, title) in [(321, "Owned"), (222, "Saved")] {
        let saved = other
            .call("playlist", &[json!(7), json!(uid), options()])
            .await
            .unwrap();
        assert_eq!(saved["title"], title);
        assert_eq!(saved["cached"], true);
        assert_eq!(saved["tracks"][1]["id"], "12");
        assert_eq!(
            saved["tracks"][0]["cover"],
            "https://music-avatars.music.yandex.net/get-music-content/123/fixture/400x400"
        );
        assert!(!saved.to_string().contains("not metadata"));
    }
    assert!(
        other
            .call("playlists", &[json!({"cache":1,"owner":888})])
            .await
            .is_err()
    );
    removed.store(true, Ordering::Release);
    f.call("playlists", &[options()]).await.unwrap();
    assert!(
        other
            .call("playlist", &[json!(7), json!(222), options()])
            .await
            .is_err()
    );
    stage(&f.dir, 777, 3600);
    let foreign = Fixture::catalog(&f.dir, &Events::default());
    foreign.restore().await;
    assert!(
        foreign
            .call("playlistSnapshot", &[options()])
            .await
            .is_err()
    );
    assert!(
        foreign
            .call("playlistSnapshot", &[json!({"cache":1,"owner":777})])
            .await
            .is_err()
    );
    f.call("logout", &[]).await.unwrap();
    assert!(other.call("playlistSnapshot", &[options()]).await.is_err());
}

#[tokio::test]
async fn incomplete_or_transient_response_preserves_good_data_but_revocation_does_not() {
    let mode = Arc::<AtomicUsize>::default();
    let state = mode.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/list" if seen(&state)==1 => Reply::result(json!([{"kind":7}])),
        "/users/321/playlists/list" => roster(),
        "/users/321/likes/playlists" => Reply::result(json!([])),
        "/users/321/playlists/7" => match seen(&state) {
            0 => list(321, "Good", 3),
            1 => Reply::result(json!({"uid":321,"kind":7,"trackCount":2,"tracks":[{"track":{"id":1}}]})),
            2 => Reply::result(json!({"uid":321,"kind":7,"tracks":[]})),
            3 => list(100, "Wrong owner", 4),
            4 => Reply::bad(503,"busy"),
            5 => Reply::result(json!({"uid":321,"kind":7,"revision":4,"title":"Now empty","trackCount":0,"tracks":[]})),
            _ => Reply::bad(403,"revoked"),
        },
        _ => panic!("unexpected endpoint")
    }).await;
    let list_args = [json!(7), json!(321), options()];
    f.call("playlists", &[options()]).await.unwrap();
    f.call("playlistWarm", &list_args).await.unwrap();
    for i in 1..=4 {
        mode.store(i, Ordering::SeqCst);
        if i == 1 {
            assert_eq!(
                f.call("playlists", &[options()]).await.unwrap()["partial"],
                true
            );
            assert_eq!(
                f.call("playlistSnapshot", &[options()]).await.unwrap()["items"][0]["id"],
                "7"
            );
        }
        let cached = f.call("playlist", &list_args).await.unwrap();
        assert_eq!(cached["cached"], true);
        assert_eq!(cached["title"], "Good");
        assert_eq!(cached["tracks"].as_array().unwrap().len(), 2);
    }
    mode.store(5, Ordering::SeqCst);
    let empty = f.call("playlist", &list_args).await.unwrap();
    assert_eq!(empty["tracks"], json!([]));
    let mut local = list_args.clone();
    local[2]["localOnly"] = json!(true);
    assert_eq!(
        f.call("playlist", &local).await.unwrap()["title"],
        "Now empty"
    );
    mode.store(6, Ordering::SeqCst);
    assert!(f.call("playlist", &list_args).await.is_err());
    assert!(f.call("playlist", &local).await.is_err());
}

#[tokio::test]
async fn private_mode_cancels_warm_before_save_and_prevents_delayed_dispatch() {
    let count = Arc::<AtomicUsize>::default();
    let calls = count.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/list" => roster(),
        "/users/321/likes/playlists" => Reply::result(json!([])),
        "/users/321/playlists/7" => {
            calls.fetch_add(1, Ordering::SeqCst);
            Reply::slow()
        }
        _ => panic!("unexpected endpoint"),
    })
    .await;
    f.call("playlists", &[]).await.unwrap();
    assert!(!f.dir.path().join("yandex-playlists.sqlite").exists());
    f.call("playlists", &[options()]).await.unwrap();
    let args = [json!(7), json!(321), options()];
    let work = f.call("playlistWarm", &args);
    let cancel = async {
        until(&count, 1).await;
        f.call("cancelCatalogCache", &[json!(1), json!(321)])
            .await
            .unwrap();
    };
    let (result, _) = timeout(Duration::from_secs(3), async { tokio::join!(work, cancel) })
        .await
        .unwrap();
    assert_eq!(result.unwrap_err(), CANCELLED);
    assert_eq!(f.call("playlistWarm", &args).await.unwrap_err(), CANCELLED);
    assert_eq!(seen(&count), 1);
    assert!(
        f.call(
            "playlist",
            &[
                json!(7),
                json!(321),
                json!({"cache":2,"owner":"321","localOnly":true})
            ]
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn temporary_outage_after_token_rotation_can_reconnect_without_another_oauth_write() {
    let renew = Arc::<AtomicUsize>::default();
    let online = Arc::<AtomicBool>::default();
    let (uses, available) = (renew.clone(), online.clone());
    let f = Fixture::new(move |r| match r.path.as_str() {
        "/token" => {
            uses.fetch_add(1, Ordering::SeqCst);
            token(3600)
        }
        "/account/status" if available.load(Ordering::Acquire) => account(),
        "/account/status" => Reply::bad(503, "busy"),
        _ => panic!("unexpected endpoint"),
    })
    .await;
    stage(&f.dir, 321, -2);
    let old = Credentials::load(f.dir.path()).unwrap().unwrap();
    f.catalog.restore().await;
    assert_eq!(f.catalog.account()["offline"], true);
    assert_eq!(seen(&renew), 1);
    let next = Credentials::load(f.dir.path()).unwrap().unwrap();
    assert!(old.refresh_token != next.refresh_token && old.access_token != next.access_token);
    assert!(f.call("reconnect", &[json!(999)]).await.is_err());
    online.store(true, Ordering::Release);
    let account = f.call("reconnect", &[json!(321)]).await.unwrap();
    assert_eq!(account["uid"], 321);
    assert_ne!(account["offline"], true);
    assert_eq!(seen(&renew), 1);
    f.call("logout", &[]).await.unwrap();
    assert!(f.call("reconnect", &[json!(321)]).await.is_err());
}

#[tokio::test]
async fn third_read_recovers_but_mutation_is_not_replayed() {
    let reads = Arc::<AtomicUsize>::default();
    let writes = Arc::<AtomicUsize>::default();
    let (read, write) = (reads.clone(), writes.clone());
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/landing3/chart" => {
            if read.fetch_add(1, Ordering::SeqCst) < 2 {
                Reply::bad(503, "busy")
            } else {
                Reply::result(json!({"chart":{"tracks":[]}}))
            }
        }
        "/users/321/likes/tracks/add-multiple" => {
            write.fetch_add(1, Ordering::SeqCst);
            Reply::bad(503, "busy")
        }
        _ => panic!("unexpected endpoint"),
    })
    .await;
    f.call("chart", &[]).await.unwrap();
    assert_eq!(seen(&reads), 3);
    assert!(f.call("like", &[json!(12), json!(true)]).await.is_err());
    assert_eq!(seen(&writes), 1);
    assert_eq!(f.catalog.account()["uid"], 321);
}

#[tokio::test]
async fn likes_merge_only_acknowledged_edits_over_a_delayed_read_and_an_incomplete_refresh() {
    let mode = Arc::<AtomicUsize>::default();
    let delayed = Arc::<AtomicUsize>::default();
    let (state, calls) = (mode.clone(), delayed.clone());
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/likes/tracks" => {
            Reply::result(json!({"library":{"tracks":[{"id":"11"},{"id":"12"}]}}))
        }
        "/tracks" => {
            if seen(&state) == 2 {
                return Reply::result(json!([{"id":11,"title":"Incomplete"}]));
            }
            let mut answer =
                Reply::result(json!([{"id":11,"title":"Remove"},{"id":12,"title":"Keep"}]));
            if seen(&state) == 1 {
                calls.fetch_add(1, Ordering::SeqCst);
                answer.delay = Duration::from_millis(300);
            }
            answer
        }
        "/users/321/likes/tracks/add-multiple" | "/users/321/likes/tracks/remove" => {
            assert_eq!(r.method, "POST");
            if r.form("track-ids") == ["99"] {
                Reply::bad(403, "denied")
            } else {
                Reply::result(json!({"revision":4}))
            }
        }
        _ => panic!("unexpected endpoint"),
    })
    .await;
    let args = [options()];
    let first = f.call("favorites", &args).await.unwrap();
    assert_eq!(first[0]["id"], "11");
    mode.store(1, Ordering::SeqCst);
    let refresh = f.call("favorites", &args);
    let changes = async {
        until(&delayed, 1).await;
        let add = [
            options(),
            json!(true),
            json!({"id":"13","title":"Added","file":"private-file","analysis":"private-analysis","url":"not-a-link"}),
        ];
        assert!(f.call("cacheFavorite", &add).await.is_err());
        f.call("like", &[json!(13), json!(true)]).await.unwrap();
        f.call("cacheFavorite", &add).await.unwrap();
        assert!(f.call("cacheFavorite", &add).await.is_err());
        f.call("like", &[json!(11), json!(false)]).await.unwrap();
        f.call(
            "cacheFavorite",
            &[options(), json!(false), json!({"id":"11"})],
        )
        .await
        .unwrap();
        assert!(f.call("like", &[json!(99), json!(true)]).await.is_err());
        assert!(
            f.call(
                "cacheFavorite",
                &[options(), json!(true), json!({"id":"99"})]
            )
            .await
            .is_err()
        );
    };
    let (read, _) = tokio::join!(refresh, changes);
    assert_eq!(read.unwrap(), first);
    let check = |saved: &Value| {
        assert_eq!(saved["cached"], true);
        assert_eq!(saved["items"].as_array().unwrap().len(), 2);
        assert_eq!(saved["items"][0], json!({"id":"13","title":"Added"}));
        assert_eq!(saved["items"][1]["id"], "12");
    };
    mode.store(2, Ordering::SeqCst);
    check(&f.call("favorites", &args).await.unwrap());
    let next = Fixture::catalog(&f.dir, &Events::default());
    next.restore().await;
    check(&next.call("favorites", &args).await.unwrap());
    f.call("logout", &[]).await.unwrap();
    assert!(next.call("favorites", &args).await.is_err());
}

#[tokio::test]
async fn later_valid_snapshot_wins_even_when_an_older_read_is_slower() {
    let reads = Arc::<AtomicUsize>::default();
    let count = reads.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/list" => roster(),
        "/users/321/likes/playlists" => Reply::result(json!([])),
        "/users/321/playlists/7" => {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                let mut old = list(321, "Stale", 3);
                old.delay = Duration::from_millis(250);
                old
            } else {
                list(321, "Current", 4)
            }
        }
        _ => panic!("unexpected endpoint"),
    })
    .await;
    f.call("playlists", &[options()]).await.unwrap();
    let args = [json!(7), json!(321), options()];
    let earlier = f.call("playlistWarm", &args);
    let current = async {
        until(&reads, 1).await;
        f.call("playlist", &args).await.unwrap()
    };
    let (old, new) = tokio::join!(earlier, current);
    assert!(old.is_err());
    assert_eq!(new["title"], "Current");
    let mut local = args;
    local[2]["localOnly"] = json!(true);
    assert_eq!(
        f.call("playlist", &local).await.unwrap()["title"],
        "Current"
    );
}
