use super::*;

fn fixture() -> Luma {
    let mut app = Luma::with_context(Context::default(), Default::default());
    app.ready = true;
    app.epoch = 42;
    app.nav.page = "home".into();
    app.nav.visible = true;
    app.data["files"] = json!([]);
    app
}

pub(crate) fn frame(app: &mut Luma, events: Vec<Event>) {
    let modifiers = match events.first() {
        Some(Event::Key { modifiers, .. }) => *modifiers,
        _ => Modifiers::NONE,
    };
    let input = RawInput {
        screen_rect: Some(rect(0., 0., 1340., 890.)),
        modifiers,
        events,
        ..Default::default()
    };
    let ctx = app.context.clone();
    let _ = ctx.run(input, |ctx| app.render(ctx));
}

pub(crate) fn press(app: &mut Luma, key: Key, modifiers: Modifiers) {
    let events = [true, false]
        .map(|pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        })
        .into();
    frame(app, events);
}

#[test]
fn escape_closes_the_queue_before_leaving_discovery() {
    let mut app = fixture();
    app.navigate("discover");
    app.drawer("queue");
    press(&mut app, Key::Escape, Modifiers::NONE);
    assert!(app.nav.drawer.is_empty());
    assert_eq!(app.nav.page, "discover");
    press(&mut app, Key::Escape, Modifiers::NONE);
    assert_eq!(app.nav.page, "home");
}

#[test]
fn arrow_shortcuts_require_exact_modifiers_and_leave_text_fields_alone() {
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    for (key, page, index) in [(Key::ArrowLeft, "home", 0), (Key::ArrowRight, "history", 2)] {
        for modifiers in [
            ctrl,
            Modifiers::ALT,
            ctrl | Modifiers::ALT,
            ctrl | Modifiers::SHIFT,
        ] {
            for editing in [false, true] {
                let mut app = fixture();
                app.navigate("library");
                app.navigate("history");
                app.history_go(false);
                app.play_rows(json!([{"id":"1"},{"id":"2"},{"id":"3"}]), 1, false);
                if editing {
                    app.context
                        .memory_mut(|m| m.request_focus(Id::new("search-text")));
                }
                press(&mut app, key, modifiers);
                let navigate = !editing && modifiers == Modifiers::ALT;
                let skip = !editing && modifiers == ctrl;
                assert_eq!(
                    (app.nav.page.as_str(), app.player.index),
                    (
                        if navigate { page } else { "library" },
                        if skip { index } else { 1 }
                    ),
                    "{key:?} {modifiers:?} editing={editing}"
                );
            }
        }
    }
}

#[test]
fn disabled_motion_keeps_the_first_frame_at_the_final_position() {
    let mut app = fixture();
    app.data["settings"]["motion"] = json!(false);
    let tick = |app: &mut Luma| {
        app.motion.tick(MotionInput {
            active: true,
            playing: false,
            enabled: app.animations(),
            fabric: false,
            pointer: None,
            level: 0.,
        });
    };
    tick(&mut app);
    app.navigate("library");
    assert_eq!(app.motion.offset(), 0.);
    tick(&mut app);
    assert_eq!(app.motion.offset(), 0.);
    app.data["settings"]["motion"] = json!(true);
    tick(&mut app);
    app.history_go(false);
    assert!(app.motion.offset() < 0.);
}
