//! Keep confirmation patches separate from large snapshots. A stale list
//! arriving after a confirmed edit cannot roll it back, even after restart.
use super::{
    Cache, Gate,
    store::{MAX_BYTES, open},
    valid_row,
};
use crate::{
    Api, CHANGED, NO_ACCESS, Result,
    credentials::now_ms,
    model::{id_text, rows, track_id, valid_track},
};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::collections::HashSet;
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

impl Gate {
    pub fn approve(&self, id: String, on: bool) {
        let mut gate = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if gate.generation <= gate.cancelled_through {
            return;
        }
        if gate.approved.len() >= 256
            && let Some(key) = gate
                .approved
                .iter()
                .min_by_key(|(_, (_, stamp))| stamp)
                .map(|(key, _)| key.clone())
        {
            gate.approved.remove(&key);
        }
        let stamp = now_ms().max(gate.last.saturating_add(1));
        gate.last = stamp;
        gate.approved.insert(id, (on, stamp));
    }
}

impl Api<'_> {
    pub async fn cache_favorite(&self, opts: &Value, on: bool, row: &Value) -> Result<Value> {
        let cache = Cache::open(self, opts)?.ok_or(NO_ACCESS)?;
        let id = track_id(&row["id"])?;
        let stamp = {
            let mut gate = self
                .session
                .cache
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(&(confirmed, stamp)) = gate.approved.get(&id) else {
                return Err(CHANGED.into());
            };
            if confirmed != on {
                return Err(CHANGED.into());
            }
            gate.approved.remove(&id);
            stamp
        };
        let payload = if on {
            let mut data = json!({"id":id,"title":row["title"].as_str().unwrap_or("Без названия")});
            for name in [
                "version",
                "artist",
                "artistId",
                "album",
                "albumId",
                "cover",
                "genre",
                "year",
                "bpm",
                "mood",
                "seconds",
                "explicit",
                "unavailable",
                "likedAt",
            ] {
                if !row[name].is_null() {
                    data[name] = row[name].clone();
                }
            }
            if !valid_row(&data, true) {
                return Err(NO_ACCESS.into());
            }
            let bytes = serde_json::to_vec(&data).map_err(|_| NO_ACCESS)?;
            if bytes.len() > 64 * 1024 {
                return Err(NO_ACCESS.into());
            }
            Some(bytes)
        } else {
            None
        };
        spawn_blocking(move || {
            let mut db=open(&cache.path).ok()?;
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate).ok()?;
            tx.execute(
                "INSERT INTO liked_changes(owner,item,stamp,body)
                 SELECT ?1,?2,?3,?4 WHERE NOT EXISTS(SELECT 1 FROM liked WHERE owner=?1 AND stamp>=?3)
                 ON CONFLICT(owner,item) DO UPDATE SET stamp=excluded.stamp,body=excluded.body
                 WHERE excluded.stamp>stamp",
                params![cache.owner,id,stamp,payload],
            ).ok()?;
            if !cache.can_write_favorites(stamp) {return None}
            tx.commit().ok()
        }).await.ok().flatten().ok_or(CHANGED)?;
        Ok(Value::Null)
    }
}

impl Cache {
    /// A permission error is authoritative. Delete only service favorites
    /// for the affected owner, including acknowledged patches. The in-memory
    /// barrier also prevents delayed readers repopulating a revoked list.
    pub async fn revoke_favorites(&self) {
        {
            let mut gate = self
                .session
                .cache
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            gate.likes_revoked = gate.likes_revoked.max(self.stamp);
            gate.approved.retain(|_, (_, stamp)| *stamp > self.stamp);
        }
        let cache = self.clone();
        let _ = spawn_blocking(move || {
            if cache.session.stop.is_cancelled() || !cache.path.is_file() {
                return None;
            }
            let mut db = open(&cache.path).ok()?;
            let tx = db
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .ok()?;
            tx.execute(
                "DELETE FROM liked WHERE owner=?1 AND stamp<=?2",
                params![cache.owner, cache.stamp],
            )
            .ok()?;
            tx.execute(
                "DELETE FROM liked_changes WHERE owner=?1 AND stamp<=?2",
                params![cache.owner, cache.stamp],
            )
            .ok()?;
            tx.commit().ok()
        })
        .await;
    }

    fn favorites_visible(&self) -> bool {
        self.active()
            && self
                .session
                .cache
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .likes_revoked
                == 0
    }

    fn can_write_favorites(&self, stamp: i64) -> bool {
        self.active()
            && self
                .session
                .cache
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .likes_revoked
                < stamp
    }

    pub async fn save_favorites(
        &self,
        data: Value,
        cancelled: Option<CancellationToken>,
    ) -> Result<Value> {
        let cache = self.clone();
        spawn_blocking(move || {
            let save = || {
                if !cache.active()
                    || rows(&data).len() > 200_000
                    || !rows(&data).iter().all(|t| valid_row(t, true))
                {
                    return None;
                }
                let bytes = serde_json::to_vec(&data).ok()?;
                if bytes.len() > MAX_BYTES {
                    return None;
                }
                let mut db = open(&cache.path).ok()?;
                let tx = db
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .ok()?;
                let accepted = tx
                    .execute(
                        "INSERT INTO liked(owner,stamp,body) VALUES(?1,?2,?3)
                     ON CONFLICT(owner) DO UPDATE SET stamp=excluded.stamp,body=excluded.body
                     WHERE excluded.stamp>stamp",
                        params![cache.owner, cache.stamp, bytes],
                    )
                    .ok()?;
                if accepted == 0 {
                    return None;
                }
                tx.execute(
                    "DELETE FROM liked_changes WHERE owner=?1 AND stamp<=?2",
                    params![cache.owner, cache.stamp],
                )
                .ok()?;
                if !cache.can_write_favorites(cache.stamp)
                    || cancelled
                        .as_ref()
                        .is_some_and(CancellationToken::is_cancelled)
                {
                    return None;
                }
                tx.commit().ok()
            };
            // An optional cache failure must not discard a valid live library.
            if save().is_some() {
                let mut gate = cache
                    .session
                    .cache
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if gate.likes_revoked < cache.stamp {
                    gate.likes_revoked = 0;
                }
            }
            data
        })
        .await
        .map_err(|_| CHANGED.into())
    }
    pub async fn load_favorites(&self) -> Option<Value> {
        let cache = self.clone();
        spawn_blocking(move || {
            if !cache.favorites_visible() || !cache.path.is_file() {
                return None;
            }
            let mut db = open(&cache.path).ok()?;
            let tx = db.transaction().ok()?;
            let base: Option<(i64, Vec<u8>)> = tx
                .query_row(
                    "SELECT stamp,body FROM liked WHERE owner=?1 AND length(body) BETWEEN 1 AND ?2",
                    params![cache.owner, MAX_BYTES as i64],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .ok()?;
            let mut saved = base.as_ref().map_or(0, |(s, _)| *s);
            let mut stmt = tx
                .prepare(
                    "SELECT item,stamp,body FROM liked_changes WHERE owner=?1 AND stamp>?2
                 AND (body IS NULL OR length(body)<=65536) ORDER BY stamp DESC LIMIT 200000",
                )
                .ok()?;
            let mut changes = stmt.query(params![cache.owner, saved]).ok()?;
            let mut keys = HashSet::new();
            let mut items = Vec::new();
            let mut size = 0usize;
            while let Some(r) = changes.next().ok()? {
                let id: String = r.get(0).ok()?;
                if !valid_track(&id) {
                    return None;
                }
                saved = saved.max(r.get(1).ok()?);
                let data: Option<Vec<u8>> = r.get(2).ok()?;
                if let Some(bytes) = data {
                    size += bytes.len();
                    if size > MAX_BYTES {
                        return None;
                    }
                    let row: Value = serde_json::from_slice(&bytes).ok()?;
                    if !valid_row(&row, true) || id_text(&row["id"]) != id {
                        return None;
                    }
                    items.push(row);
                }
                keys.insert(id);
            }
            drop(changes);
            drop(stmt);
            drop(tx);
            if saved == 0 {
                return None;
            }
            if let Some((_, bytes)) = base {
                let tracks: Vec<Value> = serde_json::from_slice(&bytes).ok()?;
                for track in tracks {
                    if !valid_row(&track, true) {
                        return None;
                    }
                    if !keys.contains(track["id"].as_str()?) {
                        items.push(track);
                    }
                }
            }
            if !cache.favorites_visible() {
                return None;
            }
            let mut out = json!({"cached":true,"savedAt":saved});
            out["items"] = Value::Array(items);
            Some(out)
        })
        .await
        .ok()?
    }
}
