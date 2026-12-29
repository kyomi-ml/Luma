//! Existing 3.x database format. Only account IDs, playlist and track IDs,
//! content digests and acknowledgements are persisted. Writes never span HTTP.
use crate::{Result, model::valid_track};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::task::spawn_blocking;

const STORAGE: &str = "Не удалось прочитать или сохранить журнал загрузок Яндекс Музыки.";
pub const UNCERTAIN: &str = "Проверьте незавершённую загрузку в Яндекс Музыке.";

#[derive(Clone)]
pub struct Ledger {
    path: PathBuf,
    uid: String,
}
pub enum Receipt {
    Absent,
    Pending(String),
    Accepted(String),
}

impl Ledger {
    pub fn new(folder: &Path, uid: &str) -> Self {
        Self {
            path: folder.join("yandex-uploads.sqlite"),
            uid: uid.to_owned(),
        }
    }
    async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Connection, &str) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T> {
        let ledger = self.clone();
        spawn_blocking(move || {
            let mut db = Connection::open(ledger.path)?;
            db.busy_timeout(Duration::from_secs(3))?;
            db.execute_batch(
                "PRAGMA trusted_schema=OFF;
                CREATE TABLE IF NOT EXISTS destinations(uid TEXT PRIMARY KEY, kind TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS receipts(
                    uid TEXT NOT NULL, digest TEXT NOT NULL, kind TEXT NOT NULL,
                    track TEXT NOT NULL, accepted INTEGER NOT NULL, PRIMARY KEY(uid,digest));",
            )?;
            job(&mut db, &ledger.uid)
        })
        .await
        .map_err(|_| STORAGE)?
        .map_err(|_| STORAGE.into())
    }
    pub async fn inventory(&self, automatic: bool) -> Result<Value> {
        self.run(move |db, uid| {
            let mut q = db
                .prepare("SELECT digest,accepted,track FROM receipts WHERE uid=? ORDER BY rowid")?;
            let mut result = q.query([uid])?;
            let mut files = Vec::new();
            let mut uncertain = 0u64;
            while let Some(row) = result.next()? {
                let accepted: i64 = row.get(1)?;
                let track: String = row.get(2)?;
                if accepted != 1 {
                    uncertain += 1;
                    if !automatic {
                        continue;
                    }
                }
                let digest: String = row.get(0)?;
                if valid_track(&track)
                    && digest.len() == 64
                    && digest.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    files.push(json!({"id":digest,"accepted":accepted,"track":track}));
                }
            }
            Ok(json!({"files":files,"uncertain":uncertain}))
        })
        .await
    }
    pub async fn lookup(&self, digest: &str) -> Result<(Receipt, Option<String>)> {
        let digest = digest.to_owned();
        self.run(move |db, uid| {
            let receipt = db
                .query_row(
                    "SELECT accepted,track FROM receipts WHERE uid=? AND digest=?",
                    params![uid, digest],
                    |r| {
                        if r.get::<_, i64>(0)? == 1 {
                            Ok(Receipt::Accepted(r.get(1)?))
                        } else {
                            Ok(Receipt::Pending(r.get(1)?))
                        }
                    },
                )
                .optional()?
                .unwrap_or(Receipt::Absent);
            let dest = db
                .query_row("SELECT kind FROM destinations WHERE uid=?", [uid], |row| {
                    row.get(0)
                })
                .optional()?;
            Ok((receipt, dest))
        })
        .await
    }
    pub async fn destination(&self, kind: &str) -> Result<()> {
        let kind = kind.to_owned();
        self.run(move |db, uid| {
            db.execute(
                "INSERT OR REPLACE INTO destinations (uid,kind) VALUES (?,?)",
                params![uid, kind],
            )?;
            Ok(())
        })
        .await
    }
    pub async fn sending(
        &self,
        digest: &str,
        kind: &str,
        track: &str,
        prior: Option<&str>,
    ) -> Result<()> {
        let (digest, kind, track, prior) = (
            digest.to_owned(),
            kind.to_owned(),
            track.to_owned(),
            prior.map(str::to_owned),
        );
        let changed=self.run(move |db,uid|{
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let changed=if let Some(old)=prior {
                tx.execute("UPDATE receipts SET kind=?,track=? WHERE uid=? AND digest=? AND accepted=0 AND track=?",
                    params![kind,track,uid,digest,old])?
            } else {
                tx.execute("INSERT OR IGNORE INTO receipts(uid,digest,kind,track,accepted) VALUES(?,?,?,?,0)",
                    params![uid,digest,kind,track])?
            };
            tx.commit()?;
            Ok(changed)
        }).await?;
        if changed != 1 {
            return Err(UNCERTAIN.into());
        }
        Ok(())
    }
    pub async fn accepted(&self, digest: &str, track: &str) -> Result<()> {
        let (digest, track) = (digest.to_owned(), track.to_owned());
        let changed=self.run(move |db,uid|{
            db.execute("UPDATE receipts SET accepted=1 WHERE uid=? AND digest=? AND track=? AND accepted=0",
                params![uid,digest,track])
        }).await?;
        if changed != 1 {
            return Err(UNCERTAIN.into());
        }
        Ok(())
    }
}
