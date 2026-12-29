//! Range-capable access to mounted files and short-lived provider streams.
//! Signed upstream URLs never cross this boundary, even in errors.
use super::{Files, Library, Notify, Reply};
use bytes::Bytes;
use futures_util::{Stream, StreamExt, TryStreamExt};
use http_body_util::{BodyExt, StreamBody};
use hyper::{Method, Response, body::Frame, header};
use luma_links::http::{HttpRequest, HttpResponse, empty};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::{io::ReaderStream, sync::CancellationToken};
use uuid::Uuid;

const ORIGIN: &str = "http://tauri.localhost";
const INVALID: &str = "Источник недоступен";
const SOURCE_LIMIT: usize = 14;
/// Keeps one current, prepared or preview entry eligible for later Range
/// reads. No URL or user data is held here. Account switches always revoke
/// the underlying session, even if a decoder has not released its lease.
#[must_use]
pub struct StreamLease {
    _active: Arc<()>,
}

#[derive(Clone)]
struct Source {
    key: String,
    url: reqwest::Url,
    tag: String,
    active: Weak<()>,
}

#[derive(Default)]
struct Session {
    owner: Option<String>,
    epoch: CancellationToken,
    sources: VecDeque<Source>,
}
pub(super) struct Gateway {
    files: Files,
    library: Arc<Library>,
    notify: Notify,
    session: Mutex<Session>,
    bind: OnceLock<String>,
    prefix: String,
    http: reqwest::Client,
}
impl Gateway {
    pub fn new(files: Files, library: Arc<Library>, notify: Notify) -> io::Result<Self> {
        // Respect OS connectivity settings. Redirects are limited to HTTPS.
        let http = reqwest::Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(12))
            // Bound individual reads. The player can consume a stream over
            // hours, or stop requesting chunks altogether while paused.
            .read_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(2)
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map_err(|_| io::Error::other("Сетевая служба недоступна"))?;
        Ok(Self {
            files,
            library,
            notify,
            http,
            session: Default::default(),
            bind: OnceLock::new(),
            prefix: format!("/{}/", Uuid::new_v4()),
        })
    }
    pub fn bind(&self, address: SocketAddr) {
        let _ = self.bind.set(format!("http://{address}{}", self.prefix));
    }
    pub fn base(&self) -> &str {
        self.bind.get().map(String::as_str).unwrap_or_default()
    }
    pub fn mount(&self, paths: Value, append: bool) -> Reply {
        let Value::Object(records) = paths else {
            return Err("Нет списка файлов".into());
        };
        let mut next = HashMap::with_capacity(records.len());
        for (key, value) in records {
            if !valid(&key) {
                continue;
            }
            if let Value::String(p) = value {
                let path = PathBuf::from(p);
                if path.is_absolute() {
                    next.insert(key, path);
                }
            }
        }
        let mut files = self.files.write().map_err(|_| "Медиатека недоступна")?;
        if append {
            files.extend(next)
        } else {
            let old = std::mem::replace(&mut *files, next);
            drop(files);
            drop(old);
        }
        Ok(Value::Null)
    }
    pub fn switch(&self, owner: Option<String>, force: bool) {
        let mut s = self.session.lock().unwrap();
        if s.owner != owner || force {
            s.epoch.cancel();
            self.library.set_account(owner.as_deref());
            *s = Session {
                owner,
                ..Default::default()
            };
        }
    }
    pub fn ticket(&self) -> CancellationToken {
        self.session.lock().unwrap().epoch.clone()
    }
    pub fn publish(&self, ticket: CancellationToken, data: Value) -> Reply {
        let raw = data["url"].as_str().ok_or(INVALID)?;
        let url = reqwest::Url::parse(raw).map_err(|_| INVALID)?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(INVALID.into());
        }
        let mut s = self.session.lock().unwrap();
        if ticket.is_cancelled() {
            return Err("Профиль изменён".into());
        }
        let key = Uuid::new_v4().to_string();
        let tag = data["tag"].as_str().unwrap_or("").to_string();
        if s.sources.len() >= SOURCE_LIMIT {
            let stale = s
                .sources
                .iter()
                .position(|v| v.active.strong_count() == 0)
                .ok_or(INVALID)?;
            s.sources.remove(stale);
        }
        let value = json!({"url":format!("{}stream/{key}",self.base()),"tag":tag,"preferred":data["preferred"]==true});
        s.sources.push_back(Source {
            key,
            url,
            tag,
            active: Weak::new(),
        });
        Ok(value)
    }

    pub fn retain(&self, local_url: &str) -> Result<StreamLease, String> {
        let key = local_url
            .strip_prefix(self.base())
            .and_then(|path| path.strip_prefix("stream/"))
            .ok_or(INVALID)?;
        let mut session = self.session.lock().map_err(|_| INVALID)?;
        let source = session
            .sources
            .iter_mut()
            .find(|source| source.key == key)
            .ok_or(INVALID)?;
        let active = source.active.upgrade().unwrap_or_default();
        source.active = Arc::downgrade(&active);
        Ok(StreamLease { _active: active })
    }

    pub async fn file(&self, key: &str) -> Option<PathBuf> {
        if !valid(key) {
            return None;
        }
        if let Some(hash) = key.strip_prefix("cloud-") {
            if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let (owner, cancel) = {
                let session = self.session.lock().ok()?;
                (session.owner.clone()?, session.epoch.clone())
            };
            let path = self.library.saved_copy(&owner, hash).await?;
            return (!cancel.is_cancelled()).then_some(path);
        }
        self.files.read().ok()?.get(key).cloned()
    }
    pub async fn respond(&self, request: HttpRequest) -> HttpResponse {
        let Some(path) = request.uri().path().strip_prefix(&self.prefix) else {
            return empty(403);
        };
        if request
            .headers()
            .get(header::ORIGIN)
            .is_some_and(|s| s != ORIGIN)
        {
            return empty(403);
        }
        let mut reply = match *request.method() {
            Method::OPTIONS => empty(204),
            Method::GET | Method::HEAD => {
                self.load(path, request.method(), request.headers().get(header::RANGE))
                    .await
            }
            _ => empty(405),
        };
        let headers = reply.headers_mut();
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, ORIGIN.parse().unwrap());
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            "GET,HEAD,OPTIONS".parse().unwrap(),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            "range,content-type".parse().unwrap(),
        );
        headers.insert(
            "access-control-allow-private-network",
            "true".parse().unwrap(),
        );
        headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
        reply
    }

    async fn load(
        &self,
        path: &str,
        method: &Method,
        range: Option<&header::HeaderValue>,
    ) -> HttpResponse {
        let Some((area, key)) = path.split_once('/') else {
            return empty(404);
        };
        if !valid(key) {
            return empty(404);
        }
        let range = match range {
            None => None,
            Some(s) => match s.to_str() {
                Ok(s) if parse_range(s).is_some() => Some(s),
                _ => return empty(416),
            },
        };
        match area {
            "files" => {
                let cancellation = if key.starts_with("cloud-") {
                    self.ticket()
                } else {
                    CancellationToken::new()
                };
                let Some(path) = self.file(key).await else {
                    return empty(404);
                };
                local(&path, range, method == Method::HEAD, cancellation).await
            }
            "stream" => {
                let (source, cancellation) = {
                    let session = self.session.lock().unwrap();
                    let Some(source) = session.sources.iter().find(|x| x.key == key) else {
                        return empty(404);
                    };
                    (source.clone(), session.epoch.clone())
                };
                self.proxy(source, method, range, cancellation).await
            }
            _ => empty(404),
        }
    }
    async fn proxy(
        &self,
        source: Source,
        method: &Method,
        range: Option<&str>,
        cancel: CancellationToken,
    ) -> HttpResponse {
        let mut request = self.http.request(method.clone(), source.url);
        if let Some(interval) = range {
            request = request.header(header::RANGE, interval);
        }
        let res = match open_response(&cancel, Duration::from_secs(15), request.send()).await {
            Ok(response) => response,
            Err(status) => return empty(status),
        };
        if !res.status().is_success() {
            return empty(res.status().as_u16());
        }
        let mut out = empty(res.status().as_u16());
        for h in [
            header::CONTENT_LENGTH,
            header::CONTENT_RANGE,
            header::CONTENT_TYPE,
            header::ACCEPT_RANGES,
        ] {
            if let Some(value) = res.headers().get(&h) {
                out.headers_mut().insert(h, value.clone());
            }
        }
        if source.tag == "Оригинал" {
            out.headers_mut()
                .insert(header::CONTENT_TYPE, "audio/mpeg".parse().unwrap());
        }
        if method == Method::HEAD {
            return out;
        }
        let mut header =
            if source.tag == "FLAC · Lossless" && range.is_none_or(|r| r.starts_with("bytes=0-")) {
                Some(Vec::new())
            } else {
                None
            };
        let notify = self.notify.clone();
        let url = format!("{}stream/{}", self.base(), source.key);
        let chunks = res
            .bytes_stream()
            .map_ok(move |bytes| {
                if let Some(buf) = &mut header {
                    buf.extend_from_slice(&bytes[..bytes.len().min(65536 - buf.len())]);
                    if let Some(label) = flac(buf) {
                        notify("format", json!({"url":url,"label":label}));
                        header = None;
                    } else if buf.len() == 65536 {
                        header = None;
                    }
                }
                bytes
            })
            .map_err(|_| io::Error::other("Ошибка чтения потока"));
        stream(out, chunks, cancel)
    }
}

// A deadline across redirects and connection setup, independent of how
// long it will subsequently take to consume the response body.
async fn open_response<T, E>(
    cancel: &CancellationToken,
    deadline: Duration,
    request: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, u16> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(404),
        response = tokio::time::timeout(deadline, request) => match response {
            Err(_) => Err(504),
            Ok(Err(_)) => Err(502),
            Ok(Ok(reply)) => Ok(reply),
        }
    }
}

fn stream<S>(mut response: HttpResponse, items: S, cancel: CancellationToken) -> HttpResponse
where
    S: Stream<Item = io::Result<Bytes>> + Send + 'static,
{
    let frames = items
        .take_until(cancel.cancelled_owned())
        .map_ok(Frame::data);
    *response.body_mut() = StreamBody::new(frames).boxed_unsync();
    response
}

fn valid(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 256
        && !key.contains(['/', '\\', '?', '#', '\0'])
        && !matches!(key, "." | "..")
}

fn parse_range(range: &str) -> Option<(Option<u64>, Option<u64>)> {
    let (a, b) = range.strip_prefix("bytes=")?.split_once('-')?;
    if a.is_empty() && b.is_empty() || !a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit()) {
        return None;
    }
    let start = if a.is_empty() {
        None
    } else {
        Some(a.parse().ok()?)
    };
    let end = if b.is_empty() {
        None
    } else {
        Some(b.parse().ok()?)
    };
    Some((start, end))
}

fn bounds(size: u64, range: Option<&str>) -> Option<(u64, u64)> {
    let mut end = size.checked_sub(1)?;
    let Some(value) = range else {
        return Some((0, end));
    };
    let (start, finish) = parse_range(value)?;
    let start = match start {
        Some(n) => {
            if let Some(limit) = finish {
                end = end.min(limit);
            }
            n
        }
        None => size.saturating_sub(finish?),
    };
    (start <= end).then_some((start, end))
}
async fn local(
    path: &Path,
    range: Option<&str>,
    head: bool,
    cancel: CancellationToken,
) -> HttpResponse {
    let Ok(mut file) = tokio::fs::File::open(path).await else {
        return empty(404);
    };
    let Ok(info) = file.metadata().await else {
        return empty(404);
    };
    if !info.is_file() || cancel.is_cancelled() {
        return empty(404);
    }
    let size = info.len();
    let Some((a, b)) = bounds(size, range) else {
        let mut r = empty(416);
        r.headers_mut().insert(
            header::CONTENT_RANGE,
            format!("bytes */{size}").parse().unwrap(),
        );
        return r;
    };
    let length = b - a + 1;
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "wav" | "wave" => "audio/wav",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" | "m4b" | "mp4" => "audio/mp4",
        "aac" => "audio/aac",
        "webm" => "audio/webm",
        "ogg" | "opus" | "oga" => "audio/ogg",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "application/octet-stream",
    };
    let mut response = Response::builder()
        .status(if range.is_some() { 206 } else { 200 })
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, length)
        .header(header::ACCEPT_RANGES, "bytes");
    if range.is_some() {
        response = response.header(header::CONTENT_RANGE, format!("bytes {a}-{b}/{size}"))
    }
    let response = response.body(empty(200).into_body()).unwrap();
    if head {
        return response;
    }
    if a > 0 && file.seek(io::SeekFrom::Start(a)).await.is_err() {
        return empty(416);
    }
    stream(
        response,
        ReaderStream::with_capacity(file.take(length), 64 * 1024),
        cancel,
    )
}

fn flac(data: &[u8]) -> Option<String> {
    let start = if data.starts_with(b"fLaC") {
        4
    } else if data.get(4..8)? == b"ftyp" {
        data[8..].windows(4).position(|s| s == b"dfLa")? + 16
    } else {
        return None;
    };
    let block = data.get(start..start + 38)?;
    if block[0] & 127 != 0 || block[1..4] != [0, 0, 34] {
        return None;
    }
    let info = u32::from_be_bytes(block[14..18].try_into().ok()?);
    let rate = info >> 12;
    let bits = ((info >> 4) & 31) + 1;
    if !(8000..=768000).contains(&rate) || bits < 8 {
        return None;
    }
    let quality = if bits >= 24 && rate > 48000 {
        "Hi-Res"
    } else {
        "Lossless"
    };
    let khz = (rate as f64 / 1000.).to_string().replace('.', ",");
    Some(format!("FLAC · {quality} · {bits} бит · {khz} кГц"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use luma_links::http::Server;
    use std::net::Ipv4Addr;

    #[tokio::test]
    async fn opening_is_bounded_and_revocation_wins_even_with_ready_headers() {
        use std::future::{pending, ready};
        let cancel = CancellationToken::new();
        let deadline = Duration::from_millis(1);
        assert_eq!(
            open_response(&cancel, deadline, pending::<Result<(), ()>>()).await,
            Err(504)
        );
        assert_eq!(
            open_response(&cancel, deadline, ready(Err::<(), _>("upstream"))).await,
            Err(502)
        );
        cancel.cancel();
        let mut polled = false;
        let result = open_response(&cancel, deadline, async {
            polled = true;
            Ok::<_, ()>(())
        })
        .await;
        assert_eq!(result, Err(404));
        assert!(!polled);
    }

    #[tokio::test]
    async fn pause_can_outlive_connection_deadline_but_not_account_switch() {
        let cancel = CancellationToken::new();
        let deadline = Duration::from_millis(1);
        let body = futures_util::stream::iter([
            Ok(Bytes::from_static(b"first")),
            Ok(Bytes::from_static(b"second")),
            Ok(Bytes::from_static(b"revoked")),
        ]);
        let chunks = open_response(&cancel, deadline, std::future::ready(Ok::<_, ()>(body)))
            .await
            .unwrap();
        let mut response = stream(empty(200), chunks, cancel.clone());
        for expected in [b"first".as_slice(), b"second"] {
            tokio::time::sleep(deadline * 4).await;
            let frame = response.body_mut().frame().await.unwrap().unwrap();
            assert_eq!(frame.into_data().unwrap().as_ref(), expected);
        }
        cancel.cancel();
        assert!(response.body_mut().frame().await.is_none());
    }

    #[test]
    fn intervals_and_native_or_boxed_flac() {
        assert_eq!(bounds(10, Some("bytes=-3")), Some((7, 9)));
        assert_eq!(bounds(10, Some("bytes=7-12")), Some((7, 9)));
        assert_eq!(bounds(10, Some("bytes=0-")), Some((0, 9)));
        for s in [
            "bytes=-",
            "bytes=-0",
            "bytes=1-0",
            "bytes=10-",
            "bytes=0-1,4-8",
            "bytes=0-+5",
            "bytes=18446744073709551616-",
        ] {
            assert!(bounds(10, Some(s)).is_none());
        }
        let mut block = [0; 38];
        block[3] = 34;
        block[14..18].copy_from_slice(&((96000u32 << 12) | (23 << 4)).to_be_bytes());
        for prefix in [b"fLaC".as_slice(), b"1234ftypabcddfLa0000"] {
            let bytes = [prefix, block.as_slice()].concat();
            assert!(flac(&bytes[..bytes.len() - 1]).is_none());
            assert_eq!(flac(&bytes).unwrap(), "FLAC · Hi-Res · 24 бит · 96 кГц");
        }
    }

    #[tokio::test]
    async fn signed_urls_are_not_disclosed_and_leases_follow_account() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::default();
        let lib = Arc::new(Library::new(dir.path().into(), files.clone()));
        let gate = Gateway::new(files, lib, Arc::new(|_, _| {})).unwrap();
        gate.bind("127.0.0.1:101".parse().unwrap());
        let source = json!({"url":"https://example.invalid/signed?private=1","tag":"FLAC"});
        let ticket = gate.ticket();
        let result = gate.publish(ticket.clone(), source.clone()).unwrap();
        assert!(!result.to_string().contains("signed"));
        gate.switch(Some("1".into()), false);
        assert!(gate.publish(ticket, source.clone()).is_err());
        assert!(gate.session.lock().unwrap().sources.is_empty());
        for _ in 0..16 {
            gate.publish(gate.ticket(), source.clone()).unwrap();
        }
        assert_eq!(gate.session.lock().unwrap().sources.len(), 14);
    }

    #[tokio::test]
    async fn seekable_slots_survive_preview_churn_but_never_account_switches() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::default();
        let lib = Arc::new(Library::new(dir.path().into(), files.clone()));
        let gate = Gateway::new(files, lib, Arc::new(|_, _| {})).unwrap();
        gate.bind("127.0.0.1:101".parse().unwrap());
        let source = json!({"url":"https://example.invalid/audio","tag":"FLAC"});
        let publish = || {
            gate.publish(gate.ticket(), source.clone()).unwrap()["url"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let current = publish();
        let hold = gate.retain(&current).unwrap();
        let next = publish();
        let scheduled = gate.retain(&next).unwrap();
        let stale = publish();
        for _ in 0..50 {
            let url = publish();
            let _preview = gate.retain(&url).unwrap();
        }
        assert!(gate.retain(&stale).is_err());
        assert!(gate.retain(&current).is_ok() && gate.retain(&next).is_ok());
        assert!(
            gate.retain(&current.replace("127.0.0.1", "localhost"))
                .is_err()
        );
        assert_eq!(gate.session.lock().unwrap().sources.len(), SOURCE_LIMIT);
        drop(hold);
        publish();
        assert!(gate.retain(&current).is_err());
        assert!(gate.retain(&next).is_ok());
        gate.switch(Some("2".into()), true);
        assert!(gate.retain(&next).is_err());
        drop(scheduled);
        let all: Vec<_> = (0..SOURCE_LIMIT)
            .map(|_| gate.retain(&publish()).unwrap())
            .collect();
        assert!(gate.publish(gate.ticket(), source.clone()).is_err());
        assert_eq!(gate.session.lock().unwrap().sources.len(), SOURCE_LIMIT);
        drop(all);
        publish();
    }

    #[tokio::test]
    async fn only_mounted_paths_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("пример.wav");
        tokio::fs::write(&path, b"0123456789").await.unwrap();
        let files = Files::default();
        let lib = Arc::new(Library::new(dir.path().into(), files.clone()));
        let gate = Arc::new(Gateway::new(files, lib, Arc::new(|_, _| {})).unwrap());
        gate.mount(json!({"chosen":path}), false).unwrap();
        let g = gate.clone();
        let server = Server::bind(Ipv4Addr::LOCALHOST, 2, move |r, _| {
            let g = g.clone();
            async move { g.respond(r).await }
        })
        .await
        .unwrap();
        gate.bind(server.address());
        let url = format!("{}files/chosen", gate.base());
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let r = client
            .get(&url)
            .header("Range", "bytes=-3")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 206);
        assert_eq!(r.headers()["content-range"], "bytes 7-9/10");
        assert_eq!(r.bytes().await.unwrap().as_ref(), b"789");
        let r = client.head(&url).send().await.unwrap();
        assert_eq!(r.headers()["content-length"], "10");
        assert_eq!(r.headers()["content-type"], "audio/wav");
        assert_eq!(
            client
                .get(&url)
                .header("Origin", "https://example.invalid")
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
        assert_eq!(
            client
                .get(&url)
                .header("Range", "bytes=-0")
                .send()
                .await
                .unwrap()
                .status(),
            416
        );
        gate.mount(json!({}), false).unwrap();
        assert_eq!(client.get(&url).send().await.unwrap().status(), 404);
    }
}
