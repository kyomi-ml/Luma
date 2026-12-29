use super::*;
use crate::{Event as HostEvent, Request, scene::Graphics};
use egui::{CentralPanel, Context, Event, Modifiers, PointerButton, RawInput, pos2};
use serde_json::json;

fn sample() -> Value {
    serde_json::from_str(include_str!("../../../../examples/widget.json")).unwrap()
}

fn fixture() -> Luma {
    let mut app = Luma::with_context(Context::default(), Graphics::default());
    app.nav.page = "settings".into();
    app.nav.prefs = "look".into();
    app.epoch = 42;
    app.ready = true;
    app
}
fn req(app: &mut Luma, name: &str) -> Request {
    let mut requests = app.requests();
    assert_eq!(requests.len(), 1, "expected one {name} call");
    let r = requests.pop().unwrap();
    assert_eq!(r.name, name);
    assert_eq!(r.epoch, 42);
    r
}
fn pick(app: &mut Luma, result: Value) {
    app.pick_widget();
    app.pick_widget();
    let request = req(app, "openWidget");
    assert_eq!(request.args, json!([]));
    app.receive(HostEvent::Result(request.id, Ok(result)));
}
fn save(app: &mut Luma) -> Value {
    let patch = req(app, "storageWrite");
    app.receive(HostEvent::Result(patch.id, Ok(true.into())));
    patch.args[0]["settings"]["homeWidgets"].clone()
}

#[test]
fn same_v1_schema_as_the_published_widget_sdk() {
    let valid = sample();
    assert_eq!(Widget::parse(&valid).unwrap().as_json(), valid);
    for action in ["queue", "files", "library", "lists", "history"] {
        let mut item = valid.clone();
        item["actions"] = json!([action]);
        assert_eq!(Widget::parse(&item).unwrap().as_json(), item);
    }
    let mut item = valid.clone();
    item["id"] = json!("a12");
    item["title"] = json!("Я".repeat(48));
    item["text"] = json!("a".repeat(160));
    assert!(Widget::parse(&item).is_ok());
    item["title"] = json!("Я".repeat(49));
    assert_eq!(Widget::parse(&item), Err(Problem::Title));
    for raw in [
        json!({}),
        Value::Null,
        json!("widget"),
        json!([]),
        json!(false),
        json!({"type":"noctlume.widget","version":1}),
    ] {
        assert_eq!(Widget::parse(&raw), Err(Problem::Schema));
    }
    for (field, v) in [
        ("entry", json!("index.js")),
        ("__proto__", json!({})),
        ("permissions", json!(["files"])),
        ("type", json!("noctlume.home")),
        ("version", json!("1")),
        ("url", json!("https://example.invalid")),
    ] {
        let mut item = valid.clone();
        item[field] = v;
        assert_eq!(Widget::parse(&item), Err(Problem::Schema));
    }
    for id in [
        "",
        "ab",
        "A-Z",
        "sp ace",
        &"a".repeat(41),
        "../../test",
        "hello.js",
        "123",
        "éclair",
    ] {
        let mut item = valid.clone();
        item["id"] = json!(id);
        assert_eq!(Widget::parse(&item), Err(Problem::Id));
    }
    for value in [
        "",
        " ",
        "a\nb",
        "a\u{202e}b",
        "a\u{200d}b",
        "a\u{fe0f}b",
        "a\u{034f}b",
        "a\u{3164}b",
        "https://example.invalid",
        "example.com",
        "abc＠host",
        "www．example",
        "abcd。ru",
        "file:///path",
        r"C:\Users",
        "<strong>click</strong>",
        "<img src=x>",
        "javascript:alert(1)",
        " .",
        "e\u{301}",
        "alpha ",
        "a..",
        "a,b.",
        "—",
        &"x".repeat(161),
    ] {
        let mut item = valid.clone();
        item["text"] = json!(value);
        if value == "a,b." {
            assert!(Widget::parse(&item).is_ok());
        } else {
            assert_eq!(Widget::parse(&item), Err(Problem::Text), "{value:?}");
        }
    }
    for actions in [
        json!("files"),
        json!(["constructor"]),
        json!(["toString"]),
        json!(["__proto__"]),
        json!(["settings"]),
        json!(["http"]),
        json!(["openURL"]),
        json!([["files"]]),
        json!([null]),
        json!(["queue", "queue"]),
        json!(["lists", "library", "history"]),
    ] {
        let mut item = valid.clone();
        item["actions"] = actions;
        assert_eq!(Widget::parse(&item), Err(Problem::Actions));
    }
}

#[test]
fn restoring_a_profile_checks_each_record_and_never_admits_a_fifth() {
    let card = sample();
    let row = json!({"enabled":true,"widget":card});
    let mut broken = row.clone();
    broken["widget"]["actions"] = json!(["openURL"]);
    let mut fifth = row.clone();
    fifth["widget"]["id"] = "out-of-range".into();
    let stored = json!([null, broken, row, row, fifth]);
    let valid = schema::read(&stored);
    assert_eq!(schema::save(&valid), json!([row]));
    assert!(
        schema::read(
            &json!([{"widget":card,"enabled":1}, {"widget":card,"enabled":true,"code":""}])
        )
        .is_empty()
    );
    assert_eq!(Widget::candidate(&card, &valid), Err(Problem::Duplicate));
    let full = Value::Array(
        (0..4)
            .map(|i| {
                let mut r = row.clone();
                r["widget"]["id"] = json!(format!("card-{i}"));
                r
            })
            .collect(),
    );
    assert_eq!(
        Widget::candidate(&card, &schema::read(&full)),
        Err(Problem::Capacity)
    );
}

#[test]
fn confirmation_toggle_and_removal_write_only_the_current_profile() {
    let mut app = fixture();
    pick(
        &mut app,
        json!({"type":"noctlume.widget","version":1,"url":"https://example.invalid"}),
    );
    assert!(app.nav.modal.is_empty() && app.settings()["homeWidgets"].is_null());
    pick(&mut app, sample());
    assert_eq!(app.nav.modal, "widget-approve");
    assert!(app.settings()["homeWidgets"].is_null() && app.requests().is_empty());
    app.confirm_widget(false);
    app.modal("");
    let rows = save(&mut app);
    assert_eq!(rows, json!([{"widget":sample(),"enabled":true}]));
    pick(&mut app, sample());
    assert!(app.nav.modal.is_empty() && app.requests().is_empty());
    let saved = Widget::parse(&sample()).unwrap();
    app.toggle_widget(&saved, false);
    assert_eq!(save(&mut app)[0]["enabled"], false);
    app.temp["homeWidgetCandidate"] = sample();
    app.confirm_widget(true);
    assert_eq!(save(&mut app), json!([]));
    assert!(app.requests().is_empty());
}
#[test]
fn settings_navigation_and_stale_removal_cannot_change_another_card() {
    let mut app = fixture();
    app.pick_widget();
    let selected = req(&mut app, "openWidget");
    app.nav.page = "home".into();
    app.receive(HostEvent::Result(selected.id, Ok(sample())));
    assert!(app.nav.modal.is_empty() && app.temp["homeWidgetCandidate"].is_null());
    let mut next = sample();
    next["title"] = "Changed".into();
    app.data["settings"]["homeWidgets"] = json!([{"widget":next,"enabled":true}]);
    app.temp["homeWidgetCandidate"] = sample();
    app.confirm_widget(true);
    assert_eq!(
        app.settings()["homeWidgets"][0]["widget"]["title"],
        "Changed"
    );
    assert!(app.requests().is_empty());
}

fn frame(app: &mut Luma, w: f32, events: Vec<Event>) -> (bool, f32) {
    let ctx = app.context.clone();
    let mut used = 0.;
    let mut shown = false;
    let _ = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., w + 16., 890.)),
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(w);
                if app.nav.page == "home" {
                    shown = app.home_widgets(ui);
                } else {
                    app.widget_manager(ui);
                }
                used = ui.min_rect().width();
            });
            if !app.nav.modal.is_empty() {
                app.dialog(ctx);
            }
        },
    );
    (shown, used)
}

#[test]
fn narrow_wide_and_two_language_cards_use_local_navigation_only() {
    for language in [true, false] {
        appearance(language, true, false);
        for w in [275., 390., 710., 1250.] {
            let mut app = fixture();
            let mut card = sample();
            card["title"] = json!("Я".repeat(48));
            card["text"] = json!("Q".repeat(160));
            app.data["settings"]["homeWidgets"] = Value::Array(
                (0..4)
                    .map(|i| {
                        card["id"] = json!(format!("card-{i}"));
                        json!({"widget":card,"enabled":true})
                    })
                    .collect(),
            );
            let (_, used) = frame(&mut app, w, vec![]);
            assert!(used <= w + 1., "settings expanded from {w} to {used}");
            app.nav.page = "home".into();
            let (shown, used) = frame(&mut app, w, vec![]);
            assert!(shown && used <= w + 1., "home expanded from {w} to {used}");
            assert!(app.requests().is_empty());
            for row in app.data["settings"]["homeWidgets"].as_array_mut().unwrap() {
                row["enabled"] = false.into();
            }
            assert!(!frame(&mut app, w, vec![]).0);
            app.temp["libraryTab"] = "liked".into();
            app.open_widget_section(Action::Lists);
            assert_eq!(app.nav.page, "library");
            assert_eq!(app.temp["libraryTab"], "lists");
            assert!(app.requests().is_empty());
        }
    }
    appearance(false, true, false);
}

#[test]
fn chooser_responds_to_pointer_and_escape_cancels_the_permission_dialog() {
    let mut app = fixture();
    frame(&mut app, 710., vec![]);
    let pos = pos2(51., 89.);
    for pressed in [true, false] {
        frame(
            &mut app,
            710.,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    let choose = req(&mut app, "openWidget");
    app.receive(HostEvent::Result(choose.id, Ok(sample())));
    assert_eq!(app.nav.modal, "widget-approve");
    for _ in 0..2 {
        frame(&mut app, 710., vec![]);
    }
    frame(
        &mut app,
        710.,
        vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(app.nav.modal.is_empty());
    assert!(app.requests().is_empty() && app.settings()["homeWidgets"].is_null());
}
