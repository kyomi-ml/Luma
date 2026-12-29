//! In-process Windows player services. Both UI paths use the same local
//! library, Yandex identity, cancellation, publications and media capabilities.
//! There is no child process, shell command or JSON serialization over stdio.
mod media;
use luma_catalog::{Catalog, Files};
use luma_files::Library;
use luma_links::{Links, http::Server};
pub use luma_links::{Notify, Reply};
pub use media::StreamLease;
use serde_json::{Value, json};
use std::{
    io,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub struct Runtime {
    catalog: Arc<Catalog>,
    library: Arc<Library>,
    media: Arc<media::Gateway>,
    links: Arc<Links>,
    listener: Mutex<Option<Server>>,
    dead: AtomicBool,
    cancel: CancellationToken,
}
fn uid(v: &Value) -> Option<String> {
    match &v["uid"] {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
impl Runtime {
    pub async fn start(profile: &Path, notify: Notify) -> io::Result<Self> {
        let files = Files::default();
        let library = Arc::new(Library::new(profile.to_owned(), files.clone()));
        let links = Arc::new(Links::new(profile, notify.clone()));
        let media = Arc::new(media::Gateway::new(
            files.clone(),
            library.clone(),
            notify.clone(),
        )?);
        let gate = media.clone();
        let listener = Server::bind(Ipv4Addr::LOCALHOST, 36, move |request, _| {
            let gate = gate.clone();
            async move { gate.respond(request).await }
        })
        .await?;
        media.bind(listener.address());
        let observer = media.clone();
        let on_event: Notify = Arc::new(move |event, payload| {
            if event == "account" {
                observer.switch(uid(&payload), false)
            }
            notify(event, payload)
        });
        let catalog = Arc::new(Catalog::new(profile.to_path_buf(), files, on_event));
        let cancel = CancellationToken::new();
        let restoring = catalog.clone();
        let owner = media.clone();
        let closing = cancel.clone();
        tokio::spawn(async move {
            tokio::select! {
                _=closing.cancelled()=>{},
                _=restoring.restore()=>owner.switch(uid(&restoring.account()),false),
            }
        });
        Ok(Self {
            catalog,
            library,
            links,
            media,
            listener: Mutex::new(Some(listener)),
            dead: AtomicBool::new(false),
            cancel,
        })
    }

    pub fn account(&self) -> Value {
        self.catalog.account()
    }
    pub async fn file(&self, key: &str) -> Option<PathBuf> {
        self.media.file(key).await
    }
    pub fn base(&self) -> String {
        self.media.base().to_owned()
    }
    /// Retain the mounted stream key while a native decoder can seek it.
    pub fn retain_stream(&self, local_url: &str) -> Result<StreamLease, String> {
        self.media.retain(local_url)
    }

    pub fn stop(&self) {
        if !self.dead.swap(true, Ordering::AcqRel) {
            self.cancel.cancel();
            self.catalog.shutdown();
            self.listener.lock().unwrap().take();
            self.media.switch(None, true);
        }
    }
    pub async fn shutdown(&self) {
        self.stop();
        self.links.revoke().await;
    }

    pub async fn request(&self, name: &str, args: Value) -> Reply {
        let Value::Array(args) = args else {
            return Err("Неверные параметры".into());
        };
        let seconds = match name {
            "upload"
            | "__yandexFiles"
            | "__folder"
            | "offlineAvailability"
            | "readCatalogTags"
            | "favorites"
            | "library"
            | "catalogPreview" => 1800,
            _ => 120,
        };
        tokio::select! {
            biased;
            _=self.cancel.cancelled()=>Err("Плеер завершает работу".into()),
            result=tokio::time::timeout(Duration::from_secs(seconds),self.dispatch(name,args))=>{
                result.map_err(|_|"Время ожидания истекло".to_string())?
            }
        }
    }
    async fn dispatch(&self, name: &str, mut args: Vec<Value>) -> Reply {
        match name {
            "init" => Ok(json!(self.media.base())),
            "__mount" => {
                let paths = args.first_mut().map(Value::take).unwrap_or_default();
                let append = args.get(1).is_some_and(|x| x == true);
                if !append {
                    self.media.switch(uid(&self.account()), true);
                }
                let media = self.media.clone();
                tokio::task::spawn_blocking(move || media.mount(paths, append))
                    .await
                    .map_err(|_| "Не удалось открыть файлы")?
            }
            "pick"
            | "__folder"
            | "__cancelFolder"
            | "readCatalogTags"
            | "savedCopies"
            | "cacheReport"
            | "clearCache"
            | "offlineAvailability"
            | "cancelAvailability" => {
                let owner = uid(&self.account());
                let result = self.library.call_owned(name, args, owner.as_deref()).await;
                if name == "savedCopies" && uid(&self.account()) != owner {
                    return Ok(json!([]));
                }
                result
            }
            "presence" | "__queuePresence" | "remote" | "remoteStatus" | "obsStart"
            | "obsUpdate" | "obsStop" | "widgetNow" => self.links.call(name, &args).await,
            "revoke" => {
                self.links.revoke().await;
                Ok(Value::Null)
            }
            "stream" => {
                let ticket = self.media.ticket();
                let source = self.catalog.call(name, &args).await?;
                self.media.publish(ticket, source)
            }
            "logout" => {
                self.media.switch(None, true);
                let (_, result) = tokio::join!(self.links.revoke(), self.catalog.call(name, &args));
                self.media.switch(uid(&self.account()), false);
                result
            }
            _ => self.catalog.call(name, &args).await,
        }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop()
    }
}
