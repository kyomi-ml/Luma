//! Optional local metadata index used by the existing "original" selector.
use crate::{
    Core, Result,
    credentials::{Staged, read_bounded},
    http::SOURCE,
    model::{
        album, artists, compact, cover, id, id_text, present, rows, seconds, text, valid_track,
    },
};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::{Arc, LazyLock};
use tokio::task::spawn_blocking;
use url::Url;

const INDEX: &str = "raw.githubusercontent.com/fcensor-data/FkCensorData/main/list_v2.json";
const UNAVAILABLE: &str = "База версий недоступна";
const LIMIT: usize = 48 * 1024 * 1024;
type Entries = Map<String, Value>;

#[derive(Default)]
pub struct Versions {
    pub tracks: Entries,
    pub albums: Entries,
    pub popular: Entries,
    pub audio: Entries,
}

pub fn github(path: &str) -> Result<Url> {
    static ALLOWED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^raw\.githubusercontent\.com/(?:fcensor-data|S4YN3X|Hazzz895)/F(?:k|ck)CensorData(?:_[0-9]+)?/"
    ).unwrap()
    });
    if !ALLOWED.is_match(path)
        || path.len() > 4096
        || path.contains(['\\', '#'])
        || path.chars().any(char::is_control)
    {
        return Err(SOURCE.into());
    }
    let url = Url::parse(&format!("https://{path}")).map_err(|_| SOURCE)?;
    let canonical = url.as_str().strip_prefix("https://").ok_or(SOURCE)?;
    if !ALLOWED.is_match(canonical) {
        return Err(SOURCE.into());
    }
    Ok(url)
}
fn volumes(v: &Value) -> impl Iterator<Item = &Value> {
    rows(&v["volumes"]).iter().flat_map(rows)
}
impl Versions {
    pub fn public(&self) -> Value {
        json!({"tracks":self.tracks,"albums":self.albums,"count":self.audio.len()})
    }
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let data: Value = serde_json::from_slice(bytes).map_err(|_| UNAVAILABLE)?;
        let sources = data["sources"]
            .as_array()
            .filter(|s| !s.is_empty())
            .ok_or(UNAVAILABLE)?;
        let mut db = Self::default();
        for src in sources {
            for store in rows(&src["tracksStorages"]) {
                for row in store["trackIds"].as_array().ok_or(UNAVAILABLE)? {
                    let key = id(row.get("id").unwrap_or(row))?;
                    let raw = text(&store["urlTemplate"]).replacen("%%", &key, 1);
                    let mut url = github(&raw)?;
                    if present(&row["v"]) {
                        url.query_pairs_mut().append_pair("v", &id(&row["v"])?);
                    }
                    db.audio.insert(
                        key,
                        json!({"url":url.as_str(),"seconds":seconds(&row["durationMs"])}),
                    );
                }
            }
            for (key, t) in src["tracks"].as_object().ok_or(UNAVAILABLE)? {
                if !valid_track(key) {
                    continue;
                }
                db.tracks.insert(key.clone(),compact(json!({
                    "id":key,"title":t["title"],"artist":artists(t),
                    "artistId":t["artists"][0]["id"],"cover":cover(t),
                    "seconds":seconds(&t["durationMs"]),"lyrics":t["__fckCensor"]["lyrics"].as_str(),
                })));
            }
            for (key, a) in src["albums"].as_object().ok_or(UNAVAILABLE)? {
                let mut item = album(a);
                item["id"] = json!(key);
                let keys: Vec<String> = volumes(a)
                    .map(|t| id_text(&t["id"]))
                    .filter(|k| valid_track(k))
                    .collect();
                for k in &keys {
                    let t = db
                        .tracks
                        .entry(k.clone())
                        .or_insert_with(|| json!({"id":k}));
                    if present(&item["title"]) {
                        t["albumId"] = json!(key);
                        t["album"] = item["title"].clone();
                        for field in ["cover", "artist", "artistId"] {
                            if !present(&t[field]) && !item[field].is_null() {
                                t[field] = item[field].clone();
                            }
                        }
                    }
                }
                item["ids"] = json!(keys);
                db.albums.insert(key.clone(), item);
            }
            if let Some(artists) = src["artists"].as_object() {
                for (key, a) in artists {
                    db.popular
                        .insert(key.clone(), json!(rows(&a["__fckCensor"]["popular"])));
                }
            }
        }
        for (key, row) in &db.audio {
            let item = db
                .tracks
                .entry(key.clone())
                .or_insert_with(|| json!({"id":key}));
            item["audio"] = Value::Bool(true);
            if present(&row["seconds"]) {
                item["seconds"] = row["seconds"].clone();
            }
        }
        if db.audio.is_empty() && db.tracks.is_empty() && db.albums.is_empty() {
            return Err(UNAVAILABLE.into());
        }
        Ok(db)
    }
}

impl Core {
    /// Query only the local metadata snapshot. Return IDs rather than copying the
    /// payload, which can contain large cover and text fields. Lookup order
    /// matches JavaScript object enumeration for numeric service identifiers.
    pub async fn version_matches(
        &self,
        query: &Value,
        parent: &tokio_util::sync::CancellationToken,
    ) -> Result<Value> {
        let text = query
            .as_str()
            .map(str::trim)
            .filter(|s| {
                !s.is_empty() && s.encode_utf16().count() <= 250 && !crate::model::sensitive(s)
            })
            .ok_or("Некорректный запрос")?
            .to_lowercase();
        self.restore_versions().await;
        let db = self.db();
        let stop = parent.child_token();
        let _cancel = stop.clone().drop_guard();
        spawn_blocking(move || {
            let matching = |entries: &Entries, album: bool| -> Result<Vec<String>> {
                let mut ids = Vec::new();
                for (i, (id, row)) in entries.iter().enumerate() {
                    if i.is_multiple_of(256) && stop.is_cancelled() {
                        return Err(crate::CHANGED.into());
                    }
                    if !present(&row["title"]) || (!album && !present(&row["artist"])) {
                        continue;
                    }
                    if ["title", "artist", "album"].iter().any(|k| {
                        row[*k]
                            .as_str()
                            .is_some_and(|s| s.to_lowercase().contains(&text))
                    }) {
                        ids.push(id.clone());
                    }
                }
                ids.sort_by_key(|s| s.parse::<u32>().unwrap_or(u32::MAX));
                Ok(ids)
            };
            Ok(json!({"tracks":matching(&db.tracks,false)?,"albums":matching(&db.albums,true)?}))
        })
        .await
        .map_err(|_| UNAVAILABLE)?
    }

    pub async fn restore_versions(&self) {
        self.index_loaded.get_or_init(|| self.load_index()).await;
    }
    async fn load_index(&self) {
        let file = self.data.join("versions.json");
        if let Ok(Some(index)) = spawn_blocking(move || {
            let bytes = read_bounded(&file, LIMIT).ok()?;
            Versions::parse(&bytes).ok()
        })
        .await
        {
            let mut current = self.versions.write().unwrap_or_else(|e| e.into_inner());
            if current.tracks.is_empty() && current.albums.is_empty() {
                *current = Arc::new(index);
            }
        }
    }

    pub async fn refresh_versions(&self) -> Result<()> {
        let Ok(mut active) = self.updating.try_lock() else {
            return self.updating.lock().await.clone();
        };
        let update = async {
            let bytes = self
                .http
                .download(github(INDEX)?, LIMIT, 20)
                .await
                .map_err(|_| UNAVAILABLE)?;
            let file = self.data.join("versions.json");
            let index = spawn_blocking(move || -> Result<_> {
                let index = Versions::parse(&bytes)?;
                Staged::new(&file, &bytes)
                    .and_then(Staged::commit)
                    .map_err(|_| UNAVAILABLE)?;
                let public = index.public();
                Ok((Arc::new(index), public))
            })
            .await
            .map_err(|_| UNAVAILABLE)??;
            *self.versions.write().unwrap_or_else(|e| e.into_inner()) = index.0;
            (self.notify)("versions", index.1);
            Ok(())
        };
        *active = update.await;
        active.clone()
    }
}
