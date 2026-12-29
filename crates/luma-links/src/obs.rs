use crate::{
    Reply,
    http::{HttpRequest, HttpResponse, Server, empty, reply},
    media,
};
use serde_json::{Value, json};
use std::net::Ipv4Addr;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use tokio::time::Instant;
use uuid::Uuid;

const OBS_ERR: &str = "Не удалось запустить источник OBS";
struct Track {
    song: Value,
    at: Instant,
    rate: f64,
    duration: f64,
    position: f64,
}
impl Track {
    fn new(raw: &Value) -> Option<Self> {
        if raw["status"] != "playing" {
            return None;
        }
        let song = media::visible(raw)?;
        let rate = raw["rate"]
            .as_f64()
            .filter(|n| *n > 0.0 && *n <= 8.0)
            .unwrap_or(1.0);
        let nonnegative = |field: &str| raw[field].as_f64().unwrap_or_default().max(0.0);
        Some(Self {
            song,
            rate,
            duration: nonnegative("duration"),
            position: nonnegative("position"),
            at: Instant::now(),
        })
    }
    fn public(&self) -> Option<Value> {
        let elapsed = self.at.elapsed().as_secs_f64();
        let position = self.position + self.rate * elapsed;
        if elapsed > 15.0 || self.duration > 0.0 && position >= self.duration {
            return None;
        }
        Some(
            json!({"status":"playing","title":self.song["title"],"artist":self.song["artist"],
            "position":(position*1000.0).floor()/1000.0,"duration":self.duration}),
        )
    }
}

struct Publication {
    _server: Server,
    track: Arc<Mutex<Option<Track>>>,
    session: String,
    sequence: Option<u64>,
}
#[derive(Default)]
pub struct Overlay {
    live: Mutex<Option<Publication>>,
    generation: Arc<AtomicU64>,
}

impl Overlay {
    pub fn stop(&self, session: &Value) -> bool {
        let mut guard = self.live.lock().unwrap();
        if !session.is_null() && guard.as_ref().is_none_or(|p| p.session != *session) {
            return false;
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        guard.take().is_some()
    }
    pub fn update(&self, session: &Value, seq: &Value, track: &Value) -> bool {
        let mut guard = self.live.lock().unwrap();
        let Some(p) = guard.as_mut().filter(|p| p.session == *session) else {
            return false;
        };
        if let Some(n) = seq
            .as_u64()
            .filter(|&n| n <= 9_007_199_254_740_991 && Some(n) > p.sequence)
        {
            p.sequence = Some(n);
            *p.track.lock().unwrap() = Track::new(track);
        }
        true
    }
    pub async fn start(&self, session: &Value) -> Reply {
        let session = session
            .as_str()
            .filter(|s| s.len() == 36 && Uuid::try_parse(s).is_ok())
            .ok_or("Проверьте сеанс OBS")?
            .to_owned();
        let version = {
            let mut slot = self.live.lock().unwrap();
            let version = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            *slot = None;
            version
        };
        let track = Arc::new(Mutex::new(None));
        let key = format!("/{}/", Uuid::new_v4().simple());
        let handler = Arc::new(Handler {
            version,
            generation: self.generation.clone(),
            key: key.clone(),
            track: track.clone(),
            nonce: Uuid::new_v4().simple().to_string(),
        });
        let server = Server::bind(Ipv4Addr::LOCALHOST, 12, move |request, _| {
            let handler = handler.clone();
            async move { handler.handle(request) }
        })
        .await
        .map_err(|_| OBS_ERR)?;
        let url = format!("http://{}{key}", server.address());
        let mut slot = self.live.lock().unwrap();
        if self.generation.load(Ordering::Acquire) != version {
            return Err(OBS_ERR.into());
        }
        *slot = Some(Publication {
            _server: server,
            session,
            track,
            sequence: None,
        });
        Ok(json!({"url":url,"json":format!("{url}now.json")}))
    }
}

struct Handler {
    version: u64,
    generation: Arc<AtomicU64>,
    key: String,
    nonce: String,
    track: Arc<Mutex<Option<Track>>>,
}
impl Handler {
    fn handle(&self, request: HttpRequest) -> HttpResponse {
        let h = request.headers();
        let host = h["host"].to_str().unwrap_or_default();
        if self.version != self.generation.load(Ordering::Acquire)
            || h.get("origin")
                .is_some_and(|o| o != format!("http://{host}").as_str())
            || h.get("sec-fetch-site")
                .is_some_and(|s| s != "same-origin" && s != "none")
        {
            return empty(403);
        }
        if request.method() != hyper::Method::GET {
            return empty(405);
        }
        let path = request.uri().path_and_query().map_or("", |p| p.as_str());
        let mut response = if path == self.key {
            reply(
                200,
                "text/html; charset=utf-8",
                include_str!("obs.html").replace("$nonce", &self.nonce),
            )
        } else if path.strip_prefix(&self.key) == Some("now.json") {
            let state = self
                .track
                .lock()
                .unwrap()
                .as_ref()
                .and_then(Track::public)
                .unwrap_or_else(|| json!({"status":"stopped"}));
            reply(200, "application/json", state.to_string())
        } else {
            return empty(404);
        };
        response.headers_mut().insert(
            "cross-origin-resource-policy",
            "same-origin".parse().unwrap(),
        );
        response.headers_mut().insert("content-security-policy",format!("default-src 'none'; script-src 'nonce-{}'; style-src 'nonce-{}'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",self.nonce,self.nonce).parse().unwrap());
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::get;
    #[tokio::test]
    async fn local_key_order_redaction_and_revocation() {
        let obs = Overlay::default();
        let id = json!(Uuid::new_v4().to_string());
        let info = obs.start(&id).await.unwrap();
        let url = &info["json"].as_str().unwrap()[7..];
        let split = url.find('/').unwrap();
        let (host, path) = url.split_at(split);
        let track = json!({"status":"playing","title":"Study","artist":"Voice","rate":1,"duration":50,"cover":"private","line":"private"});
        assert!(obs.update(&id, &json!(2), &track));
        assert!(obs.update(&id, &json!(1), &Value::Null));
        let data = get(host, path, "").await;
        assert!(data.contains("Study") && !data.contains("private"));
        assert!(
            get(host, path, "Origin: https://example.invalid\r\n")
                .await
                .starts_with("HTTP/1.1 403")
        );
        assert!(get(host, "/", "").await.starts_with("HTTP/1.1 404"));
        assert!(obs.update(
            &id,
            &json!(3),
            &json!({"title":"track","private":true,"status":"playing"})
        ));
        assert!(
            get(host, path, "")
                .await
                .ends_with("{\"status\":\"stopped\"}")
        );
        let second = json!(Uuid::new_v4().to_string());
        assert!(!obs.stop(&second));
        assert!(obs.stop(&id));
        assert!(!obs.update(&id, &json!(4), &track));
    }
    #[tokio::test(start_paused = true)]
    async fn expires_instead_of_showing_old_track() {
        let t = Track::new(&json!({"title":"test","status":"playing","duration":100})).unwrap();
        tokio::time::advance(std::time::Duration::from_secs(16)).await;
        assert!(t.public().is_none());
    }
}
