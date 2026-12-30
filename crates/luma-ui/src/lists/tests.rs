use super::*;

#[test]
fn repeated_tracks_highlight_the_matching_occurrence_after_filtering() {
    let source = json!([{"id":"a","title":"A"},{"id":"b","title":"B"},{"id":"a","title":"A"}]);
    let tracks = rows(&source);
    let mut table = Table::build(tracks, &[], &[], false);
    table.filter("a");
    table.advance(&fixture(), tracks, &[], std::time::Instant::now());
    assert_eq!(table.playing(tracks, &[], tracks, 2), Some(1));
    assert_eq!(table.playing(tracks, &[], tracks, 1), None);
    let (result, index) = table.playable_rows(tracks, &[], Some(1));
    assert_eq!(result.len(), 2);
    assert_eq!(index, 1);
    assert_eq!(table.playing(tracks, &[], &result, index), Some(1));
}
use crate::{Event as HostEvent, Request, scene::Graphics};
use egui::{CentralPanel, Context, Event, Modifiers, PointerButton, RawInput, pos2};

pub(super) fn fixture() -> Luma {
    let mut app = Luma::with_context(Context::default(), Graphics::default());
    app.nav.page = "library".into();
    app.epoch = 42;
    app.ready = true;
    app.remote = json!({"account":{"uid":"7"},"copies":[]});
    app.profile = json!({"owner":1,"epoch":42,"shared":[
        {"id":"same","owner":2,"title":"Mix","by":"Polaris","tracks":[{"id":"7","title":"Rain"}]},
        {"id":"same","owner":3,"title":"Sky","by":"Nova","tracks":[{"id":"8","title":"Shine"}]}
    ]});
    app.data["folders"] = json!(["Winter"]);
    app.data["files"] = json!([{"id":"local-1","file":"one","digest":"a".repeat(64),"title":"Dawn","artist":"Nova"}]);
    app.data["lists"] = json!([{"id":"local","title":"My list","kind":"list","folder":"Winter","shared":false,
       "pinned":false,"cover":"custom","importProgress":{"v":1},"tracks":[{"id":"3","title":"Rain"},{"id":"5","title":"Dawn"},{"id":"3","title":"Rain 2"}]}]);
    app.data["queue"] = app.data["lists"][0]["tracks"].clone();
    app.data["rules"] = json!([{"name":"Sky","rule":{"term":"Sky"}}]);
    app.reindex();
    app
}
pub(super) fn req(app: &mut Luma, name: &str) -> Request {
    let all = app.requests();
    assert_eq!(
        all.iter().filter(|r| r.name == name).count(),
        1,
        "expected one {name}, got {:?}",
        all.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    let request = all.into_iter().find(|r| r.name == name).unwrap();
    assert_eq!(request.epoch, 42);
    request
}

#[test]
fn shared_access_is_scoped_to_owner_and_latest_profile_reply() {
    let mut app = fixture();
    let first = shared_key(&app.profile["shared"][0]);
    let second = shared_key(&app.profile["shared"][1]);
    assert_ne!(first, second);
    app.go("shared", &first);
    let req1 = req(&mut app, "profileInfo");
    app.go("shared", &second);
    let req2 = req(&mut app, "profileInfo");
    assert!(app.playlist_rows().is_empty());
    app.receive(HostEvent::Result(req1.id, Ok(app.profile.clone())));
    assert!(app.playlist_rows().is_empty());
    app.receive(HostEvent::Result(req2.id, Ok(app.profile.clone())));
    assert_eq!(app.playlist_rows()[0]["id"], "8");
    app.lists_enter();
    let req3 = req(&mut app, "profileInfo");
    let mut removed = app.profile.clone();
    removed["shared"].as_array_mut().unwrap().remove(1);
    app.receive(HostEvent::Result(req3.id, Ok(removed)));
    assert!(app.playlist_rows().is_empty());
    assert!(app.lists.shared == Access::Closed);
    assert_eq!(app.profile["shared"][0]["owner"], 2);
    app.lists_enter();
    let req4 = req(&mut app, "profileInfo");
    app.receive(HostEvent::Result(
        req4.id,
        Ok(json!({"owner":99,"epoch":42,"shared":[]})),
    ));
    assert!(app.lists.shared == Access::Error);
    assert_eq!(app.profile["shared"][0]["owner"], 2);
}

#[test]
fn inaccessible_private_copies_are_skipped_in_listening_and_copying() {
    let app = fixture();
    let tracks = json!([
        {"id":"private","file":format!("cloud-{}","b".repeat(64))},
        {"id":"public","file":format!("cloud-{}","a".repeat(64))},
        {"id":"broken","file":"cloud-fake"},
        {"id":"own","file":format!("cloud-{}","c".repeat(64))},
        {"id":"catalog"}
    ]);
    let copies =
        json!([{"id":"b".repeat(64),"localOnly":true},{"id":"c".repeat(64)},{"id":"fake"}]);
    let files = rows(&app.data["files"]);
    let table = Table::build(rows(&tracks), files, rows(&copies), true);
    let (listen, index) = table.playable_rows(rows(&tracks), files, Some(3));
    assert_eq!(index, 1);
    assert_eq!(table.unavailable, 2);
    assert_eq!(
        listen.iter().map(id_of).collect::<Vec<_>>(),
        ["local-1", "own", "catalog"]
    );
    assert_eq!(listen[0]["file"], "one");
    assert_eq!(tracks[1]["id"], "public");
}

#[test]
fn create_waits_for_durable_storage_and_does_not_redirect_after_navigation() {
    let mut app = fixture();
    app.lists.folder = "Winter".into();
    assert!(app.create_playlist("   Draft  ", vec![app.data["files"][0].clone()]));
    let request = req(&mut app, "storageWrite");
    let list = &request.args[0]["lists"][0];
    assert_eq!(list["title"], "Draft");
    assert_eq!(list["folder"], "Winter");
    assert_eq!(list["shared"], false);
    assert_eq!(app.nav.page, "library");
    app.receive(HostEvent::Result(request.id, Ok(true.into())));
    assert_eq!(app.nav.page, "list");
    assert_eq!(app.nav.target, id_of(list));
    assert!(app.create_playlist("Another", vec![]));
    let request = req(&mut app, "storageWrite");
    app.navigate("home");
    app.receive(HostEvent::Result(request.id, Ok(true.into())));
    assert_eq!(app.nav.page, "home");
}

#[test]
fn append_preserves_duplicates_import_state_and_manual_cover_and_removes_only_selected_slots() {
    let mut app = fixture();
    let track = app.data["lists"][0]["tracks"][0].clone();
    assert!(app.append_playlist("local", vec![track.clone(), track]));
    let request = req(&mut app, "storageWrite");
    let list = &request.args[0]["lists"][0];
    assert_eq!(rows(&list["tracks"]).len(), 5);
    assert_eq!(list["cover"], "custom");
    assert_eq!(list["importProgress"]["v"], 1);
    app.receive(HostEvent::Result(request.id, Ok(true.into())));
    let version = app.lists_version();
    assert!(!app.remove_playlist_slots("local", &BTreeSet::from([1, 5]), version));
    assert!(!app.remove_playlist_slots("local", &BTreeSet::from([0]), version + 1));
    assert_eq!(rows(&app.data["lists"][0]["tracks"]).len(), 5);
    assert!(app.remove_playlist_slots("local", &BTreeSet::from([0, 4]), version));
    let patch = req(&mut app, "storageWrite");
    let new = rows(&patch.args[0]["lists"][0]["tracks"]);
    assert_eq!(
        new.iter().map(|t| string(&t["title"])).collect::<Vec<_>>(),
        ["Dawn", "Rain 2", "Rain"]
    );
    assert_eq!(rows(&app.data["queue"]).len(), 3);
}

fn frame(app: &mut Luma, w: f32, h: f32, events: Vec<Event>) -> f32 {
    let ctx = app.context.clone();
    let mut used = 0.;
    let out = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., w + 16., h)),
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(w);
                match app.nav.page.as_str() {
                    "library" => {
                        ScrollArea::vertical().show(ui, |ui| app.library_lists(ui));
                    }
                    "list" | "shared" => app.playlist_view(ui),
                    _ => {}
                }
                used = ui.min_rect().width();
            });
            if !app.nav.modal.is_empty() {
                app.dialog(ctx);
            }
        },
    );
    assert!(out.shapes.len() > 4);
    used
}

#[test]
fn glass_controls_fit_compact_and_wide_views_and_can_open_the_create_dialog() {
    for english_mode in [false, true] {
        appearance(english_mode, true, false);
        for width in [320., 460., 820.] {
            let mut app = fixture();
            let used = frame(&mut app, width, 760., vec![]);
            assert!(used <= width + 1., "library expanded {width} to {used}");
            let pos = pos2(45., 26.);
            for pressed in [true, false] {
                frame(
                    &mut app,
                    width,
                    760.,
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
            assert_eq!(app.nav.modal, "create");
            app.modal("");
            app.go("list", "local");
            let used = frame(&mut app, width, 760., vec![]);
            assert!(used <= width + 1., "playlist expanded {width} to {used}");
            app.nav.filter = "rain".into();
            app.player.index = 2;
            app.player.active = app.data["queue"][2].clone();
            frame(&mut app, width, 760., vec![]);
            assert_eq!(app.lists.table.active, Some(1));
            for mode in [edit::Mode::Edit, edit::Mode::Share, edit::Mode::Delete] {
                app.playlist_edit_mode("local", mode);
                for _ in 0..2 {
                    frame(&mut app, width, 560., vec![]);
                }
                app.modal("");
            }
        }
    }
    appearance(false, true, false);
}
#[test]
fn filtering_follows_personal_titles_without_rewriting_duplicate_slots() {
    let mut app = fixture();
    app.go("list", "local");
    app.nav.filter = "renamed".into();
    app.playlist_table();
    assert!(app.lists.table.shown.is_empty());
    app.data["trackAppearance"] = json!({"3":{"title":"Renamed","track":{"id":"3"}}});
    app.changed("trackAppearance");
    let expected = vec![Entry::Track(0), Entry::Track(2)];
    app.playlist_table();
    assert_eq!(app.lists.table.shown, expected);
    app.lists_enter();
    app.playlist_table();
    assert_eq!(app.lists.table.shown, expected);
    assert_eq!(app.playlist_entry(1).unwrap()["title"], "Rain 2");
    app.data["trackAppearance"] = json!({});
    app.changed("trackAppearance");
    app.playlist_table();
    assert!(app.lists.table.shown.is_empty());
    app.nav.filter = "rain".into();
    app.playlist_table();
    assert_eq!(app.lists.table.shown, expected);
}

#[test]
fn a_large_filter_yields_and_replaces_outdated_results_before_bulk_operations() {
    let app = fixture();
    let mut tracks = vec![Value::Null; 100_001];
    tracks[0] = json!({"id":"1","title":"Rain"});
    tracks[100_000] = json!({"id":"2","title":"Dawn"});
    let mut table = Table::build(&tracks, &[], &[], false);
    table.filter("rain");
    table.advance(&app, &tracks, &[], std::time::Instant::now());
    assert_eq!(table.cursor, 64);
    assert!(table.pending());
    assert_eq!(table.shown, vec![Entry::Track(0)]);
    table.filter("dawn");
    assert!(table.shown.is_empty());
    while table.pending() {
        table.advance(
            &app,
            &tracks,
            &[],
            std::time::Instant::now() + std::time::Duration::from_millis(2),
        );
    }
    assert_eq!(table.shown, vec![Entry::Track(100_000)]);
    assert_eq!(table.playable, 1);
    table.filter("");
    assert!(!table.pending());
    assert_eq!(table.shown.len(), 100_001);
}
