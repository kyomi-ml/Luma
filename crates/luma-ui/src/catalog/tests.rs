use super::*;
#[test]
fn playlist_targets_include_the_owner() {
    let lists = json!([{"id":"54","uid":"8"},{"id":"54","uid":"9"}]);
    assert!(page_query("playlist", "54", rows(&lists)).is_none());
    assert_eq!(
        page_query("playlist", "8:54", rows(&lists)),
        Some(json!(["54", "8"]))
    );
    assert_eq!(
        page_query("playlist", "54", &rows(&lists)[..1]),
        Some(json!(["54", "8"]))
    );
    for invalid in ["54:", "7:file", "7:8:9", "artist:private", ""] {
        assert!(page_query("playlist", invalid, &[]).is_none());
    }
    assert!(page_query("artist", "artist:private", &[]).is_none());
    let uploaded = "38046490-e73f-11ed-929a-0242ac120002";
    assert_eq!(
        page_query("trackDetails", uploaded, &[]),
        Some(json!([uploaded]))
    );
    for kind in ["artist", "album", "playlist"] {
        assert!(page_query(kind, uploaded, &[]).is_none());
    }
    assert!(page_query("playlist", &format!("{uploaded}:12"), &[]).is_none());
}

use crate::{Event as HostEvent, Request, scene::Graphics};
pub(super) fn fixture() -> Luma {
    let mut app = Luma::with_context(Context::default(), Graphics::default());
    app.nav.page = "home".into();
    app.profile = json!({"name":"Synthetic"});
    app.data["settings"] = json!({"quality":"best"});
    app.data["files"] = json!([
        {"id":"local-0","file":"a","artist":"Артист 2","album":"A","albumArtist":"Группа","trackNumber":2,"year":2024,"title":"B","seconds":92},
        {"id":"local-1","file":"b","artist":"Артист 2","album":"A","albumArtist":"Группа","trackNumber":1,"year":2024,"title":"A","seconds":80},
        {"id":"local-2","file":"c","artist":"Артист 10","album":"B","compilation":true,"title":"C","seconds":102},
        {"id":"local-3","file":"d","artist":"Локальный файл","title":"D","seconds":10},
    ]);
    app.data["likes"] = json!([]);
    app.data["lists"] = json!([{"id":"local","title":"Мой тест","tracks":[app.data["files"][2]]}]);
    app.data["queue"] = json!([]);
    app.data["news"] = json!([]);
    app.data["following"] = json!({});
    app.reindex();
    app
}
pub(super) fn take(app: &mut Luma, name: &str) -> Request {
    app.requests()
        .into_iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("missing {name}"))
}
pub(super) fn ok(app: &mut Luma, id: u64, v: Value) {
    app.receive(HostEvent::Result(id, Ok(v)))
}
pub(super) fn frame(app: &mut Luma, width: f32, events: Vec<eframe::egui::Event>) -> f32 {
    let ctx = app.context.clone();
    let mut used = 0.;
    let output = ctx.run(
        RawInput {
            screen_rect: Some(rect(0., 0., width + 16., 696.)),
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(width);
                match app.nav.page.as_str() {
                    "library" => app.catalog_library(ui, app.temp["libraryTab"] == "artists"),
                    "search" => {
                        if !app.catalog_search_cards(ui) {
                            message(ui, "Треки");
                        }
                    }
                    "likes" => app.catalog_likes(ui),
                    _ => app.catalog_view(ui),
                }
                used = ui.min_rect().width();
            });
        },
    );
    assert!(output.shapes.len() > 1);
    used
}
fn service_item(kind: &str) -> Value {
    json!({
        "kind":kind,"id":"1","title":"Синтетическая запись с заведомо длинным названием в карточке", "verified":true,"bio":"Биография",
        "artist":"Аноним","artistId":19,"year":2023,"tracks":[{"id":"32","artistId":19,"artist":"Аноним","albumId":1,"album":"Тест","title":"Демо","seconds":123,"explicit":true}],
        "albums":[{"kind":"album","id":"14","title":"Сборник","artist":"Синтетика"}],"artists":[{"id":"7","kind":"artist","title":"Соседний артист"}],
    })
}

#[test]
fn route_payload_and_late_reply_cannot_override_new_page() {
    let mut app = fixture();
    app.open_catalog_card(&json!({"kind":"playlist","uid":22,"id":6}));
    assert_eq!(app.nav.target, "22:6");
    let list = take(&mut app, "playlist");
    assert_eq!(list.args, json!(["6", "22"]));
    app.open_catalog_card(&json!({"kind":"artist","id":"3"}));
    let artist = take(&mut app, "artist");
    assert_eq!(artist.args, json!(["3", true]));
    ok(&mut app, artist.id, json!({"title":"Fresh","tracks":[]}));
    ok(&mut app, list.id, json!({"title":"Stale","tracks":[]}));
    assert_eq!(app.remote["collection"]["title"], "Fresh");
    app.go("trackDetails", "8");
    let track = take(&mut app, "trackDetails");
    assert_eq!(track.args, json!(["8"]));
    ok(&mut app, track.id, json!({"incomplete":true}));
    assert!(app.temp["errors"]["collection"].is_string());
    app.catalog_enter();
    let retry = take(&mut app, "trackDetails");
    ok(&mut app, retry.id, service_item("trackDetails"));
    assert_eq!(app.collection()[0]["id"], "32");
    assert!(app.temp["errors"]["collection"].is_null());
}

#[test]
fn local_navigation_uses_current_tags_and_file_ids_stay_local() {
    let mut app = fixture();
    let stale =
        json!({"id":"local-0","artist":"Wrong","album":"Old","albumId":"65","artistId":"88"});
    app.open_track_collection(&stale, false);
    assert_eq!(app.nav.target, r#"album:["a","группа",2024]"#);
    frame(&mut app, 680., vec![]);
    assert_eq!(app.collection()[0]["id"], "local-1");
    assert_eq!(app.collection()[1]["id"], "local-0");
    let album = app.remote["collection"].clone();
    app.open_track_collection(&album, true);
    assert_eq!(app.nav.target, "artist:группа");
    frame(&mut app, 680., vec![]);
    assert_eq!(rows(app.collection()).len(), 2);
    assert_eq!(app.remote["collection"]["albums"][0]["id"], album["id"]);
    app.open_track_collection(&stale, true);
    assert_eq!(app.nav.target, "artist:артист 2");
    frame(&mut app, 680., vec![]);
    assert_eq!(rows(app.collection()).len(), 2);
    assert!(!app.requests().iter().any(|r| matches!(
        r.name.as_str(),
        "artist" | "album" | "playlist" | "trackDetails"
    )));
}

#[test]
fn album_customization_does_not_replace_catalog_source() {
    let mut app = fixture();
    let record = service_item("album");
    app.data["albumEdits"] = json!({"1":{"id":"1","title":"Edit","tracks":[{"id":"2"}]}});
    app.go("album", "1");
    let req = take(&mut app, "album");
    ok(&mut app, req.id, record.clone());
    frame(&mut app, 640., vec![]);
    assert_eq!(app.remote["collection"]["title"], "Edit");
    assert_eq!(app.catalog_state.source_album.as_ref(), Some(&record));
    app.data["albumEdits"] = json!({});
    frame(&mut app, 640., vec![]);
    assert_eq!(app.remote["collection"], record);
    assert!(app.catalog_state.source_album.is_none());
}

#[test]
fn headless_catalog_widths_and_language_switches() {
    for page in [
        "artist",
        "album",
        "playlist",
        "trackDetails",
        "releases",
        "library",
        "likes",
        "search",
    ] {
        for en in [false, true] {
            crate::kit::appearance(en, true, false);
            for width in [390., 615., 1090.] {
                let mut app = fixture();
                app.nav.page = page.to_owned();
                app.nav.target = "1".into();
                app.remote["collection"] = service_item(page);
                app.data["following"] = json!({"1":{"title":"First","known":[]}});
                app.data["news"] =
                    json!([{"id":"1","kind":"album","title":"Release","releaseDate":"2024-12-01"}]);
                app.remote["search"] = json!({"albums":[{"title":"Test","id":"3","kind":"album"}],"episodes":[{"id":"41","title":"Episode"}]});
                for mode in [
                    "tracks",
                    "albums",
                    "artists",
                    "bio",
                    "playlists",
                    "episodes",
                ] {
                    app.temp["catalogSection"] = json!(mode);
                    app.temp["catalogSearchTab"] = json!(mode);
                    app.temp["libraryTab"] = json!(mode);
                    let used = frame(&mut app, width, vec![]);
                    assert!(
                        used <= width + 3.,
                        "page {page}/{mode} en={en}, {used} > {width}"
                    );
                }
            }
        }
    }
}

#[test]
fn private_search_never_shows_old_provider_cards() {
    let mut app = fixture();
    app.nav.page = "search".into();
    app.nav.query = "Артист".into();
    app.temp["queryLocal"] = json!(true);
    app.temp["catalogSearchTab"] = json!("artists");
    app.remote["search"] = json!({"artists":[{"id":"1","title":"Online"}]});
    frame(&mut app, 790., vec![]);
    let titles = app
        .catalog_state
        .library
        .cards
        .iter()
        .map(|c| c.as_json()["title"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        titles,
        json!(["Артист 2", "Артист 10"]).as_array().unwrap().clone()
    );
    assert!(app.requests().is_empty());
}

#[test]
fn auto_and_manual_catalog_merge_with_both_playlist_owners() {
    let mut app = fixture();
    app.nav.page = "search".into();
    app.nav.query = "тест".to_owned();
    app.temp["catalogSearchTab"] = json!("playlists");
    app.remote["search"] = json!({"playlists":[{"uid":22,"id":"3","title":"A"},{"uid":23,"id":"3","title":"B"},{"uid":22,"id":"3","title":"A"}]});
    frame(&mut app, 780., vec![]);
    let cards = &app.catalog_state.library.cards;
    assert_eq!(cards.len(), 3);
    assert_eq!(cards[0].as_json()["kind"], "list");
    assert_eq!(cards[1].as_json()["uid"], "22");
    assert_eq!(cards[2].as_json()["uid"], "23");
}
