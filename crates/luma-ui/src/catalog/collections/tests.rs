use super::super::tests::fixture;
use super::*;
use eframe::egui::Event;

fn panel<T>(
    app: &mut Luma,
    width: f32,
    events: Vec<Event>,
    mut draw: impl FnMut(&mut Luma, &mut Ui) -> T,
) -> T {
    let ctx = app.context.clone();
    let mut result = None;
    let _ = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., width + 16., 698.)),
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(width);
                result = Some(draw(app, ui));
            });
        },
    );
    result.unwrap()
}
fn frame(app: &mut Luma, width: f32, events: Vec<Event>) -> f32 {
    panel(app, width, events, |app, ui| {
        app.body(ui, ui.max_rect());
        ui.min_rect().width()
    })
}
fn submitted(app: &mut Luma) -> Vec<String> {
    (0..rows(app.collection()).len())
        .map(|i| id_of(app.track_at(i)))
        .collect()
}
fn key_event(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn no_copy_of_tracks_in_the_library_and_no_duplicate_displays() {
    let mut app = fixture();
    app.nav.page = "library".into();
    app.temp["libraryTab"] = json!("tracks");
    app.remote["favorites"] =
        json!([{"id":"7","title":"Provider"},{"id":"local-0","title":"Selected"}]);
    app.data["likes"] = json!([{"id":"8"},{"id":"7","title":"Old"}]);
    app.data["lists"] = json!([{"id":"one","tracks":[app.data["files"][2],{"id":"9"},{"id":"9"}]},{"id":"two","tracks":[{"id":"10"}]}]);
    frame(&mut app, 720., vec![]);
    assert_eq!(
        submitted(&mut app),
        [
            "7", "local-0", "8", "local-1", "local-2", "local-3", "9", "10"
        ]
    );
    assert_eq!(app.track_at(0)["title"], "Provider");
    assert!(std::ptr::eq(app.track_at(3), &app.data["files"][1]));
    assert!(std::ptr::eq(
        app.track_at(6),
        &app.data["lists"][0]["tracks"][1]
    ));
    assert!(rows(app.collection()).iter().all(Value::is_number));
    app.data["lists"][1]["tracks"][0]["id"] = json!("11");
    app.revise("lists");
    frame(&mut app, 720., vec![]);
    assert_eq!(app.track_at(7)["id"], "11");
    app.nav.page = "home".into();
    app.release_collections();
    assert!(app.temp["librarySlots"].is_null());
}

#[test]
fn device_view_deduplicates_old_personal_copies_but_keeps_all_local_files() {
    let mut app = fixture();
    app.nav.page = "files".into();
    app.data["files"][1]["digest"] = json!("a".repeat(64));
    app.remote["copies"] = json!([{"id":"a".repeat(64)},{"id":"b".repeat(64),"title":"Only copy"},{"id":"b".repeat(64)},{"id":"bad"}]);
    frame(&mut app, 600., vec![]);
    assert_eq!(rows(app.collection()).len(), 5);
    assert_eq!(app.track_at(4)["title"], "Only copy");
    assert_eq!(app.track_at(4)["file"], format!("cloud-{}", "b".repeat(64)));
    app.remote["copies"] = json!([]);
    app.release_collections();
    frame(&mut app, 600., vec![]);
    assert_eq!(rows(app.collection()).len(), 4);
    assert!(app.temp["libraryCopies"].is_null());
}

#[test]
fn tabs_use_logical_keyboard_order_and_selection() {
    let mut app = fixture();
    app.nav.page = "library".into();
    let id = panel(&mut app, 305., vec![], |app, ui| {
        let id = ui.make_persistent_id(("catalog-tabs", "library-sections"));
        app.table_sections(ui);
        id
    });
    app.context
        .memory_mut(|m| m.request_focus(id.with("lists")));
    for (key, next) in [
        (Key::ArrowRight, "tracks"),
        (Key::End, "albums"),
        (Key::Home, "lists"),
        (Key::ArrowLeft, "albums"),
    ] {
        panel(&mut app, 305., vec![key_event(key)], |app, ui| {
            app.table_sections(ui)
        });
        assert_eq!(app.temp["libraryTab"], next);
        assert!(app.context.memory(|m| m.has_focus(id.with(next))));
    }
    assert!(app.requests().is_empty());
}

#[test]
fn narrow_wide_library_and_browse_do_not_overflow_or_request_data() {
    for english in [false, true] {
        appearance(english, false, false);
        for width in [285., 345., 688., 1534.] {
            for (page, tab) in [
                ("library", "lists"),
                ("library", "tracks"),
                ("library", "albums"),
                ("library", "artists"),
                ("browse", ""),
                ("files", ""),
                ("history", ""),
                ("likes", ""),
                ("search", "tracks"),
                ("search", "episodes"),
            ] {
                let mut app = fixture();
                app.nav.page = page.to_owned();
                app.temp["libraryTab"] = json!(tab);
                app.temp["catalogSearchTab"] = json!(tab);
                app.remote["chart"] = json!([{"id":"1","albumId":2,"title":"Test","artist":"Artist","album":"Album"}]);
                app.remote["search"] = json!({"episodes":[{"id":"1","title":"Episode"}]});
                app.temp["searchResults"] = json!([0, 2]);
                let used = frame(&mut app, width, vec![]);
                assert!(
                    used <= width + 2.,
                    "overflow on {page}/{tab} at {width} en={english}, used {used}"
                );
                let calls = app.requests();
                assert!(
                    calls
                        .iter()
                        .all(|q| matches!(q.name.as_str(), "cover" | "artwork" | "savedCopies")),
                    "unexpected action while drawing {page}/{tab}"
                );
            }
        }
    }
    appearance(false, true, false);
}

#[test]
fn interruption_and_tag_changes_never_publish_stale_filter_results() {
    let mut app = fixture();
    app.nav.page = "files".into();
    app.data["files"]=Value::Array((0..18000).map(|id|json!({
        "id":format!("local-{id}"),"file":format!("item-{id}"),
        "title":format!("Title {id}"),"artist":if id==23{"Polaris"}else{"Anonymous"},"digest":"a".repeat(64)
    })).collect());
    app.data["fileTags"] =
        json!({"item-23":{"digest":"a".repeat(64),"patch":{"artist":"New name"}}});
    app.reindex();
    app.files_ready();
    app.requests();
    let step = |app: &mut Luma, term: &str| {
        panel(app, 800., vec![], |a, ui| a.filter_tracks(ui, 18000, term))
    };
    assert!(!step(&mut app, "polaris"));
    assert!(app.temp["filtered"].is_null());
    for _ in 0..2000 {
        if step(&mut app, "new name") {
            break;
        }
    }
    assert_eq!(app.temp["filtered"], json!([23]));
    app.data["fileTags"]["item-23"]["patch"]["artist"] = json!("Updated");
    app.revise("fileTags");
    for _ in 0..2000 {
        if step(&mut app, "new name") {
            break;
        }
    }
    assert_eq!(app.temp["filtered"], json!([]));
    app.data["edits"]["local-23"] = json!({"artist":"Current version"});
    app.revise("edits");
    for _ in 0..2000 {
        if step(&mut app, "current version") {
            break;
        }
    }
    assert_eq!(app.temp["filtered"], json!([23]));
    assert!(app.requests().is_empty());
}

#[test]
fn huge_filter_and_queue_construction_yield_and_cancel_before_transport() {
    let mut app = fixture();
    app.nav.page = "files".into();
    let count = 100_000;
    app.data["files"]=Value::Array((0..count).map(|i| json!({"id":i.to_string(),"file":"unopened","title":format!("Title {i}"),"artist":"Artist"})).collect());
    let mut slices = vec![];
    let mut next = 0;
    for _ in 0..5000 {
        let complete = panel(&mut app, 800., vec![], |app, ui| {
            let start = Instant::now();
            let complete = app.filter_tracks(ui, count, "title 9999");
            slices.push(start.elapsed());
            complete
        });
        if complete {
            break;
        }
        let current = app.catalog_state.collections.filter.as_ref().unwrap().next;
        assert!(current > next);
        next = current;
        assert!(app.temp["filtered"].is_null());
    }
    assert_eq!(rows(&app.temp["filtered"]).len(), 11);
    assert_eq!(app.temp["filtered"][0], 9999);
    assert_eq!(app.temp["filtered"][10], 99999);
    assert!(slices.len() >= 12);
    slices.sort();
    println!(
        "100k substring filter on synthetic metadata · {} slices, total {:?}, p95 {:?}, worst {:?}",
        slices.len(),
        slices.iter().sum::<Duration>(),
        slices[slices.len() * 95 / 100],
        slices[slices.len() - 1]
    );
    app.nav.filter = "title".into();
    app.temp["filtered"] = Value::Array((0..count).map(Value::from).collect());
    app.table_playback(count, Some(count - 1), false);
    assert!(app.catalog_state.collections.playback.is_some());
    app.nav.page = "history".into();
    app.release_collections();
    assert!(app.catalog_state.collections.playback.is_none());
    assert!(rows(&app.data["queue"]).is_empty());
    assert!(app.requests().is_empty());
    app.nav.page = "files".into();
    app.nav.filter.clear();
    app.temp["filtered"] = Value::Null;
    app.ready = true;
    let start = Instant::now();
    app.table_playback(count, Some(count - 1), false);
    let submit = start.elapsed();
    let mut slowest = Duration::ZERO;
    while app.queue_size_pending().is_some() {
        std::thread::sleep(Duration::from_millis(1));
        let frame = Instant::now();
        app.tick_catalog_queue();
        slowest = slowest.max(frame.elapsed());
        assert!(start.elapsed() < Duration::from_secs(8));
    }
    println!(
        "100k files to queue, request {submit:?}, longest UI poll {slowest:?}, elapsed including background order {:?}",
        start.elapsed()
    );
    let files = app.data.snapshot("files").unwrap();
    let queue = app.data.snapshot("queue").unwrap();
    assert!(std::sync::Arc::ptr_eq(&files, &queue));
    assert_eq!(app.player.index, count - 1);
    assert_eq!(app.player.active["id"], (count - 1).to_string());
    assert!(app.catalog_state.collections.playback.is_none());
}

#[test]
fn logical_keyboard_navigation_reaches_unpainted_rows() {
    let mut app = fixture();
    let n = 1000;
    app.nav.page = "files".into();
    app.data["files"] = Value::Array(
        (0..n)
            .map(|id| json!({"id":id.to_string(),"title":"Fixture"}))
            .collect(),
    );
    let show = |app: &mut Luma, events| {
        panel(app, 524., events, |app, ui| {
            let id = ui.make_persistent_id((
                "music-rows",
                &app.nav.page,
                &app.nav.target,
                app.epoch,
                "",
                &String::new(),
                app.temp["queryId"].as_u64(),
            ));
            app.track_table(ui, n);
            id
        })
    };
    let row_id = show(&mut app, vec![]);
    let row = |i: usize| Id::new((row_id, i));
    assert!(app.context.read_response(row(0)).is_some());
    assert!(app.context.read_response(row(n - 1)).is_none());
    app.context.memory_mut(|m| m.request_focus(row(0)));
    show(&mut app, vec![]);
    for (key, next) in [
        (Key::End, n - 1),
        (Key::ArrowUp, n - 2),
        (Key::Home, 0),
        (Key::ArrowDown, 1),
    ] {
        show(&mut app, vec![key_event(key)]);
        assert!(
            app.context.read_response(row(next)).is_some(),
            "key {key:?} did not reveal {next}"
        );
        assert!(
            app.context.memory(|m| m.has_focus(row(next))),
            "key {key:?} lost focus at {next}"
        );
    }
    assert!(app.requests().is_empty());
}

#[test]
fn profile_form_enter_trims_name_and_rejects_busy_or_duplicate_requests() {
    fn enter(app: &mut Luma, name: &str) -> Vec<crate::Request> {
        let view = |app: &mut Luma, events| {
            panel(app, 350., events, |app, ui| {
                app.settings_page(ui, ui.max_rect())
            })
        };
        app.temp["newProfile"] = json!(name);
        view(app, vec![]);
        app.context
            .memory_mut(|m| m.request_focus(Id::new("local-profile-name")));
        view(app, vec![key_event(Key::Enter)]);
        app.requests()
    }
    let mut app = fixture();
    app.ready = true;
    app.nav.prefs = "account".into();
    app.profile = json!({"name":"User","owner":1,"people":[{"name":"User","id":1},{"name":"Слушатель","id":2}]});
    for invalid in ["  ", " User ", "  слушАтель  "] {
        assert!(
            !enter(&mut app, invalid)
                .iter()
                .any(|r| r.name == "chooseLocal")
        );
        assert!(!app.storage.switching);
    }
    let mut requests = enter(&mut app, "  Профиль  ");
    assert!(app.storage.switching);
    if let Some(write) = requests.iter().find(|r| r.name == "save") {
        super::super::tests::ok(&mut app, write.id, Value::Null);
        requests.extend(app.requests());
    }
    let names = requests.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
    let choices = requests
        .iter()
        .filter(|r| r.name == "chooseLocal")
        .collect::<Vec<_>>();
    assert_eq!(choices.len(), 1, "{names:?}");
    assert_eq!(choices[0].args, json!(["Профиль"]));
    assert!(
        !enter(&mut app, "Ещё")
            .iter()
            .any(|r| r.name == "chooseLocal")
    );
}

#[test]
fn file_guards_do_not_retain_old_queue_values_or_publish_mutations() {
    let mut app = fixture();
    assert!(app.data.guard("missing").is_none());
    let first = app.data.guard("files").unwrap();
    app.data["files"][0]["title"] = json!("Renamed");
    assert!(first.upgrade().is_none());
    let old = app.data.guard("files").unwrap();
    app.data.share("queue", old.upgrade().unwrap());
    assert!(std::sync::Weak::ptr_eq(
        &old,
        &app.data.guard("queue").unwrap()
    ));
    app.data["queue"][0]["title"] = json!("Queued");
    assert_eq!(app.data["queue"][0]["title"], "Queued");
    assert_eq!(app.data["files"][0]["title"], "Renamed");
    assert!(std::sync::Weak::ptr_eq(
        &old,
        &app.data.guard("files").unwrap()
    ));
    assert!(!std::sync::Weak::ptr_eq(
        &old,
        &app.data.guard("queue").unwrap()
    ));
}
