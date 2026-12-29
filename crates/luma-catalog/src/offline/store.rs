use super::{Cache, complete_list, list_key, valid_index, valid_row};
use crate::{Result, credentials::now_ms, model::rows};
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio::task::spawn_blocking;

const STORAGE: &str = "Не удалось сохранить плейлист на компьютере.";
pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;
const REFRESH_MS: i64 = 60 * 60 * 1000;

pub(super) fn open(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(2))?;
    // At 4096 bytes/page, cap this disposable store at 512 MiB. Running
    // out of space rolls back the replacement instead of deleting good data.
    db.execute_batch(
        "PRAGMA trusted_schema=OFF;
         PRAGMA max_page_count=131072;
         CREATE TABLE IF NOT EXISTS snapshots (
            owner TEXT NOT NULL, item TEXT NOT NULL, listed INTEGER NOT NULL,
            stamp INTEGER NOT NULL DEFAULT 0, revision INTEGER, count INTEGER,
            saved INTEGER, body BLOB, PRIMARY KEY (owner,item)
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS liked (
            owner TEXT PRIMARY KEY,stamp INTEGER NOT NULL,body BLOB NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS liked_changes (
            owner TEXT NOT NULL,item TEXT NOT NULL,stamp INTEGER NOT NULL,body BLOB,
            PRIMARY KEY(owner,item)
         ) WITHOUT ROWID;",
    )?;
    Ok(db)
}

pub(super) fn forget(path: &Path, uid: &str) {
    if path.is_file()
        && let Ok(mut db) = open(path)
        && let Ok(tx) = db.transaction()
        && tx
            .execute("DELETE FROM snapshots WHERE owner=?1", [uid])
            .is_ok()
        && tx
            .execute("DELETE FROM liked WHERE owner=?1", [uid])
            .is_ok()
        && tx
            .execute("DELETE FROM liked_changes WHERE owner=?1", [uid])
            .is_ok()
    {
        let _ = tx.commit();
    }
}

impl Cache {
    pub(super) async fn load(&self, key: String) -> Option<Value> {
        let cache = self.clone();
        spawn_blocking(move || {
            if !cache.active() || !cache.permitted(&key) || !cache.path.is_file() {
                return None;
            }
            let db = open(&cache.path).ok()?;
            let (bytes, when): (Vec<u8>, i64) = db.query_row(
                "SELECT body,saved FROM snapshots WHERE owner=?1 AND item=?2 AND length(body) BETWEEN 1 AND ?3",
                params![cache.owner,key,MAX_BYTES as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            ).ok()?;
            let mut data: Value = serde_json::from_slice(&bytes).ok()?;
            if key.is_empty() {
                if !valid_index(&data) {
                    return None;
                }
            } else {
                let tracks = data.as_object_mut()?.remove("tracks")?;
                let safe = valid_row(&data, false);
                data["tracks"] = tracks;
                if !safe || !complete_list(&key, &data, rows(&data["tracks"]).len()) {
                    return None;
                }
            }
            data["cached"] = json!(true);
            data["savedAt"] = json!(when);
            (cache.active() && cache.permitted(&key)).then_some(data)
        }).await.ok()?
    }

    pub async fn save_index(&self, data: Value) -> Result<Value> {
        let cache = self.clone();
        spawn_blocking(move || {
            let mut data = data;
            if let Some(queue) = cache.write_index(&data).ok().flatten()
                && cache.mark_index(None)
            {
                data["pendingCache"] = Value::Array(queue);
            } else {
                data["notSaved"] = json!(true);
            }
            data
        })
        .await
        .map_err(|_| STORAGE.into())
    }

    pub async fn restrict_index(&self, mut data: Value) -> Result<Value> {
        let cache = self.clone();
        spawn_blocking(move || {
            if !cache.mark_index(Some(&data)) {
                return Err(crate::CHANGED.into());
            }
            // Replace the index with only rows from endpoints that explicitly
            // succeeded. Delete obsolete memberships in the same transaction.
            data["partial"] = json!(false);
            if cache.path.is_file()
                && cache.write_index(&data).ok().flatten().is_none()
                && cache.current_index()
                && let Ok(db) = open(&cache.path)
            {
                // Denial must also win when the new payload is malformed or
                // the store is full. Never remove a newer successful index.
                let _ = db.execute(
                    "DELETE FROM snapshots WHERE owner=?1 AND listed<=?2",
                    params![cache.owner, cache.stamp],
                );
            }
            data["partial"] = json!(true);
            data["restricted"] = json!(true);
            Ok(data)
        })
        .await
        .map_err(|_| STORAGE)?
    }

    fn write_index(&self, data: &Value) -> rusqlite::Result<Option<Vec<Value>>> {
        if !self.active() || !self.current_index() || !valid_index(data) {
            return Ok(None);
        }
        let Ok(body) = serde_json::to_vec(data) else {
            return Ok(None);
        };
        if body.len() > MAX_BYTES {
            return Ok(None);
        }
        let mut db = open(&self.path)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_ms();
        let accepted = tx.execute(
            "INSERT INTO snapshots(owner,item,listed,stamp,saved,body) VALUES(?1,'',?2,?2,?3,?4)
             ON CONFLICT(owner,item) DO UPDATE SET listed=excluded.listed,stamp=excluded.stamp,
                 saved=excluded.saved,body=excluded.body WHERE excluded.stamp>stamp",
            params![self.owner, self.stamp, now, body],
        )?;
        if accepted == 0 {
            return Ok(None);
        }
        let mut queue = Vec::new();
        {
            let mut mark = tx.prepare(
                "INSERT INTO snapshots(owner,item,listed) VALUES(?1,?2,?3)
                 ON CONFLICT(owner,item) DO UPDATE SET listed=excluded.listed
                 RETURNING saved,revision,count",
            )?;
            for item in rows(&data["items"]) {
                if !self.active() {
                    return Ok(None);
                }
                let Some(key) = list_key(item) else {
                    return Ok(None);
                };
                let (saved, revision, count): (Option<i64>, Option<i64>, Option<i64>) = mark
                    .query_row(params![self.owner, key, self.stamp], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })?;
                let fresh = saved.is_some_and(|then| {
                    item["count"].as_i64().is_none_or(|n| Some(n) == count)
                        && match item["revision"].as_i64() {
                            Some(expected) => revision.is_some_and(|actual| actual >= expected),
                            None => (0..REFRESH_MS).contains(&now.saturating_sub(then)),
                        }
                });
                if !fresh {
                    queue.push(json!([item["id"], item["uid"]]));
                }
            }
        }
        tx.execute(
            "DELETE FROM snapshots WHERE owner=?1 AND listed<>?2",
            params![self.owner, self.stamp],
        )?;
        if !self.active() || !self.current_index() {
            return Ok(None);
        }
        tx.commit()?;
        Ok(Some(queue))
    }

    pub async fn save_list(&self, key: String, data: Value, warm: bool) -> Result<Value> {
        let cache = self.clone();
        spawn_blocking(move || {
            let mut data = data;
            let stored = cache.write_list(&key, &mut data).unwrap_or(false);
            if warm {
                return if stored {
                    Ok(json!(true))
                } else {
                    Err(STORAGE.into())
                };
            }
            if !stored {
                data["notSaved"] = json!(true);
            }
            Ok(data)
        })
        .await
        .map_err(|_| STORAGE)?
    }

    fn write_list(&self, key: &str, data: &mut Value) -> rusqlite::Result<bool> {
        if !self.active() {
            return Ok(false);
        }
        let tracks = data["tracks"].take();
        let Some(fields) = data.as_object_mut() else {
            return Ok(false);
        };
        fields.remove("tracks");
        let safe = valid_row(data, false);
        data["tracks"] = tracks;
        if !safe {
            return Ok(false);
        }
        let Ok(body) = serde_json::to_vec(&data) else {
            return Ok(false);
        };
        if body.len() > MAX_BYTES {
            return Ok(false);
        }
        let mut db = open(&self.path)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // UPDATE only: a late response cannot resurrect a removed membership.
        let accepted = tx.execute(
            "UPDATE snapshots SET stamp=?3, saved=?4, revision=?5, count=?6, body=?7
              WHERE owner=?1 AND item=?2 AND stamp<?3 AND listed<=?3
                AND (revision IS NULL OR ?5 IS NULL OR revision<=?5)",
            params![
                self.owner,
                key,
                self.stamp,
                now_ms(),
                data["revision"].as_i64(),
                rows(&data["tracks"]).len() as i64,
                body
            ],
        )?;
        if !self.active() || !self.permitted(key) || accepted == 0 {
            return Ok(false);
        }
        tx.commit()?;
        Ok(true)
    }

    pub async fn invalidate(&self, key: String) {
        let cache = self.clone();
        let _ = spawn_blocking(move || {
            if cache.active()
                && cache.path.is_file()
                && let Ok(db) = open(&cache.path)
            {
                let _ = db.execute(
                    "UPDATE snapshots SET saved=NULL,revision=NULL,body=NULL,stamp=?3
                     WHERE owner=?1 AND item=?2 AND stamp<?3",
                    params![cache.owner, key, cache.stamp],
                );
            }
        })
        .await;
    }
}
