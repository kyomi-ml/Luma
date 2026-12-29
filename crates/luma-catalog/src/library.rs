//! Public catalogue lookups and user library operations.
use crate::{
    Api, CANCELLED, Result,
    http::Music,
    model::{
        album, artist, compact, id, id_text, playlist, present, rows, sensitive, text, track,
        track_id, track_in, valid_track,
    },
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const LOGIN: &str = "Сначала войдите в Яндекс";
const TRACK: &str = "Нет доступа к записи";
const FAVORITES: &str = "Не удалось получить список любимых треков";
const LIST: &str = "Плейлист недоступен";
const PLAYLISTS: &str = "Яндекс не ответил. Обновите плейлисты.";
const SEARCH: &str = "Введите название или исполнителя";
const REOPEN: &str = "Откройте список заново";
const AVATAR: &str = "Не удалось получить фото профиля";

fn wrapped_tracks(items: &Value) -> Value {
    Value::Array(
        rows(items)
            .iter()
            .filter_map(|row| row["track"].as_object().map(|_| track(&row["track"])))
            .collect(),
    )
}
fn liked_at(value: &Value) -> Option<i64> {
    let date = OffsetDateTime::parse(text(value), &Rfc3339).ok()?;
    i64::try_from(date.unix_timestamp_nanos() / 1_000_000).ok()
}

impl Api<'_> {
    async fn details(&self, ids: Vec<String>) -> Result<Vec<Value>> {
        let ids: Vec<_> = ids.into_iter().filter(|s| valid_track(s)).collect();
        let mut output = Vec::with_capacity(ids.len());
        for batch in ids.chunks(100) {
            let fields: Vec<_> = std::iter::once(("with-positions", "true"))
                .chain(batch.iter().map(|key| ("track-ids", key.as_str())))
                .collect();
            let found = self.music(Music::get("/tracks").form(&fields)).await?;
            let mut by_id = HashMap::with_capacity(batch.len());
            for item in found
                .as_array()
                .ok_or(TRACK)?
                .iter()
                .filter(|row| row.is_object())
            {
                by_id.insert(id_text(&item["id"]), track(item));
            }
            output.extend(batch.iter().filter_map(|key| by_id.get(key).cloned()));
        }
        Ok(output)
    }
    pub async fn track_details(&self, key: &Value) -> Result<Value> {
        let row = self
            .details(vec![track_id(key)?])
            .await?
            .pop()
            .ok_or(TRACK)?;
        Ok(compact(
            json!({"title":row["title"],"artist":row["artist"],"artistId":row["artistId"],"cover":row["cover"],"tracks":[row]}),
        ))
    }
    pub async fn shared_tracks(&self, ids: &Value) -> Result<Value> {
        self.session.uid().map_err(|_| REOPEN)?;
        let items = ids
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= 1000)
            .ok_or(REOPEN)?;
        let mut unique = HashSet::new();
        let ids = items
            .iter()
            .map(id)
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .filter(|k| unique.insert(k.clone()))
            .collect();
        Ok(Value::Array(self.details(ids).await?))
    }
    pub async fn chart(&self) -> Result<Value> {
        let result = self.core.http.public(Music::get("/landing3/chart")).await?;
        if !result["chart"]["tracks"].is_array() {
            return Err("Чарт недоступен".into());
        }
        Ok(wrapped_tracks(&result["chart"]["tracks"]))
    }
    pub async fn search(&self, query: &Value, page: Option<&Value>) -> Result<Value> {
        let query = query.as_str().filter(|s| !sensitive(s)).ok_or(SEARCH)?;
        let page = id(page.unwrap_or(&json!(0)))?;
        let text: String = query.chars().take(250).collect();
        let result = self
            .core
            .http
            .public(Music::get("/search").query(&[
                ("type", "all"),
                ("page", &page),
                ("text", &text),
            ]))
            .await?;
        let found = |name: &str| {
            rows(&result[name]["results"])
                .iter()
                .filter(|item| item.is_object())
        };
        Ok(json!({
            "tracks":found("tracks").map(track).collect::<Vec<_>>(),
            "artists":found("artists").map(artist).collect::<Vec<_>>(),
            "albums":found("albums").chain(found("podcasts")).map(album).collect::<Vec<_>>(),
            "playlists":found("playlists").map(playlist).collect::<Vec<_>>(),
            "episodes":found("podcast_episodes").map(track).collect::<Vec<_>>(),
        }))
    }
    pub async fn album(&self, key: &Value, enabled: bool) -> Result<Value> {
        let id = id(key)?;
        let db = self.core.db();
        let supplement = db.albums.get(&id).filter(|_| enabled);
        let (mut result, items) = if let Some(extra) = supplement.filter(|a| present(&a["title"])) {
            (extra.clone(), Vec::new())
        } else {
            let raw = self
                .core
                .http
                .public(Music::get(&format!("/albums/{id}/with-tracks")))
                .await?;
            if !raw.is_object() {
                return Err("Альбом недоступен".into());
            }
            let items = rows(&raw["volumes"])
                .iter()
                .flat_map(rows)
                .map(|t| track_in(t, &raw))
                .collect::<Vec<_>>();
            (album(&raw), items)
        };
        let order = supplement.map(|a| rows(&a["ids"])).unwrap_or_default();
        let tracks = if order.is_empty() {
            items
        } else {
            let indexed: HashMap<_, _> = items.iter().map(|t| (text(&t["id"]), t)).collect();
            order
                .iter()
                .filter_map(|k| {
                    indexed
                        .get(text(k))
                        .copied()
                        .or_else(|| db.tracks.get(text(k)))
                        .cloned()
                })
                .collect()
        };
        result["tracks"] = Value::Array(tracks);
        Ok(result)
    }
    pub async fn artist(&self, key: &Value, enabled: bool) -> Result<Value> {
        let id = id(key)?;
        let raw = self
            .core
            .http
            .public(Music::get(&format!("/artists/{id}/brief-info")))
            .await?;
        if !raw["artist"].is_object() {
            return Err("Исполнитель недоступен".into());
        }
        let mut result = artist(&raw["artist"]);
        result["bio"] = raw["artist"]["description"]["text"].clone();
        result["verified"] = raw["artist"]["verified"].clone();
        let db = self.core.db();
        let mut albums = Vec::new();
        let mut tracks = Vec::new();
        let mut seen = HashSet::new();
        if enabled {
            for a in db
                .albums
                .values()
                .filter(|a| id_text(&a["artistId"]) == id && present(&a["title"]))
            {
                seen.insert(id_text(&a["id"]));
                albums.push(a.clone());
            }
            if let Some(top) = db.popular.get(&id) {
                tracks.extend(
                    rows(top)
                        .iter()
                        .filter_map(|k| db.tracks.get(&id_text(k)))
                        .cloned(),
                );
            }
        }
        tracks.extend(rows(&raw["popularTracks"]).iter().map(track));
        albums.extend(
            rows(&raw["albums"])
                .iter()
                .filter(|a| !seen.contains(&id_text(&a["id"])))
                .map(album),
        );
        result["tracks"] = Value::Array(tracks);
        result["albums"] = Value::Array(albums);
        result["artists"] = Value::Array(rows(&raw["similarArtists"]).iter().map(artist).collect());
        Ok(compact(result))
    }
    pub async fn playlist(&self, kind: &Value, uid: &Value) -> Result<Value> {
        let (kind, uid) = (id(kind)?, id(uid)?);
        let p = self
            .music(Music::get(&format!("/users/{uid}/playlists/{kind}")))
            .await?;
        if !p.is_object() {
            return Err(LIST.into());
        }
        let mut result = playlist(&p);
        let items = rows(&p["tracks"]);
        let missing = items
            .iter()
            .filter(|t| !t["track"].is_object())
            .map(|t| id_text(&t["id"]))
            .collect();
        let extra: HashMap<_, _> = self
            .details(missing)
            .await?
            .into_iter()
            .map(|v| (id_text(&v["id"]), v))
            .collect();
        result["tracks"] = Value::Array(
            items
                .iter()
                .filter_map(|t| {
                    if t["track"].is_object() {
                        Some(track(&t["track"]))
                    } else {
                        extra.get(&id_text(&t["id"])).cloned()
                    }
                })
                .collect(),
        );
        Ok(result)
    }
    pub async fn avatar(&self) -> Result<Value> {
        let Some(token) = self.session.token() else {
            return Ok(json!(""));
        };
        let raw = self
            .core
            .http
            .avatar(&token.access_token)
            .await
            .map_err(|_| AVATAR)?;
        let id = text(&raw["default_avatar_id"]);
        if raw["is_avatar_empty"] == true
            || id.len() > 256
            || !id.split('/').all(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            })
        {
            return Ok(json!(""));
        }
        Ok(json!(format!(
            "https://avatars.yandex.net/get-yapic/{id}/islands-200"
        )))
    }
    pub async fn favorites(&self, ticket: &Value) -> Result<Value> {
        let uid = self.session.uid().map_err(|_| LOGIN)?;
        let active = if present(ticket) {
            Some(self.core.favorites.start(ticket.clone(), true, CANCELLED)?)
        } else {
            None
        };
        let load = async {
            let result = self
                .music(Music::get(&format!("/users/{uid}/likes/tracks")))
                .await?;
            let likes = result["library"]["tracks"].as_array().ok_or(FAVORITES)?;
            let mut times = HashMap::new();
            let mut ids = Vec::with_capacity(likes.len());
            for entry in likes {
                let key = id_text(&entry["id"]);
                if let Some(when) = liked_at(&entry["timestamp"]) {
                    times.insert(key.clone(), when);
                }
                ids.push(key);
            }
            drop(result);
            let mut tracks = self.details(ids).await?;
            for track in &mut tracks {
                if let Some(when) = times.get(text(&track["id"])) {
                    track["likedAt"] = json!(when);
                }
            }
            Ok(Value::Array(tracks))
        };
        if let Some(guard) = active {
            tokio::select! {
                biased;
                _=guard.job.stop.cancelled()=>Err(CANCELLED.into()),
                result=load=>result,
            }
        } else {
            load.await
        }
    }
    pub async fn playlists(&self) -> Result<Value> {
        let uid = self.session.uid().map_err(|_| LOGIN)?;
        let own_path = format!("/users/{uid}/playlists/list");
        let liked_path = format!("/users/{uid}/likes/playlists");
        let (own, saved) = tokio::join!(
            self.music(Music::get(&own_path)),
            self.music(Music::get(&liked_path))
        );
        let own = own.ok().filter(Value::is_array);
        let saved = saved.ok().filter(Value::is_array);
        if own.is_none() && saved.is_none() {
            return Err(PLAYLISTS.into());
        }
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for row in own.as_ref().into_iter().flat_map(rows).chain(
            saved
                .as_ref()
                .into_iter()
                .flat_map(rows)
                .map(|l| &l["playlist"]),
        ) {
            let item = playlist(row);
            let (uid, id) = (id_text(&item["uid"]), text(&item["id"]));
            if uid.is_empty() || id.is_empty() || !seen.insert((uid, id.to_owned())) {
                continue;
            }
            items.push(item);
        }
        Ok(json!({"items":items,"partial":own.is_none()||saved.is_none()}))
    }
    pub async fn like(&self, key: &Value, on: bool) -> Result<Value> {
        let uid = self.session.uid()?;
        let id = track_id(key)?;
        let action = if on { "add-multiple" } else { "remove" };
        let result = self
            .music(
                Music::get(&format!("/users/{uid}/likes/tracks/{action}"))
                    .form(&[("track-ids", &id)]),
            )
            .await?;
        if result.get("revision").is_none() {
            return Err("Не удалось изменить лайк".into());
        }
        Ok(Value::Null)
    }
    pub async fn wave(&self, last: &Value) -> Result<Value> {
        if self.session.uid().is_err() {
            return self.similar(last).await;
        }
        let (key, value) = if present(last) {
            ("queue", track_id(last)?)
        } else {
            ("settings2", "true".to_owned())
        };
        let raw = self
            .music(Music::get("/rotor/station/user%3Aonyourwave/tracks").query(&[(key, &value)]))
            .await?;
        if !raw["sequence"].is_array() {
            return Err("Моя волна недоступна".into());
        }
        Ok(wrapped_tracks(&raw["sequence"]))
    }
    pub async fn similar(&self, key: &Value) -> Result<Value> {
        let key = track_id(key)?;
        let raw = self
            .music(Music::get(&format!("/tracks/{key}/similar")))
            .await?;
        let tracks = raw["similarTracks"].as_array().ok_or(TRACK)?;
        Ok(Value::Array(tracks.iter().map(track).collect()))
    }
}
