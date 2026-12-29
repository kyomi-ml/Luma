//! Headless desktop regression scenarios. No dialog is opened, no audio is
//! read and no request is sent to a provider. The real transfer worker and
//! egui paint/input path are exercised using a synthetic host.
use super::*;
use crate::{Event as HostEvent, Request, scene::Graphics};
use egui::{CentralPanel, Context, Event, Modifiers, PointerButton, RawInput, pos2};

fn fixture() -> Luma {
    let mut app = Luma::with_context(Context::default(), Graphics::default());
    app.nav.page = "transfer".into();
    app.epoch = 42;
    app.ready = true;
    app.remote = json!({"account":{"uid":17},"favorites":[{"id":7,"title":"Sky","artist":"Nova"}]});
    app.data["lists"] = json!([]);
    app.data["likes"] = json!([]);
    app.data["files"] = json!([
        {"id":"local-1","file":"one","title":"Orbit","artist":"Nova","cover":"private-art","raw":"not-for-export","seconds":100},
        {"id":"local-2","file":"two","title":"Orbit II","artist":"Nova","seconds":120}
    ]);
    app.reindex();
    app
}
fn frame(app: &mut Luma, w: f32, events: Vec<Event>) -> f32 {
    let ctx = app.context.clone();
    let mut used = 0.;
    let out = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., w + 16., 1080.)),
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(w);
                app.transfer_view(ui);
                used = ui.min_rect().width();
            });
        },
    );
    assert!(out.shapes.len() > 4);
    used
}
fn click(app: &mut Luma, width: f32, x: f32, y: f32) {
    let pos = pos2(x, y);
    for pressed in [true, false] {
        frame(
            app,
            width,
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
}
fn request(app: &mut Luma, name: &str) -> Request {
    let all = app.requests();
    assert_eq!(all.iter().filter(|r| r.name == name).count(), 1, "{name}");
    all.into_iter().find(|r| r.name == name).expect("request")
}
fn worker(app: &mut Luma, op: &str) {
    let req = request(app, "transfer");
    assert_eq!(req.args[0], op);
    assert_eq!(req.epoch, 42);
    let response = if let Some(lists) = req.fields.get("lists") {
        assert!(req.args[1][2].is_null());
        luma_import::call_with_lists(op, rows(&req.args[1]), lists)
    } else {
        luma_import::call(op, rows(&req.args[1]))
    };
    app.receive(HostEvent::Result(req.id, response));
}
fn finish(app: &mut Luma) {
    while app.transfer.build.is_some() {
        app.transfer_build_tick()
    }
    worker(app, "reviewPlaylist");
    assert_eq!(app.transfer.view, View::Review);
}
fn read(app: &mut Luma, text: &str) {
    app.transfer_enter();
    app.transfer_read(text.into(), 0, Value::Null);
    worker(app, "transferJob");
    finish(app);
}
fn ok(app: &mut Luma, name: &str, value: Value) {
    let req = request(app, name);
    app.receive(HostEvent::Result(req.id, Ok(value)));
}

#[test]
fn import_honors_provider_approval_rate_limit_and_cancellation() {
    let mut app = fixture();
    read(
        &mut app,
        "Nova — Orbit\nMoon — Quasar\nSun — New dawn\nMoon — Quasar",
    );
    assert_eq!(app.transfer.review.count(Filter::Ready), 1);
    assert_eq!(app.transfer.review.count(Filter::Missing), 3);
    app.transfer_consent(false);
    worker(&mut app, "planBatch");
    assert_eq!(app.transfer.view, View::Consent);
    assert_eq!(app.transfer.batch.groups.len(), 2);
    let query = app.transfer.batch.groups[0]["query"].clone();
    app.transfer_search_tick();
    assert!(app.requests().is_empty());
    app.transfer_send();
    app.transfer_search_tick();
    let req = request(&mut app, "search");
    assert_eq!(req.args, json!([query, 0]));
    app.receive(HostEvent::Result(
        req.id,
        Ok(json!({"tracks":[{"id":21,"title":"Quasar","artist":"Moon"}]})),
    ));
    worker(&mut app, "matchPlaylist");
    assert_eq!(app.transfer.batch.matched, 2);
    assert_eq!(app.transfer.review.fetched.len(), 1);
    app.transfer_search_tick();
    assert!(app.requests().is_empty());
    app.transfer_cancel();
    assert_eq!(app.transfer.review.count(Filter::Ready), 3);
    app.transfer_consent(false);
    worker(&mut app, "planBatch");
    app.transfer.last_query = None;
    app.transfer_send();
    app.transfer_search_tick();
    let op = request(&mut app, "search");
    app.transfer_cancel();
    app.receive(HostEvent::Result(
        op.id,
        Ok(json!({"tracks":[{"id":22,"title":"New dawn","artist":"Sun"}]})),
    ));
    assert!(app.requests().is_empty());
    assert_eq!(app.transfer.review.count(Filter::Missing), 1);
}

#[test]
fn explicit_link_and_lookup_never_leak_origin_or_run_in_private_mode() {
    let mut app = fixture();
    app.transfer.draft.link =
        "https://music.yandex.ru/users/23/playlists/41?from=private".to_owned();
    app.transfer_link();
    let req = request(&mut app, "playlist");
    assert_eq!(req.args, json!(["41", "23"]));
    app.receive(HostEvent::Result(
        req.id,
        Ok(json!({"title":"Set","tracks":[
            {"id":22,"artist":"Nova","title":"Orbit"},{"id":44,"artist":"Example","title":"Indigo"}
        ]})),
    ));
    worker(&mut app, "transferJob");
    finish(&mut app);
    assert_eq!(app.transfer.review.entries[0]["track"], 1);
    assert_eq!(app.transfer.review.entries[1]["track"]["id"], 44);
    app.transfer.start_edit(0);
    app.transfer.editor.query = "https://invalid.example/private".into();
    app.transfer_consent(true);
    assert_eq!(app.transfer.view, View::Edit);
    app.transfer.editor.query = "Nova".into();
    app.transfer_consent(true);
    assert_eq!(app.transfer.view, View::Consent);
    app.data["settings"]["privateMode"] = true.into();
    app.transfer_send();
    app.transfer_link();
    assert_eq!(app.transfer.view, View::Edit);
    assert!(app.requests().is_empty());
}

#[test]
fn local_lookup_skip_and_copy_keep_numbered_unmatched_rows() {
    let mut app = fixture();
    read(&mut app, "Nova — Orbit\nMoon — Quasar\nSun — New dawn");
    app.transfer.skip(1);
    app.transfer_unmatched();
    worker(&mut app, "unmatchedText");
    assert!(app.transfer.unmatched.starts_with("3. "));
    assert_eq!(app.transfer.unmatched.lines().count(), 1);
    app.transfer.back();
    app.transfer.start_edit(2);
    app.transfer.editor.query = "Nova".into();
    app.transfer.local_lookup();
    while app.transfer.build.is_some() {
        app.transfer_build_tick()
    }
    worker(&mut app, "searchPlaylist");
    let choice = app.transfer.editor.results.first().unwrap().clone();
    app.transfer.choose(choice);
    assert_eq!(app.transfer.review.slots(), "+-+");
}

#[test]
fn commit_waits_for_sqlite_and_resume_fills_only_missing_positions() {
    let mut app = fixture();
    let input = "Nova — Orbit\nMoon — Quasar\nNova — Orbit";
    read(&mut app, input);
    app.transfer_save(false);
    app.transfer_save(false);
    worker(&mut app, "checkImport");
    assert_eq!(app.transfer.busy(), Some(Phase::Write));
    let req = request(&mut app, "storageWrite");
    let db = &req.args[0]["lists"][0];
    assert_eq!(db["importProgress"]["slots"], "+?+");
    assert_eq!(rows(&db["tracks"]).len(), 2);
    assert_eq!(app.nav.page, "transfer");
    let id = db["id"].clone();
    app.receive(HostEvent::Result(
        req.id,
        Err("synthetic disk error".into()),
    ));
    assert!(app.storage.failed.is_some());
    assert_eq!(app.nav.page, "transfer");
    app.storage.failed = None;
    app.tick_save();
    ok(&mut app, "storageWrite", true.into());
    assert_eq!(app.nav.page, "list");
    app.navigate("transfer");
    app.remote["favorites"] = json!([{"id":22,"artist":"Moon","title":"Quasar"}]);
    read(&mut app, input);
    assert_eq!(app.transfer.review.saved(), 2);
    app.transfer.skip(0);
    assert_eq!(app.transfer.review.slots(), "+++");
    app.transfer_save(false);
    assert_eq!(app.transfer.view, View::Confirm);
    app.transfer_save(false);
    worker(&mut app, "checkImport");
    ok(&mut app, "storageWrite", true.into());
    assert_eq!(rows(&app.data["lists"]).len(), 1);
    assert_eq!(app.data["lists"][0]["id"], id);
    assert_eq!(app.data["lists"][0]["tracks"][1]["id"], 22);
}

#[test]
fn local_dialog_preserves_duplicates_and_rejects_stale_files_or_target() {
    let mut app = fixture();
    app.transfer_pick(true);
    ok(
        &mut app,
        "playlistImport",
        json!({"title":"Repeat","keys":["two","one","two","missing"],"skipped":1}),
    );
    app.transfer_build_tick();
    assert_eq!(app.transfer.review.skipped, 2);
    app.transfer_save(false);
    worker(&mut app, "checkImport");
    let data = request(&mut app, "storageWrite");
    assert_eq!(
        rows(&data.args[0]["lists"][0]["tracks"])
            .iter()
            .map(|t| string(&t["file"]))
            .collect::<Vec<_>>(),
        ["two", "one", "two"]
    );
    app.receive(HostEvent::Result(data.id, Ok(true.into())));
    app.navigate("transfer");
    app.transfer_pick(true);
    ok(
        &mut app,
        "playlistImport",
        json!({"title":"Repeat","keys":["two","one","two"]}),
    );
    app.transfer_build_tick();
    app.transfer_save(false);
    worker(&mut app, "checkImport");
    assert_eq!(app.transfer.confirm["duplicate"], true);
    app.data["files"][0]["file"] = "replaced".into();
    app.transfer_save(true);
    assert!(!app.transfer.error.is_empty());
    assert!(app.requests().is_empty());
}

#[test]
fn stale_catalog_or_navigation_prevents_inserting_into_other_profiles() {
    let mut app = fixture();
    app.transfer_pick(false);
    let req = request(&mut app, "openPlaylist");
    app.navigate("library");
    app.navigate("transfer");
    app.receive(HostEvent::Result(
        req.id,
        Ok(json!({"name":"private.json","base64":"e30="})),
    ));
    assert!(app.requests().is_empty());
    read(&mut app, "Nova — Orbit");
    app.transfer_save(false);
    app.data["files"] = json!([]);
    worker(&mut app, "checkImport");
    assert!(app.requests().is_empty());
    assert!(!app.transfer.error.is_empty());
    assert!(rows(&app.data["lists"]).is_empty());
}

#[test]
fn export_preview_masks_files_and_enforces_exact_snapshot() {
    let mut app = fixture();
    let t = &app.data["files"][0];
    app.data["lists"] = json!([{"title":"Set","id":"a","tracks":[t,{"id":45,"title":"Blue"},t]}]);
    app.temp["transferListId"] = "a".into();
    app.transfer_enter();
    assert_eq!(app.transfer.view, View::Export);
    app.transfer_export();
    let req = request(&mut app, "playlistExport");
    assert_eq!(req.args, json!([{"format":"m3u8","keys":["one","one"]}]));
    app.receive(HostEvent::Result(req.id, Ok(Value::Null)));
    app.transfer.export.format = Format::Json;
    app.transfer_preview();
    worker(&mut app, "transferJob");
    app.transfer_export();
    let req = request(&mut app, "saveDocument");
    assert_eq!(req.args[0]["kind"], "playlist-json");
    let out = string(&req.args[0]["text"]);
    for private in ["one", "local-1", "not-for-export", "private-art"] {
        assert!(!out.contains(private))
    }
    app.receive(HostEvent::Result(req.id, Ok(true.into())));
    app.data["lists"][0]["title"] = "Edited".into();
    app.transfer_export();
    assert!(app.requests().is_empty());
    assert!(!app.transfer.error.is_empty());
}

#[test]
fn headless_narrow_and_wide_frames_handle_pointer_navigation() {
    let mut app = fixture();
    for w in [300., 430., 750.] {
        for mode in [Input::File, Input::Paste, Input::Link, Input::Local] {
            app.transfer.draft.input = mode;
            let used = frame(&mut app, w, vec![]);
            assert!(used <= w + 1., "width {w} expanded to {used}");
        }
    }
    app.transfer.draft.input = Input::File;
    frame(&mut app, 750., vec![]);
    click(&mut app, 750., 610., 70.);
    assert_eq!(app.transfer.view, View::Export);
    frame(&mut app, 750., vec![]);
    click(&mut app, 750., 90., 70.);
    assert_eq!(app.transfer.view, View::Source);
    read(&mut app, "Nova — Orbit\nMoon — Quasar");
    for w in [300., 430., 750.] {
        let used = frame(&mut app, w, vec![]);
        assert!(used <= w + 1., "review width {w} expanded to {used}");
        app.transfer.start_edit(1);
        frame(&mut app, w, vec![]);
        app.transfer_consent(true);
        assert!(frame(&mut app, w, vec![]) <= w + 1.);
        app.transfer.back();
        app.transfer.back();
    }
}
#[test]
fn export_projects_before_dispatch_and_detects_cow_or_interrupted_changes() {
    let mut app = fixture();
    let track = app.data["files"][0].clone();
    app.data["lists"] =
        json!([{"id":"a","title":"Set","importProgress":{"source":"legacy-source"}}]);
    app.data["lists"][0]["tracks"] = Value::Array(vec![track; 2_300]);
    app.temp["transferListId"] = "a".into();
    app.transfer_enter();
    app.transfer.export.format = Format::Csv;
    app.transfer_preview();
    assert_eq!(app.transfer.busy(), Some(Phase::Preview));
    assert!(app.requests().is_empty());
    assert!(app.transfer.export.work.as_ref().unwrap().processed() <= 256);
    app.transfer_cancel();
    assert!(app.transfer.busy().is_none());
    app.transfer_export_step();
    assert!(app.requests().is_empty());

    app.transfer_preview();
    let held = app.data.snapshot("lists").unwrap();
    app.data["lists"][0]["tracks"][0]["title"] = "New".into();
    app.transfer_export_step();
    assert!(!app.transfer.error.is_empty());
    assert!(app.requests().is_empty());
    assert_ne!(held[0]["tracks"][0]["title"], "New");

    app.transfer_preview();
    while app.transfer.export.work.is_some() {
        app.transfer_export_step();
    }
    let req = request(&mut app, "transfer");
    assert_eq!(req.args[0], "transferJob");
    let source = &req.args[1][0]["source"];
    let projected = luma_import::call(
        "documentSource",
        std::slice::from_ref(&app.data["lists"][0]),
    )
    .unwrap();
    assert_eq!(source, &projected);
    let text = source.to_string();
    for field in [
        "legacy-source",
        "one",
        "private-art",
        "local-1",
        "not-for-export",
    ] {
        assert!(!text.contains(field), "{field}");
    }
    let reply = luma_import::call("transferJob", rows(&req.args[1]));
    app.data["lists"][0]["tracks"][1]["artist"] = "Another".into();
    app.receive(HostEvent::Result(req.id, reply));
    assert!(app.transfer.export.snapshot.is_none());
    assert!(app.transfer.export.report.is_null());
    assert!(!app.transfer.error.is_empty());
}

#[test]
fn path_export_keeps_duplicates_without_scanning_the_catalog_for_an_indexed_file() {
    let mut app = fixture();
    let local = app.data["files"][0].clone();
    let library = app.data["files"].as_array_mut().unwrap();
    library.resize(4096, Value::Null);
    app.temp["filesIndex"]["local-1"] = 0.into();
    app.data["lists"] = json!([{"id":"a","title":"Set","tracks":[local,local]}]);
    app.temp["transferListId"] = "a".into();
    app.transfer_enter();
    app.transfer_export();
    let req = request(&mut app, "playlistExport");
    assert_eq!(req.args[0]["keys"], json!(["one", "one"]));
    app.receive(HostEvent::Result(req.id, Ok(Value::Null)));

    app.data["lists"][0]["tracks"][0]["id"] = "legacy".into();
    app.data["lists"][0]["tracks"][1]["file"] = "not-mounted".into();
    app.transfer_export();
    assert_eq!(app.transfer.busy(), Some(Phase::Preview));
    assert!(app.requests().is_empty());
    while app.transfer.export.work.is_some() {
        app.transfer_export_step();
    }
    let req = request(&mut app, "playlistExport");
    assert_eq!(req.args[0]["keys"], json!(["one"]));
}
#[test]
fn shared_import_rechecks_the_exact_columns_and_resumes_a_prior_target() {
    let mut app = fixture();
    app.data["lists"] = Value::Array(
        (0..72)
            .map(|i| json!({"id":i+1,"title":"Other","tracks":[]}))
            .collect(),
    );
    let input = "Nova — Orbit\nMoon — Quasar\nNova — Orbit";
    read(&mut app, input);
    app.transfer_save(false);
    let req = request(&mut app, "transfer");
    assert_eq!(req.args[0], "checkImport");
    assert!(req.args[1][2].is_null());
    let shared = &req.fields["lists"];
    assert!(std::ptr::eq(shared.as_ref(), &app.data["lists"]));
    let out = luma_import::call_with_lists("checkImport", rows(&req.args[1]), shared);
    app.data["lists"][0]["title"] = "Edited".into();
    app.receive(HostEvent::Result(req.id, out));
    assert!(!app.transfer.error.is_empty());
    assert!(app.requests().is_empty());
    assert_eq!(rows(&app.data["lists"]).len(), 72);

    app.transfer_save(false);
    worker(&mut app, "checkImport");
    let written = request(&mut app, "storageWrite");
    let id = written.fields["lists"][0]["id"].clone();
    assert_eq!(written.fields["lists"][0]["importProgress"]["slots"], "+?+");
    app.receive(HostEvent::Result(written.id, Ok(true.into())));
    app.navigate("transfer");
    app.remote["favorites"] = json!([{"id":22,"artist":"Moon","title":"Quasar"}]);
    read(&mut app, input);
    assert_eq!(app.transfer.review.saved(), 2);
    app.transfer_save(false);
    assert_eq!(app.transfer.view, View::Confirm);
    app.transfer_save(false);
    let req = request(&mut app, "transfer");
    assert_eq!(req.args[1][1]["targetId"], id);
    assert!(req.args[1][1]["target"].is_null());
    let out = luma_import::call_with_lists("checkImport", rows(&req.args[1]), &req.fields["lists"]);
    app.receive(HostEvent::Result(req.id, out));
    ok(&mut app, "storageWrite", true.into());
    assert_eq!(rows(&app.data["lists"]).len(), 73);
    assert_eq!(app.data["lists"][0]["id"], id);
    assert_eq!(app.data["lists"][0]["tracks"][1]["id"], 22);
    assert_eq!(app.data["lists"][1]["title"], "Edited");
}

fn repeated_local(app: &mut Luma, count: usize) {
    app.transfer_pick(true);
    let keys = vec![Value::from("one"); count];
    ok(
        app,
        "playlistImport",
        json!({"title":"Set","keys":keys,"skipped":0}),
    );
    while app.transfer.build.is_some() {
        app.transfer_build_tick();
    }
    assert_eq!(app.transfer.review.count(Filter::Ready), count);
}

#[test]
fn import_is_cancellable_between_frames_and_rejects_replaced_sources() {
    let mut app = fixture();
    repeated_local(&mut app, 2100);
    app.transfer_save(false);
    app.transfer_save(false);
    assert_eq!(app.transfer.busy(), Some(Phase::Check));
    assert!(app.transfer.commit.as_ref().unwrap().processed() <= 256);
    assert!(app.requests().is_empty());
    app.transfer_cancel();
    app.transfer_commit_step();
    assert!(app.transfer.busy().is_none());
    assert!(app.requests().is_empty());
    app.transfer_save(false);
    app.data["files"][0]["file"] = "replaced".into();
    app.transfer_commit_step();
    assert!(!app.transfer.error.is_empty());
    assert!(app.requests().is_empty());
    assert!(rows(&app.data["lists"]).is_empty());
}

#[test]
#[ignore = "large synthetic profile for the native transfer pipeline"]
fn local_transfer_100k_library_and_50k_duplicates() {
    let mut app = fixture();
    let files = app.data["files"].as_array_mut().unwrap();
    files.extend(
        (2..100_001).map(|i| json!({"id":format!("local-{i}"),"file":format!("other-{i}")})),
    );
    let start = Instant::now();
    repeated_local(&mut app, 50_000);
    let joined = start.elapsed();
    app.transfer_save(false);
    let mut steps = 1;
    while app.transfer.commit.is_some() {
        app.transfer_commit_step();
        steps += 1;
    }
    let prepared = start.elapsed() - joined;
    assert!(steps >= 50_000usize.div_ceil(256));
    worker(&mut app, "checkImport");
    let write = request(&mut app, "storageWrite");
    let list = &write.fields["lists"][0];
    assert_eq!(rows(&list["tracks"]).len(), 50_000);
    assert_eq!(list["tracks"][49_999]["file"], "one");
    assert_eq!(list["cover"], "private-art");
    app.receive(HostEvent::Result(write.id, Ok(true.into())));
    assert_eq!(app.nav.page, "list");
    eprintln!(
        "100k local + 50k duplicates, join {joined:?}, draft {prepared:?} in {steps} steps, total {:?}",
        start.elapsed()
    );
}
