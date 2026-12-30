//! Native Yandex Music catalogue, device login, and transfer operations.
//!
//! The caller owns profile epochs, permissions and the file mount. Returned
//! stream URLs are for the Rust transport only: never forward them to the UI.
mod auth;
mod credentials;
mod http;
mod library;
mod model;
mod offline;
mod playback;
mod receipts;
mod transfers;
mod versions;

mod sdk {
    include!(concat!(env!("OUT_DIR"), "/sdk.rs"));
}

use auth::{Auth, Session};
use http::Http;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;
use versions::Versions;

pub type Notify = Arc<dyn Fn(&str, Value) + Send + Sync>;
pub type Files = Arc<RwLock<HashMap<String, PathBuf>>>;
type Result<T> = std::result::Result<T, String>;
const CHANGED: &str = "Аккаунт изменился";
const CANCELLED: &str = "Обновление отменено";
const NO_ACCESS: &str = "Войдите в Яндекс";
const BUSY: &str = "Дождитесь окончания передачи или остановите её.";

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut output = String::with_capacity(2 * bytes.len());
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

pub struct Catalog {
    core: Arc<Core>,
}

struct Core {
    data: PathBuf,
    files: Files,
    notify: Notify,
    http: Http,
    auth: Mutex<Auth>,
    versions: RwLock<Arc<Versions>>,
    index_loaded: OnceCell<()>,
    initialized: OnceCell<()>,
    restored: CancellationToken,
    updating: tokio::sync::Mutex<Result<()>>,
    favorites: Slot,
    transfer: Slot,
    exporting: Slot,
}

/// Each call holds a snapshot of its session. Replacing it cancels *all* old
/// work, including futures waiting on an HTTP response or token renewal.
struct Api<'a> {
    core: &'a Arc<Core>,
    session: &'a Arc<Session>,
}

impl Catalog {
    pub fn new(data: PathBuf, files: Files, notify: Notify) -> Self {
        Self {
            core: Arc::new(Core {
                data,
                files,
                notify,
                http: Http::new(),
                auth: Mutex::default(),
                versions: RwLock::default(),
                index_loaded: OnceCell::new(),
                initialized: OnceCell::new(),
                restored: CancellationToken::new(),
                updating: tokio::sync::Mutex::new(Ok(())),
                favorites: Slot::default(),
                transfer: Slot::default(),
                exporting: Slot::default(),
            }),
        }
    }

    pub async fn restore(&self) {
        self.core
            .initialized
            .get_or_init(|| async {
                tokio::join!(self.core.restore_versions(), self.core.restore_session());
                self.core.restored.cancel();
            })
            .await;
    }

    pub fn account(&self) -> Value {
        self.core.session().account.clone()
    }

    /// Cancel detached authorization and ongoing session work, leaving
    /// protected credentials intact for the next process start.
    pub fn shutdown(&self) {
        self.core.stop_login(None);
        self.core.session().stop.cancel();
    }

    pub async fn call(&self, name: &str, args: &[Value]) -> Result<Value> {
        let core = &self.core;
        let arg = |i: usize| args.get(i).unwrap_or(&Value::Null);
        match name {
            "__identity" => {
                let _ =
                    tokio::time::timeout(Duration::from_secs(3), core.restored.cancelled()).await;
                return Ok(self.account());
            }
            "account" => return Ok(self.account()),
            "reconnect" => return core.reconnect(arg(0)).await,
            "cancelCatalogCache" => {
                let session = core.session();
                if model::id_text(arg(1)) == model::id_text(&session.account["uid"]) {
                    session.cache.cancel(arg(0).as_u64().unwrap_or_default());
                }
                return Ok(Value::Null);
            }
            "login" => {
                core.login(arg(0)["requestId"].as_u64().filter(|n| *n > 0));
                return Ok(Value::Null);
            }
            "stopLogin" => {
                core.stop_login(arg(0)["requestId"].as_u64().filter(|n| *n > 0));
                return Ok(Value::Null);
            }
            "logout" => {
                core.logout().await?;
                return Ok(Value::Null);
            }
            "copyCode" => return core.copy_code(arg(0)),
            "versions" => {
                core.restore_versions().await;
                let db = core.db();
                return tokio::task::spawn_blocking(move || db.public())
                    .await
                    .map_err(|_| "База версий недоступна".into());
            }
            "refresh" => {
                core.refresh_versions().await?;
                return Ok(Value::Null);
            }
            "cancelExport" => {
                core.exporting.cancel(None);
                return Ok(Value::Null);
            }
            "cancelFavorites" => {
                if !arg(0).is_null() {
                    core.favorites.cancel(Some(arg(0)));
                }
                return Ok(Value::Null);
            }
            _ => {}
        }
        let session = core.session();
        let api = Api {
            core,
            session: &session,
        };
        let enabled = arg(1).as_bool().unwrap_or(false);
        let work = async {
            match name {
                "chart" => api.chart().await,
                "search" => api.search(arg(0), args.get(1)).await,
                "versionMatches" => core.version_matches(arg(0), &session.stop).await,
                "trackDetails" => api.track_details(arg(0)).await,
                "sharedTracks" => api.shared_tracks(arg(0)).await,
                "album" => api.album(arg(0), enabled).await,
                "artist" => api.artist(arg(0), enabled).await,
                "playlist" | "playlistWarm" => {
                    api.playlist(arg(0), arg(1), arg(2), name == "playlistWarm")
                        .await
                }
                "avatar" => api.avatar().await,
                "favorites" => api.favorites(arg(0)).await,
                "playlists" => api.playlists(arg(0)).await,
                "playlistSnapshot" => api.playlist_snapshot(arg(0)).await,
                "library" => {
                    let (tracks, mut lists) =
                        tokio::try_join!(api.favorites(&Value::Null), api.playlists(&Value::Null))?;
                    let mut result = json!({});
                    result["tracks"] = tracks;
                    result["playlists"] = lists["items"].take();
                    Ok(result)
                }
                "like" => api.like(arg(0), enabled).await,
                "cacheFavorite" => api.cache_favorite(arg(0), enabled, arg(2)).await,
                "wave" => api.wave(arg(0)).await,
                "similar" => api.similar(arg(0)).await,
                "lyrics" => api.lyrics(arg(0), enabled).await,
                "stream" => {
                    api.stream(arg(0), enabled, arg(2), arg(3) == "native")
                        .await
                }
                "scanQuality" => Ok(api
                    .stream(arg(0), false, &json!("best"), arg(1) == "native")
                    .await?["tag"]
                    .take()),
                "catalogPreview" => api.preview(arg(1), arg(2)).await,
                "upload" => api.export(arg(0), arg(1), arg(2)).await,
                "__yandexFiles" => api.files(arg(0), arg(1)).await,
                _ => Err("Нет команды".into()),
            }
        };
        tokio::select! {
            biased;
            _ = session.stop.cancelled() => Err(CHANGED.into()),
            result = work => {
                if session.stop.is_cancelled() { Err(CHANGED.into()) } else { result }
            },
        }
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Core {
    fn session(&self) -> Arc<Session> {
        self.auth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session
            .clone()
    }
    fn db(&self) -> Arc<Versions> {
        self.versions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

#[derive(Default)]
struct Slot(Mutex<Option<Arc<Job>>>);
struct Job {
    key: Value,
    stop: CancellationToken,
}
struct Active<'a> {
    slot: &'a Slot,
    job: Arc<Job>,
}
impl Slot {
    fn start(&self, key: Value, replace: bool, busy: &str) -> Result<Active<'_>> {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = &*current {
            if !replace {
                return Err(busy.into());
            }
            old.stop.cancel();
        }
        let job = Arc::new(Job {
            key,
            stop: CancellationToken::new(),
        });
        *current = Some(job.clone());
        Ok(Active { slot: self, job })
    }
    fn cancel(&self, key: Option<&Value>) {
        if let Some(job) = self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            && key.is_none_or(|k| k == &job.key)
        {
            job.stop.cancel();
        }
    }
}
impl Drop for Active<'_> {
    fn drop(&mut self) {
        let mut current = self.slot.0.lock().unwrap_or_else(|e| e.into_inner());
        if current
            .as_ref()
            .is_some_and(|job| Arc::ptr_eq(&self.job, job))
        {
            *current = None;
        }
        self.job.stop.cancel();
    }
}

#[cfg(test)]
mod tests;
