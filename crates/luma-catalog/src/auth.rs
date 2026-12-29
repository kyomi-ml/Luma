//! Device authorization and session replacement. Login attempts never replace
//! a working session until both account/status and protected persistence succeed.
use crate::{
    Api, CHANGED, Core, NO_ACCESS, Result,
    credentials::{Credentials, RESTORE, SAVE, now_ms},
    http::{Failure, Music},
    model::{digits, id_text, text},
    sdk,
};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    task::spawn_blocking,
    time::{Instant, sleep_until, timeout_at},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

const ISSUE: &str = "Не удалось получить код у Яндекса. Повторите вход.";
const INVALID: &str = "Яндекс не прислал действительный код. Запросите новый код.";
const CONFIRM: &str = "Яндекс не подтвердил вход. Запросите новый код.";
const PROFILE: &str =
    "Вход подтверждён, но профиль Яндекс Музыки недоступен. Повторите вход позже.";
const LOGOUT: &str =
    "Не удалось удалить сохранённый вход в Яндекс. Проверьте доступ к папке профиля.";

#[derive(Default)]
pub(super) struct Session {
    pub account: Value,
    pub stop: CancellationToken,
    token: RwLock<Option<Arc<Credentials>>>,
    refreshing: tokio::sync::Mutex<()>,
    pub denied: AtomicBool,
    pub cache: crate::offline::Gate,
}
impl Session {
    pub fn token(&self) -> Option<Arc<Credentials>> {
        self.token.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn uid(&self) -> Result<String> {
        let uid = id_text(&self.account["uid"]);
        if digits(&uid, 32) && self.account["offline"] != true {
            Ok(uid)
        } else {
            Err(NO_ACCESS.into())
        }
    }
}
#[derive(Default)]
pub(super) struct Auth {
    pub session: Arc<Session>,
    epoch: u64,
    request: CancellationToken,
    code: Option<(String, Instant, i64)>,
    native_attempt: Option<u64>,
    newest_native: u64,
    authorizing: bool,
}
impl Auth {
    fn reset_attempt(&mut self) {
        self.request.cancel();
        self.epoch = self.epoch.wrapping_add(1);
        self.request = CancellationToken::new();
        self.code = None;
        self.native_attempt = None;
        self.authorizing = false;
    }
    fn replace(&mut self, account: Value, token: Option<Arc<Credentials>>) {
        self.session.stop.cancel();
        self.session = Arc::new(Session {
            account,
            token: RwLock::new(token),
            ..Default::default()
        });
    }
}
impl Core {
    fn auth(&self) -> std::sync::MutexGuard<'_, Auth> {
        self.auth.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn stop_login(&self, attempt: Option<u64>) {
        let mut auth = self.auth();
        if let Some(request) = attempt {
            // A cancellation can be scheduled before its initiating command.
            // Don't let either packet disturb a newer attempt.
            auth.newest_native = auth.newest_native.max(request);
            if auth.native_attempt.is_none_or(|active| active > request) {
                return;
            }
        }
        auth.reset_attempt();
    }
    pub fn copy_code(&self, code: &Value) -> Result<Value> {
        if let Some((saved, until, deadline)) = &self.auth().code
            && Some(saved.as_str()) == code.as_str()
            && *until > Instant::now()
            && *deadline > now_ms()
        {
            return Ok(code.clone());
        }
        Err("Код устарел".into())
    }
    pub fn login(self: &Arc<Self>, attempt: Option<u64>) {
        let (epoch, cancel) = {
            let mut auth = self.auth();
            if let Some(request) = attempt {
                if request <= auth.newest_native {
                    return;
                }
                auth.newest_native = request;
            }
            auth.reset_attempt();
            auth.native_attempt = attempt;
            auth.authorizing = true;
            (auth.epoch, auth.request.clone())
        };
        let core = self.clone();
        tokio::spawn(async move {
            let result = tokio::select! {
                biased;
                _=cancel.cancelled()=>return,
                result=core.authorize(epoch)=>result,
            };
            {
                let mut auth = core.auth();
                if auth.epoch != epoch {
                    return;
                }
                auth.code = None;
                auth.authorizing = false;
            }
            if let Err(message) = result {
                let event = if let Some(id) = attempt {
                    json!({"requestId":id,"error":message})
                } else {
                    Value::String(message)
                };
                (core.notify)("authError", event);
            }
        });
    }

    async fn authorize(self: &Arc<Self>, epoch: u64) -> Result<()> {
        let device = Uuid::new_v4().simple().to_string();
        let mut data = self
            .http
            .oauth(
                "/device/code",
                &[
                    ("client_id", sdk::DEFAULT_CLIENT_ID),
                    ("device_id", &device[..10]),
                    ("device_name", "Luma"),
                ],
            )
            .await
            .map_err(|e| e.login_message(ISSUE))?;
        let user = id_text(data.get("user_code").unwrap_or(&data["userCode"]));
        let code = user.trim();
        let id = data
            .get_mut("device_code")
            .map(Value::take)
            .unwrap_or_else(|| data["deviceCode"].take());
        let Value::String(device_code) = id else {
            return Err(INVALID.into());
        };
        let device_code = Zeroizing::new(device_code);
        let seconds = data.get("expires_in").unwrap_or(&data["expiresIn"]);
        let expires = seconds
            .as_u64()
            .or_else(|| text(seconds).parse().ok())
            .unwrap_or_default();
        if code.is_empty()
            || code.len() > 128
            || code.chars().any(char::is_control)
            || device_code.trim().is_empty()
            || device_code.len() > 16384
            || !(1..=2_147_483).contains(&expires)
        {
            return Err(INVALID.into());
        }
        let until = Instant::now() + Duration::from_secs(expires);
        let deadline = now_ms() + expires as i64 * 1000;
        let mut interval = Duration::from_secs(
            data["interval"]
                .as_u64()
                .filter(|n| *n > 0)
                .unwrap_or(5)
                .min(expires),
        );
        let attempt = {
            let mut auth = self.auth();
            if auth.epoch != epoch {
                return Err(CHANGED.into());
            }
            auth.code = Some((code.to_owned(), until, deadline));
            auth.native_attempt
        };
        let mut event = json!({"code":code,"expires":expires});
        if let Some(id) = attempt {
            event["requestId"] = json!(id);
        }
        (self.notify)("code", event);
        let mut failures = 0;
        while Instant::now() < until && now_ms() < deadline {
            let response = timeout_at(
                until,
                self.http.oauth(
                    "/token",
                    &[
                        ("grant_type", "device_code"),
                        ("code", &device_code),
                        ("client_id", sdk::DEFAULT_CLIENT_ID),
                        ("client_secret", sdk::DEFAULT_CLIENT_SECRET),
                    ],
                ),
            )
            .await;
            if Instant::now() >= until || now_ms() >= deadline {
                break;
            }
            let delay = match response {
                Err(_) => break,
                Ok(Ok(value)) => {
                    let token = Credentials::from_payload(value, None)?;
                    return self.connect(token, epoch, None).await;
                }
                Ok(Err(Failure::Pending)) => {
                    failures = 0;
                    interval
                }
                Ok(Err(Failure::Slow)) => {
                    failures = 0;
                    interval += Duration::from_secs(5);
                    interval
                }
                Ok(Err(e)) => {
                    let Some(after) = e.retry_delay().filter(|_| failures < 3) else {
                        return Err(e.login_message(CONFIRM));
                    };
                    let wait = after.max(interval * (1 << failures));
                    failures += 1;
                    wait
                }
            };
            let next = until.min(Instant::now() + delay);
            // Windows can wake slightly early. A second poll must never arrive
            // inside the previous interval or at the original expiration.
            while Instant::now() < next {
                sleep_until(next).await;
            }
        }
        Err(Failure::Expired.login_message(CONFIRM))
    }
    async fn renew(&self, token: &Credentials, session: Option<&Session>) -> Result<Credentials> {
        let refresh = token
            .refresh_token
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or(NO_ACCESS)?;
        let value = self
            .http
            .oauth(
                "/token",
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", refresh),
                    ("client_id", sdk::DEFAULT_CLIENT_ID),
                    ("client_secret", sdk::DEFAULT_CLIENT_SECRET),
                ],
            )
            .await
            .map_err(|e| {
                if let Some(session) = session
                    && matches!(
                        e,
                        Failure::Grant | Failure::Denied | Failure::Status(401 | 403, _)
                    )
                {
                    session.denied.store(true, Ordering::Release);
                }
                e.login_message(PROFILE)
            })?;
        Credentials::from_payload(value, Some(token))
    }
    async fn connect(
        self: &Arc<Self>,
        mut token: Credentials,
        epoch: u64,
        existing: Option<Arc<Session>>,
    ) -> Result<()> {
        let restoring = existing.is_some();
        let session = existing.unwrap_or_else(|| self.session());
        if self.auth().epoch != epoch || session.stop.is_cancelled() {
            return Err(CHANGED.into());
        }
        let expired = restoring
            && token.expires_at.is_some_and(|time| time < now_ms())
            && token.refresh_token.is_some();
        let mut rotated = expired;
        if expired {
            token = self.renew(&token, Some(&session)).await?;
        }
        let status = Music::get("/account/status");
        let account = match self.http.music(&status, Some(&token.access_token)).await {
            Err(e) if e.unauthorized() && !expired && token.refresh_token.is_some() => {
                token = self.renew(&token, restoring.then_some(&session)).await?;
                rotated = true;
                self.http.music(&status, Some(&token.access_token)).await
            }
            result => result,
        };
        let account = match account {
            Ok(value) => value,
            Err(error) => {
                if restoring && matches!(error, Failure::Status(401 | 403, _)) {
                    session.denied.store(true, Ordering::Release);
                }
                // A refresh may have rotated both credentials before a dropped
                // status response. Keep that pair for the *same* offline
                // identity, without marking the session authenticated.
                if restoring
                    && rotated
                    && error.retry_delay().is_some()
                    && !token.offline_identity().is_null()
                {
                    let core = self.clone();
                    spawn_blocking(move || -> Result<()> {
                        let staged = token.stage(&core.data)?;
                        let auth = core.auth();
                        if auth.epoch != epoch || session.stop.is_cancelled() {
                            return Err(CHANGED.into());
                        }
                        staged.commit().map_err(|_| SAVE.into())
                    })
                    .await
                    .map_err(|_| SAVE)??;
                }
                return Err(error.login_message(PROFILE));
            }
        };
        let info = &account["account"];
        let uid = id_text(&info["uid"]);
        let previous = id_text(&token.identity["uid"]);
        if !digits(&uid, 32) || uid == "0" || (!previous.is_empty() && previous != uid) {
            return Err(PROFILE.into());
        }
        let name = [&info["displayName"], &info["login"]]
            .into_iter()
            .map(text)
            .find(|s| !s.is_empty())
            .unwrap_or("Яндекс");
        token.identity = json!({"name":name,"uid":info["uid"]});
        let identity = token.identity.clone();
        let core = self.clone();
        spawn_blocking(move || -> Result<()> {
            let staged = token.stage(&core.data)?;
            let mut auth = core.auth();
            if auth.epoch != epoch || session.stop.is_cancelled() {
                return Err(CHANGED.into());
            }
            staged.commit().map_err(|_| SAVE)?;
            auth.replace(token.identity.clone(), Some(Arc::new(token)));
            auth.code = None;
            Ok(())
        })
        .await
        .map_err(|_| SAVE)??;
        if self.auth().epoch == epoch {
            (self.notify)("account", identity);
        }
        Ok(())
    }

    pub async fn restore_session(self: &Arc<Self>) {
        let (epoch, cancel) = {
            let auth = self.auth();
            if auth.epoch != 0 {
                return;
            }
            (auth.epoch, auth.request.clone())
        };
        let work = async {
            let data = self.data.clone();
            let token = spawn_blocking(move || Credentials::load(&data))
                .await
                .map_err(|_| RESTORE)??;
            let Some(token) = token else {
                return Ok(());
            };
            let identity = token.offline_identity();
            if !identity.is_null() {
                let mut auth = self.auth();
                if auth.epoch != epoch {
                    return Err(CHANGED.into());
                }
                auth.replace(identity, None);
            }
            self.connect(token, epoch, Some(self.session())).await
        };
        tokio::select! {
            biased;
            _=cancel.cancelled()=>{},
            result=work=>{
                if result.is_err() && self.auth().epoch==epoch {
                    (self.notify)("notice",json!(RESTORE));
                }
            }
        }
    }

    /// Retry the protected sign-in from startup without requiring a new
    /// device code. A logout, a manual login, or a different UID always wins.
    pub async fn reconnect(self: &Arc<Self>, uid: &Value) -> Result<Value> {
        let owner = id_text(uid);
        let session = self.session();
        if owner.is_empty() || owner != id_text(&session.account["uid"]) {
            return Err(CHANGED.into());
        }
        if session.account["offline"] != true || !self.restored.is_cancelled() {
            return Ok(session.account.clone());
        }
        let _attempt = session.refreshing.lock().await;
        if session.denied.load(Ordering::Acquire) {
            return Err(NO_ACCESS.into());
        }
        let (epoch, cancel) = {
            let auth = self.auth();
            if !Arc::ptr_eq(&session, &auth.session)
                || session.stop.is_cancelled()
                || auth.authorizing
            {
                return Err(CHANGED.into());
            }
            (auth.epoch, auth.request.clone())
        };
        let data = self.data.clone();
        let work = async {
            let token = spawn_blocking(move || Credentials::load(&data))
                .await
                .map_err(|_| RESTORE)??
                .ok_or(RESTORE)?;
            if owner != id_text(&token.identity["uid"]) || session.stop.is_cancelled() {
                return Err(CHANGED.into());
            }
            self.connect(token, epoch, Some(session.clone())).await?;
            Ok(self.session().account.clone())
        };
        tokio::select! {
            biased;
            _=cancel.cancelled()=>Err(CHANGED.into()),
            result=work=>result
        }
    }

    pub async fn logout(self: &Arc<Self>) -> Result<()> {
        let epoch = {
            let mut state = self.auth();
            state.reset_attempt();
            state.epoch
        };
        let core = self.clone();
        spawn_blocking(move || -> Result<()> {
            let mut auth = core.auth();
            if auth.epoch != epoch {
                return Err(CHANGED.into());
            }
            if let Err(e) = std::fs::remove_file(core.data.join("session.bin"))
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(LOGOUT.into());
            }
            let previous = auth.session.account.clone();
            auth.replace(Value::Null, None);
            drop(auth);
            crate::offline::clear_owner(&core.data, &previous);
            Ok(())
        })
        .await
        .map_err(|_| LOGOUT)??;
        if self.auth().epoch == epoch {
            (self.notify)("account", Value::Null);
        }
        Ok(())
    }
}

impl Api<'_> {
    async fn refresh(&self, previous: Arc<Credentials>) -> Result<Arc<Credentials>> {
        // One renewal across concurrent 401 responses. An old request waiting
        // here cannot rotate the refresh token once another request succeeded.
        let _renewal = self.session.refreshing.lock().await;
        let current = self.session.token().ok_or(NO_ACCESS)?;
        if !Arc::ptr_eq(&previous, &current) {
            return Ok(current);
        }
        if self.session.stop.is_cancelled() {
            return Err(CHANGED.into());
        }
        let token = Arc::new(self.core.renew(&current, Some(self.session)).await?);
        let (core, session) = (self.core.clone(), self.session.clone());
        spawn_blocking(move || {
            let staged = token.stage(&core.data)?;
            let auth = core.auth();
            if !Arc::ptr_eq(&session, &auth.session) || session.stop.is_cancelled() {
                return Err(CHANGED.into());
            }
            staged.commit().map_err(|_| SAVE)?;
            *session.token.write().unwrap_or_else(|e| e.into_inner()) = Some(token.clone());
            Ok(token)
        })
        .await
        .map_err(|_| SAVE)?
    }

    pub async fn music(&self, req: Music<'_>) -> Result<Value> {
        self.read_music(req).await.map_err(ReadError::message)
    }

    pub async fn read_music(&self, req: Music<'_>) -> std::result::Result<Value, ReadError> {
        let token = self.session.token();
        let response = self
            .core
            .http
            .music(&req, token.as_ref().map(|t| t.access_token.as_str()))
            .await;
        if response.as_ref().is_err_and(|e| e.unauthorized())
            && let Some(previous) = token
            && previous.refresh_token.is_some()
        {
            let next = self
                .refresh(previous)
                .await
                .map_err(|message| ReadError::Session {
                    message,
                    retryable: !self.session.denied.load(Ordering::Acquire)
                        && !self.session.stop.is_cancelled(),
                })?;
            return self
                .core
                .http
                .music(&req, Some(&next.access_token))
                .await
                .map_err(ReadError::Upstream);
        }
        response.map_err(ReadError::Upstream)
    }
}

pub(super) enum ReadError {
    Upstream(Failure),
    Session { message: String, retryable: bool },
}
impl ReadError {
    pub fn revoked(&self) -> bool {
        matches!(
            self,
            Self::Upstream(Failure::Status(401 | 403 | 404 | 410, _))
                | Self::Session {
                    retryable: false,
                    ..
                }
        )
    }
    pub fn message(self) -> String {
        match self {
            Self::Upstream(f) => f.message(),
            Self::Session { message, .. } => message,
        }
    }
    pub fn temporary(&self) -> bool {
        matches!(
            self,
            Self::Session {
                retryable: true,
                ..
            }
        ) || matches!(self, Self::Upstream(f) if f.retry_delay().is_some() || *f == Failure::Invalid)
    }
}
