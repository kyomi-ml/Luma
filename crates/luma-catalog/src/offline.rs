//! Metadata only. A complete library snapshot defines the set of playlist
//! owners/kinds that may be kept for one authenticated Yandex identity.
//! Unsubscribing removes that membership and its rows in the same transaction.
mod favorites;
mod store;

use crate::{
    Api, CANCELLED, CHANGED, NO_ACCESS, Result, Session,
    credentials::now_ms,
    model::{digits, id_text, rows, text, valid_track},
};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::Ordering},
};
use tokio_util::sync::CancellationToken;

const DATABASE: &str = "yandex-playlists.sqlite";
pub const UNAVAILABLE: &str = "Этот плейлист ещё не сохранён. Обновите его при подключении к сети.";
const INDEX: &str = "Нет сохранённых плейлистов. Подключитесь к сети, чтобы обновить медиатеку.";

#[derive(Default)]
struct State {
    last: i64,
    generation: u64,
    cancelled_through: u64,
    stop: CancellationToken,
    approved: std::collections::HashMap<String, (bool, i64)>,
    index_stamp: i64,
    likes_revoked: i64,
    restricted_to: Option<std::collections::HashSet<String>>,
}

#[derive(Default)]
pub(crate) struct Gate(Mutex<State>);
impl Gate {
    pub fn cancel(&self, through: u64) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if through > state.cancelled_through {
            state.cancelled_through = through;
            if state.generation <= through {
                state.stop.cancel();
                state.approved.clear();
                state.stop = CancellationToken::new();
            }
        }
    }
}

#[derive(Clone)]
pub struct Cache {
    path: PathBuf,
    owner: String,
    session: Arc<Session>,
    pub stop: CancellationToken,
    stamp: i64,
}
impl Cache {
    pub fn open(api: &Api<'_>, opts: &Value) -> Result<Option<Self>> {
        let Some(generation) = opts["cache"].as_u64() else {
            return Ok(None);
        };
        let owner = id_text(&api.session.account["uid"]);
        if !digits(&owner, 32) || owner == "0" || owner != id_text(&opts["owner"]) {
            return Err(CHANGED.into());
        }
        if api.session.denied.load(Ordering::Acquire) {
            return Err(NO_ACCESS.into());
        }
        let mut gate = api
            .session
            .cache
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if generation <= gate.cancelled_through {
            return Err(CANCELLED.into());
        }
        if generation < gate.generation {
            return Err(CANCELLED.into());
        }
        if generation > gate.generation {
            gate.stop.cancel();
            gate.stop = CancellationToken::new();
            gate.approved.clear();
            gate.generation = generation;
        }
        gate.last = now_ms().max(gate.last.saturating_add(1));
        Ok(Some(Self {
            path: api.core.data.join(DATABASE),
            owner,
            session: api.session.clone(),
            stop: gate.stop.clone(),
            stamp: gate.last,
        }))
    }
    fn active(&self) -> bool {
        !self.session.denied.load(Ordering::Acquire)
            && !self.session.stop.is_cancelled()
            && !self.stop.is_cancelled()
    }
    // A denied roster revokes access immediately, including while its
    // SQLite transaction is waiting for the writer lock. Until the next
    // successful index, only the explicitly confirmed subset remains usable.
    pub fn permitted(&self, key: &str) -> bool {
        let gate = self
            .session
            .cache
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        gate.restricted_to
            .as_ref()
            .is_none_or(|allowed| allowed.contains(key))
    }
    fn mark_index(&self, restricted: Option<&Value>) -> bool {
        let allowed =
            restricted.map(|data| rows(&data["items"]).iter().filter_map(list_key).collect());
        let mut gate = self
            .session
            .cache
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if self.stamp < gate.index_stamp {
            return false;
        }
        gate.index_stamp = self.stamp;
        gate.restricted_to = allowed;
        true
    }
    fn current_index(&self) -> bool {
        self.stamp
            >= self
                .session
                .cache
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .index_stamp
    }
    pub async fn read(&self, key: &str) -> Result<Value> {
        self.load(key.to_owned())
            .await
            .ok_or_else(|| if key.is_empty() { INDEX } else { UNAVAILABLE }.into())
    }
}

impl Api<'_> {
    pub async fn playlist_snapshot(&self, opts: &Value) -> Result<Value> {
        Cache::open(self, opts)?.ok_or(NO_ACCESS)?.read("").await
    }
}

pub fn clear_owner(data: &Path, account: &Value) {
    let uid = id_text(&account["uid"]);
    if digits(&uid, 32) {
        store::forget(&data.join(DATABASE), &uid);
    }
}

pub fn list_key(value: &Value) -> Option<String> {
    let uid = id_text(&value["uid"]);
    let id = id_text(&value["id"]);
    (digits(&uid, 18) && digits(&id, 18)).then(|| format!("{uid}:{id}"))
}

/// Never replay an arbitrary path, file binding, credentials, or nested
/// object from disk. These are the projected service fields, not wire JSON.
fn valid_row(row: &Value, track: bool) -> bool {
    let Some(fields) = row.as_object() else {
        return false;
    };
    if track {
        if !valid_track(text(&row["id"])) || !row["title"].is_string() {
            return false;
        }
    } else if list_key(row).is_none() || row["kind"] != "playlist" {
        return false;
    }
    fields.iter().all(|(name, value)| {
        if value.is_object() || value.is_array() {
            return false;
        }
        match name.as_str() {
            "id" | "artist" | "title" => value.is_string(),
            "cover" => value.as_str().is_some_and(|s| {
                s.is_empty()
                    || (s.len() <= 2048
                        && s.starts_with("https://")
                        && !s.contains(['#', '@', '\\'])
                        && s.split_once('?').is_none_or(|(_, query)| digits(query, 20)))
            }),
            "uid" | "kind" | "count" | "revision" => !track,
            "version" | "genre" | "bpm" | "mood" | "artistId" | "album" | "albumId" | "year"
            | "seconds" | "explicit" | "unavailable" | "likedAt" => track,
            _ => false,
        }
    })
}

pub fn complete_list(key: &str, data: &Value, count: usize) -> bool {
    let Some(tracks) = data["tracks"].as_array() else {
        return false;
    };
    tracks.len() == count
        && list_key(data).as_deref() == Some(key)
        && count <= 200_000
        && match data.get("count") {
            Some(n) => n.as_u64() == Some(count as u64),
            None => count > 0,
        }
        && tracks.iter().all(|row| valid_row(row, true))
}

fn valid_index(data: &Value) -> bool {
    data["partial"] == false
        && data["items"].is_array()
        && rows(&data["items"]).len() <= 100_000
        && rows(&data["items"]).iter().all(|row| valid_row(row, false))
}
