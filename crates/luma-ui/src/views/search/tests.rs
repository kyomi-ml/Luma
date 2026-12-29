use super::*;
use crate::{Event as HostEvent, Request, scene::Graphics};
fn fixture() -> Luma {
    let mut app = Luma::with_context(Context::default(), Graphics::default());
    app.nav.page = "home".into();
    app.data["settings"] = json!({});
    app.data["files"] = json!([
        {"id":"local-0","file":"one","title":"Кино","artist":"Артист 1","album":"A"},
        {"id":"local-1","file":"two","title":"Про кино","artist":"Артист 2","album":"B"},
        {"id":"local-2","file":"three","title":"Movie","artist":"Кино","album":"C"}
    ]);
    app.data["searchHistory"] = json!([]);
    app.remote["account"] = json!({"uid":"17"});
    app.reindex();
    app
}
fn take(app: &mut Luma, name: &str) -> Request {
    app.requests()
        .into_iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("missing {name}"))
}
#[test]
fn commands_do_not_leave_device() {
    let mut app = fixture();
    app.nav.query = "> sleep timer".into();
    app.temp["quick"] = json!(true);
    app.lookup(false);
    app.search_tick();
    assert!(app.requests().is_empty());
    assert!(rows(&app.data["searchHistory"]).is_empty());
    app.quick_submit();
    assert!(app.player.sleep.is_some());
    assert_eq!(take(&mut app, "sleep").args, json!([1800]));
}
#[test]
fn private_search_has_local_titles_and_no_request() {
    let mut app = fixture();
    app.data["settings"]["privateMode"] = json!(true);
    app.nav.query = "Кино".into();
    app.run_search();
    app.search_tick();
    assert_eq!(app.nav.page, "search");
    assert_eq!(app.search_track(0)["id"], "local-0");
    assert_eq!(app.search_track(1)["id"], "local-2");
    assert!(app.requests().is_empty());
    assert!(rows(&app.data["searchHistory"]).is_empty());
}
#[test]
fn late_search_cannot_override_new_query() {
    let mut app = fixture();
    app.nav.query = "A".into();
    app.run_search();
    let first = take(&mut app, "search");
    app.nav.query = "B".into();
    app.run_search();
    let last = take(&mut app, "search");
    app.receive(HostEvent::Result(
        last.id,
        Ok(json!({"tracks":[{"id":"43","title":"B"}]})),
    ));
    app.receive(HostEvent::Result(
        first.id,
        Ok(json!({"tracks":[{"id":"42","title":"A"}]})),
    ));
    assert_eq!(app.remote["search"]["tracks"][0]["id"], "43");
}

fn press(key: Key) -> eframe::egui::Event {
    eframe::egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}
fn panel(app: &mut Luma, width: f32, input: Vec<eframe::egui::Event>) {
    let ctx = app.context.clone();
    let _ = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., width, 520.)),
            events: input,
            ..Default::default()
        },
        |ctx| {
            app.quick_keys(ctx);
            CentralPanel::default().show(ctx, |ui| {
                let (r, _) =
                    ui.allocate_exact_size(vec2((width - 50.).max(60.), 34.), Sense::hover());
                if app.temp["quick"] == true {
                    app.quick_search(ctx, r, true);
                }
            });
        },
    );
}

#[test]
fn enter_reuses_an_inflight_preview_and_no_stale_suggestion_enters_history() {
    let mut app = fixture();
    app.nav.query = "кино".to_owned();
    app.temp["quick"] = json!(true);
    app.quick_changed();
    app.lookup(false);
    app.search_state.suggestions.due = Some(Instant::now());
    app.search_tick();
    let call = take(&mut app, "search");
    assert_eq!(call.args, json!(["кино", 0]));
    app.quick_submit();
    assert!(app.requests().iter().all(|r| r.name != "search"));
    app.receive(HostEvent::Result(
        call.id,
        Ok(json!({"tracks":[{"id":"11","title":"Кино"},{"id":"12","title":"Cinema"}]})),
    ));
    assert_eq!(app.temp["catalogBusy"], false);
    assert_eq!(app.search_track(0)["id"], "local-0");
    assert_eq!(app.search_track(1)["id"], "11");
    assert_eq!(app.search_track(2)["id"], "local-2");
    assert_eq!(app.search_track(3)["id"], "12");
    assert_eq!(
        app.data["searchHistory"],
        json!([{"source":"Все","text":"кино"}])
    );
}

#[test]
fn expired_preview_is_not_reused_and_paging_retries_only_the_failed_page() {
    let mut app = fixture();
    app.nav.query = "Test".into();
    app.search_state.preview = Some(Preview {
        search: app.search_for("Test"),
        expires: Instant::now() - Duration::from_secs(2),
        data: json!({"tracks":[{"id":"1"}]}),
    });
    app.run_search();
    let page0 = take(&mut app, "search");
    app.receive(HostEvent::Result(
        page0.id,
        Ok(json!({"tracks":[{"id":"2","title":"Live"}]})),
    ));
    app.search_more();
    app.search_more();
    let reads = app.requests();
    assert_eq!(reads.iter().filter(|r| r.name == "search").count(), 1);
    let next = reads.iter().find(|r| r.name == "search").unwrap();
    assert_eq!(next.args, json!(["Test", 1]));
    app.receive(HostEvent::Result(next.id, Err("Offline".into())));
    assert_eq!(app.temp["searchPage"], 0);
    assert_eq!(app.temp["searchError"], "Offline");
    assert_eq!(app.search_track(0)["title"], "Live");
    app.search_more();
    let retry = take(&mut app, "search");
    assert_eq!(retry.args, next.args);
    app.receive(HostEvent::Result(
        retry.id,
        Ok(json!({"tracks":[{"id":"2","title":"Duplicate"},{"id":"3","title":"More"}]})),
    ));
    assert_eq!(app.search_track(0)["title"], "Live");
    assert_eq!(app.search_track(1)["title"], "More");
    assert!(app.temp["searchError"].is_null());
    assert_eq!(app.temp["searchPage"], 1);
    app.search_more();
    let empty = take(&mut app, "search");
    app.receive(HostEvent::Result(empty.id, Ok(json!({"tracks":[]}))));
    app.search_more();
    assert!(app.requests().is_empty());
}

#[test]
fn changing_profile_or_entering_private_mode_discards_network_result() {
    let mut app = fixture();
    app.nav.query = "A".into();
    app.run_search();
    let network = take(&mut app, "search");
    app.data["settings"]["privateMode"] = json!(true);
    app.search_tick();
    app.receive(HostEvent::Result(
        network.id,
        Ok(json!({"tracks":[{"id":"2"}]})),
    ));
    assert!(app.remote["search"].is_null());
    assert!(app.search_state.pending.is_none());
    app.search_more();
    assert!(app.requests().is_empty());
}

#[test]
fn device_only_history_never_becomes_a_provider_query() {
    let mut app = fixture();
    app.temp["quick"] = json!(true);
    app.data["searchHistory"] = json!([{"text":"кино","source":"На устройстве"}]);
    panel(&mut app, 710., vec![]);
    panel(&mut app, 710., vec![press(Key::ArrowDown)]);
    panel(&mut app, 710., vec![press(Key::Enter)]);
    assert_eq!(app.temp["queryLocal"], true);
    assert_eq!(app.nav.query, "кино");
    app.search_more();
    app.run_search();
    assert!(app.requests().is_empty());
    assert_eq!(app.data["searchHistory"][0]["source"], "На устройстве");
}

#[test]
fn link_handling_passes_only_canonical_targets() {
    let mut app = fixture();
    for q in [
        "file:///tmp/private",
        "C:\\Music\\etc",
        "Cookie=example",
        "https://invalid.example/path",
    ] {
        app.nav.query = q.into();
        app.run_search();
        assert!(app.nav.query.is_empty());
        assert!(app.requests().is_empty());
    }
    app.nav.query = "https://music.yandex.ru/album/43/track/1?from=ignored".into();
    app.run_search();
    assert_eq!(take(&mut app, "trackDetails").args, json!(["1"]));
    assert_ne!(app.nav.page, "search");
    app.nav.query = "https://music.yandex.by/users/123/playlists/6?from=ignored".into();
    app.run_search();
    assert_eq!(app.nav.page, "transfer");
    assert_eq!(
        app.temp["transferLink"],
        "https://music.yandex.by/users/123/playlists/6"
    );
    assert!(rows(&app.data["searchHistory"]).is_empty());
}
#[test]
fn sqlite_is_cancelled_and_late_failure_cannot_displace_new_query() {
    let mut app = fixture();
    app.data["files"]=Value::Array((0..1800).map(|id|json!({"id":format!("local-{id}"),"file":format!("file-{id}"),"title":format!("Song {id}")})).collect());
    app.data["settings"]["privateMode"] = json!(true);
    app.nav.query = "Song".into();
    app.run_search();
    let first = take(&mut app, "searchLocal");
    app.nav.query = "Song 12".into();
    app.run_search();
    let calls = app.requests();
    assert!(
        calls
            .iter()
            .any(|r| r.name == "searchLocal" && r.args[0]["cancel"] == first.args[0]["requestId"])
    );
    let second = calls
        .iter()
        .find(|r| r.name == "searchLocal" && r.args[0]["requestId"].is_number())
        .unwrap();
    app.receive(HostEvent::Result(first.id, Err("cancelled".into())));
    app.receive(HostEvent::Result(second.id, Ok(json!([12, 120, 121]))));
    app.search_tick();
    assert_eq!(app.search_track(0)["title"], "Song 12");
    assert!(app.temp["localSearchError"].is_null());
}
#[test]
fn keyboard_history_deletion_escape_and_narrow_palette_are_headless() {
    for width in [340., 760.] {
        for en in [false, true] {
            crate::kit::appearance(en, true, false);
            let mut app = fixture();
            app.temp["quick"] = json!(true);
            app.data["searchHistory"] = json!([{"text":"Mine","source":"Все"}]);
            panel(&mut app, width, vec![]);
            panel(&mut app, width, vec![press(Key::ArrowDown)]);
            panel(&mut app, width, vec![press(Key::Delete)]);
            assert!(rows(&app.data["searchHistory"]).is_empty());
            app.nav.query = "> ".into();
            panel(&mut app, width, vec![]);
            panel(&mut app, width, vec![press(Key::Escape)]);
            assert!(app.nav.query.is_empty());
            assert_eq!(app.temp["quick"], false);
            assert!(app.requests().is_empty());
        }
    }
}

#[test]
fn manual_tags_augment_sqlite_and_remove_obsolete_hits() {
    let mut app = fixture();
    app.data["settings"]["privateMode"] = json!(true);
    app.data["files"]=Value::Array((0..1600).map(|id|json!({
        "id":format!("local-{id}"),"file":format!("item-{id}"),
        "title":format!("Song {id}"),"artist":if id==23{"Polaris"}else{"Anonymous"},"digest":"a".repeat(64)
    })).collect());
    app.data["fileTags"] = json!({"item-23":{"digest":"a".repeat(64),"patch":{"artist":"New"}}});
    app.reindex();
    app.files_ready();
    app.requests();
    for (q, hits, found) in [("New", json!([]), true), ("Polaris", json!([23]), false)] {
        app.nav.query = q.to_owned();
        app.run_search();
        let lookup = take(&mut app, "searchLocal");
        app.receive(HostEvent::Result(lookup.id, Ok(hits)));
        app.search_tick();
        assert_eq!(!rows(&app.temp["searchResults"]).is_empty(), found);
        if found {
            assert_eq!(app.search_track(0)["id"], "local-23");
        }
    }
    assert_eq!(app.data["files"][23]["artist"], "Polaris");
    assert!(app.requests().iter().all(|r| r.name != "search"));
}

#[test]
fn indexed_failure_falls_back_to_interruptible_exact_match() {
    let mut app = fixture();
    app.data["settings"]["privateMode"] = json!(true);
    app.data["files"]=Value::Array((0..1600).map(|id|json!({"id":format!("local-{id}"),"file":format!("file-{id}"),"title":format!("Song {id}")})).collect());
    app.nav.query = "Song 92".into();
    app.run_search();
    let lookup = take(&mut app, "searchLocal");
    app.receive(HostEvent::Result(
        lookup.id,
        Err("index temporarily unavailable".into()),
    ));
    assert!(app.temp["localSearchError"].is_string());
    for _ in 0..400 {
        if app.temp["localBusy"] != true && app.search_state.merge.is_none() {
            break;
        }
        app.search_tick();
    }
    assert_eq!(app.search_track(0)["title"], "Song 92");
    assert!(app.temp["localSearchError"].is_null());
}

#[test]
fn short_query_and_offline_copies_never_require_fts() {
    let mut app = fixture();
    let digest = "a".repeat(64);
    let known = "b".repeat(64);
    app.data["settings"]["privateMode"] = json!(true);
    app.data["files"][0]["digest"] = json!(known);
    app.remote["copies"] = json!([{"id":digest,"title":"Q"},{"id":known,"title":"Q duplicate"}]);
    app.nav.query = "Q".to_owned();
    app.run_search();
    app.search_tick();
    assert_eq!(rows(&app.temp["searchResults"]).len(), 1);
    assert_eq!(app.search_track(0)["id"], format!("personal-{digest}"));
    assert!(app.requests().is_empty());
}

#[test]
fn restored_metadata_follows_live_records_never_duplicate_or_enter_private_tab() {
    let mut app = fixture();
    app.remote["versions"] = json!({"tracks":{"4":{"id":"4","title":"Previously"},"5":{"id":"5","title":"Supplement"}},"albums":{"11":{"id":"11","title":"Other"}}});
    app.nav.query = "Extra".to_owned();
    app.run_search();
    let live = take(&mut app, "search");
    app.search_tick();
    let extras = take(&mut app, "versionMatches");
    assert_eq!(extras.args, json!(["Extra"]));
    app.receive(HostEvent::Result(
        extras.id,
        Ok(json!({"tracks":["4","5"],"albums":["11"]})),
    ));
    app.receive(HostEvent::Result(
        live.id,
        Ok(json!({"tracks":[{"id":"4","title":"Fresh"}]})),
    ));
    assert_eq!(rows(&app.temp["searchResults"]).len(), 2);
    assert_eq!(app.search_track(0)["title"], "Fresh");
    assert_eq!(app.search_track(1)["title"], "Supplement");
    app.data["settings"]["privateMode"] = json!(true);
    app.search_tick();
    app.nav.query = "Extra".to_owned();
    app.run_search();
    app.search_tick();
    assert!(app.requests().is_empty());
    assert!(app.temp["searchExtras"].is_null());
}

#[test]
fn reset_drops_typed_input_rows_and_pending_callbacks() {
    let mut app = fixture();
    app.nav.query = "Previous".into();
    app.run_search();
    let old = take(&mut app, "search");
    app.load();
    let next = take(&mut app, "open");
    app.receive(HostEvent::Result(
        next.id,
        Ok(json!({
            "profile":{"epoch":2,"name":"Other"},"data":{"files":[],"settings":{"privateMode":true}}
        })),
    ));
    app.receive(HostEvent::Result(
        old.id,
        Ok(json!({"tracks":[{"id":"42","title":"Unused"}]})),
    ));
    assert!(app.nav.query.is_empty());
    assert!(app.search_state.full.is_none());
    assert!(app.search_state.pending.is_none());
    assert!(app.remote["search"].is_null());
    assert!(app.temp["queryText"].is_null());
    assert!(app.temp["searchResults"].is_null());
    assert!(app.temp["searchExtras"].is_null());
}

#[test]
fn returning_from_an_album_restores_the_category_filter_and_query_without_refetching() {
    let mut app = fixture();
    app.nav.query = "A".into();
    app.run_search();
    let first = take(&mut app, "search");
    app.receive(HostEvent::Result(
        first.id,
        Ok(json!({"albums":[{"kind":"album","id":"501","title":"A"}]})),
    ));
    app.temp["catalogSearchTab"] = json!("albums");
    app.nav.filter = "First filter".into();
    let album = app.remote["search"]["albums"][0].clone();
    app.open_catalog_card(&album);
    let load = take(&mut app, "album");
    assert_eq!(load.args, json!(["501", true]));
    app.receive(HostEvent::Result(
        load.id,
        Ok(json!({"id":"501","title":"A","tracks":[{"id":"51"}]})),
    ));
    app.nav.filter = "Second filter".into();
    app.open_catalog_card(&json!({"id":"52","kind":"artist"}));
    let artist = take(&mut app, "artist");
    app.receive(HostEvent::Result(
        artist.id,
        Ok(json!({"id":"52","tracks":[{"id":"52"}],"albums":[album]})),
    ));
    app.temp["catalogSection"] = json!("albums");
    app.history_go(false);
    assert_eq!(app.nav.page, "album");
    assert_eq!(app.nav.target, "501");
    assert_eq!(app.nav.filter, "Second filter");
    let late = take(&mut app, "album");
    app.nav.query = "unsubmitted".into();
    app.history_go(false);
    assert_eq!(app.nav.page, "search");
    assert_eq!(app.nav.query, "A");
    assert_eq!(app.nav.filter, "First filter");
    assert_eq!(app.temp["catalogSearchTab"], "albums");
    assert_eq!(app.remote["search"]["albums"][0]["id"], "501");
    assert!(app.requests().iter().all(|r| r.name != "search"));
    app.receive(HostEvent::Result(
        late.id,
        Ok(json!({"id":"501","tracks":[{"id":"999"}]})),
    ));
    app.history_go(true);
    app.history_go(true);
    assert_eq!(app.nav.target, "52");
    assert_eq!(app.temp["catalogSection"], "albums");
}

#[test]
fn consecutive_searches_have_independent_navigation_and_page_retries() {
    let mut app = fixture();
    app.nav.query = "Alpha".into();
    app.run_search();
    let page = take(&mut app, "search");
    app.receive(HostEvent::Result(
        page.id,
        Ok(json!({"tracks":[{"id":"1"}]})),
    ));
    app.search_more();
    let page = take(&mut app, "search");
    app.receive(HostEvent::Result(
        page.id,
        Ok(json!({"tracks":[{"id":"2"}]})),
    ));
    let first = app.nav.target.clone();
    app.temp["catalogSearchTab"] = json!("playlists");
    app.nav.filter = "Favorites".into();
    app.nav.query = "Beta".into();
    app.run_search();
    assert_ne!(app.nav.target, first);
    let second = take(&mut app, "search");
    let recent = app.data["searchHistory"].clone();
    app.history_go(false);
    let oldest = take(&mut app, "search");
    assert_eq!(oldest.args, json!(["Alpha", 1]));
    assert_eq!(app.temp["catalogSearchTab"], "playlists");
    assert_eq!(app.nav.filter, "Favorites");
    app.receive(HostEvent::Result(
        second.id,
        Ok(json!({"tracks":[{"id":"999"}]})),
    ));
    app.receive(HostEvent::Result(oldest.id, Err("Offline".into())));
    app.search_more();
    let retry = take(&mut app, "search");
    assert_eq!(retry.args, oldest.args);
    app.receive(HostEvent::Result(
        retry.id,
        Ok(json!({"tracks":[{"id":"2"}]})),
    ));
    assert_eq!(app.remote["search"]["tracks"], json!([{"id":"2"}]));
    app.history_go(true);
    assert_eq!(take(&mut app, "search").args, json!(["Beta", 0]));
    assert_eq!(app.temp["catalogSearchTab"], "tracks");
    assert_eq!(app.data["searchHistory"], recent);
}

#[test]
fn navigation_never_reissues_private_or_previous_account_searches() {
    for reason in ["private", "changed", "history"] {
        let mut app = fixture();
        app.data["settings"]["privateMode"] = json!(reason == "private");
        app.nav.query = "Initial".into();
        app.run_search();
        app.requests();
        app.nav.filter = "Personal".into();
        app.navigate("files");
        if reason == "changed" {
            app.remote["account"] = json!({"uid":"22"});
        } else if reason == "history" {
            app.data["settings"]["privateMode"] = json!(true);
            app.search_tick();
            app.data["settings"]["privateMode"] = json!(false);
            app.search_tick();
        } else {
            app.nav.query = "Next".into();
            app.run_search();
            app.data["settings"]["privateMode"] = json!(false);
            app.history_go(false);
            assert!(rows(&app.data["searchHistory"]).is_empty());
        }
        app.requests();
        app.history_go(false);
        assert!(
            app.requests().iter().all(|r| r.name != "search"),
            "{reason}"
        );
        assert_eq!(app.nav.page, "browse", "{reason}");
        assert!(app.nav.filter.is_empty());
        assert!(app.nav.query.is_empty());
        assert!(app.remote["search"].is_null());
    }
}

#[test]
fn library_list_artist_and_owned_provider_playlist_restore_separate_views() {
    let mut app = fixture();
    app.data["lists"] =
        json!([{"id":"local","title":"Mine","tracks":[{"id":"2","title":"Local"}]}]);
    app.navigate("library");
    app.temp["libraryTab"] = json!("albums");
    app.temp["catalogAlbumOrder"] = json!("year");
    app.open_catalog_card(&json!({"kind":"list","id":"local"}));
    app.nav.filter = "My filter".into();
    assert_eq!(app.track_at(0)["title"], "Local");
    app.open_catalog_card(&json!({"kind":"playlist","uid":"9","id":"42"}));
    assert_eq!(app.nav.target, "9:42");
    let list = take(&mut app, "playlist");
    assert_eq!(list.args, json!(["42", "9"]));
    app.receive(HostEvent::Result(
        list.id,
        Ok(json!({"title":"Other","tracks":[{"id":"2","title":"Remote"}]})),
    ));
    assert_eq!(app.track_at(0)["title"], "Remote");
    app.history_go(false);
    assert_eq!(app.track_at(0)["title"], "Local");
    assert_eq!(app.nav.filter, "My filter");
    app.temp["libraryTab"] = json!("lists");
    app.history_go(false);
    assert_eq!(app.nav.page, "library");
    assert_eq!(app.temp["libraryTab"], "albums");
    assert_eq!(app.temp["catalogAlbumOrder"], "year");
    app.history_go(true);
    assert_eq!(app.nav.target, "local");
    app.history_go(true);
    assert_eq!(take(&mut app, "playlist").args, json!(["42", "9"]));
}

#[test]
fn polish_empty_search_does_not_cover_the_page_with_a_commands_card() {
    for raw in ["", "   "] {
        let mut app = fixture();
        app.nav.page = "search".into();
        app.nav.query = raw.into();
        app.temp["quick"] = json!(true);
        panel(&mut app, 710., vec![]);
        panel(&mut app, 710., vec![]);
        let menu = Id::new("quick-results");
        assert!(
            app.context.memory(|m| m.area_rect(menu)).is_none(),
            "Unsolicited popover on {raw:?}"
        );
        app.nav.query = ">".into();
        panel(&mut app, 710., vec![]);
        assert!(app.context.memory(|m| m.area_rect(menu)).is_some());
    }
}
