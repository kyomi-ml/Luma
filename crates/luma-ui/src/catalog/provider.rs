//! Library refresh is scoped to the account that started it. Confirmed edits
//! made while a read is in flight always win over that read.
use super::*;

#[derive(Default)]
pub(super) struct Session {
    owner: String,
    ticket: Option<String>,
    changes: Vec<(Value, bool)>,
    writes: std::collections::HashMap<String, u64>,
    latest: u64,
    pub(super) pending: Vec<(Value, bool)>,
    failed: Option<(Value, bool)>,
    list_request: u64,
    partial: bool,
    pub(super) revision: u64,
}

pub(super) fn merge_favorites(
    remote: Vec<Value>,
    local: &[Value],
    changes: &[(Value, bool)],
    oldest: bool,
) -> Vec<Value> {
    let mut keys = HashSet::with_capacity(remote.len() + local.len());
    let mut result = Vec::with_capacity(remote.len() + local.len());
    for (row, add) in changes.iter().rev() {
        let id = id_of(row);
        if !id.is_empty() && keys.insert(id) && *add {
            result.push(row.clone());
        }
    }
    let first = result.len();
    for row in remote {
        let id = id_of(&row);
        if !id.is_empty() && keys.insert(id) {
            result.push(row);
        }
    }
    let mut sort = false;
    for row in local {
        let id = id_of(row);
        if id.is_empty() || !keys.insert(id) {
            continue;
        }
        sort |= row["likedAt"].is_i64();
        result.push(row.clone());
    }
    if sort {
        result[first..]
            .sort_by_key(|row| std::cmp::Reverse(row["likedAt"].as_i64().unwrap_or_default()));
    }
    if oldest {
        result.reverse()
    }
    result
}

fn playlist_keys(row: &Value) -> (String, String) {
    (key(&row["uid"]), id_of(row))
}

impl Luma {
    /// Keep a manual file replacement local. A favorite of the original
    /// catalog recording is identified by its service ID, never by file path.
    fn favorite_source(&self, mut track: Value) -> Value {
        let id = id_of(&track);
        if let Some(i) = self.temp["filesIndex"][&id].as_u64()
            && let Some(local) = rows(&self.data["files"]).get(i as usize)
            && local["id"] == track["id"]
            && local["file"] == track["file"]
        {
            return local.clone();
        }
        if track["changed"] == true && service_id(&id) {
            if let Some(source) = rows(&self.data["queue"]).get(self.player.index)
                && source["id"] == track["id"]
                && !source["file"].is_string()
            {
                return source.clone();
            }
            if let Some(source) = self
                .catalog_state
                .row_source
                .as_ref()
                .filter(|v| v["id"] == track["id"])
            {
                return source.clone();
            }
            if track["file"].is_string()
                && track["file"] == self.data["edits"][&id]["file"]
                && let Some(fields) = track.as_object_mut()
            {
                for field in [
                    "file", "digest", "analysis", "changed", "pinned", "lyrics", "audio",
                ] {
                    fields.remove(field);
                }
            }
        }
        track
    }

    pub(crate) fn submit_favorite(&mut self, track: Value) {
        let id = id_of(&track);
        if id.is_empty() || self.catalog_state.provider.writes.contains_key(&id) {
            return;
        }
        let add = !self.catalog_liked(&track);
        let mut track = self.favorite_source(track);
        let owner = key(&self.remote["account"]["uid"]);
        let provider = !owner.is_empty() && !track["file"].is_string() && service_id(&id);
        self.cue(if add {
            "favorite_add"
        } else {
            "favorite_remove"
        });
        track["likedAt"] = json!(millis());
        let session = &mut self.catalog_state.provider;
        session.latest = session.latest.wrapping_add(1);
        session.failed = None;
        let write = session.latest;
        if !provider {
            self.catalog_like_changed(&track, add, false, true);
            return;
        }
        if self.remote["account"]["offline"] == true {
            self.catalog_like_failed(
                &track,
                add,
                say(
                    "Войдите в Яндекс, чтобы обновить любимые треки.",
                    "Sign in to Yandex to update your favorites.",
                )
                .into(),
            );
            return;
        }
        session.writes.insert(id.clone(), write);
        session.pending.push((track.clone(), add));
        self.temp["pendingLikes"][&id] = json!(add);
        self.pending_favorites_changed();
        self.call("like", json!([track["id"], add]), move |app, response| {
            let session = &mut app.catalog_state.provider;
            if session.writes.get(&id) != Some(&write)
                || key(&app.remote["account"]["uid"]) != owner
            {
                return;
            }
            session.writes.remove(&id);
            session.pending.retain(|(row, _)| row["id"] != track["id"]);
            let newest = session.latest == write;
            if let Some(obj) = app.temp["pendingLikes"].as_object_mut() {
                obj.remove(&id);
            }
            match response {
                Ok(_) => app.catalog_like_changed(&track, add, true, newest),
                Err(error) => {
                    app.pending_favorites_changed();
                    if newest {
                        app.catalog_like_failed(&track, add, error);
                    }
                }
            }
        });
    }

    fn pending_favorites_changed(&mut self) {
        if self.nav.page == "likes" && self.small_favorites() {
            self.catalog_favorite_view();
        }
    }

    pub(super) fn likes_changed(&mut self) {
        self.catalog_state.provider.revision = self.catalog_state.provider.revision.wrapping_add(1);
        self.temp["discoveryRevision"] = json!(
            self.temp["discoveryRevision"]
                .as_u64()
                .unwrap_or_default()
                .wrapping_add(1)
        );
        if self.nav.page == "likes"
            || (self.nav.page == "library"
                && matches!(string(&self.temp["libraryTab"]), "liked" | "tracks"))
        {
            self.catalog_favorite_view();
        } else {
            self.catalog_state.favorites.current = false;
            self.temp["likes"] = Value::Null;
        }
    }

    fn catalog_like_changed(&mut self, track: &Value, add: bool, provider: bool, newest: bool) {
        let session = &mut self.catalog_state.provider;
        if provider && session.ticket.is_some() {
            session.changes.retain(|(t, _)| t["id"] != track["id"]);
            session.changes.push((track.clone(), add));
        }
        self.favorite_changed(track, add, provider);
        self.likes_changed();
        if !newest {
            return;
        }
        self.catalog_state.provider.failed = None;
        self.notice(if add {
            say("Добавлено в «Мне нравится»", "Added to favorites")
        } else {
            say("Убрано из «Мне нравится»", "Removed from favorites")
        });
    }

    pub(crate) fn catalog_like_failed(&mut self, track: &Value, add: bool, error: String) {
        self.catalog_state.provider.failed = Some((track.clone(), add));
        self.notice(error);
    }

    fn cancel_favorites(&mut self) {
        if let Some(ticket) = self.catalog_state.provider.ticket.take() {
            self.fire("cancelFavorites", json!([ticket]));
        }
        self.catalog_state.provider.changes.clear();
        self.cancel_incoming_favorites();
        self.temp["retrieving"]["favorites"] = Value::Null;
    }
    pub(crate) fn refresh_yandex_library(&mut self) {
        self.cancel_favorites();
        let owner = key(&self.remote["account"]["uid"]);
        if self.catalog_state.provider.owner != owner {
            let replace = !self.catalog_state.provider.owner.is_empty();
            self.catalog_state.provider.owner = owner.clone();
            self.catalog_state.provider.writes.clear();
            self.catalog_state.provider.pending.clear();
            self.temp["pendingLikes"] = Value::Null;
            self.catalog_state.provider.failed = None;
            self.catalog_state.provider.partial = false;
            self.temp["errors"]["favorites"] = Value::Null;
            self.temp["errors"]["playlists"] = Value::Null;
            if replace {
                self.remote["formats"] = Value::Null;
                self.remote["verifiedFormats"] = Value::Null;
                let old = self.remote["favorites"].take();
                let index = std::mem::take(&mut self.catalog_state.favorites);
                self.catalog_state
                    .worker
                    .retire(rows(&old).len(), (index, old));
                self.remote["playlists"] = Value::Null;
                self.likes_changed();
            }
        }
        if owner.is_empty() || self.remote["account"]["offline"] == true {
            let provider = &mut self.catalog_state.provider;
            provider.list_request = provider.list_request.wrapping_add(1);
            self.temp["retrieving"]["playlists"] = Value::Null;
            return;
        }
        self.refresh_catalog_lists();
        let ticket = uuid::Uuid::new_v4().to_string();
        self.catalog_state.provider.ticket = Some(ticket.clone());
        self.temp["retrieving"]["favorites"] = json!(ticket);
        self.temp["errors"]["favorites"] = Value::Null;
        self.call("favorites", json!([ticket]), move |app, result| {
            let session = &mut app.catalog_state.provider;
            if session.ticket.as_deref() != Some(&ticket)
                || key(&app.remote["account"]["uid"]) != owner
            {
                return;
            }
            match result {
                Ok(Value::Array(rows)) => {
                    app.start_incoming_favorites(rows);
                    return;
                }
                Ok(_) => {
                    app.temp["errors"]["favorites"] = json!(say(
                        "Неполный ответ Яндекс Музыки",
                        "Incomplete response from Yandex Music"
                    ))
                }
                Err(error) => app.temp["errors"]["favorites"] = json!(error),
            }
            session.ticket = None;
            session.changes.clear();
            app.temp["retrieving"]["favorites"] = Value::Null;
        });
    }

    pub(super) fn finish_favorites(&mut self) -> Vec<(Value, bool)> {
        let session = &mut self.catalog_state.provider;
        session.ticket = None;
        self.temp["retrieving"]["favorites"] = Value::Null;
        std::mem::take(&mut session.changes)
    }

    fn refresh_catalog_lists(&mut self) {
        let owner = key(&self.remote["account"]["uid"]);
        if owner.is_empty() || self.remote["account"]["offline"] == true {
            return;
        }
        let request = self.catalog_state.provider.list_request.wrapping_add(1);
        self.catalog_state.provider.list_request = request;
        self.temp["retrieving"]["playlists"] = json!(request);
        self.temp["errors"]["playlists"] = Value::Null;
        self.call("playlists", json!([]), move |app, result| {
            if app.catalog_state.provider.list_request != request
                || key(&app.remote["account"]["uid"]) != owner
            {
                return;
            }
            app.temp["retrieving"]["playlists"] = Value::Null;
            match result {
                Ok(mut data) if data["items"].is_array() => {
                    let Value::Array(mut items) = data["items"].take() else {
                        return;
                    };
                    let partial = data["partial"] == true;
                    if partial {
                        let mut seen: HashSet<_> = items.iter().map(playlist_keys).collect();
                        items.extend(
                            rows(&app.remote["playlists"])
                                .iter()
                                .filter(|v| seen.insert(playlist_keys(v)))
                                .cloned(),
                        );
                    }
                    app.catalog_state.provider.partial = partial;
                    app.remote["playlists"] = Value::Array(items);
                }
                Ok(_) => {
                    app.temp["errors"]["playlists"] = json!(say(
                        "Плейлисты временно недоступны",
                        "Playlists are unavailable"
                    ))
                }
                Err(error) => app.temp["errors"]["playlists"] = json!(error),
            }
        });
    }

    pub(crate) fn catalog_playlist_status(&mut self, ui: &mut Ui) {
        if self.remote["account"].is_null() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if self.remote["account"]["offline"] == true {
                if pill(
                    ui,
                    "UserRound",
                    say("Войти в Яндекс", "Sign in to Yandex"),
                    false,
                ) {
                    self.begin_login();
                }
            } else if self.temp["retrieving"]["playlists"].is_number() {
                ui.spinner();
                message(ui, say("Обновляю плейлисты…", "Refreshing playlists…"));
            } else {
                if let Some(e) = self.temp["errors"]["playlists"].as_str() {
                    message(ui, e)
                } else if self.catalog_state.provider.partial {
                    message(
                        ui,
                        say(
                            "Не все плейлисты обновлены",
                            "Some playlists could not be updated",
                        ),
                    )
                }
                if glyph(
                    ui,
                    "RefreshCw",
                    say("Обновить плейлисты Яндекса", "Refresh Yandex playlists"),
                    false,
                ) {
                    self.refresh_catalog_lists();
                }
            }
        });
    }

    pub(crate) fn catalog_likes(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.remote["account"].is_null() || self.remote["account"]["offline"] == true {
                if pill(
                    ui,
                    "UserRound",
                    say("Войти в Яндекс", "Sign in to Yandex"),
                    false,
                ) {
                    self.begin_login()
                }
            } else if self.catalog_state.provider.ticket.is_some() {
                ui.spinner();
                if pill(ui, "X", say("Отменить обновление", "Stop updating"), false)
                {
                    self.cancel_favorites();
                }
            } else {
                if let Some(e) = self.temp["errors"]["favorites"].as_str() {
                    message(ui, e)
                }
                if glyph(ui, "RefreshCw", say("Обновить", "Refresh"), false) {
                    self.refresh_yandex_library();
                }
            }
            let oldest = self.settings()["oldestLikes"] == true;
            if pill(
                ui,
                "ArrowDownUp",
                if oldest {
                    say("Сначала старые", "Oldest first")
                } else {
                    say("Сначала новые", "Newest first")
                },
                false,
            ) {
                self.set("oldestLikes", json!(!oldest));
                self.catalog_favorite_view();
            }
            if let Some((track, add)) = &self.catalog_state.provider.failed {
                if *add == self.liked(track) {
                    self.catalog_state.provider.failed = None;
                } else {
                    message(
                        ui,
                        &format!(
                            "{} · {}",
                            say("Не удалось изменить лайк", "Could not update favorite"),
                            string(&track["title"])
                        ),
                    );
                    if pill(ui, "RotateCw", say("Повторить", "Retry"), false) {
                        let t = track.clone();
                        self.catalog_state.provider.failed = None;
                        self.toggle_like(t);
                    } else if glyph(ui, "X", say("Закрыть", "Dismiss"), false) {
                        self.catalog_state.provider.failed = None;
                    }
                }
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn favorite_order_preserves_local_dates_and_acknowledged_edits() {
        let remote = vec![
            json!({"id":"1","title":"new"}),
            json!({"id":"2","likedAt":50}),
            json!({"id":"3"}),
        ];
        let local = vec![
            json!({"id":"1","title":"old"}),
            json!({"id":"4","likedAt":100}),
            json!({"id":"5"}),
        ];
        let patches = vec![
            (json!({"id":"7"}), true),
            (json!({"id":"3"}), false),
            (json!({"id":"8"}), true),
        ];
        let x = merge_favorites(remote.clone(), &local, &patches, false);
        assert_eq!(
            x.iter().map(id_of).collect::<Vec<_>>(),
            ["8", "7", "4", "2", "1", "5"]
        );
        assert_eq!(x[4]["title"], "new");
        let y = merge_favorites(remote, &local, &patches, true);
        assert!(y.iter().rev().eq(x.iter()));
    }
}

#[cfg(test)]
mod races {
    use super::super::tests::{fixture, ok, take};
    use super::*;
    use crate::Event as HostEvent;
    fn logged_in() -> Luma {
        let mut app = fixture();
        app.remote["account"] = json!({"uid":42});
        app.nav.page = "likes".to_owned();
        app
    }
    #[test]
    fn cancelled_read_and_late_error_never_erase_favorites() {
        let mut app = logged_in();
        app.remote["favorites"] = json!([{"id":"7"}]);
        app.refresh_yandex_library();
        let first = take(&mut app, "favorites");
        app.refresh_yandex_library();
        let calls = app.requests();
        assert_eq!(
            calls
                .iter()
                .find(|r| r.name == "cancelFavorites")
                .unwrap()
                .args,
            first.args
        );
        let second = calls.iter().find(|r| r.name == "favorites").unwrap();
        assert_ne!(first.args, second.args);
        ok(&mut app, first.id, json!([{"id":"8"}]));
        assert_eq!(app.remote["favorites"][0]["id"], "7");
        app.receive(HostEvent::Result(second.id, Err("Offline".into())));
        assert_eq!(app.temp["errors"]["favorites"], "Offline");
        assert_eq!(app.remote["favorites"][0]["id"], "7");
        app.refresh_yandex_library();
        let pending = take(&mut app, "favorites");
        app.cancel_favorites();
        assert_eq!(take(&mut app, "cancelFavorites").args, pending.args);
        ok(&mut app, pending.id, json!([]));
        assert_eq!(app.remote["favorites"][0]["id"], "7");
        assert!(app.temp["errors"]["favorites"].is_null());
    }
    #[test]
    fn acknowledged_like_survives_earlier_server_snapshot() {
        let mut app = logged_in();
        app.remote["favorites"] = json!([{"id":"1"}]);
        app.refresh_yandex_library();
        let refresh = take(&mut app, "favorites");
        app.toggle_like(json!({"id":"2","title":"new"}));
        let add = take(&mut app, "like");
        assert_eq!(add.args, json!(["2", true]));
        ok(&mut app, add.id, Value::Null);
        app.toggle_like(json!({"id":"1"}));
        let remove = take(&mut app, "like");
        assert_eq!(remove.args, json!(["1", false]));
        ok(&mut app, remove.id, Value::Null);
        ok(&mut app, refresh.id, json!([{"id":"1"},{"id":"3"}]));
        assert_eq!(
            rows(&app.remote["favorites"])
                .iter()
                .map(id_of)
                .collect::<Vec<_>>(),
            ["2", "3"]
        );
        assert_eq!(app.temp["likes"], app.remote["favorites"]);
    }
    #[test]
    fn offline_refresh_keeps_the_last_success_and_drops_inflight_requests() {
        let mut app = logged_in();
        app.refresh_yandex_library();
        let earlier = app.requests();
        app.remote["favorites"] = json!([{"id":"7"}]);
        app.remote["playlists"] = json!([{"id":"5","uid":42}]);
        app.remote["account"]["offline"] = json!(true);
        app.refresh_yandex_library();
        app.refresh_catalog_lists();
        assert!(app.requests().iter().all(|r| r.name == "cancelFavorites"));
        for r in earlier {
            ok(
                &mut app,
                r.id,
                match r.name.as_str() {
                    "favorites" => json!([]),
                    _ => json!({"items":[]}),
                },
            );
        }
        assert_eq!(app.remote["favorites"][0]["id"], "7");
        assert_eq!(app.remote["playlists"][0]["id"], "5");
        assert!(app.temp["retrieving"]["playlists"].is_null());
        assert!(app.temp["retrieving"]["favorites"].is_null());
        app.remote["account"] = Value::Null;
        app.refresh_yandex_library();
        assert!(app.remote["favorites"].is_null());
        assert!(app.remote["playlists"].is_null());
        assert!(app.requests().is_empty());
    }
    #[test]
    fn account_switch_filters_both_lists_and_likes() {
        let mut app = logged_in();
        app.refresh_yandex_library();
        let earlier = app.requests();
        app.remote["account"] = json!({"uid":43});
        app.refresh_yandex_library();
        for r in earlier {
            ok(
                &mut app,
                r.id,
                match r.name.as_str() {
                    "favorites" => json!([{"id":"1"}]),
                    _ => json!({"items":[{"id":"1","uid":42}]}),
                },
            );
        }
        assert!(rows(&app.remote["favorites"]).is_empty());
        assert!(rows(&app.remote["playlists"]).is_empty());
    }
    #[test]
    fn partial_response_merges_by_owner_and_preserves_known_missing_rows() {
        let mut app = logged_in();
        app.remote["playlists"] =
            json!([{"uid":"6","id":"5","title":"old"},{"uid":7,"id":"5","title":"other"}]);
        app.refresh_catalog_lists();
        let call = take(&mut app, "playlists");
        ok(
            &mut app,
            call.id,
            json!({"items":[{"uid":6,"id":"5","title":"fresh"}],"partial":true}),
        );
        assert_eq!(rows(&app.remote["playlists"]).len(), 2);
        assert_eq!(app.remote["playlists"][0]["title"], "fresh");
        assert_eq!(app.remote["playlists"][1]["title"], "other");
        app.refresh_catalog_lists();
        let call = take(&mut app, "playlists");
        ok(&mut app, call.id, json!({"invalid":true}));
        assert_eq!(rows(&app.remote["playlists"]).len(), 2);
        assert!(app.temp["errors"]["playlists"].is_string());
        app.refresh_catalog_lists();
        let call = take(&mut app, "playlists");
        ok(&mut app, call.id, json!({"items":[],"partial":false}));
        assert!(rows(&app.remote["playlists"]).is_empty());
        assert!(!app.catalog_state.provider.partial);
    }
}
