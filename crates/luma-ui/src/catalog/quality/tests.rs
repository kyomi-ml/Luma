use super::super::tests::{fixture, ok, take};
use super::*;

fn app() -> Luma {
    let mut app = fixture();
    app.ready = true;
    app.epoch = 42;
    app.remote["account"] = json!({"uid":"12"});
    app.data["files"] = json!([
        {"id":"local-0","file":"offline","format":"FLAC · Lossless","title":"Ёлка","artist":"ABC","seconds":200},
        {"id":"local-1","file":"offline2","format":"MP3","title":"Other","artist":"XYZ","seconds":201}
    ]);
    app.data["likes"] = json!([{"id":"7","title":"ёлка","artist":"abc","seconds":200}]);
    app.data["lists"] = json!([{"id":"mine","title":"Collection","tracks":[
        {"id":"7","title":"Already liked","artist":"abc","seconds":200},
        {"id":"8","title":"Елка!!!","artist":"ABC","seconds":204},
        {"id":"test-fake","title":"Not a service ID","artist":"Test"}
    ]}]);
    app.reindex();
    app.open_quality_tools();
    app
}
fn frame(app: &mut Luma, w: f32) {
    let ctx = app.context.clone();
    let _ = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., w + 16., 890.)),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(w);
                app.files_view(ui);
                assert!(
                    ui.min_rect().width() <= w + 1.,
                    "width={w}, got {}",
                    ui.min_rect().width()
                );
            });
        },
    );
}

#[test]
fn filters_and_duplicates_use_the_whole_deduplicated_library() {
    let mut app = app();
    frame(&mut app, 318.);
    let index = &app.catalog_state.quality.result;
    assert_eq!(index.flat.len(), 5);
    assert_eq!(index.provider.len(), 2);
    assert_eq!(index.lossless, 1);
    app.temp["qualityTab"] = json!("duplicates");
    app.nav.filter = "ЕЛКА".into();
    frame(&mut app, 342.);
    let index = &app.catalog_state.quality.result;
    assert_eq!(index.groups, 1);
    assert_eq!(index.flat.len(), 4);
    let ids = index
        .flat
        .iter()
        .filter_map(|row| match row {
            Row::Track(i) => Some(id_of(app.library_track(*i))),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(ids, ["7", "local-0", "8"]);
    assert!(app.requests().is_empty());
}

fn advance(app: &mut Luma) {
    if let Some(work) = app.catalog_state.quality.work.as_mut() {
        work.due = Instant::now();
    }
    app.quality_tick();
}
#[test]
fn single_flight_best_quality_native_checks_are_spaced_and_preserve_good_tags() {
    let mut app = app();
    app.remote["formats"] = json!({"8":"FLAC · Lossless"});
    frame(&mut app, 720.);
    app.quality_scan();
    app.quality_scan();
    let mut out = app.requests();
    assert_eq!(out.len(), 1);
    let req = out.pop().unwrap();
    assert_eq!(req.name, "scanQuality");
    assert_eq!(req.args, json!(["7", "native"]));
    app.quality_tick();
    assert!(app.requests().is_empty());
    let now = Instant::now();
    ok(&mut app, req.id, json!("FLAC · Lossless"));
    assert!(
        app.catalog_state.quality.work.as_ref().unwrap().due >= now + Duration::from_millis(300)
    );
    advance(&mut app);
    let next = take(&mut app, "scanQuality");
    assert_eq!(next.args, json!(["8", "native"]));
    app.receive(crate::Event::Result(next.id, Err("Offline".into())));
    assert!(app.catalog_state.quality.work.is_none());
    assert_eq!(
        app.remote["formats"],
        json!({"7":"FLAC · Lossless","8":"FLAC · Lossless"})
    );
    assert_eq!(app.catalog_state.quality.result.lossless, 3);
    app.player.active = json!({"id":"7"});
    app.stream_ready(json!({"tag":"MP3 · 192"}));
    assert_eq!(app.remote["formats"]["7"], "FLAC · Lossless");
    let rule = json!({"mode":"lossless"});
    assert!(
        luma_discovery::SmartFilter::new(&rule, &app.remote["formats"])
            .matches(&app.data["likes"][0])
    );
    assert!(app.requests().is_empty());
}

#[test]
fn scan_cancellation_owner_private_and_edits_reject_old_answers() {
    for reason in [
        "stop",
        "owner",
        "privacy",
        "offline",
        "navigation",
        "back",
        "revision",
        "filter",
        "profile",
        "closed",
    ] {
        let mut app = app();
        frame(&mut app, 750.);
        app.quality_scan();
        let req = take(&mut app, "scanQuality");
        match reason {
            "stop" => app.quality_stop(),
            "owner" => app.remote["account"]["uid"] = json!("88"),
            "privacy" => app.data["settings"]["privateMode"] = json!(true),
            "offline" => app.remote["account"]["offline"] = json!(true),
            "navigation" => app.navigate("home"),
            "back" => {
                app.navigate("home");
                app.history_go(false);
                frame(&mut app, 650.);
                assert_eq!(app.nav.target, "quality");
            }
            "revision" => app.revise("lists"),
            "filter" => app.nav.filter = "unrelated".into(),
            "profile" => app.epoch += 1,
            _ => app.ready = false,
        }
        ok(&mut app, req.id, json!("FLAC · Lossless"));
        advance(&mut app);
        assert!(app.remote["formats"]["7"].is_null(), "{reason}");
        assert!(app.catalog_state.quality.work.is_none(), "{reason}");
        assert!(app.requests().is_empty(), "{reason}");
    }
}

#[test]
fn alternative_candidates_match_the_same_recording_and_store_only_pinned_flac() {
    let mut app = app();
    app.remote["formats"] = json!({"7":"MP3"});
    frame(&mut app, 635.);
    app.find_flac(0);
    let search = take(&mut app, "search");
    assert_eq!(search.args, json!(["ёлка abc", 0]));
    let mut candidates = vec![
        json!({"id":"7","title":"Ёлка","artist":"ABC","seconds":200}),
        json!({"id":"14","title":"Ёлка","artist":"ABC","seconds":205}),
        json!({"id":"15","title":"Ёлка","artist":"Other","seconds":200}),
        json!({"id":"16","title":"Other","artist":"ABC","seconds":200}),
        json!({"id":"17","file":"my-file","title":"Ёлка","artist":"ABC","seconds":200}),
        json!({"id":"18","unavailable":true,"title":"Ёлка","artist":"ABC","seconds":200}),
    ];
    candidates.extend((20..30).map(|id|json!({"id":id.to_string(),"title":"Елка!!!","artist":"ABC","seconds":204.999,"album":"Edition"})));
    ok(&mut app, search.id, json!({"tracks":candidates}));
    for id in 20..26 {
        advance(&mut app);
        let req = take(&mut app, "scanQuality");
        assert_eq!(req.args, json!([id.to_string(), "native"]));
        ok(
            &mut app,
            req.id,
            json!(if id % 2 == 0 {
                "FLAC · Lossless"
            } else {
                "AAC"
            }),
        );
    }
    assert!(app.catalog_state.quality.work.is_none());
    assert!(app.requests().is_empty());
    let a = app.catalog_state.quality.alternate.as_ref().unwrap();
    assert_eq!(
        a.found.iter().map(id_of).collect::<Vec<_>>(),
        ["20", "22", "24"]
    );
    assert!(
        a.found
            .iter()
            .all(|t| t["pinned"] == true && t["quality"] == "best")
    );
    app.quality_save_alternatives();
    let save = take(&mut app, "storageWrite");
    assert_eq!(save.args[0]["lists"][0]["title"], "ёлка · FLAC");
    assert_eq!(rows(&save.args[0]["lists"][0]["tracks"]).len(), 3);
    assert_eq!(app.nav.page, "tools");
    ok(&mut app, save.id, json!(true));
    assert_eq!(app.nav.page, "list");
    assert_eq!(app.track_at(1)["id"], "22");
}

#[test]
fn lossless_saving_applies_filter_and_preserves_originals_without_double_submit() {
    let mut app = app();
    app.remote["formats"] = json!({"7":"FLAC · Hi-Res","8":"MP3"});
    app.data["lists"][0]["tracks"][1]["title"] = json!("Second");
    app.nav.filter = "елка".into();
    frame(&mut app, 625.);
    app.quality_save();
    frame(&mut app, 625.);
    app.quality_save();
    let mut writes = app.requests();
    assert_eq!(writes.len(), 1);
    let save = writes.pop().unwrap();
    assert_eq!(save.name, "storageWrite");
    let list = &save.args[0]["lists"][0];
    assert_eq!(list["title"], "Lossless");
    assert_eq!(list["shared"], false);
    assert_eq!(
        rows(&list["tracks"]).iter().map(id_of).collect::<Vec<_>>(),
        ["7", "local-0"]
    );
    assert!(
        rows(&list["tracks"])
            .iter()
            .all(|t| t["pinned"] == true && t["quality"] == "best")
    );
    assert!(app.data["likes"][0]["pinned"].is_null());
    assert!(app.data["files"][0]["pinned"].is_null());
    ok(&mut app, save.id, json!(true));
    assert_eq!(app.nav.page, "list");
    assert_eq!(app.track_at(0)["id"], "7");
    app.history_go(false);
    assert_eq!(app.nav.page, "tools");
    assert_eq!(app.nav.target, "quality");
    assert_eq!(app.nav.filter, "елка");
}

#[test]
fn narrow_wide_offline_and_private_panels_never_send_local_metadata() {
    for english in [false, true] {
        appearance(english, false, false);
        for w in [288., 318., 640., 1248.] {
            for mode in ["private", "offline", "guest", "local"] {
                let mut app = app();
                app.remote["formats"] = json!({"7":"MP3"});
                match mode {
                    "private" => app.data["settings"]["privateMode"] = json!(true),
                    "offline" => app.remote["account"]["offline"] = json!(true),
                    "guest" => app.remote["account"] = Value::Null,
                    _ => {
                        app.data["likes"][0]["title"] = json!(r"C:\music\personal.mp3");
                        app.data["likes"][0]["artist"] = json!("Private");
                    }
                }
                frame(&mut app, w);
                if mode != "local" {
                    app.quality_scan();
                }
                app.find_flac(0);
                app.find_flac(1);
                app.quality_tick();
                assert!(app.requests().is_empty(), "{mode} on {w}");
            }
        }
    }
    appearance(false, true, false);
}

#[test]
fn hundred_thousand_duplicates_are_indexed_incrementally_without_requesting_playback() {
    let mut app = app();
    let n = 100_000;
    app.data["likes"] = json!([]);
    app.data["lists"] = json!([]);
    app.data["files"] = Value::Array(
        (0..n)
            .map(|id| {
                json!({
                    "id":format!("local-{id}"),"file":format!("offline-{id}"),
                    "title":format!("Song {}",id/2),"artist":"Artist"
                })
            })
            .collect(),
    );
    app.temp["qualityTab"] = json!("duplicates");
    app.temp["librarySlots"] = Value::Array((0..n).map(Value::from).collect());
    let mut cost = Vec::new();
    for _ in 0..5000 {
        let now = Instant::now();
        let done = app.quality_prepare();
        cost.push(now.elapsed());
        if done {
            break;
        }
    }
    cost.sort();
    println!(
        "100k duplicate check: {} slices, p95 {:?}, worst {:?}",
        cost.len(),
        cost[cost.len() * 95 / 100],
        cost.last().unwrap()
    );
    assert!(cost.len() > 10);
    let result = &app.catalog_state.quality.result;
    assert!(result.done);
    assert!(result.records.is_empty() && result.lookup.is_empty());
    assert_eq!(result.flat.len(), 150_000);
    assert_eq!(result.groups, 50_000);
    assert!(matches!(result.flat[149_999], Row::Track(99_999)));
    assert!(app.requests().is_empty());
}
