//! Render through egui's headless input system. No GPU device, window,
//! physical output, personal profile or media session is created.
use super::*;

fn app() -> Luma {
    let mut app = Luma::with_context(Context::default(), Default::default());
    app.ready = true;
    app.data["eq"] = state::neutral();
    app.player.active = json!({"id":"local-abc","title":"An exceptionally long name for a synthetic test of a music track",
        "album":"A long synthetic album title for a narrow layout","artist":"Example","format":"WAVE"});
    app.player.details = json!({"device":{"name":"Headphones","id":"dev","is_default":true},
        "source_rate":44100,"rate":48000,"bits":24,"codec":"FLAC","source_channels":2,
        "rate_factor":1,"level":"lufs","filters":2,"gain":1,"preamp":-4.,"buffered_ms":34,"volume":0.65});
    app.remote["devices"] =
        json!([app.player.details["device"],{"id":"hdmi","name":"HDMI 2","is_default":false}]);
    app
}

fn show(app: &mut Luma, page: &str, w: f32) {
    let ctx = app.context.clone();
    let raw = RawInput {
        screen_rect: Some(rect(0., 0., w, 5600.)),
        ..Default::default()
    };
    let result = ctx.run(raw, |ctx| {
        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            ui.set_width(w);
            match page {
                "profile" => app.profile_page(ui),
                "parametric" => app.parametric_page(ui),
                "calibration" => app.calibration_page(ui),
                "stereo" => app.stereo_page(ui),
                "apo" => app.apo_page(ui),
                _ => app.sound_view(ui, page),
            }
            assert!(
                ui.min_rect().width() <= w + 1.,
                "{page} at {w} expanded to {:?}",
                ui.min_rect()
            );
            assert!(ui.min_rect().height() > 32., "Empty {page}");
        });
    });
    let meshes = ctx.tessellate(result.shapes, result.pixels_per_point);
    assert!(!meshes.is_empty(), "{page}");
    for primitive in meshes {
        if let eframe::egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
            assert!(
                mesh.is_valid() && mesh.vertices.iter().all(|v| v.pos.is_finite()),
                "{page}"
            );
        }
    }
}

#[test]
fn narrow_and_full_sound_pages_do_not_mutate_saved_settings_or_start_audio() {
    let mut app = app();
    app.data["settings"]["normalize"] = json!(true);
    app.data["settings"]["replayGain"] = json!("lufs");
    app.data["settings"]["trimLong"] = json!(true);
    app.data["settings"]["adaptiveTransition"] = json!(true);
    app.data["eq"]["grids"] = json!({"31":vec![1.0;31]});
    app.data["eq"]["activeGrid"] = json!(31);
    app.data["eq"]["effect"] = json!("Реверберация");
    app.data["eq"]["wet"] = json!(0.317);
    app.data["eq"]["peq"] = json!([{"hz":100,"q":1.41,"db":3},{"hz":6500,"q":1.34,"db":-3.5}]);
    app.data["soundProfiles"] = json!([{"id":"a","name":"Demo","eq":state::neutral()}]);
    let before = app.data.clone();
    for lang in [false, true] {
        crate::kit::appearance(lang, false, false);
        for w in [286., 318., 480., 900.] {
            for page in [
                "mini",
                "signal",
                "audio",
                "eq",
                "fx",
                "play",
                "profile",
                "stereo",
                "parametric",
                "apo",
                "calibration",
            ] {
                show(&mut app, page, w);
                assert!(
                    app.requests().is_empty(),
                    "Unexpected commands in {page}, {w}"
                );
                assert_eq!(app.data, before, "Mutation in {page}, {w}");
            }
        }
    }
    crate::kit::appearance(false, true, false);
}

#[test]
fn scoped_sound_device_track_profile_and_undo() {
    let mut app = app();
    app.on_device();
    assert_eq!(app.volume(), 0.25);
    app.requests();
    app.on_device();
    assert!(app.requests().is_empty());
    assert_eq!(app.settings()["lastSoundOutput"], "dev");
    app.sound_patch(json!({"bass":2}));
    app.sound_remember(true, None);
    app.sound_correction("Device EQ");
    app.sound_patch(json!({"bass":5}));
    app.remember_volume(0.61);
    app.remember_volume(0.);
    app.sound_toggle_track(true);
    app.sound_patch(json!({"bass":8}));
    assert_eq!(app.data["eq"]["bass"], 2);
    assert_eq!(app.settings()["outputSound"]["dev"]["eq"]["bass"], 5);
    assert!((num(&app.settings()["outputSound"]["dev"]["volume"], 0.) - 0.61).abs() < 0.00001);
    assert_eq!(app.effective_eq()["profile"], "Device EQ");
    assert_eq!(app.effective_eq()["bass"], 8);
    app.data["soundProfiles"] = json!([{"id":"s","name":"B","eq":state::neutral()}]);
    app.cycle_sound_profile();
    // The portable Luma v1 format materializes omitted gain fields as zeros.
    assert_eq!(app.effective_eq()["bass"], 0);
    assert_eq!(app.effective_eq()["profile"], "Device EQ");
    app.sound_toggle_track(false);
    assert_eq!(app.effective_eq()["bass"], 5);
    app.sound_remember(false, None);
    assert_eq!(app.effective_eq()["bass"], 2);
    app.player.details["device"] = json!({"id":"other","name":"Headphones"});
    app.change_volume(0.);
    app.on_device();
    assert_eq!(app.volume(), 0.);
    assert_eq!(app.settings()["lastSoundOutput"], "other");
}

#[test]
fn keyboard_dropdown_returns_focus_and_commits_one_choice() {
    let app = app();
    crate::kit::appearance(false, false, false);
    let ctx = &app.context;
    let mut choice_made = None;
    let mut press = |key: Option<Key>, first: bool| {
        let mut input = RawInput {
            screen_rect: Some(rect(0., 0., 320., 320.)),
            ..Default::default()
        };
        if let Some(key) = key {
            for pressed in [true, false] {
                input.events.push(Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
        }
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let id = ui.make_persistent_id("selector");
                if first {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                if let Some(v) = choice(
                    ui,
                    "selector",
                    "Качество",
                    &json!(128),
                    &[
                        ("128", json!(128)),
                        ("192", json!(192)),
                        ("320", json!(320)),
                    ],
                ) {
                    assert!(choice_made.is_none());
                    choice_made = Some(v);
                }
            });
        });
    };
    press(None, true);
    press(Some(Key::Enter), false);
    press(None, false);
    assert!(Popup::is_any_open(ctx));
    press(Some(Key::ArrowDown), false);
    press(Some(Key::Enter), false);
    press(None, false);
    assert_eq!(choice_made, Some(json!(192)));
    assert!(!Popup::is_any_open(ctx));
    crate::kit::appearance(false, true, false);
}
#[test]
fn rejected_and_disconnected_outputs_preserve_the_queue_and_known_profile() {
    let mut app = app();
    app.data["settings"]["outputDevice"] = json!("dev");
    app.on_device();
    app.requests();
    app.temp["switchOutput"] = json!(true);
    app.temp["wantedOutput"] = json!("hdmi");
    app.output_event(json!({"kind":"rejected","message":"Unavailable"}));
    assert_eq!(app.settings()["outputDevice"], "dev");
    assert_ne!(app.temp["switchOutput"], true);
    app.temp["switchOutput"] = json!(true);
    app.temp["wantedOutput"] = json!("hdmi");
    app.output_event(json!({"kind":"accepted","id":"dev"}));
    assert_eq!(app.temp["switchOutput"], true);
    app.output_event(
        json!({"device":{"id":"hdmi","name":"HDMI 2","is_default":false},"paused":false}),
    );
    app.output_event(json!({"kind":"accepted","id":"hdmi"}));
    assert_eq!(app.settings()["outputDevice"], "hdmi");
    assert_eq!(app.settings()["lastSoundOutput"], "hdmi");
    app.data["queue"] = json!([app.player.active,{"id":"other"}]);
    app.data["settings"]["skipUnavailable"] = json!(true);
    app.player.serial = 7;
    app.player.loading = true;
    app.player.index = 0;
    app.output_event(json!({"kind":"missing","serial":5,"message":"obsolete"}));
    assert!(app.player.loading);
    app.output_event(json!({"device":null,"paused":true}));
    app.output_event(json!({"kind":"missing","serial":7,"message":"Device unavailable"}));
    assert_eq!(app.player.index, 0);
    assert!(!app.player.loading && !app.player.playing);
    assert_eq!(app.data["queue"][0]["id"], app.player.active["id"]);
    assert_eq!(app.settings()["outputDevice"], "hdmi");
    app.remote["devices"] = json!([{"id":"dev","name":"Headphones","is_default":true}]);
    assert!(app.sound_device().is_null());
}

#[test]
fn deadline_follows_manual_skips_and_stops_a_pending_source() {
    use std::time::{Duration, Instant};
    let mut app = app();
    app.requests();
    app.player.sleep = Some(Instant::now() + Duration::from_secs(31));
    app.restore_sleep();
    let requests = app.requests();
    let armed = requests.iter().find(|r| r.name == "sleep").unwrap();
    assert!((29.0..=31.0).contains(&num(&armed.args[0], 0.)));
    app.player.serial = 8;
    app.player.loading = true;
    app.player.sleep = Some(Instant::now() - Duration::from_millis(1));
    app.tick_sound();
    assert!(app.player.sleep.is_none());
    assert_eq!(app.player.serial, 0);
    assert!(!app.player.loading);
    assert!(app.requests().iter().any(|r| r.name == "stop"));
    app.player.at_end = true;
    app.restore_sleep();
    assert!(
        app.requests()
            .iter()
            .any(|r| r.name == "sleep" && r.args[0] == "track")
    );
}
#[test]
fn format_fallback_restores_catalog_then_320_without_mutating_the_queue() {
    let mut app = app();
    app.data["queue"] = json!([{"id":"123","title":"Catalog","seconds":81}]);
    app.data["settings"]["quality"] = json!("best");
    app.player.active = json!({"id":"123","title":"Alternative","audio":true,"changed":true});
    app.player.elapsed = 12.5;
    app.player.serial = app.serial();
    app.player.loading = true;
    let data = app.data.clone();
    let serial = app.player.serial;
    assert!(app.retry_format(&json!({"serial":serial,"canRetryStream":true,"original":true})));
    let first = app
        .requests()
        .into_iter()
        .find(|r| r.name == "playTrack")
        .unwrap();
    assert_ne!(first.args[0], serial);
    assert_eq!(first.args[1], app.data["queue"][0]);
    assert_eq!(first.args[2], 12.5);
    assert_eq!(first.args[3], "best");
    app.receive(crate::Event::Result(
        first.id,
        Ok(json!({"tag":"FLAC","preferred":true})),
    ));
    assert_eq!(app.player.label, "FLAC");
    assert_eq!(app.player.active["title"], "Catalog");
    assert!(
        app.retry_format(&json!({"serial":first.args[0],"canRetryStream":true,"preferred":true}))
    );
    let second = app
        .requests()
        .into_iter()
        .find(|r| r.name == "playTrack")
        .unwrap();
    assert_eq!(second.args[1], app.data["queue"][0]);
    assert_eq!(second.args[2], 12.5);
    assert_eq!(second.args[3], 320);
    app.receive(crate::Event::Result(second.id, Ok(json!({"tag":"MP3"}))));
    assert_eq!(app.player.label, "MP3");
    assert_eq!(app.remote["formats"]["123"], "MP3");
    assert!(
        !app.retry_format(&json!({"serial":second.args[0],"canRetryStream":true,"preferred":true}))
    );
    assert_eq!(app.data, data);
    app.player.started = true;
    app.player.playing = true;
    app.inform_fallback();
    assert!(app.temp["streamFallback"].is_null());
}

#[test]
fn format_retry_never_changes_local_or_audible_tracks_and_ignores_late_replies() {
    let mut app = app();
    app.data["queue"] = json!([{"id":"43","title":"Catalog"}]);
    app.player.active = json!({"id":"43","audio":true,"changed":true});
    app.player.serial = app.serial();
    app.stream_ready(json!({"tag":"FLAC","preferred":true}));
    assert_eq!(app.player.active, app.data["queue"][0]);
    let failure = json!({"serial":app.player.serial,"canRetryStream":true,"preferred":true});
    assert!(!app.retry_format(&json!({"serial":app.player.serial,"preferred":true})));
    app.player.started = true;
    assert!(!app.retry_format(&failure));
    app.player.started = false;
    app.player.active["file"] = json!("key");
    assert!(!app.retry_format(&failure));
    app.player.active["file"] = Value::Null;
    assert!(app.retry_format(&failure));
    let retry = app
        .requests()
        .into_iter()
        .find(|r| r.name == "playTrack")
        .unwrap();
    app.player.serial = app.serial();
    app.player.label = "Next".into();
    app.receive(crate::Event::Result(retry.id, Ok(json!({"tag":"Late"}))));
    assert_eq!(app.player.label, "Next");
    assert!(!app.retry_format(&failure));
}
#[test]
fn long_popup_virtualizes_user_names_and_wraps_keyboard_navigation() {
    use std::cell::RefCell;
    let app = app();
    crate::kit::appearance(true, false, false);
    let ctx = app.context.clone();
    let seen = RefCell::new(Vec::new());
    let mut selected = None;
    let mut frame = |key: Option<Key>, first: bool| {
        seen.borrow_mut().clear();
        let mut input = RawInput {
            screen_rect: Some(rect(0., 0., 318., 420.)),
            ..Default::default()
        };
        if let Some(key) = key {
            for pressed in [true, false] {
                input.events.push(Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
        }
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let id = ui.make_persistent_id("big");
                if first {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                if let Some(value) =
                    choice_rows(ui, "big", "Track", Some(49_999), 50_000, |index| {
                        seen.borrow_mut().push(index);
                        format!("Real title {index}").into()
                    })
                {
                    assert!(selected.is_none());
                    selected = Some(value);
                }
            });
        });
        assert!(seen.borrow().len() < 40, "Only visible labels are needed");
    };
    frame(None, true);
    assert!(seen.borrow().iter().all(|i| *i == 49_999));
    frame(Some(Key::Enter), false);
    frame(None, false);
    assert!(Popup::is_any_open(&ctx));
    assert!(seen.borrow().contains(&49_998), "{seen:?}");
    frame(Some(Key::ArrowDown), false);
    frame(None, false);
    assert!(seen.borrow().contains(&0), "{seen:?}");
    frame(Some(Key::Enter), false);
    frame(None, false);
    assert_eq!(selected, Some(0));
    assert!(!Popup::is_any_open(&ctx));
    crate::kit::appearance(false, true, false);
}
#[test]
fn preload_obeys_transport_preferences_trimmed_endpoint_rate_and_quality() {
    let mut app = app();
    app.player.serial = 7;
    app.player.duration = 240.;
    app.player.elapsed = 239.;
    assert!(app.preload_due(), "new profiles preload by default");
    app.data["settings"]
        .as_object_mut()
        .unwrap()
        .remove("gapless");
    assert!(
        app.preload_due(),
        "upgrades with no saved preference also preload"
    );
    app.data["settings"]["gapless"] = json!(false);
    assert!(
        !app.preload_due(),
        "disabled preload must not consume network data"
    );
    app.data["settings"]["gapless"] = json!(true);
    assert!(app.preload_due());
    app.player.elapsed = 195.;
    app.player.details = json!({"serial":7,"playback_end":217.,"rate_factor":2.});
    assert!(app.preload_due(), "11 seconds remain at twice the speed");
    app.player.details["serial"] = json!(8);
    assert!(
        !app.preload_due(),
        "a previous decoder's trim cannot affect this track"
    );
    app.player.details = Value::Null;
    app.data["settings"]["gapless"] = json!(false);
    app.data["settings"]["fade"] = json!(5);
    app.player.elapsed = 224.;
    assert!(app.preload_due());
    app.data["settings"]["fade"] = json!(0);
    app.data["shuffle"] = json!(true);
    app.player.elapsed = 235.;
    assert!(app.preload_due());
    app.player.at_end = true;
    assert!(!app.preload_due());
    app.player.at_end = false;
    app.data["settings"]["quality"] = json!(128);
    app.temp["preloadQuality"] = json!("best");
    app.player.prepared = Some((11, 3));
    app.tick_sound();
    assert!(app.player.prepared.is_none());
    assert_eq!(
        app.requests()
            .iter()
            .filter(|r| r.name == "clearNext")
            .count(),
        1
    );
    app.tick_sound();
    assert!(app.requests().is_empty());
}
fn active_transport() -> Luma {
    let mut app = app();
    app.data["queue"] = json!([{"id":"7","title":"Synthetic recording","artist":"Example","seconds":160},
        {"id":"7","title":"Other copy","artist":"Example","seconds":160}]);
    app.data["position"] = json!(1);
    app.data["settings"]["resume"] = json!(true);
    app.restore_player();
    app.select_slot(1, 42.5);
    app.requests();
    app
}
fn control(app: &mut Luma, action: &str) {
    app.receive(crate::Event::Notify("control".into(), json!(action)));
}

#[test]
fn retry_follows_the_failed_occurrence_and_clears_on_success() {
    let mut app = active_transport();
    app.player_event(json!({"event":"failed","serial":app.player.serial,"message":"offline"}));
    assert_eq!(app.retry_target(), Some((1, 42.5)));
    app.reorder(1, Some(0));
    assert_eq!(app.retry_target(), Some((0, 42.5)));
    app.requests();
    let (slot, time) = app.retry_target().unwrap();
    app.select_slot(slot, time);
    let play = app
        .requests()
        .into_iter()
        .find(|r| r.name == "playTrack")
        .unwrap();
    assert_eq!(play.args[2], 42.5);
    assert_eq!(play.args[1]["title"], "Other copy");
    app.player_event(json!({"event":"started","serial":app.player.serial}));
    assert!(app.retry_target().is_none());
    assert_eq!(app.player.elapsed, 42.5);
}

#[test]
fn changed_tempo_reaches_tray_windows_and_presence_once_without_new_media_session() {
    let mut app = active_transport();
    app.data["settings"]["rate"] = json!(1.5);
    app.data["settings"]["discord"] = json!(true);
    app.data["settings"]["widgetNow"] = json!(true);
    app.player_event(json!({"event":"started","serial":app.player.serial}));
    app.tick_player();
    let initial = app.requests();
    let first = initial.iter().find(|r| r.name == "mediaSync").unwrap();
    assert_eq!(first.args[0]["rate"], 1.5);
    let ticket = first.args[0]["ticket"].clone();
    assert!(ticket.is_string());
    app.data["settings"]["slowed"] = json!(true);
    app.tick_player();
    let changed = app.requests();
    let next = changed.iter().find(|r| r.name == "mediaSync").unwrap();
    assert_eq!(next.args[0]["serial"], first.args[0]["serial"]);
    assert_eq!(next.args[0]["ticket"], ticket);
    assert_eq!(next.args[0]["rate"], 0.8);
    assert_eq!(
        changed.iter().find(|r| r.name == "presence").unwrap().args[1]["rate"],
        0.8
    );
    assert_eq!(
        changed.iter().find(|r| r.name == "widgetNow").unwrap().args[0]["rate"],
        0.8
    );
    app.tick_player();
    assert!(!app.requests().iter().any(|r| r.name == "mediaSync"));
    app.set("privateMode", json!(true));
    app.tick_player();
    let hidden = app.requests();
    let last = hidden.iter().rev().find(|r| r.name == "mediaSync").unwrap();
    assert_eq!(last.args[0]["private"], true);
    assert_eq!(last.args[0]["title"], "Luma");
    assert_eq!(last.args[1], "");
    assert_ne!(last.args[0]["ticket"], ticket);
    assert!(
        hidden
            .iter()
            .filter(|r| matches!(r.name.as_str(), "mediaSync" | "presence" | "widgetNow"))
            .all(|r| !r.args.to_string().contains("Other copy"))
    );
}

#[test]
fn tray_shortcuts_state_survives_disconnect_resume_and_exit_without_a_physical_device() {
    let mut app = active_transport();
    app.nav.tray = true;
    app.data["settings"]["tray"] = json!(true);
    app.data["settings"]["keysOn"] = json!(true);
    app.data["settings"]["pauseDisconnect"] = json!(true);
    assert!(app.tray());
    app.hotkeys_init();
    let bindings = app
        .requests()
        .into_iter()
        .find(|r| r.name == "hotkeys")
        .unwrap();
    assert_eq!(bindings.args[0]["toggle"], "Ctrl+Alt+Space");
    assert_eq!(bindings.args[0]["mute"], "Ctrl+Alt+M");
    app.on_device();
    let serial = app.player.serial;
    app.player_event(json!({"event":"started","serial":serial}));
    control(&mut app, "forward10");
    assert_eq!(app.player.elapsed, 52.5);
    control(&mut app, "back10");
    assert_eq!(app.player.elapsed, 42.5);
    let volume = app.volume();
    control(&mut app, "mute");
    assert_eq!(app.volume(), 0.);
    control(&mut app, "mute");
    assert_eq!(app.volume(), volume);
    let mut custom = state::neutral();
    custom["bass"] = json!(5);
    app.data["soundProfiles"] = json!([{"id":"eq","name":"Demo","eq":custom}]);
    control(&mut app, "sound");
    assert_eq!(app.effective_eq()["bass"], 5);
    app.requests();
    app.output_event(json!({"device":{"name":"HDMI","id":"hdmi","is_default":true}}));
    assert!(!app.player.playing);
    assert_eq!(app.data["resume"]["time"], 42.5);
    control(&mut app, "toggle");
    let requests = app.requests();
    assert_eq!(requests.iter().filter(|r| r.name == "pause").count(), 1);
    assert_eq!(requests.iter().filter(|r| r.name == "resume").count(), 1);
    assert!(!requests.iter().any(|r| r.name == "playTrack"));
    assert_eq!(app.player.serial, serial);
    app.player_event(json!({"event":"started","serial":serial}));
    app.suspend();
    assert!(app.requests().iter().any(|r| r.name == "revoke"));
    assert!(!app.player.started);
    app.player.elapsed = 0.;
    app.restore_player();
    assert_eq!(app.player.elapsed, 42.5);
    control(&mut app, "play");
    let play = app
        .requests()
        .into_iter()
        .find(|r| r.name == "playTrack")
        .unwrap();
    assert_ne!(play.args[0], serial);
    assert_eq!(play.args[2], 42.5);
    app.storage.reload = true;
    control(&mut app, "mute");
    control(&mut app, "toggle");
    assert!(app.requests().is_empty());
}
fn playing() -> Luma {
    let mut app = active_transport();
    app.data["history"] = json!([]);
    app.data["journal"] = json!([]);
    app.data["settings"]["autoplay"] = json!(true);
    app.player_event(json!({"event":"started","serial":app.player.serial}));
    app.tick_player();
    app.requests();
    app
}
fn choose_source(app: &mut Luma, id: &str, file: &str) {
    app.data["edits"][id] = json!({"file":file,"seconds":157,"format":"WAVE"});
    app.data["choices"][id] = json!("custom");
    app.changed("choices");
    app.changed("edits");
    app.tick_player();
}

#[test]
fn active_source_switches_once_paused_selection_waits_and_history_is_one_listen() {
    let mut app = playing();
    let event = app.player.event_id.clone();
    let old = app.player.serial;
    choose_source(&mut app, "7", "one");
    assert_ne!(app.player.serial, old);
    assert_eq!(app.player.active["file"], "one");
    assert_eq!(app.player.elapsed, 0.);
    let first = app.player.serial;
    let requests = app.requests();
    assert_eq!(requests.iter().filter(|r| r.name == "playTrack").count(), 1);
    app.player_event(json!({"event":"started","serial":old}));
    assert!(!app.player.started);
    app.player_event(json!({"event":"started","serial":first}));
    assert_eq!(app.player.event_id, event);
    app.changed("likes");
    app.tick_player();
    assert!(!app.requests().iter().any(|r| r.name == "playTrack"));
    app.control("pause");
    app.requests();
    choose_source(&mut app, "7", "two");
    let requests = app.requests();
    assert!(requests.iter().any(|r| r.name == "stop"));
    assert!(
        !requests
            .iter()
            .any(|r| matches!(r.name.as_str(), "playTrack" | "resume"))
    );
    assert!(!app.player.started && !app.player.playing);
    assert_eq!(app.player.serial, 0);
    app.control("toggle");
    let play = app
        .requests()
        .into_iter()
        .find(|r| r.name == "playTrack")
        .unwrap();
    assert_eq!(play.args[1]["file"], "two");
    app.player_event(json!({"event":"started","serial":app.player.serial}));
    assert_eq!(app.player.event_id, event);
    assert_eq!(app.data["counts"]["played"], 1);
    assert_eq!(rows(&app.data["history"]).len(), 1);
    assert_eq!(rows(&app.data["journal"]).len(), 1);
    assert!(
        app.data["listening"]
            .as_object()
            .unwrap()
            .values()
            .all(|i| i["id"] == event)
    );
}

#[test]
fn source_switch_respects_pin_private_session_and_catalog_fallback() {
    let mut app = playing();
    let serial = app.player.serial;
    app.data["queue"][1]["pinned"] = true.into();
    choose_source(&mut app, "7", "blocked");
    assert_eq!(app.player.serial, serial);
    app.data["queue"][1]["pinned"] = false.into();
    app.set("privateMode", json!(true));
    app.set("privateMode", json!(false));
    choose_source(&mut app, "7", "private");
    assert!(app.player.private);
    app.player_event(json!({"event":"started","serial":app.player.serial}));
    app.tick_player();
    assert_eq!(rows(&app.data["journal"]).len(), 1);
    assert!(app.player.event_id.is_empty());
    assert!(app.data["resume"].is_null());
    let last = app
        .requests()
        .into_iter()
        .rev()
        .find(|r| r.name == "mediaSync")
        .unwrap();
    assert_eq!(last.args[0]["private"], true);
    let mut app = playing();
    app.remote["versions"] = json!({"tracks":{"7":{"audio":true}}});
    app.revise("versions");
    app.tick_player();
    let offer = app
        .requests()
        .into_iter()
        .find(|r| r.name == "playTrack")
        .unwrap();
    assert_eq!(offer.args[1]["audio"], true);
    app.receive(crate::Event::Result(offer.id, Ok(json!({"tag":"MP3"}))));
    app.player_event(json!({"event":"started","serial":app.player.serial}));
    app.changed("likes");
    app.tick_player();
    assert!(app.player.active["audio"].is_null());
    assert!(!app.requests().iter().any(|r| r.name == "playTrack"));
}

#[test]
fn changed_next_recording_replaces_only_the_preloaded_deck() {
    let mut app = playing();
    let serial = app.player.serial;
    app.enqueue(vec![json!({"id":"8","title":"Next","seconds":66})], true);
    app.data["settings"]["gapless"] = json!(true);
    app.player.elapsed = 155.;
    app.player.details = json!({"serial":serial,"preload_ready":true});
    app.tick_player();
    let first = app
        .requests()
        .into_iter()
        .find(|r| r.name == "prepareTrack")
        .unwrap();
    choose_source(&mut app, "8", "replacement");
    let requests = app.requests();
    assert_eq!(requests.iter().filter(|r| r.name == "clearNext").count(), 1);
    let second = requests.iter().find(|r| r.name == "prepareTrack").unwrap();
    assert_eq!(second.args[1]["file"], "replacement");
    assert!(!requests.iter().any(|r| r.name == "playTrack"));
    assert_eq!(app.player.serial, serial);
    app.receive(crate::Event::Result(first.id, Ok(json!({"tag":"stale"}))));
    assert!(app.remote["prepared"].is_null());
    app.receive(crate::Event::Result(second.id, Ok(json!({"tag":"WAVE"}))));
    app.player_event(json!({"event":"transition","serial":serial,"to":second.args[0]}));
    app.player_event(json!({"event":"started","serial":second.args[0]}));
    app.tick_player();
    assert_eq!(app.player.active["file"], "replacement");
    assert_eq!(rows(&app.data["journal"]).len(), 2);
    assert!(!app.requests().iter().any(|r| r.name == "playTrack"));
}

#[test]
fn manual_next_at_the_end_prefers_an_intervening_explicit_choice() {
    let mut app = playing();
    app.control("next");
    app.control("next");
    let pending = app.requests();
    assert_eq!(pending.iter().filter(|r| r.name == "similar").count(), 1);
    let request = pending.iter().find(|r| r.name == "similar").unwrap();
    app.enqueue(vec![json!({"id":"8","title":"Explicit choice"})], true);
    app.receive(crate::Event::Result(request.id, Ok(json!([{"id":"9"}]))));
    assert_eq!(app.player.active["id"], "8");
    assert_eq!(app.data["journal"][0]["skipped"], true);
    assert!(!app.requests().iter().any(|r| r.name == "continuation"));
    let mut app = playing();
    app.control("next");
    let r = app
        .requests()
        .into_iter()
        .find(|r| r.name == "similar")
        .unwrap();
    app.receive(crate::Event::Result(r.id, Ok(json!([{"id":"9"}]))));
    let r = app
        .requests()
        .into_iter()
        .find(|r| r.name == "continuation")
        .unwrap();
    app.receive(crate::Event::Result(
        r.id,
        Ok(luma_queue::plan_continuation(&r.args[0])),
    ));
    assert_eq!(app.player.active["id"], "9");
    assert_eq!(app.player.active["suggestion"], "similar");
    assert_eq!(app.data["journal"][0]["skipped"], true);
}

#[test]
fn stale_suggestions_do_not_start_playback_after_cancel_privacy_or_profile_change() {
    for mode in ["pause", "private", "profile", "autoplay", "seek"] {
        let mut app = playing();
        app.control("next");
        let r = app
            .requests()
            .into_iter()
            .find(|r| r.name == "similar")
            .unwrap();
        match mode {
            "pause" => app.control("pause"),
            "private" => app.set("privateMode", true.into()),
            "profile" => app.epoch += 1,
            "autoplay" => app.set("autoplay", false.into()),
            _ => app.position(20.),
        }
        app.receive(crate::Event::Result(r.id, Ok(json!([{"id":"9"}]))));
        assert_eq!(app.player.active["id"], "7");
        assert!(
            !app.requests()
                .iter()
                .any(|r| matches!(r.name.as_str(), "playTrack" | "continuation")),
            "{mode}"
        );
    }
    let mut app = playing();
    app.temp["finiteMix"] = true.into();
    app.control("next");
    assert!(
        !app.requests()
            .iter()
            .any(|r| matches!(r.name.as_str(), "similar" | "continuation"))
    );
}

#[test]
fn local_continuation_shares_large_snapshots_and_never_uses_private_history() {
    for private in [false, true] {
        let mut app = playing();
        app.data["files"] = Value::Array(
            (0..100_000)
                .map(|i| json!({"id":i,"file":"sample"}))
                .collect(),
        );
        app.data["queue"] = json!(vec![json!({"id":"local-0","file":"a"}); 320]);
        app.data["journal"] = json!(vec![json!({"title":"local journal"}); 320]);
        app.data["settings"]["noRepeat"] = json!(1.);
        app.data["settings"]["privateMode"] = private.into();
        app.data["position"] = json!(319);
        app.restore_player();
        app.select_slot(319, 0.);
        app.requests();
        app.control("next");
        let r = app
            .requests()
            .into_iter()
            .find(|r| r.name == "continuation")
            .unwrap();
        assert_eq!(r.args[0]["source"], "library");
        assert!(r.args[0].get("files").is_none());
        assert!(r.args[0].get("queue").is_none());
        assert!(r.args[0].get("journal").is_none());
        for key in ["files", "queue"] {
            assert!(std::sync::Arc::ptr_eq(
                &r.fields[key],
                &app.data.snapshot(key).unwrap()
            ));
        }
        assert_eq!(r.fields.contains_key("journal"), !private);
    }
}

#[test]
fn polish_sliders_and_toggles_reserve_the_same_vertical_gap() {
    let a = app();
    let _ = a.context.run(
        RawInput {
            screen_rect: Some(rect(0., 0., 930., 700.)),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let y = ui.next_widget_position().y;
                widgets::Scale::GAIN.edit(ui, "bass-test", "Bass", &json!(0.0));
                let dy = ui.next_widget_position().y - y;
                let expected = 50. + ui.spacing().item_spacing.y;
                assert!((dy - expected).abs() < 0.5, "row step {dy} vs {expected}");
            });
        },
    );
}
