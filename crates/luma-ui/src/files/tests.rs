//! Synthetic host messages for the native file flows. No filesystem dialogs,
//! account credentials or live provider endpoints are used here.
use super::*;
use crate::{Event as HostEvent, Request, scene::Graphics};
use egui::{CentralPanel, Context, RawInput};

pub(super) fn fixture() -> Luma {
    let mut app = Luma::with_context(Context::default(), Graphics::default());
    app.nav.page = "tools".into();
    app.epoch = 42;
    app.ready = true;
    app.remote = json!({"account":{"uid":"18"},"copies":[]});
    app.data["files"] = json!([
        {"id":"local-one","file":"one","digest":"a".repeat(64),"title":"Winter","titleFromFile":false,"artist":"Polaris","album":"Cold","seconds":120.0,"format":"FLAC"},
        {"id":"local-two","file":"two","digest":"b".repeat(64),"title":"Cloud","titleFromFile":false,"artist":"Nova","album":"Cold","seconds":100,"format":"MP3"},
        {"id":"local-three","file":"three","digest":"c".repeat(64),"title":"Rain","titleFromFile":false,"artist":"Nova","album":"Cold","seconds":89,"format":"WAV"}
    ]);
    app.data["lists"] = json!([{"id":"test","title":"Sample","tracks":[app.data["files"][0],{"id":"44","albumId":"9","artist":"Nova","title":"Haze"}]}]);
    app.data["edits"] = json!({});
    app.data["choices"] = json!({});
    app.reindex();
    app
}
pub(super) fn request(app: &mut Luma, op: &str) -> Request {
    let all = app.requests();
    assert_eq!(
        all.iter().filter(|r| r.name == op).count(),
        1,
        "{op}, got {:?}",
        all.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    let req = all.into_iter().find(|r| r.name == op).unwrap();
    assert_eq!(req.epoch, 42);
    req
}
pub(super) fn ok(app: &mut Luma, op: &str, value: Value) {
    let req = request(app, op);
    app.receive(HostEvent::Result(req.id, Ok(value)));
}
#[test]
fn file_tool_history_restores_the_panel_but_never_carries_it_to_another_profile() {
    let mut app = fixture();
    app.file_page(Page::Health);
    app.navigate("home");
    app.history_go(false);
    assert_eq!(app.nav.page, "tools");
    assert_eq!(app.files.page, Page::Health);
    app.history_go(true);
    assert_eq!(app.nav.page, "home");
    app.install(&mut json!({"profile":{"epoch":43},"data":{}}))
        .unwrap();
    app.history_go(false);
    assert_eq!(app.nav.page, "home");
    assert_eq!(app.files.page, Page::Folders);
}

#[test]
fn sparse_and_legacy_tags_recover_the_correct_index_after_a_move() {
    let mut app = fixture();
    let mut records: Vec<_> = (0..100)
        .map(|n| json!({"id":format!("local-{n}"),"file":n.to_string()}))
        .collect();
    app.data["fileTags"] = json!({"9":{"patch":{"artist":"Nova"}}});
    app.data["fileMatches"] = json!({"entries":{"99":{"match":{"id":"15"}},"55":{"match":null}}});
    app.data["files"] = Value::Array(records.clone());
    app.reindex();
    app.file_overrides();
    assert_eq!(app.files.overrides, HashSet::from([9, 99]));
    records[9]["id"] = "legacy".into();
    records.swap(9, 45);
    app.data["files"] = Value::Array(records);
    app.reindex();
    app.file_overrides();
    assert_eq!(app.files.overrides, HashSet::from([45, 99]));
    app.data["fileTags"] = json!({});
    app.data["fileMatches"] = json!({});
    app.file_overrides();
    assert!(app.files.overrides.is_empty());
}
fn frame(app: &mut Luma, w: f32, settings: bool) -> f32 {
    let ctx = app.context.clone();
    let mut used = 0.;
    let out = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., w + 16., 1080.)),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(w);
                if settings {
                    app.files_settings(ui)
                } else {
                    app.files_view(ui)
                }
                used = ui.min_rect().width();
            });
        },
    );
    assert!(out.shapes.len() > 4);
    used
}

#[test]
fn muted_profile_filters_queries_and_keeps_corrections_private() {
    let mut app = fixture();
    let t = app.data["files"][0].clone();
    assert_eq!(display::query(&t).as_deref(), Some("Polaris Winter"));
    assert_eq!(
        display::revision(&t),
        format!(
            "[\"{}\",\"Winter\",false,\"Polaris\",\"Cold\",120,null,null,null]",
            "a".repeat(64)
        )
    );
    for suspect in [
        r"D:\Songs\Private.mp3",
        "https://invalid.example/test",
        "token ABCD",
        "private.mp3",
    ] {
        let mut v = t.clone();
        v["title"] = suspect.into();
        assert_eq!(display::query(&v), None);
    }
    let mut old = t.clone();
    old["titleFromFile"] = Value::Null;
    assert_eq!(display::query(&old), None);
    app.data["fileTags"] = json!({"one":{"digest":t["digest"],"patch":{"artist":"New","year":2024,"trackNumber":0,"genre":"unsafe"}}});
    app.file_overrides();
    let mut local = app.resolve(&t);
    assert_eq!(local["artist"], "New");
    assert_eq!(local["year"], 2024);
    assert!(local["trackNumber"].is_null() && local["genre"].is_null());
    assert_eq!(app.file_edited_indices().collect::<Vec<_>>(), [0]);
    let index = app.file_edited_indices().next().unwrap();
    assert_eq!(app.resolve(&app.data["files"][index])["artist"], "New");
    assert_eq!(app.data["files"][0], t);
    app.data["fileMatches"] = json!({"uid":"18","entries":{"one":{"revision":display::revision(&local),"match":{"id":"55","album":"Other","genre":"Jazz","cover":"https://avatars.yandex.net/get-music-content/123/key/%%"}}}});
    local = app.resolve(&t);
    assert_eq!(local["lyricCatalogId"], "55");
    assert_eq!(local["album"], "Cold");
    assert_eq!(local["genre"], "Jazz");
    assert_eq!(app.file_lyric_catalog(&t), "55");
    app.data["settings"]["privateMode"] = true.into();
    assert!(app.file_lyric_catalog(&local).is_null());
    app.data["settings"]["privateMode"] = false.into();
    app.remote["account"]["uid"] = "19".into();
    assert!(app.file_lyric_catalog(&local).is_null());
    app.data["fileTags"]["one"]["digest"] = "new".into();
    assert_eq!(app.resolve(&t)["artist"], "Polaris");
}

#[test]
fn picker_merges_against_current_library_without_replaying_duplicates() {
    let mut app = fixture();
    app.files_pick();
    app.files_pick();
    let req = request(&mut app, "pick");
    assert_eq!(req.args, json!(["files"]));
    let new = json!({"id":"local-4","file":"four","title":"Wind"});
    app.receive(HostEvent::Result(
        req.id,
        Ok(json!([new, app.data["files"][1], new])),
    ));
    assert_eq!(rows(&app.data["files"]).len(), 4);
    assert_eq!(app.data["files"][0], new);
    assert_eq!(app.file_index(&new), Some(0));
    assert!(app.storage.dirty.contains("files"));
}

#[test]
fn tag_reindex_ignores_stale_revisions_and_never_touches_manual_fields() {
    let mut app = fixture();
    app.data["files"][0]["year"] = 2024.into();
    app.file_page(Page::Reindex);
    let req = request(&mut app, "readCatalogTags");
    assert_eq!(req.args, json!([["one", "two", "three"]]));
    app.receive(HostEvent::Result(
        req.id,
        Ok(json!([
            {"title":"Wrong","albumArtist":"Group","year":1984,"discNumber":1},
            {"trackNumber":3},null
        ])),
    ));
    app.data["files"][1]["digest"] = "replaced".into();
    app.apply_reindex();
    let change = request(&mut app, "storageWrite");
    let rows = &change.args[0]["files"];
    assert_eq!(rows[0]["title"], "Winter");
    assert_eq!(rows[0]["albumArtist"], "Group");
    assert_eq!(rows[0]["year"], 2024);
    assert!(rows[1]["trackNumber"].is_null());
}

#[test]
fn cancelling_audit_discards_worker_completion_and_excludes_legacy_copies() {
    let mut app = fixture();
    app.data["lists"][0]["tracks"] =
        json!([{"file":"one"},{"file":"missing"},{"file":format!("cloud-{}","f".repeat(64))}]);
    app.file_page(Page::Audit);
    let req = request(&mut app, "offlineAvailability");
    assert_eq!(req.args[1], json!(["one", "two", "three", "missing"]));
    app.file_page(Page::Folders);
    let cancel = request(&mut app, "cancelAvailability");
    assert_eq!(cancel.args[0], req.args[0]);
    app.receive(HostEvent::Result(req.id, Ok(json!(["missing"]))));
    assert_eq!(app.files.page, Page::Folders);
    assert!(app.requests().is_empty());
}

#[test]
fn playlist_export_preserves_order_stamps_and_rechecks_snapshot() {
    let mut app = fixture();
    app.nav.page = "list".into();
    app.nav.target = "test".into();
    app.catalog_open();
    let request1 = request(&mut app, "catalogPreview");
    assert_eq!(request1.args[0], "Sample");
    assert!(request1.args[1][0]["digest"].is_null());
    let plan = json!({"ready":[1],"local":[0],"stamps":{"0":"revision"},"bytes":100});
    app.receive(HostEvent::Result(request1.id, Ok(plan.clone())));
    app.catalog_send();
    let export = request(&mut app, "upload");
    assert_eq!(rows(&export.args[1]).len(), 1);
    assert_eq!(export.args[1][0]["id"], "44");
    app.receive(HostEvent::Result(export.id, Ok(json!({"added":1}))));
    app.requests();
    app.nav.page = "list".into();
    app.nav.target = "test".into();
    app.catalog_open();
    ok(&mut app, "catalogPreview", plan);
    app.data["lists"][0]["title"] = "Changed".into();
    app.catalog_send();
    assert!(app.requests().is_empty());
}

#[test]
fn staying_after_a_failed_write_cannot_replay_an_earlier_profile_or_restore_request() {
    let mut app = fixture();
    app.changed("lists");
    app.switch_profile("chooseLocal", json!([3]));
    let save = request(&mut app, "storageWrite");
    app.receive(HostEvent::Result(save.id, Err("fixture".into())));
    assert_eq!(app.nav.modal, "save-error");
    app.stay_after_save_error();
    app.nav.modal.clear();
    app.requests();
    app.switch_profile("chooseLocal", json!([9]));
    app.storage.failed = None;
    app.tick_save();
    let retry = request(&mut app, "storageWrite");
    app.receive(HostEvent::Result(retry.id, Ok(true.into())));
    let switches = app
        .requests()
        .into_iter()
        .filter(|r| r.name == "chooseLocal")
        .map(|r| r.args)
        .collect::<Vec<_>>();
    assert_eq!(switches, [json!([9])]);
}

#[test]
fn backup_restore_is_fenced_until_previous_writes_finish() {
    let mut app = fixture();
    app.changed("lists");
    app.backup_command("backupPlaylists", json!({"id":"snapshot"}));
    ok(
        &mut app,
        "backupPlaylists",
        json!([{"id":"test","slot":"list:0001","count":1}]),
    );
    app.backup_command(
        "backupRestorePlaylist",
        json!({"id":"test","slot":"list:0001"}),
    );
    let save = request(&mut app, "storageWrite");
    assert!(app.ready);
    app.receive(HostEvent::Result(save.id, Ok(true.into())));
    let restore = request(&mut app, "backupRestorePlaylist");
    assert!(!app.ready && app.loading);
    assert_eq!(
        restore.args,
        json!([{"id":{"snapshot":"snapshot","slot":"list:0001","playlist":"test"}}])
    );
    app.receive(HostEvent::Result(
        restore.id,
        Ok(json!({"safety":"created"})),
    ));
    request(&mut app, "open");
}

#[test]
fn headless_file_pages_fit_compact_and_wide_windows() {
    let mut app = fixture();
    for english_mode in [false, true] {
        appearance(english_mode, true, false);
        for width in [320., 480., 780.] {
            for page in [
                Page::Folders,
                Page::Health,
                Page::Batch,
                Page::Edit,
                Page::Copies,
                Page::Reindex,
                Page::Audit,
            ] {
                app.file_page(page);
                let used = frame(&mut app, width, false);
                assert!(
                    used <= width + 1.,
                    "{page:?} expanded from {width} to {used}"
                );
            }
            let t = app.data["files"][0].clone();
            app.file_details(&t);
            assert!(frame(&mut app, width, false) <= width + 1.);
            let used = frame(&mut app, width, true);
            assert!(
                used <= width + 1.,
                "settings expanded from {width} to {used}, english={english_mode}"
            );
        }
    }
    appearance(false, true, false);
}
fn restart_profile(size: usize) -> Value {
    let n = size - 1;
    let active = json!({"id":format!("local-{n}"),"file":n.to_string(),"digest":"test","title":"Synthetic","artist":"Nova","seconds":230.});
    let widget: Value =
        serde_json::from_str(include_str!("../../../../examples/widget.json")).unwrap();
    let mut profile = json!({
        "firstLaunch":false,"profile":{"name":"Fixture","epoch":42,"deferred":true},
        "data":{
            "settings":{"releaseSeen":env!("CARGO_PKG_VERSION"),"sounds":false,"autoFileMetadata":false,
                        "homeWidgets":[{"enabled":true,"widget":widget}]},
            "homeLayout":{"order":["files","lists"],"hidden":["chart"],"start":"files"},
            "queue":[active,active],"position":1,"resume":{"id":active["id"],"time":15.5},
            "folders":["Synthetic"],"fileTags":{},"fileRules":[{"name":"Recent","rule":{"category":"tags"}}],
            "lists":[{"id":"set","title":"Set","folder":"Synthetic","tracks":[active,active],
                      "importProgress":{"source":"a".repeat(64),"slots":"+?+"}}]
        }
    });
    let mut files: Vec<_> = (0..n)
        .map(|i| json!({"id":format!("local-{i}"),"file":i.to_string()}))
        .collect();
    files.push(active);
    profile["data"]["files"] = Value::Array(files);
    profile["data"]["fileTags"][n.to_string()] =
        json!({"digest":"test","patch":{"artist":"Personal"}});
    profile
}

fn verify_restart(app: &mut Luma, size: usize) {
    let n = size - 1;
    assert!(app.ready);
    assert_eq!(app.nav.page, "files");
    assert_eq!(app.data["homeLayout"]["order"], json!(["files", "lists"]));
    assert_eq!(app.settings()["homeWidgets"][0]["enabled"], true);
    assert_eq!(app.data["fileRules"][0]["rule"]["category"], "tags");
    assert_eq!(app.data["lists"][0]["folder"], "Synthetic");
    assert_eq!(app.data["lists"][0]["importProgress"]["slots"], "+?+");
    assert_eq!(rows(&app.data["lists"][0]["tracks"]).len(), 2);
    assert_eq!(app.player.index, 1);
    assert_eq!(app.player.elapsed, 15.5);
    assert_eq!(app.player.active["artist"], "Personal");
    assert_eq!(app.data["files"][n]["artist"], "Nova");
    assert_eq!(app.data["lists"][0]["tracks"][0]["artist"], "Nova");
    assert_eq!(app.temp["filesIndex"][format!("local-{n}")], n);
    assert_eq!(app.file_edited_indices().collect::<Vec<_>>(), [n]);
    assert!(app.requests().iter().all(|r| !matches!(
        r.name.as_str(),
        "search" | "ownedFiles" | "yandexFiles" | "upload"
    )));
}

#[test]
fn older_profile_reopens_with_personal_tags_layout_widgets_and_duplicate_queue_slot() {
    let mut app = fixture();
    for size in [1, 32, 256] {
        let mut state = restart_profile(size);
        app.install(&mut state).unwrap();
        verify_restart(&mut app, size);
        let mut next = json!({"firstLaunch":false,"profile":{"name":"Other","epoch":43},"data":{"settings":{"releaseSeen":env!("CARGO_PKG_VERSION")}}});
        app.install(&mut next).unwrap();
        assert_eq!(app.nav.page, "home");
        assert!(app.settings()["homeWidgets"].is_null());
        assert!(app.file_edited_indices().next().is_none());
        assert!(rows(&app.data["lists"]).is_empty() && rows(&app.data["queue"]).is_empty());
    }
}

#[test]
fn prepared_index_is_transient_and_duplicate_ids_remain_compatible_when_adding_and_removing() {
    let mut app = fixture();
    let mut state = restart_profile(540);
    state["data"]["files"][3]["id"] = "local-0".into();
    state["filesIndex"] = Luma::prepare_file_index(&state["data"]["files"]);
    assert_eq!(state["filesIndex"]["local-0"], 3);
    app.install(&mut state).unwrap();
    assert!(app.data["filesIndex"].is_null());
    assert!(state["filesIndex"].is_null());
    assert_eq!(app.temp["filesIndex"]["local-0"], 3);
    assert!(app.file_index(&app.data["files"][0]).is_none());
    assert_eq!(app.file_index(&app.data["files"][3]), Some(3));
    app.requests();
    app.files_pick();
    ok(
        &mut app,
        "pick",
        json!([{"id":"local-new","file":"new"},{"id":"local-0","file":"other"}]),
    );
    assert_eq!(rows(&app.data["files"]).len(), 541);
    assert_eq!(app.temp["filesIndex"]["local-0"], 4);
    let removed = app.data["files"].as_array_mut().unwrap().remove(4);
    app.shift_file_slots(0, Some((id_of(&removed), 4)));
    assert_eq!(app.temp["filesIndex"]["local-0"], 1);
    assert_eq!(
        app.temp["filesIndex"],
        Luma::prepare_file_index(&app.data["files"])
    );
    app.after_save(|_| {});
    let save = request(&mut app, "storageWrite");
    assert!(save.args[0].get("filesIndex").is_none());
    assert!(!save.fields.contains_key("filesIndex"));
    assert_eq!(rows(&save.fields["files"]).len(), 540);
}

#[test]
#[ignore = "explicit timing of native state installation and picker updates"]
fn cold_profile_and_single_addition_on_100k_files() {
    let size = 100_001;
    let mut app = fixture();
    let mut state = restart_profile(size);
    let start = Instant::now();
    state["filesIndex"] = Luma::prepare_file_index(&state["data"]["files"]);
    let worker = start.elapsed();
    let start = Instant::now();
    app.install(&mut state).unwrap();
    let loaded = start.elapsed();
    verify_restart(&mut app, size);

    let new = json!({"id":"local-extra","file":"extra","title":"Extra"});
    app.files_pick();
    let pick = request(&mut app, "pick");
    let start = Instant::now();
    app.receive(HostEvent::Result(pick.id, Ok(json!([new, new]))));
    let added = start.elapsed();
    assert_eq!(app.temp["filesIndex"]["local-extra"], 0);
    assert_eq!(app.temp["filesIndex"]["local-0"], 1);
    assert_eq!(app.temp["filesIndex"]["local-100000"], size);
    assert_eq!(app.file_edited_indices().collect::<Vec<_>>(), [size]);
    app.requests();
    app.files_pick();
    let pick = request(&mut app, "pick");
    let start = Instant::now();
    app.receive(HostEvent::Result(pick.id, Ok(json!([new]))));
    let duplicate = start.elapsed();
    assert_eq!(rows(&app.data["files"]).len(), size + 1);
    eprintln!(
        "100k worker {worker:?}, profile install {loaded:?}, prepend {added:?}, duplicate {duplicate:?}"
    );
}
