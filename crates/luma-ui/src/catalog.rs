//! Native record pages. Navigation keys for local files and for service playlists are
//! intentionally distinct, even when two people have playlists with the same kind.
use crate::{
    Luma,
    discover::{glyph, pill, say},
    id_of, key,
    kit::*,
    millis, rows, string,
};
use eframe::egui::*;
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};
mod actions;
mod catalog_grid;
mod collections;
mod favorites;
mod local;
mod login;
mod network;
mod provider;
mod quality;
mod queue;
mod releases;
#[cfg(test)]
mod tests;
mod view;
mod worker;

#[derive(Default)]
pub(crate) struct State {
    library: local::Collection,
    login: login::Login,
    release: releases::Tracker,
    provider: provider::Session,
    network: network::Connectivity,
    quality: quality::Quality,
    favorites: favorites::Index,
    collections: collections::Collections,
    serial: u64,
    source_album: Option<Value>,
    album_edits: Option<std::sync::Weak<Value>>,
    pub(crate) row_source: Option<Value>,
    worker: worker::Worker,
    batch: Option<actions::Batch>,
    queue: Option<queue::Pending>,
}

fn service_number(id: &str) -> bool {
    (1..=18).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_digit())
}
fn service_id(id: &str) -> bool {
    service_number(id) || (id.len() == 36 && uuid::Uuid::parse_str(id).is_ok())
}

fn page_query(page: &str, target: &str, lists: &[Value]) -> Option<Value> {
    match page {
        "playlist" => {
            let (uid, id) = match target.split_once(':') {
                Some((uid, id)) => (uid.to_owned(), id),
                None => {
                    // Old links omitted the owner. Never guess between distinct owners.
                    let mut owners = lists
                        .iter()
                        .filter(|v| id_of(v) == target)
                        .map(|v| key(&v["uid"]));
                    let uid = owners.next()?;
                    if owners.any(|other| other != uid) {
                        return None;
                    }
                    (uid, target)
                }
            };
            (service_number(id) && service_number(&uid)).then(|| json!([id, uid]))
        }
        "album" | "artist" if service_number(target) => Some(json!([target, true])),
        "trackDetails" if service_id(target) => Some(json!([target])),
        _ => None,
    }
}

fn caption(kind: &str) -> &'static str {
    match kind {
        "artist" | "localArtist" => say("Артист", "Artist"),
        "album" | "localAlbum" => say("Альбом", "Album"),
        "playlist" | "list" => say("Плейлист", "Playlist"),
        "episode" => say("Выпуск", "Episode"),
        _ => say("Трек", "Track"),
    }
}

impl Luma {
    pub(crate) fn catalog_enter(&mut self) {
        self.catalog_state.serial = self.catalog_state.serial.wrapping_add(1);
        let serial = self.catalog_state.serial;
        self.catalog_state.library = Default::default();
        self.release_catalog_source();
        self.temp["catalogSection"] = json!("tracks");
        self.temp["catalogWave"] = Value::Null;
        self.temp["filterKey"] = Value::Null;
        self.temp["errors"]["collection"] = Value::Null;
        self.temp["retrieving"]["collection"] = Value::Null;
        let page = self.nav.page.clone();
        let target = self.nav.target.clone();
        if matches!(page.as_str(), "releases" | "localAlbum" | "localArtist") {
            return;
        }
        let Some(mut args) = page_query(&page, &target, rows(&self.remote["playlists"])) else {
            self.temp["errors"]["collection"] = json!(say(
                "Ссылка неполная. Откройте запись из поиска.",
                "Incomplete link. Open the item from search."
            ));
            return;
        };
        if page == "playlist" {
            self.prepare_saved_playlist(&mut args);
        }
        self.temp["retrieving"]["collection"] = json!(serial);
        self.call(&page.clone(), args, move |app, result| {
            if serial != app.catalog_state.serial
                || app.nav.page != page
                || app.nav.target != target
            {
                return;
            }
            app.temp["retrieving"]["collection"] = Value::Null;
            match result {
                Ok(mut data) if data["tracks"].is_array() => {
                    if page == "album" && app.data["albumEdits"][&target].is_object() {
                        let mut display = json!({"id":target});
                        app.apply_edited_album(&mut display);
                        if display["tracks"].is_array() {
                            app.catalog_state.source_album =
                                Some(std::mem::replace(&mut data, display));
                        }
                    }
                    if page == "playlist" && data["cached"] == true {
                        app.schedule_catalog_recovery();
                    }
                    app.remote["collection"] = data;
                }
                Ok(_) => {
                    app.temp["errors"]["collection"] = json!(say(
                        "Каталог вернул неполные данные.",
                        "Incomplete response from the catalog."
                    ))
                }
                Err(error) => app.temp["errors"]["collection"] = json!(error),
            }
        });
    }

    pub(crate) fn open_catalog_card(&mut self, item: &Value) {
        let page = string(&item["kind"]);
        let id = id_of(item);
        let (page, target) = match page {
            "playlist" => (page, format!("{}:{id}", key(&item["uid"]))),
            "artist" | "album" | "localArtist" | "localAlbum" | "list" | "trackDetails" => {
                (page, id)
            }
            "track" | "episode" if service_id(&id) => ("trackDetails", id),
            _ => return,
        };
        if !target.is_empty() {
            self.go(page, &target);
        }
    }

    pub(crate) fn open_track_collection(&mut self, track: &Value, artist: bool) {
        if let Some(item) = self.track_route(track, artist) {
            self.open_catalog_card(&item);
        } else {
            self.notice(say(
                "У записи нет этих метаданных.",
                "This recording has no matching metadata.",
            ));
        }
    }

    pub(crate) fn catalog_tick(&mut self) {
        if !self.ready {
            return;
        }
        self.tick_releases();
        self.tick_login();
        self.tick_catalog_network();
        self.tick_favorites();
        self.tick_catalog_queue();
        self.quality_tick();
        if matches!(
            self.nav.page.as_str(),
            "album" | "artist" | "playlist" | "trackDetails" | "localArtist" | "localAlbum"
        ) {
            self.tick_catalog_action();
        } else if self.remote["collection"].is_object() || self.catalog_state.batch.is_some() {
            self.release_catalog_source();
        }
        self.release_collections();
        if !matches!(
            self.nav.page.as_str(),
            "library" | "search" | "localAlbum" | "localArtist"
        ) {
            self.catalog_state.library.release();
        }
    }
}
