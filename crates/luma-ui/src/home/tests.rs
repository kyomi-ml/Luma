use super::*;

#[test]
fn layout_compatibility_and_privacy() {
    let mut v = layout(
        &json!({"order":["wave","private","wave"],"hidden":["wave","wave"],"start":"lists"}),
    );
    assert_eq!(v["start"], "library");
    assert_eq!(v["order"][0], "wave");
    assert_eq!(rows(&v["order"]).len(), BLOCKS.len());
    v["type"] = json!("noctlume.home");
    v["version"] = json!(1);
    assert!(editor::parse(&v).is_ok());
    v["path"] = json!("invalid");
    assert!(editor::parse(&v).is_err());
}
use crate::{Event as HostEvent, Request, scene::Graphics};

fn app() -> Luma {
    let mut app = Luma::with_context(Context::default(), Graphics::default());
    app.nav.page = "home".into();
    app.nav.visible = true;
    app.nav.welcome = false;
    app.epoch = 42;
    app.ready = true;
    app.data["homeLayout"] = layout(&Value::Null);
    app.data["settings"] = json!({});
    app.temp["newRelease"] = false.into();
    app
}
fn request(app: &mut Luma, name: &str) -> Request {
    let mut calls = app.requests();
    assert_eq!(calls.len(), 1, "{name}");
    let call = calls.pop().unwrap();
    assert_eq!(call.name, name);
    assert_eq!(call.epoch, 42);
    call
}

#[derive(Clone, Copy)]
enum View {
    Home,
    Editor,
    Files,
}
fn frame(app: &mut Luma, w: f32, view: View, events: Vec<Event>) -> f32 {
    let ctx = app.context.clone();
    let mut width = 0.;
    let _ = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., w + 16., 1450.)),
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(w);
                match view {
                    View::Home => app.home(ui),
                    View::Editor => app.customize(ui),
                    View::Files => {
                        app.home_shelf(ui, "files");
                    }
                }
                width = ui.min_rect().width();
            });
        },
    );
    width
}
fn button_event(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}
fn target(app: &Luma, id: Id) -> Pos2 {
    app.context
        .read_response(id)
        .expect("missing control")
        .rect
        .center()
}
fn click(app: &mut Luma, view: View, id: Id) {
    // Outside Context::run egui swaps this_pass and prev_pass. After a
    // reorder, allow both passes to reflect the new positions, otherwise
    // read_response() gives the location of the arrow *before* the drag.
    frame(app, 700., view, vec![]);
    frame(app, 700., view, vec![]);
    let pos = target(app, id);
    for pressed in [true, false] {
        frame(app, 700., view, button_event(pos, pressed));
    }
}
fn drag(app: &mut Luma, view: View, start: Pos2, end: Pos2) {
    frame(app, 700., view, button_event(start, true));
    frame(
        app,
        700.,
        view,
        vec![Event::PointerMoved(start.lerp(end, 0.5))],
    );
    frame(app, 700., view, vec![Event::PointerMoved(end)]);
    frame(app, 700., view, button_event(end, false));
}

#[test]
fn edit_controls_drag_and_save_one_atomic_layout() {
    let mut app = app();
    let before = app.data["homeLayout"].clone();
    click(&mut app, View::Home, Id::new("customize-home"));
    assert_eq!(app.nav.drawer, "home");
    let eye = Id::new(("home-item", "wave", 2_i32));
    click(&mut app, View::Editor, eye);
    assert_eq!(app.temp["draft"]["hidden"], json!(["wave"]));
    assert_eq!(app.data["homeLayout"], before);
    click(&mut app, View::Editor, eye);
    assert_eq!(app.temp["draft"]["hidden"], json!([]));
    let start = target(&app, Id::new(("home-drag", "wave")));
    let end = target(&app, Id::new(("home-drag", "recent")));
    drag(&mut app, View::Editor, start, end);
    assert_eq!(app.temp["draft"]["order"][4], "wave");
    click(
        &mut app,
        View::Editor,
        Id::new(("home-item", "wave", 0_i32)),
    );
    assert_eq!(app.temp["draft"]["order"][3], "wave");
    assert_eq!(app.data["homeLayout"], before);
    assert!(app.requests().is_empty());
    click(&mut app, View::Home, Id::new("customize-home"));
    assert_eq!(app.nav.drawer, "");
    let write = request(&mut app, "storageWrite");
    assert_eq!(write.args[0]["homeLayout"]["order"][3], "wave");
    app.receive(HostEvent::Result(write.id, Ok(true.into())));
    assert!(app.requests().is_empty());
}

#[test]
fn import_preview_is_cancelable_and_stale_dialog_cannot_replace_draft() {
    let mut app = app();
    let before = app.data["homeLayout"].clone();
    let external = editor::export(
        &json!({"order":["files"],"hidden":["chart"],"start":"likes",
        "uid":"local","token":"ignored","folders":["synthetic"]}),
    );
    assert_eq!(external.as_object().unwrap().len(), 5);
    app.begin_layout();
    app.layout_transfer(false, &before);
    app.layout_transfer(false, &before);
    let picker = request(&mut app, "importJson");
    assert_eq!(picker.args, json!(["home"]));
    app.drawer("home");
    app.begin_layout();
    app.layout_transfer(false, &before);
    let active = request(&mut app, "importJson");
    app.receive(HostEvent::Result(picker.id, Ok(external.clone())));
    assert_eq!(app.temp["draft"], before);
    app.receive(HostEvent::Result(active.id, Ok(external.clone())));
    assert_eq!(app.temp["draft"]["start"], "likes");
    assert_eq!(app.temp["draft"]["order"][0], "files");
    assert_eq!(app.data["homeLayout"], before);
    app.layout_transfer(true, &app.temp["draft"].clone());
    let export = request(&mut app, "exportJson");
    assert_eq!(export.args, json!(["home", external]));
    app.receive(HostEvent::Result(export.id, Ok(Value::Null)));
    app.drawer("home");
    app.begin_layout();
    assert_eq!(app.temp["draft"], before);
    assert!(app.requests().is_empty());
    for (field, invalid) in [
        ("type", json!("foreign")),
        ("version", json!("1")),
        ("order", json!(["wave", "wave"])),
        ("hidden", json!(["wave", "wave"])),
        ("hidden", json!({})),
        ("start", json!("settings")),
        ("private", json!(true)),
    ] {
        let mut bad = external.clone();
        bad[field] = invalid;
        assert!(editor::parse(&bad).is_err(), "{field}");
    }
}
fn files(n: usize) -> Value {
    Value::Array((0..n).map(|i|{
        json!({"file":format!("f{i}"),"id":format!("local-f{i}"),"seconds":70,"title":format!("Track {i}"),"artist":"Luma"})
    }).collect())
}

#[test]
fn shelves_keep_recency_with_successful_unique_songs_and_rank_repeats() {
    let mut history = vec![
        json!({"id":"x","failed":true}),
        json!({"id":"b"}),
        json!({"id":"a"}),
        json!({"id":"c"}),
    ];
    history.extend(rows(&files(60)).iter().cloned());
    for id in ["a", "b", "a", "c", "local-f55", "local-f55", "local-f55"] {
        history.push(json!({"id":id}));
    }
    let (recent, repeat) = shelves::history_indices(&history);
    assert_eq!(recent, (1..=24).collect::<Vec<_>>());
    assert_eq!(repeat, [2, 1, 3]);
}

#[test]
fn shelf_swipes_advance_one_page_in_either_direction_and_ignore_vertical_drag() {
    let mut app = app();
    app.data["files"] = files(26);
    app.reindex();
    frame(&mut app, 700., View::Files, vec![]);
    let start = target(&app, Id::new(("item", "files", 1_usize)));
    drag(&mut app, View::Files, start, start + vec2(-62., 84.));
    assert!(app.temp["shelves"]["files"].is_null());
    drag(&mut app, View::Files, start, start - vec2(95., 3.));
    assert_eq!(app.temp["shelves"]["files"], 4);
    drag(&mut app, View::Files, start, start + vec2(110., 7.));
    assert_eq!(app.temp["shelves"]["files"], 0);
    click(&mut app, View::Files, Id::new(("files", "shelf", 1_usize)));
    assert_eq!(app.temp["shelves"]["files"], 4);
    assert_eq!(app.nav.page, "home");
    assert!(app.requests().is_empty());
}

#[test]
fn welcome_and_release_links_open_the_correct_native_destinations() {
    for (key, page) in [
        ("local", "files"),
        ("account", "settings"),
        ("skip", "home"),
    ] {
        let mut app = app();
        app.nav.welcome = true;
        assert!(app.home_intro());
        app.welcome_select(key);
        assert!(!app.home_intro());
        assert_eq!(app.nav.page, page);
        if key == "account" {
            assert_eq!(app.nav.prefs, "account");
        }
    }
    for (key, page) in [
        ("files", "files"),
        ("library", "library"),
        ("look", "settings"),
        ("play", "settings"),
        ("data", "settings"),
        ("close", "home"),
    ] {
        let mut app = app();
        app.temp["newRelease"] = true.into();
        let id = if key == "close" {
            Id::new("dismiss-release")
        } else {
            Id::new(("release", key))
        };
        click(&mut app, View::Home, id);
        assert_eq!(app.nav.page, page, "{key}");
        assert_eq!(app.temp["newRelease"], false);
        if page == "settings" {
            assert_eq!(app.nav.prefs, key);
        }
    }
    for (key, page) in [
        ("files", "files"),
        ("recent", "history"),
        ("lists", "library"),
    ] {
        let mut app = app();
        app.home_more(key);
        assert_eq!(app.nav.page, page);
        if key == "lists" {
            assert_eq!(app.temp["libraryTab"], key);
        }
    }
}

#[test]
fn clearing_history_removes_last_mix_from_home_and_profile_write() {
    let mut a = app();
    a.data["files"] = files(3);
    a.reindex();
    a.data["settings"] = json!({"senseLast":["local-f1"],"rate":1.5});
    a.data["history"] = json!([{"id":"local-f1"}]);
    a.home_sense_snapshot();
    assert_eq!(a.temp["homeSense"]["valid"], true);
    a.temp["homeMixOpen"] = true.into();
    a.clear_history();
    assert!(a.temp["homeSense"].is_null());
    assert_ne!(a.temp["homeMixOpen"], true);
    a.after_save(|_| {});
    let save = request(&mut a, "storageWrite");
    let patch = &save.args[0];
    assert_eq!(patch["clearListening"], true);
    assert_eq!(patch["settings"]["rate"], 1.5);
    assert!(patch["settings"]["senseLast"].is_null());
    let mut reopened = app();
    reopened
        .install(&mut json!({
            "profile":{"epoch":43},
            "data":{"settings":patch["settings"],"files":files(3)}
        }))
        .unwrap();
    assert_eq!(reopened.settings()["rate"], 1.5);
    reopened.home_sense_snapshot();
    assert!(reopened.temp["homeSense"].is_null());
}

#[test]
fn sense_snapshot_is_local_only_counts_unavailable_and_respects_privacy() {
    let mut app = app();
    app.data["files"] = files(5);
    app.reindex();
    app.data["settings"]["senseLast"] = json!(["local-f1", "local-lost", "local-f2"]);
    app.home_sense_snapshot();
    assert_eq!(app.temp["homeSense"]["indices"], json!([1, 2]));
    assert_eq!(app.temp["homeSense"]["missing"], 1);
    app.data["settings"]["senseLast"] = json!(["local-f1", "123"]);
    app.home_sense_snapshot();
    assert_ne!(app.temp["homeSense"]["valid"], true);
    app.data["settings"]["senseLast"] = json!(["local-f1"]);
    app.data["settings"]["privateMode"] = true.into();
    app.home_sense_snapshot();
    assert!(app.temp["homeSense"].is_null());
    assert!(app.requests().is_empty());
}

#[test]
fn replay_refresh_merges_measured_time_once_and_ignores_stale_private_or_bad_replies() {
    let mut app = app();
    app.data["journal"] = json!([{"id":"local-f0","at":crate::millis()-1,"artist":"Track A"}]);
    app.refresh_home_week(false);
    app.refresh_home_week(false);
    let req = request(&mut app, "listenSummary");
    assert_eq!(req.args[0], app.temp["homeWeek"]["bounds"]);
    app.receive(HostEvent::Result(req.id, Ok(json!({"ms":45678}))));
    assert_eq!(app.temp["homeWeek"]["ms"], 45678);
    app.refresh_home_week(false);
    assert!(app.requests().is_empty());
    app.refresh_home_week(true);
    let req = request(&mut app, "listenSummary");
    app.receive(HostEvent::Result(req.id, Ok(json!({"ms":-1}))));
    assert_eq!(app.temp["homeWeek"]["ms"], 45678);
    assert_eq!(app.temp["homeWeek"]["error"], true);
    app.refresh_home_week(true);
    let req = request(&mut app, "listenSummary");
    app.data["settings"]["privateMode"] = true.into();
    app.receive(HostEvent::Result(req.id, Ok(json!({"ms":99999}))));
    assert_ne!(app.temp["homeWeek"]["ms"], 99999);
    frame(&mut app, 700., View::Home, vec![]);
    assert!(app.temp["homeWeek"].is_null());
    assert!(app.requests().is_empty());
}

#[test]
fn russian_and_english_home_editor_and_full_cards_fit_compact_windows() {
    for english in [true, false] {
        appearance(english, true, false);
        for w in [284., 340., 450., 710., 1220.] {
            let mut app = app();
            app.nav.welcome = true;
            app.temp["newRelease"] = true.into();
            let used = frame(&mut app, w, View::Home, vec![]);
            assert!(used <= w + 1., "home {used} > {w}");
            app.data["files"] = files(7);
            app.reindex();
            app.data["settings"]["senseLast"] = json!(["local-f1", "local-missing"]);
            app.data["history"] = app.data["files"].clone();
            app.remote["chart"] =
                json!([{"id":"5","title":"Synthetic","album":"Records","albumId":42}]);
            app.data["lists"] = json!([{"id":"list-a","title":"Tracks","tracks":[]}]);
            app.player.active = app.data["files"][0].clone();
            let used = frame(&mut app, w, View::Home, vec![]);
            assert!(used <= w + 1., "full home {used} > {w}");
            app.begin_layout();
            let used = frame(&mut app, w, View::Editor, vec![]);
            assert!(used <= w + 1., "editor {used} > {w}");
            assert!(app.requests().is_empty());
        }
    }
    appearance(false, true, false);
}
fn button_labels(app: &mut Luma, editor: bool) -> Vec<String> {
    let ctx = app.context.clone();
    ctx.enable_accesskit();
    let output = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., 690., 1200.)),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                if editor {
                    app.customize(ui);
                } else {
                    app.home(ui);
                }
            });
        },
    );
    output
        .platform_output
        .accesskit_update
        .expect("AccessKit tree")
        .nodes
        .into_iter()
        .filter_map(|(_, node)| node.label().map(str::to_owned))
        .collect()
}
#[test]
fn accesskit_reports_the_actual_home_editor_and_show_hide_actions() {
    appearance(false, true, false);
    let mut app = app();
    let home = button_labels(&mut app, false);
    assert!(home.iter().any(|s| s == "Настроить главную"), "{home:?}");
    app.begin_layout();
    let before = button_labels(&mut app, true);
    for title in [
        "Скрыть · Моя волна",
        "Готово",
        "Экспорт раскладки",
        "Импорт раскладки",
    ] {
        assert!(
            before.iter().any(|s| s == title),
            "{title} missing in {before:?}"
        );
    }
    app.temp["draft"]["hidden"] = json!(["wave"]);
    let after = button_labels(&mut app, true);
    assert!(
        after.iter().any(|s| s == "Показать · Моя волна"),
        "{after:?}"
    );
    assert!(!after.iter().any(|s| s == "Скрыть · Моя волна"));
    assert!(app.requests().is_empty());
}
