use super::*;
use crate::{Event as HostEvent, Request, scene::Graphics};

pub(super) fn fixture(page: &str) -> Luma {
    let mut app = Luma::with_context(Context::default(), Graphics::default());
    app.nav.page = page.to_string();
    app.profile = json!({"name":"Synthetic"});
    app.data["settings"]["discovery"] = json!({"source":"files"});
    app.data["settings"]["quality"] = json!("best");
    app.data["files"]=Value::Array((0..32).map(|i|json!({
        "id":format!("local-{i}"),"file":format!("synthetic-{i}"),"seconds":148+i,
        "title":format!("Track {i}"),"artist":format!("Artist {}",i%5),"genre":"jazz","bpm":85+i,
        "format":"Lossless"
    })).collect());
    app.data["likes"] = json!([app.data["files"][2]]);
    app.data["journal"] = json!([]);
    app.data["lists"] = json!([{"id":"a","title":"Test","tracks":[app.data["files"][0]]}]);
    app.data["queue"] = json!([]);
    app.data["rules"] = json!([]);
    app.data["soundAnalysis"] = json!({});
    app.reindex();
    app
}
pub(super) fn frame(
    app: &mut Luma,
    page: &str,
    width: f32,
    events: Vec<eframe::egui::Event>,
) -> f32 {
    let ctx = app.context.clone();
    let raw = RawInput {
        screen_rect: Some(rect(0., 0., width + 16., 1080.)),
        events,
        ..Default::default()
    };
    let mut used = 0.;
    let out = ctx.run(raw, |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            ui.set_width(width);
            app.discovery_view(ui, page);
            used = ui.min_rect().width();
        });
    });
    assert!(out.shapes.len() > 6, "{page}");
    used
}
pub(super) fn request(app: &mut Luma, name: &str) -> Request {
    app.requests()
        .into_iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("missing {name}"))
}
pub(super) fn local(app: &mut Luma) {
    let req = request(app, "discovery");
    let result = planning::call(string(&req.args[0]), rows(&req.args[1]));
    app.receive(HostEvent::Result(req.id, result));
}
fn key_press(key: Key) -> eframe::egui::Event {
    eframe::egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn desktop_and_drawer_render_within_their_viewports() {
    for page in ["sense", "discover", "smart", "wave", "mix"] {
        for width in if matches!(page, "mix" | "wave") {
            [282., 318., 900.]
        } else {
            [450., 640., 990.]
        } {
            for en in [false, true] {
                let mut app = fixture(page);
                crate::kit::appearance(en, true, false);
                if matches!(page, "mix" | "wave") && width <= 318. {
                    app.nav.drawer = page.into();
                }
                for _ in 0..2 {
                    let used = frame(&mut app, page, width, Vec::new());
                    assert!(
                        used <= width + 3.,
                        "{page}/{en} expected {width}, used {used}"
                    );
                }
            }
        }
    }
}

#[test]
fn manual_timed_mix_keeps_forecast_and_rejects_pending_and_future_replans() {
    let mut app = fixture("mix");
    app.ready = true;
    app.epoch = 7;
    let queue = Value::Array(rows(&app.data["files"])[..3].to_vec());
    app.play_selection(&queue, 0, true);
    app.player_event(json!({"event":"started","serial":app.player.serial}));
    let end = millis() + 400_000;
    app.temp["mixGoal"] = json!({"end":end,"pool":[],"paused":true});
    app.mix_tick();
    let pending = request(&mut app, "discovery");
    assert_eq!(pending.args[0], "replan");
    app.reorder(1, Some(2));
    let edited = app.data["queue"].clone();
    assert_eq!(edited[1]["id"], queue[2]["id"]);
    assert_eq!(app.temp["mixGoal"]["end"], end);
    assert_eq!(app.temp["finiteMix"], true);
    app.receive(HostEvent::Result(pending.id, Ok(queue)));
    let before = app.mix_seconds_left();
    app.control("pause");
    app.mix_tick();
    app.set("rate", json!(2.));
    app.control("play");
    app.player_event(json!({"event":"started","serial":app.player.serial}));
    app.mix_tick();
    assert!(app.mix_seconds_left() < before);
    assert_eq!(app.data["queue"], edited);
    assert_eq!(app.temp["mixGoal"]["end"], end);
    app.data["settings"]["autoplay"] = true.into();
    app.select_slot(2, 0.);
    app.player_event(json!({"event":"started","serial":app.player.serial}));
    app.player_event(json!({"event":"ended","serial":app.player.serial}));
    assert!(!app.player.playing && !app.player.loading);
    assert!(
        !app.requests()
            .iter()
            .any(|r| r.name == "continuation" || r.args[0] == "replan")
    );
}

#[test]
fn private_sense_is_local_and_never_mutates_remembered_mix() {
    let mut app = fixture("sense");
    app.data["settings"]["privateMode"] = json!(true);
    app.data["settings"]["senseLast"] = json!(["local-1"]);
    app.data["settings"]["sensePresets"] = json!([{"name":"Private field"}]);
    app.start_sense_preset(planning::initial_sense());
    app.restore_last_sense();
    assert!(app.requests().is_empty());
    assert_eq!(app.data["settings"]["senseLast"], json!(["local-1"]));
    frame(&mut app, "sense", 790., vec![]);
    assert_eq!(app.temp["discoverySense"]["private"], true);
}
#[test]
fn large_sense_scan_uses_no_file_payload_and_aborts_on_library_revision() {
    let mut app = fixture("sense");
    let count = if std::env::var_os("LUMA_DISCOVERY_LARGE").is_some() {
        100_000
    } else {
        5120
    };
    app.data["files"] = Value::Array(
        (0..count)
            .map(|i| {
                json!({
                    "id":format!("local-{i}"),"file":i.to_string(),"seconds":120,
                    "title":format!("Synthetic {i}"),"artist":"Fixture"
                })
            })
            .collect(),
    );
    app.start_sense_preset(planning::initial_sense());
    assert!(!app.requests().iter().any(|r| r.name == "discovery"));
    app.temp["discoveryRevision"] = json!(64);
    app.discovery_tick();
    assert_eq!(app.temp["discoverySense"]["busy"], false);
    assert!(app.temp["discoverySense"]["plan"].is_null());
    app.start_sense_preset(planning::initial_sense());
    let mut times = Vec::new();
    while app.temp["discoverySense"]["busy"] == true {
        let start = std::time::Instant::now();
        app.discovery_tick();
        times.push(start.elapsed());
        assert!(times.len() < 1500);
    }
    times.sort();
    eprintln!(
        "{count} local rows in {} slices, median {:?}, p95 {:?}, slowest {:?}",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times.last().unwrap()
    );
    assert_eq!(app.temp["discoverySense"]["plan"]["matches"], count);
    assert_eq!(rows(&app.data["queue"]).len(), 15);
    assert!(!app.requests().iter().any(|r| r.name == "discovery"));
}
#[test]
fn preset_autoplays_only_if_original_selection_survives() {
    for skip in [true, false] {
        let mut app = fixture("sense");
        app.start_sense_preset(planning::initial_sense());
        if skip {
            app.player.serial = 74;
        }
        local(&mut app);
        let planned = rows(&app.temp["discoverySense"]["plan"]["rows"]).len();
        assert!(planned > 1);
        assert_eq!(
            rows(&app.data["queue"]).len(),
            if skip { 0 } else { planned }
        );
        if !skip {
            assert_eq!(app.temp["finiteMix"], true);
            assert_eq!(rows(&app.data["settings"]["senseLast"]).len(), planned);
            frame(&mut app, "sense", 740., vec![]);
        }
    }
}
#[test]
fn deck_ignores_stale_error_and_stops_preview_on_leave() {
    let mut app = fixture("discover");
    frame(&mut app, "discover", 790., vec![]);
    let key = "discoveryDeck";
    assert!(rows(&app.temp[key]["page"]["items"]).len() > 2);
    assert!(
        !app.requests()
            .iter()
            .any(|r| matches!(r.name.as_str(), "similar" | "wave" | "previewTrack"))
    );
    app.temp[key]["at"] = json!(0);
    app.discovery_tick();
    let one = request(&mut app, "previewTrack");
    assert_eq!(one.args[3], 30.);
    assert!(num(&one.args[2], 0.) > 0.);
    frame(&mut app, "discover", 790., vec![key_press(Key::ArrowRight)]);
    assert_eq!(app.temp[key]["page"]["index"], 1);
    request(&mut app, "stopPreview");
    app.temp[key]["at"] = json!(0);
    app.discovery_tick();
    let two = request(&mut app, "previewTrack");
    assert!(two.args[0].as_u64() > one.args[0].as_u64());
    app.receive(HostEvent::Result(one.id, Err("stale".into())));
    app.remote["preview"] = json!({"serial":two.args[0],"status":"playing"});
    app.discovery_tick();
    assert_eq!(app.temp[key]["stage"], "playing");
    app.nav.page = "home".into();
    app.discovery_tick();
    request(&mut app, "stopPreview");
    assert!(app.temp[key].is_null());
}
#[test]
fn mix_preview_never_installs_late_result() {
    let mut app = fixture("mix");
    frame(&mut app, "mix", 318., vec![]);
    app.temp["discoveryMix"]["fetchAt"] = json!(0);
    frame(&mut app, "mix", 318., vec![]);
    let old = request(&mut app, "discovery");
    app.temp["discoveryMix"]["input"]["minutes"] = json!(15);
    frame(&mut app, "mix", 318., vec![]);
    app.receive(HostEvent::Result(
        old.id,
        Ok(json!({"rows":[{"id":"old"}]})),
    ));
    assert!(app.temp["discoveryMix"]["plan"].is_null());
    app.temp["discoveryMix"]["fetchAt"] = json!(0);
    frame(&mut app, "mix", 318., vec![]);
    local(&mut app);
    let mix = &app.temp["discoveryMix"]["plan"];
    assert!(num(&mix["seconds"], 0.) > 0. && num(&mix["seconds"], 0.) <= 900.);
    let used = frame(&mut app, "mix", 318., vec![]);
    assert!(used <= 321., "{used}");
}
#[test]
fn passing_a_deadline_does_not_restart_the_next_day() {
    let mut app = fixture("mix");
    frame(&mut app, "mix", 318., vec![]);
    app.temp["discoveryMix"]["input"]["mode"] = json!("deadline");
    app.temp["discoveryMix"]["input"]["end"] = json!(millis() - 9000);
    frame(&mut app, "mix", 318., vec![]);
    app.temp["discoveryMix"]["fetchAt"] = json!(0);
    frame(&mut app, "mix", 318., vec![]);
    assert!(!app.requests().iter().any(|q| q.name == "discovery"));
}
