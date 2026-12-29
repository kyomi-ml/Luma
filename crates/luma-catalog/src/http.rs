//! Credentials are only attached at the fixed music and avatar origins.
//! No request can forward cookies or OAuth headers through a redirect.
use crate::{Result, model::text, sdk};
use reqwest::{
    Client, Method, RequestBuilder, StatusCode,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue, RETRY_AFTER},
    multipart::{Form, Part},
    redirect::Policy,
};
use serde_json::Value;
use std::time::Duration;
use time::{OffsetDateTime, format_description::well_known::Rfc2822};
use tokio::{
    sync::Semaphore,
    time::{Instant, sleep, timeout},
};
use tokio_util::io::ReaderStream;
use url::Url;
use zeroize::Zeroizing;

const API: &str = "https://api.music.yandex.net";
const OAUTH: &str = "https://oauth.yandex.ru";
const JSON_LIMIT: usize = 32 * 1024 * 1024;
const INVALID: &str = "Яндекс вернул некорректные данные";
pub const SOURCE: &str = "Источник недоступен";
const GENERIC: &str = "Не удалось получить данные. Проверьте подключение и доступ к записи.";

pub struct Http {
    client: Option<Client>,
    capacity: Semaphore,
    music_limit: std::sync::Mutex<Option<Instant>>,
    #[cfg(test)]
    endpoint: std::sync::Mutex<Option<std::net::SocketAddr>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Network,
    Status(u16, u64),
    Invalid,
    Pending,
    Slow,
    Denied,
    Expired,
    Grant,
    Client,
}
type Reply<T> = std::result::Result<T, Failure>;

fn retry_after(value: &str) -> Option<u64> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(seconds);
    }
    let deadline = OffsetDateTime::parse(value, &Rfc2822).ok()?;
    Some((deadline.unix_timestamp() - OffsetDateTime::now_utc().unix_timestamp()).max(0) as u64)
}

impl Failure {
    fn status(status: StatusCode, retry: u64) -> Self {
        Self::Status(status.as_u16(), retry)
    }
    pub fn unauthorized(self) -> bool {
        matches!(self, Self::Status(401, _))
    }
    pub fn retry_delay(self) -> Option<Duration> {
        match self {
            Self::Network => Some(Duration::ZERO),
            Self::Status(408 | 429 | 500..=599, seconds) => {
                Some(Duration::from_secs(seconds.min(86400)))
            }
            _ => None,
        }
    }
    fn backoff(self, attempt: u32, remaining: Duration) -> Option<Duration> {
        // A 429 has at most one retry. Never shorten the server's deadline,
        // even if that means returning the original error immediately.
        if attempt >= 2 || (attempt > 0 && matches!(self, Self::Status(429, _))) {
            return None;
        }
        let minimum = self.retry_delay()?;
        let jitter = u64::from(uuid::Uuid::new_v4().as_bytes()[0]);
        let delay = minimum.max(Duration::from_millis((250 << attempt) + jitter));
        (delay + Duration::from_secs(1) < remaining).then_some(delay)
    }
    pub fn login_message(self, default: &str) -> String {
        match self {
            Self::Denied => "Вход отклонён в Яндексе. Чтобы повторить, запросите новый код.",
            Self::Expired => "Срок действия кода истёк. Запросите новый код.",
            Self::Grant => "Код больше не действует. Запросите новый код.",
            Self::Client => "Яндекс отклонил запрос приложения. Проверьте обновления Luma.",
            Self::Status(429, _) => "Слишком много запросов к Яндексу. Попробуйте позже.",
            f if f.retry_delay().is_some() => {
                "Не удалось связаться с Яндексом. Проверьте подключение и повторите вход."
            }
            _ => default,
        }
        .into()
    }
    pub fn message(self) -> String {
        match self {
            Self::Status(n, _) => format!("Яндекс Музыка · {n}"),
            Self::Invalid => INVALID.into(),
            _ => GENERIC.into(),
        }
    }
}

type Pairs<'a> = &'a [(&'a str, &'a str)];
pub enum Body<'a> {
    Get,
    Empty,
    Form(Pairs<'a>),
    Json(&'a Value),
}
pub struct Music<'a> {
    path: &'a str,
    query: Pairs<'a>,
    body: Body<'a>,
    header: Option<&'static str>,
}
impl<'a> Music<'a> {
    pub fn get(path: &'a str) -> Self {
        Self {
            path,
            query: &[],
            body: Body::Get,
            header: Some(sdk::DEFAULT_CLIENT_HEADER),
        }
    }
    pub fn query(mut self, query: Pairs<'a>) -> Self {
        self.query = query;
        self
    }
    pub fn form(mut self, data: Pairs<'a>) -> Self {
        self.body = Body::Form(data);
        self
    }
    pub fn post(mut self) -> Self {
        self.body = Body::Empty;
        self
    }
    pub fn json(mut self, data: &'a Value) -> Self {
        self.body = Body::Json(data);
        self
    }
    pub fn desktop(mut self) -> Self {
        self.header = Some(sdk::DESKTOP_CLIENT);
        self
    }
}

struct Response {
    status: StatusCode,
    retry: u64,
    bytes: Vec<u8>,
}
impl Response {
    fn success(self) -> Reply<Vec<u8>> {
        if self.status.is_success() {
            Ok(self.bytes)
        } else {
            Err(Failure::status(self.status, self.retry))
        }
    }
    fn json(self) -> Reply<Value> {
        let v: Value = serde_json::from_slice(&self.success()?).map_err(|_| Failure::Invalid)?;
        if !v["error"].is_null() {
            return Err(Failure::Invalid);
        }
        Ok(v)
    }
}

pub fn yandex_url(raw: &str) -> Result<Url> {
    if raw.len() > 16 * 1024
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(SOURCE.into());
    }
    let url = Url::parse(raw).map_err(|_| SOURCE)?;
    let host = url.domain().ok_or(SOURCE)?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
        || ![
            ".yandex.ru",
            ".yandex.net",
            ".yandex.com",
            ".yandexcloud.net",
        ]
        .iter()
        .any(|suffix| host.ends_with(suffix))
    {
        return Err(SOURCE.into());
    }
    Ok(url)
}

fn auth(builder: RequestBuilder, token: &str) -> Reply<RequestBuilder> {
    let header = Zeroizing::new(format!("OAuth {token}"));
    let mut value = HeaderValue::from_str(&header).map_err(|_| Failure::Invalid)?;
    value.set_sensitive(true);
    Ok(builder.header(AUTHORIZATION, value))
}

impl Http {
    pub fn new() -> Self {
        let builder = Client::builder()
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(8))
            .pool_idle_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(4)
            .user_agent(sdk::USER_AGENT);
        #[cfg(not(test))]
        let builder = builder.https_only(true);
        #[cfg(test)]
        let builder = builder.no_proxy();
        Self {
            client: builder.build().ok(),
            capacity: Semaphore::new(12),
            music_limit: Default::default(),
            #[cfg(test)]
            endpoint: std::sync::Mutex::default(),
        }
    }
    #[cfg(test)]
    pub fn use_fixture(&self, addr: std::net::SocketAddr) {
        assert!(addr.ip().is_loopback());
        *self.endpoint.lock().unwrap() = Some(addr);
    }
    fn request(&self, method: Method, url: Url) -> Reply<RequestBuilder> {
        let client = self.client.as_ref().ok_or(Failure::Network)?;
        #[cfg(test)]
        {
            // Unit tests have no path to a live account, even on a developer PC.
            let endpoint = self.endpoint.lock().unwrap().ok_or(Failure::Network)?;
            let target = format!("http://{endpoint}{}", &url[url::Position::BeforePath..]);
            Ok(client
                .request(method, target)
                .header("x-fixture-origin", url.host_str().unwrap_or_default()))
        }
        #[cfg(not(test))]
        Ok(client.request(method, url))
    }

    async fn execute(
        &self,
        request: RequestBuilder,
        limit: usize,
        seconds: u64,
        retry_get: bool,
    ) -> Reply<Response> {
        let attempt = |request: RequestBuilder| async move {
            let _slot = self
                .capacity
                .acquire()
                .await
                .map_err(|_| Failure::Network)?;
            let mut r = request.send().await.map_err(|_| Failure::Network)?;
            let status = r.status();
            let retry = r
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(retry_after)
                .unwrap_or_default();
            if r.content_length().is_some_and(|len| len > limit as u64) {
                return Err(Failure::Invalid);
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = r.chunk().await.map_err(|_| Failure::Network)? {
                if chunk.len() > limit - bytes.len() {
                    return Err(Failure::Invalid);
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(Response {
                status,
                retry,
                bytes,
            })
        };
        let budget = Duration::from_secs(seconds);
        let started = Instant::now();
        let work = async {
            for retry in 0..2 {
                if !retry_get {
                    break;
                }
                let Some(mut next) = request.try_clone() else {
                    break;
                };
                // Reserve part of the end-to-end budget for a new connection
                // when the first server accepts the request and then stalls.
                if retry == 0 && seconds >= 8 {
                    next = next.timeout(budget * 3 / 5);
                }
                let result = attempt(next).await;
                let failure = match &result {
                    Ok(r) => Failure::status(r.status, r.retry),
                    Err(f) => *f,
                };
                let Some(after) = failure.backoff(retry, budget.saturating_sub(started.elapsed()))
                else {
                    return result;
                };
                drop(result);
                sleep(after).await;
            }
            attempt(request).await
        };
        timeout(budget, work).await.unwrap_or(Err(Failure::Network))
    }

    pub async fn oauth(&self, path: &str, fields: Pairs<'_>) -> Reply<Value> {
        if !matches!(path, "/token" | "/device/code") {
            return Err(Failure::Invalid);
        }
        let url = Url::parse(&format!("{OAUTH}{path}")).map_err(|_| Failure::Invalid)?;
        let req = self.request(Method::POST, url)?.form(fields);
        let r = self.execute(req, 128 * 1024, 15, false).await?;
        let fallback = Failure::status(r.status, r.retry);
        let bytes = Zeroizing::new(r.bytes);
        let parsed: Value = serde_json::from_slice(&bytes).map_err(|_| {
            if r.status.is_success() {
                Failure::Invalid
            } else {
                fallback
            }
        })?;
        match text(&parsed["error"]) {
            "authorization_pending" => Err(Failure::Pending),
            "slow_down" => Err(Failure::Slow),
            "access_denied" => Err(Failure::Denied),
            "expired_token" | "code_expired" => Err(Failure::Expired),
            "invalid_grant" => Err(Failure::Grant),
            "invalid_client" => Err(Failure::Client),
            "" if r.status.is_success() => Ok(parsed),
            _ => Err(fallback),
        }
    }

    pub async fn music(&self, req: &Music<'_>, token: Option<&str>) -> Reply<Value> {
        if !req.path.starts_with('/') || req.path.contains(['?', '#', '\\']) {
            return Err(Failure::Invalid);
        }
        let now = Instant::now();
        if let Some(deadline) = *self.music_limit.lock().unwrap_or_else(|e| e.into_inner())
            && deadline > now
        {
            return Err(Failure::Status(
                429,
                deadline.duration_since(now).as_secs() + 1,
            ));
        }
        let mut url = Url::parse(&format!("{API}{}", req.path)).map_err(|_| Failure::Invalid)?;
        if !req.query.is_empty() {
            url.query_pairs_mut().extend_pairs(req.query);
        }
        let read = matches!(req.body, Body::Get);
        let mut builder = self.request(if read { Method::GET } else { Method::POST }, url)?;
        if let Some(header) = req.header {
            builder = builder.header("X-Yandex-Music-Client", header);
        }
        if let Some(token) = token {
            builder = auth(builder, token)?;
        }
        builder = match req.body {
            Body::Get | Body::Empty => builder,
            Body::Form(fields) => builder.form(fields),
            Body::Json(data) => builder
                .header(CONTENT_TYPE, "application/json")
                .body(data.to_string()),
        };
        let response = self
            .execute(builder, JSON_LIMIT, 15, read || req.path == "/tracks")
            .await?;
        // A terminal Retry-After also applies to the background snapshot
        // queue. Another call must not immediately hit the limited origin.
        if response.status == StatusCode::TOO_MANY_REQUESTS && response.retry > 0 {
            let until = Instant::now() + Duration::from_secs(response.retry.min(86400));
            let mut gate = self.music_limit.lock().unwrap_or_else(|e| e.into_inner());
            *gate = Some(gate.map_or(until, |v| v.max(until)));
        }
        let mut result = if response.bytes.len() > 128 * 1024 {
            tokio::task::spawn_blocking(move || response.json())
                .await
                .map_err(|_| Failure::Invalid)??
        } else {
            response.json()?
        };
        if let Some(value) = result.get_mut("result") {
            Ok(value.take())
        } else {
            Ok(result)
        }
    }
    pub async fn public(&self, mut req: Music<'_>) -> Result<Value> {
        req.header = None;
        self.music(&req, None).await.map_err(Failure::message)
    }
    pub async fn avatar(&self, token: &str) -> Reply<Value> {
        let url =
            Url::parse("https://login.yandex.ru/info?format=json").map_err(|_| Failure::Invalid)?;
        let builder = auth(self.request(Method::GET, url)?, token)?;
        self.execute(builder, 128 * 1024, 9, true).await?.json()
    }
    pub async fn download(&self, url: Url, limit: usize, seconds: u64) -> Result<Vec<u8>> {
        let req = self.request(Method::GET, url).map_err(Failure::message)?;
        self.execute(req, limit, seconds, true)
            .await
            .and_then(Response::success)
            .map_err(Failure::message)
    }
    pub async fn upload(
        &self,
        target: Url,
        name: String,
        file: tokio::fs::File,
        size: u64,
    ) -> Result<()> {
        let req = self
            .request(Method::POST, target)
            .map_err(Failure::message)?;
        let stream = ReaderStream::with_capacity(file, 64 * 1024);
        let part = Part::stream_with_length(reqwest::Body::wrap_stream(stream), size)
            .file_name(name)
            .mime_str("application/octet-stream")
            .map_err(|_| GENERIC)?;
        let request = req.multipart(Form::new().part("file", part));
        self.execute(request, 1024 * 1024, 120, false)
            .await
            .and_then(Response::success)
            .map(|_| ())
            .map_err(|_| "Яндекс не принял аудиофайл".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_after_and_budget_do_not_override_access_or_rate_limits() {
        assert_eq!(retry_after(" 12 "), Some(12));
        assert_eq!(retry_after("Sun, 06 Nov 1994 08:49:37 GMT"), Some(0));
        assert_eq!(retry_after("0.3 nonsense"), None);
        let budget = Duration::from_secs(8);
        for code in [400, 401, 403, 404, 410] {
            assert!(Failure::Status(code, 0).backoff(0, budget).is_none());
        }
        assert_eq!(
            Failure::Status(429, 3).backoff(0, budget),
            Some(Duration::from_secs(3))
        );
        assert_eq!(Failure::Status(429, 9).backoff(0, budget), None);
        assert_eq!(Failure::Status(429, 1).backoff(1, budget), None);
        assert!(Failure::Network.backoff(1, budget).unwrap() >= Duration::from_millis(500));
        assert!(Failure::Network.backoff(2, budget).is_none());
    }
}
