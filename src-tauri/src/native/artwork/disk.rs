//! Optional cache for public Yandex thumbnails. Profile flags are owned by
//! the UI; cloned permits are invalidated immediately on privacy changes.
use super::{CONTENT, PLAYLIST, decode, remote};
use image::DynamicImage;
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::task::spawn_blocking;

const DB: &str = "yandex-art.sqlite";
const LIMIT: i64 = 96 * 1024 * 1024;
const MAX_FILE: i64 = 2 * 1024 * 1024;
const MAX_ITEMS: i64 = 4096;

fn timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn owner_key(uid: &Value) -> Option<Vec<u8>> {
    let uid = uid
        .as_u64()
        .map(|n| n.to_string())
        .or_else(|| uid.as_str().map(str::to_owned))?;
    if uid == "0" || !(1..=32).contains(&uid.len()) || !uid.bytes().all(|n| n.is_ascii_digit()) {
        return None;
    }
    Some(Sha256::digest(format!("luma-yandex-art-v1:{uid}")).to_vec())
}
fn open(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_millis(450))?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF;
         PRAGMA auto_vacuum=FULL;
         CREATE TABLE IF NOT EXISTS images(
            id INTEGER PRIMARY KEY AUTOINCREMENT, owner BLOB NOT NULL,
            item BLOB NOT NULL, pixels INTEGER NOT NULL, saved INTEGER NOT NULL,
            data BLOB NOT NULL, UNIQUE(owner,item)
         );",
    )?;
    Ok(db)
}

#[derive(Default)]
pub(crate) struct Disk(Option<Scope>);

#[derive(Clone)]
pub(crate) struct Scope {
    path: PathBuf,
    epoch: u64,
    uid: Value,
    owner: Vec<u8>,
    offline: bool,
    active: Arc<AtomicBool>,
    preview: Arc<Mutex<Option<(String, i64)>>>,
}

impl Disk {
    pub fn reset(&mut self) {
        if let Some(old) = self.0.take() {
            old.active.store(false, Ordering::Release);
        }
    }
    pub fn scope(&self, epoch: u64) -> Option<Scope> {
        self.0
            .as_ref()
            .filter(|s| s.epoch == epoch && s.live())
            .cloned()
    }
    pub fn update(&mut self, profile: &Path, identity: Option<(u64, &Value, bool)>) {
        if let Some(current) = self.0.as_mut()
            && let Some((epoch, uid, offline)) = identity
            && current.epoch == epoch
            && current.uid == *uid
        {
            current.offline = offline;
            return;
        }
        self.reset();
        if let Some((epoch, uid, offline)) = identity
            && let Some(owner) = owner_key(uid)
        {
            self.0 = Some(Scope {
                path: profile.join(DB),
                epoch,
                uid: uid.clone(),
                owner,
                offline,
                active: Arc::new(AtomicBool::new(true)),
                preview: Default::default(),
            });
        }
    }
}
impl Drop for Disk {
    fn drop(&mut self) {
        self.reset()
    }
}
pub(crate) async fn forget(profile: &Path, uid: &Value) {
    let Some(owner) = owner_key(uid) else { return };
    let path = profile.join(DB);
    let _ = spawn_blocking(move || {
        if path.is_file()
            && let Ok(db) = open(&path)
        {
            let _ = db.execute("DELETE FROM images WHERE owner=?1", [owner]);
        }
    })
    .await;
}

impl Scope {
    fn live(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
    pub fn matches(&self, uid: &Value) -> bool {
        self.live() && owner_key(uid).as_ref() == Some(&self.owner)
    }
    pub(super) fn entry(self, path: &str) -> Option<Entry> {
        let url = remote(path, 400)?;
        if !url.path().starts_with(CONTENT) && !url.path().starts_with(PLAYLIST) {
            return None;
        }
        // Host aliases and rendering sizes share one best-quality entry;
        // retain numeric playlist revisions for proper invalidation.
        let item = Sha256::digest(&url[url::Position::BeforePath..]).to_vec();
        Some(Entry { scope: self, item })
    }

    /// Add only the current owner's disposable thumbnails to the existing
    /// storage estimate. The base service validates the preview token first.
    pub async fn report(self, report: &mut Value, clear: Option<String>) {
        let Some(token) = report["token"].as_str().map(str::to_owned) else {
            return;
        };
        let Ok(Some((count, bytes, freed))) =
            spawn_blocking(move || self.summarize(token, clear).ok()).await
        else {
            return;
        };
        for (field, n) in [
            ("coverCount", count),
            ("covers", bytes),
            ("bytes", bytes),
            ("reclaim", bytes),
            ("freed", freed),
        ] {
            if n > 0 {
                report[field] = json!(report[field].as_i64().unwrap_or_default().saturating_add(n));
            }
        }
    }
    fn summarize(&self, token: String, clear: Option<String>) -> rusqlite::Result<(i64, i64, i64)> {
        if !self.live() || !self.path.is_file() {
            return Ok((0, 0, 0));
        }
        let mut db = open(&self.path)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut preview = self.preview.lock().unwrap_or_else(|e| e.into_inner());
        let mut freed = 0;
        if let Some(clear) = clear
            && let Some((prior, cutoff)) = preview.take()
            && prior == clear
        {
            freed = tx.query_row(
                "SELECT COALESCE(SUM(length(data)),0) FROM images WHERE owner=?1 AND id<=?2",
                params![self.owner, cutoff],
                |r| r.get(0),
            )?;
            tx.execute(
                "DELETE FROM images WHERE owner=?1 AND id<=?2",
                params![self.owner, cutoff],
            )?;
        }
        let (count,bytes,last)=tx.query_row(
            "SELECT COUNT(*),COALESCE(SUM(length(data)),0),COALESCE(MAX(id),0) FROM images WHERE owner=?1",
            [&self.owner],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        if !self.live() {
            return Ok((0, 0, 0));
        }
        tx.commit()?;
        *preview = Some((token, last));
        Ok((count, bytes, freed))
    }
}

#[derive(Clone)]
pub(super) struct Entry {
    scope: Scope,
    item: Vec<u8>,
}
pub(super) struct Saved {
    pub image: DynamicImage,
    pub fresh: bool,
}
impl Entry {
    pub async fn read(&self, size: u32) -> Option<Saved> {
        let entry = self.clone();
        spawn_blocking(move || {
            let scope=&entry.scope;
            if !scope.live() || !scope.path.is_file() {return None}
            let db=open(&scope.path).ok()?;
            let (bytes,pixels,saved):(Vec<u8>,u32,i64)=db.query_row(
                "SELECT data,pixels,saved FROM images WHERE owner=?1 AND item=?2 AND length(data) BETWEEN 1 AND ?3",
                params![scope.owner,entry.item,MAX_FILE], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
            ).ok()?;
            drop(db);
            let image=decode(bytes,size)?;
            let fresh=scope.offline || (pixels>=size.min(600) && timestamp().saturating_sub(saved)<7*86400);
            scope.live().then_some(Saved{image,fresh})
        }).await.ok()?
    }
    // Called only on the decoder's blocking thread after successfully
    // decoding the response. A bad response cannot replace valid artwork.
    pub fn store(&self, bytes: &[u8], pixels: u32) -> rusqlite::Result<()> {
        let scope = &self.scope;
        if !(1..=MAX_FILE).contains(&(bytes.len() as i64)) || !scope.live() {
            return Ok(());
        }
        let mut db = open(&scope.path)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT OR REPLACE INTO images(owner,item,pixels,saved,data)
             SELECT ?1,?2,?3,?4,?5 WHERE NOT EXISTS(
               SELECT 1 FROM images WHERE owner=?1 AND item=?2 AND pixels>?3
             )",
            params![scope.owner, self.item, pixels, timestamp(), bytes],
        )?;
        let (count, total): (i64, i64) =
            tx.query_row("SELECT COUNT(*),SUM(length(data)) FROM images", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        if count > MAX_ITEMS || total > LIMIT {
            tx.execute(
                "DELETE FROM images WHERE id IN (
                    SELECT id FROM (
                      SELECT id,ROW_NUMBER() OVER (ORDER BY id DESC) AS n,
                        SUM(length(data)) OVER (ORDER BY id DESC) AS weight FROM images
                    ) WHERE n>?1 OR weight>?2
                 )",
                params![MAX_ITEMS * 9 / 10, LIMIT * 9 / 10],
            )?;
        }
        if scope.live() {
            tx.commit()?
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const URI: &str =
        "https://music-avatars.music.yandex.net/get-music-content/42/ab.a.17-1/400x400";
    const BYTES: &[u8] = include_bytes!("../../../../public/icon.png");
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("luma-qa-thumbnails-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            if self.0.parent() == Some(std::env::temp_dir().as_path())
                && self
                    .0
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("luma-qa-thumbnails-")
            {
                let _ = std::fs::remove_file(self.0.join(DB));
                let _ = std::fs::remove_dir(&self.0);
            }
        }
    }
    #[tokio::test]
    async fn privacy_and_owner_epoch_cancel_late_writes_and_allow_an_offline_restart() {
        let dir = Temp::new();
        let mut disk = Disk::default();
        disk.update(&dir.0, Some((4, &json!(321), false)));
        let scope = disk.scope(4).unwrap();
        assert!(scope.matches(&json!("321")));
        assert!(disk.scope(5).is_none());
        for uri in [
            "https://avatars.yandex.net/get-yapic/123/400x400",
            "https://avatars.yandex.net/get-music-content/1/test/400x400?key=1",
            "nm://app/files/a",
            "cover:test",
            "replay:test",
        ] {
            assert!(scope.clone().entry(uri).is_none());
        }
        let first = scope.clone().entry(URI).unwrap();
        assert!(first.read(96).await.is_none());
        first.store(BYTES, 100).unwrap();
        assert!(first.read(96).await.unwrap().fresh);
        assert!(!first.read(400).await.unwrap().fresh);
        disk.update(&dir.0, None);
        assert!(!scope.live());
        assert!(first.read(96).await.is_none());
        first.store(&[1, 2, 3], 400).unwrap();
        let mut second = Disk::default();
        second.update(&dir.0, Some((17, &json!(777), false)));
        let other = second.scope(17).unwrap().entry(URI).unwrap();
        assert!(other.read(100).await.is_none());
        other.store(BYTES, 400).unwrap();
        second.update(&dir.0, Some((21, &json!("321"), true)));
        assert!(other.read(100).await.is_none());
        let alias = URI
            .replace("music-avatars.music.yandex.net", "avatars.yandex.net")
            .replace("400x400", "100x100");
        let restored = second.scope(21).unwrap().entry(&alias).unwrap();
        assert!(restored.read(720).await.unwrap().fresh);
        forget(&dir.0, &json!(321)).await;
        assert!(restored.read(96).await.is_none());
        second.update(&dir.0, Some((22, &json!(777), false)));
        assert!(
            second
                .scope(22)
                .unwrap()
                .entry(URI)
                .unwrap()
                .read(96)
                .await
                .is_some()
        );
        let raw = std::fs::read(dir.0.join(DB)).unwrap();
        assert!(
            !raw.windows(b"get-music-content".len())
                .any(|s| s == b"get-music-content")
        );
    }
    #[tokio::test]
    async fn cleanup_matches_only_the_previewed_owner_and_unchanged_thumbnail() {
        let dir = Temp::new();
        let mut disk = Disk::default();
        disk.update(&dir.0, Some((10, &json!(321), false)));
        let scope = disk.scope(10).unwrap();
        let old = scope.clone().entry(URI).unwrap();
        let list = "https://avatars.yandex.net/get-music-user-playlist/1/ab/400x400?1712829665068";
        let replaced = scope.clone().entry(list).unwrap();
        old.store(BYTES, 100).unwrap();
        replaced.store(BYTES, 100).unwrap();
        let mut report = json!({"token":"first","covers":9,"reclaim":0,"coverCount":1});
        scope.clone().report(&mut report, None).await;
        assert_eq!(report["covers"], 9 + BYTES.len() * 2);
        assert_eq!(report["coverCount"], 3);
        assert_eq!(report["reclaim"], BYTES.len() * 2);
        replaced.store(BYTES, 400).unwrap();
        let revised = scope.clone().entry(&list.replace("5068", "5069")).unwrap();
        assert!(revised.read(100).await.is_none());
        revised.store(BYTES, 100).unwrap();
        let mut clear = json!({"token":"second","freed":1});
        scope.clone().report(&mut clear, Some("first".into())).await;
        assert_eq!(clear["freed"], BYTES.len() + 1);
        assert!(old.read(50).await.is_none());
        assert!(replaced.read(400).await.unwrap().fresh);
        assert!(revised.read(50).await.is_some());
        let mut replay = json!({"token":"third","freed":0});
        scope.report(&mut replay, Some("first".into())).await;
        assert_eq!(replay["freed"], 0);
        assert_eq!(replay["coverCount"], 2);
    }
}
