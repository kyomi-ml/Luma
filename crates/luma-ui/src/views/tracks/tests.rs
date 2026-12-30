//! Exercise the real table through headless egui. Requests stay in the local
//! test queue and cannot reach an audio device, file service or account.
use super::*;

fn fixture(page: &str) -> Luma {
    let mut app = Luma::with_context(Context::default(), Default::default());
    app.ready = true;
    app.epoch = 1;
    app.nav.page = page.to_owned();
    let mut track =
        json!({"id":"7","artist":"Example","title":"Synthetic recording","seconds":160});
    if matches!(page, "files" | "browse" | "smart") {
        track["id"] = "local-7".into();
        track["file"] = "fixture".into();
    }
    let table = json!([track,{"id":"8","title":"Different recording","seconds":89}]);
    match page {
        "files" | "browse" | "smart" => app.data["files"] = table,
        "home" => {
            app.remote["chart"] = table;
            app.data["homeLayout"] = json!({"order":["chart"],"hidden":["resume","wave","sense","replay","recent","repeat","lists","albums","files","releases"]});
        }
        "list" => {
            app.nav.target = "fixture-list".into();
            app.data["lists"] =
                json!([{"id":"fixture-list","title":"Fixture list","kind":"list","tracks":table}]);
        }
        "search" => {
            app.remote["search"]["tracks"] = table;
            app.temp["searchResults"] = json!([-1, -2]);
        }
        "album" | "playlist" => app.remote["collection"]["tracks"] = table,
        _ => unreachable!(),
    }
    app.data["history"] = json!([]);
    app.data["journal"] = json!([]);
    app.data["queue"] = json!([{"id":"1","title":"Previous"},track,{"id":"3","title":"Next"}]);
    app.data["position"] = json!(1);
    app.restore_player();
    app.select_slot(1, 75.);
    app.requests();
    app
}

fn frame(app: &mut Luma, row: usize, events: Vec<Event>) -> Id {
    let ctx = app.context.clone();
    let mut row_id = Id::NULL;
    let input = RawInput {
        screen_rect: Some(rect(0., 0., 711., 936.)),
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            let table_id = ui.make_persistent_id((
                "music-rows",
                &app.nav.page,
                &app.nav.target,
                app.epoch,
                "",
                &String::new(),
                None::<u64>,
            ));
            row_id = match app.nav.page.as_str() {
                "browse" => {
                    app.browse_home(ui);
                    Id::new(("browse-files", app.epoch, row))
                }
                "list" => {
                    app.playlist_view(ui);
                    Id::new((("playlist", &app.nav.page, &app.nav.target, app.epoch), row))
                }
                "home" => {
                    app.home(ui);
                    Id::new(("chart", row))
                }
                "smart" => {
                    app.discovery_view(ui, "smart");
                    Id::new(("smart-result", app.epoch, row))
                }
                _ => {
                    app.track_table(ui, rows(app.collection()).len());
                    Id::new((table_id, row))
                }
            };
        });
    });
    row_id
}

fn click_row(app: &mut Luma, row: usize) {
    let rect = (0..8)
        .find_map(|_| {
            let id = frame(app, row, vec![]);
            app.context.read_response(id)
        })
        .unwrap_or_else(|| panic!("Missing {} row {}", app.nav.page, row))
        .rect;
    let pos = rect.left_center() + vec2(if app.nav.page == "browse" { 30. } else { 64. }, 0.);
    for pressed in [true, false] {
        frame(
            app,
            row,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
}

fn wait_between_clicks(app: &Luma) {
    let now = app.context.input(|i| i.time);
    let _ = app.context.run(
        RawInput {
            time: Some(now + 1.),
            ..Default::default()
        },
        |_| {},
    );
}

#[test]
fn double_click_starts_the_selected_row_once_and_a_later_click_pauses_it() {
    for started in [false, true] {
        let mut app = fixture("album");
        click_row(&mut app, 1);
        assert_eq!(app.player.index, 1);
        assert_eq!(app.player.active["id"], "8");
        let serial = app.player.serial;
        if started {
            app.player_event(json!({"event":"started","serial":serial}));
        }
        click_row(&mut app, 1);
        let requests = app.requests();
        assert_eq!(requests.iter().filter(|r| r.name == "playTrack").count(), 1);
        assert!(
            !requests
                .iter()
                .any(|r| matches!(r.name.as_str(), "pause" | "stop"))
        );
        assert_eq!(app.player.serial, serial);
        if !started {
            app.player_event(json!({"event":"started","serial":serial}));
        }
        wait_between_clicks(&app);
        click_row(&mut app, 1);
        assert!(app.requests().iter().any(|r| r.name == "pause"));
    }
}

#[test]
fn clicking_current_cover_pauses_and_resumes_at_the_same_position_in_the_original_queue() {
    for page in [
        "files", "album", "search", "browse", "home", "list", "smart", "playlist",
    ] {
        let mut app = fixture(page);
        let serial = app.player.serial;
        app.player_event(json!({"event":"started","serial":serial}));
        app.requests();
        let original = app.data["queue"].clone();
        let occurrence = app.player.order.occurrence();
        click_row(&mut app, 0);
        assert_eq!(
            app.requests().iter().filter(|r| r.name == "pause").count(),
            1,
            "{page}"
        );
        assert!(!app.player.playing);
        wait_between_clicks(&app);
        click_row(&mut app, 0);
        let requests = app.requests();
        assert_eq!(
            requests.iter().filter(|r| r.name == "resume").count(),
            1,
            "{page}"
        );
        assert!(!requests.iter().any(|r| r.name == "playTrack"));
        assert_eq!(app.data["queue"], original);
        assert_eq!(app.player.index, 1);
        assert_eq!(app.player.order.occurrence(), occurrence);
        assert_eq!(app.player.elapsed, 75.);
        assert_eq!(app.player.serial, serial);
        app.player_event(json!({"event":"started","serial":serial}));
        assert_eq!(rows(&app.data["journal"]).len(), 1);
    }
}

#[test]
fn a_repeated_recording_only_resumes_at_the_current_playlist_occurrence() {
    for page in ["list", "playlist"] {
        let mut app = fixture(page);
        let track = app.data["queue"][1].clone();
        let playlist = json!([track,{"id":"other","title":"Other"},track]);
        if page == "list" {
            app.data["lists"][0]["tracks"] = playlist.clone();
        } else {
            app.remote["collection"]["tracks"] = playlist.clone();
        }
        app.play_rows(playlist, 2, false);
        let serial = app.player.serial;
        app.player_event(json!({"event":"started","serial":serial}));
        app.position(75.);
        app.control("pause");
        app.requests();
        click_row(&mut app, 2);
        assert!(app.requests().iter().any(|r| r.name == "resume"), "{page}");
        assert_eq!(app.player.index, 2);
        assert_eq!(app.player.elapsed, 75.);
        app.player_event(json!({"event":"started","serial":serial}));
        app.control("pause");
        app.requests();
        click_row(&mut app, 0);
        let requests = app.requests();
        assert!(!requests.iter().any(|r| r.name == "resume"), "{page}");
        assert!(requests.iter().any(|r| r.name == "playTrack"), "{page}");
        assert_eq!(app.player.index, 0);
        assert_eq!(app.player.elapsed, 0.);
    }
}

#[test]
fn clicking_the_pending_row_cancels_but_another_row_starts_the_selected_collection() {
    let mut app = fixture("album");
    click_row(&mut app, 0);
    let cancel = app.requests();
    assert_eq!(cancel.iter().filter(|r| r.name == "stop").count(), 1);
    assert!(!cancel.iter().any(|r| r.name == "playTrack"));
    assert_eq!(rows(&app.data["queue"]).len(), 3);
    click_row(&mut app, 1);
    let play = app
        .requests()
        .into_iter()
        .find(|r| r.name == "playTrack")
        .unwrap();
    assert_eq!(play.args[1]["id"], "8");
    assert_eq!(play.args[2], 0.);
    assert_eq!(rows(&app.data["queue"]).len(), 2);
    assert_eq!(app.player.index, 1);
}
