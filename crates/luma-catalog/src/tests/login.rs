use super::*;
use crate::{
    auth::Session,
    credentials::{Credentials, INVALID_TOKEN, SAVE},
};
use std::fs;

fn session_path(f: &Fixture) -> PathBuf {
    f.dir.path().join("session.bin")
}
fn assert_safe(events: &Events) {
    for (_, value) in events.lock().unwrap().iter() {
        let data = value.to_string();
        for private in [
            "fixture-diagnostic-only",
            "test-only",
            "accessToken",
            "access_token",
            "refreshToken",
            "refresh_token",
        ] {
            assert!(
                !data.contains(private),
                "private response leaked through event"
            );
        }
    }
}

#[tokio::test]
async fn device_code_validate_copy_expire_and_cancel_poll() {
    let calls = Arc::<AtomicUsize>::default();
    let count = calls.clone();
    let f = Fixture::new(move |r| {
        assert!(!r.authorized && !r.client);
        assert_eq!(r.host, "oauth.yandex.ru");
        assert_eq!(r.method, "POST");
        match r.path.as_str() {
            "/device/code" => {
                assert_eq!(r.form("device_name"), ["Luma"]);
                assert_eq!(r.form("device_id")[0].len(), 10);
                issue(30)
            }
            "/token" => {
                assert_eq!(r.form("grant_type"), ["device_code"]);
                count.fetch_add(1, Ordering::SeqCst);
                Reply::slow()
            }
            _ => panic!("unexpected route"),
        }
    })
    .await;
    f.call("login", &[]).await.unwrap();
    let code = f.wait("code").await;
    assert_eq!(code, json!({"code":"TEST","expires":30}));
    until(&calls, 1).await;
    assert_eq!(f.call("copyCode", &[json!("TEST")]).await.unwrap(), "TEST");
    assert!(f.call("copyCode", &[json!("different")]).await.is_err());
    f.call("stopLogin", &[]).await.unwrap();
    assert!(f.call("copyCode", &[json!("TEST")]).await.is_err());
    assert!(f.catalog.account().is_null());
    assert_eq!(f.events.lock().unwrap().len(), 1);
    assert!(!session_path(&f).exists());
}

#[tokio::test]
async fn scoped_login_cancellation_and_duplicate_events_preserve_latest_request() {
    let counter = Arc::new(AtomicUsize::default());
    let calls = counter.clone();
    let f = Fixture::new(move |r| match r.path.as_str() {
        "/device/code" => {
            calls.fetch_add(1, Ordering::SeqCst);
            issue(30)
        }
        "/token" => Reply::slow(),
        _ => panic!("unexpected route"),
    })
    .await;
    let older = json!({"requestId":1});
    let newer = json!({"requestId":2});
    f.call("stopLogin", std::slice::from_ref(&older))
        .await
        .unwrap();
    f.call("login", std::slice::from_ref(&older)).await.unwrap();
    f.call("login", std::slice::from_ref(&newer)).await.unwrap();
    f.call("login", std::slice::from_ref(&newer)).await.unwrap();
    f.call("stopLogin", &[older]).await.unwrap();
    let event = f.wait("code").await;
    assert_eq!(event["requestId"], 2);
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    assert!(f.call("copyCode", &[json!("TEST")]).await.is_ok());
    f.call("stopLogin", &[newer]).await.unwrap();
    assert!(f.call("copyCode", &[json!("TEST")]).await.is_err());
    assert_safe(&f.events);
}
#[tokio::test]
async fn native_authorization_errors_remain_scoped_and_redacted() {
    let f = Fixture::new(|r| match r.path.as_str() {
        "/device/code" => issue(30),
        "/token" => Reply::bad(400, "access_denied"),
        _ => panic!("unexpected route"),
    })
    .await;
    f.call("login", &[json!({"requestId":43})]).await.unwrap();
    let error = f.wait("authError").await;
    assert_eq!(error["requestId"], 43);
    assert!(
        error["error"]
            .as_str()
            .is_some_and(|s| s.contains("отклонён"))
    );
    assert!(f.call("copyCode", &[json!("TEST")]).await.is_err());
    assert_safe(&f.events);
}
#[tokio::test]
async fn login_errors_are_safe_and_preserve_previous_session() {
    for (mode, expected) in [
        ("client", "отклонил"),
        ("code", "действительный"),
        ("denied", "отклонён"),
        ("expired", "истёк"),
        ("invalid", "не подтвердил"),
        ("rate", "Слишком"),
        ("profile", "профиль"),
        ("grant", "больше не действует"),
    ] {
        let f = Fixture::new(move |r| match r.path.as_str() {
            "/device/code" if mode == "client" => Reply::bad(401, "invalid_client"),
            "/device/code" if mode == "rate" => Reply::bad(429, "limit"),
            "/device/code" if mode == "code" => Reply::json(json!({"user_code":4,"expires_in":0})),
            "/device/code" => issue(30),
            "/token" if mode == "denied" => Reply::bad(400, "access_denied"),
            "/token" if mode == "expired" => Reply::bad(400, "expired_token"),
            "/token" if mode == "grant" => Reply::bad(400, "invalid_grant"),
            "/token" if mode == "invalid" => Reply::json(json!({"access_token":""})),
            "/token" => token(3000),
            "/account/status" => Reply::result(json!({"account":{}})),
            _ => panic!("unexpected route"),
        })
        .await;
        fs::write(session_path(&f), b"previous file").unwrap();
        f.call("login", &[]).await.unwrap();
        assert!(
            f.wait("authError")
                .await
                .as_str()
                .unwrap()
                .contains(expected),
            "{mode}"
        );
        assert_safe(&f.events);
        assert!(f.catalog.account().is_null());
        assert_eq!(fs::read(session_path(&f)).unwrap(), b"previous file");
    }
}
#[tokio::test]
async fn pending_and_slow_down_never_poll_at_expiration() {
    for error in ["authorization_pending", "slow_down"] {
        let calls = Arc::<AtomicUsize>::default();
        let count = calls.clone();
        let f = Fixture::new(move |r| match r.path.as_str() {
            "/device/code" => issue(1),
            "/token" => {
                count.fetch_add(1, Ordering::SeqCst);
                Reply::bad(400, error)
            }
            _ => panic!("unexpected route"),
        })
        .await;
        f.call("login", &[]).await.unwrap();
        assert!(
            f.wait("authError")
                .await
                .as_str()
                .unwrap()
                .contains("истёк")
        );
        assert_eq!(seen(&calls), 1);
        assert_safe(&f.events);
    }
}
#[tokio::test]
async fn retry_only_polls_for_same_code() {
    let codes = Arc::<AtomicUsize>::default();
    let requests = codes.clone();
    let polls = Arc::<AtomicUsize>::default();
    let count = polls.clone();
    let f = Fixture::new(move |r| match r.path.as_str() {
        "/device/code" => {
            requests.fetch_add(1, Ordering::SeqCst);
            issue(30)
        }
        "/token" => match count.fetch_add(1, Ordering::SeqCst) {
            0 => Reply::bad(400, "authorization_pending"),
            1 => Reply::bad(503, "temporary"),
            _ => token(3000),
        },
        "/account/status" => {
            assert!(r.authorized && r.client);
            account()
        }
        _ => panic!("unexpected route"),
    })
    .await;
    f.call("login", &[]).await.unwrap();
    assert_eq!(f.wait("account").await, json!({"name":"QA","uid":321}));
    assert_eq!(seen(&codes), 1);
    assert_eq!(seen(&polls), 3);
    assert_safe(&f.events);
    assert!(f.call("copyCode", &[json!("TEST")]).await.is_err());
}

#[tokio::test]
async fn save_failure_does_not_activate_login() {
    let f = Fixture::new(move |r| match r.path.as_str() {
        "/device/code" => issue(30),
        "/token" => token(1000),
        "/account/status" => account(),
        _ => panic!("unexpected route"),
    })
    .await;
    fs::create_dir(session_path(&f)).unwrap();
    f.call("login", &[]).await.unwrap();
    assert_eq!(f.wait("authError").await, SAVE);
    assert!(f.catalog.account().is_null());
    assert_eq!(fs::read_dir(f.dir.path()).unwrap().count(), 1);
}
#[tokio::test]
async fn logout_cancels_pending_account_status() {
    let calls = Arc::<AtomicUsize>::default();
    let count = calls.clone();
    let f = Fixture::new(move |r| match r.path.as_str() {
        "/device/code" => issue(30),
        "/token" => token(1200),
        "/account/status" => {
            count.fetch_add(1, Ordering::SeqCst);
            Reply::slow()
        }
        _ => panic!("unexpected route"),
    })
    .await;
    f.call("login", &[]).await.unwrap();
    until(&calls, 1).await;
    f.call("logout", &[]).await.unwrap();
    assert!(f.wait("account").await.is_null());
    assert!(f.catalog.account().is_null());
    assert!(!session_path(&f).exists());
    assert!(
        !f.events
            .lock()
            .unwrap()
            .iter()
            .any(|(name, _)| name == "authError")
    );
}

#[tokio::test]
async fn dpapi_round_trip_legacy_shape_and_offline_restore() {
    let f = Fixture::logged(|_| panic!("unexpected route")).await;
    let session = fs::read(session_path(&f)).unwrap();
    let token = Credentials::load(f.dir.path()).unwrap().unwrap();
    assert_eq!(token.identity, f.catalog.account());
    let bytes = token.access_token.as_bytes();
    assert!(!session.windows(bytes.len()).any(|part| part == bytes));
    let clear = serde_json::to_value(&token).unwrap();
    assert!(clear["accessToken"].is_string() && clear["refreshToken"].is_string());
    assert!(clear["expiresAt"].is_i64() && clear["expiresIn"].is_i64());
    assert_eq!(clear["tokenType"], "bearer");
    let events = Events::default();
    let restore = Fixture::catalog(&f.dir, &events);
    // No fixture is configured for this new instance. The HTTP client must
    // fail closed; restore keeps only the cached profile, with offline=true.
    restore.restore().await;
    assert_eq!(
        restore.account(),
        json!({"uid":321,"name":"QA","offline":true})
    );
    assert!(
        restore
            .call("like", &[json!(1), json!(true)])
            .await
            .is_err()
    );
    assert_eq!(fs::read(session_path(&f)).unwrap(), session);
    assert!(events.lock().unwrap().iter().any(|(k, _)| k == "notice"));
    assert_safe(&events);
    restore.call("logout", &[]).await.unwrap();
    assert!(restore.account().is_null());
    assert!(!session_path(&f).exists());
}

#[tokio::test]
async fn expired_restore_preserves_refresh_and_identity() {
    let uses = Arc::<AtomicUsize>::default();
    let count = uses.clone();
    let f = Fixture::new(move |r| match r.path.as_str() {
        "/token" => {
            assert_eq!(r.form("grant_type"), ["refresh_token"]);
            assert!(!r.authorized && !r.client);
            count.fetch_add(1, Ordering::SeqCst);
            Reply::json(
                json!({"access_token":uuid::Uuid::new_v4().simple().to_string(),"expires_in":1800}),
            )
        }
        "/account/status" => account(),
        _ => panic!("unexpected route"),
    })
    .await;
    let mut old =
        Credentials::from_payload(serde_json::from_slice(&token(-5).body).unwrap(), None).unwrap();
    old.identity = json!({"name":"Old","uid":321});
    old.stage(f.dir.path()).unwrap().commit().unwrap();
    f.catalog.restore().await;
    f.catalog.restore().await;
    assert_eq!(seen(&uses), 1);
    assert_eq!(
        f.call("__identity", &[]).await.unwrap(),
        json!({"name":"QA","uid":321})
    );
    let restored = Credentials::load(f.dir.path()).unwrap().unwrap();
    assert!(old.refresh_token == restored.refresh_token);
    assert!(old.access_token != restored.access_token);
    assert_safe(&f.events);
}

#[tokio::test]
async fn concurrent_unauthorized_requests_renew_once() {
    let count = Arc::<AtomicUsize>::default();
    let requests = count.clone();
    let renew = Arc::<AtomicUsize>::default();
    let rotations = renew.clone();
    let f = Fixture::new(move |r| match r.path.as_str() {
        "/device/code" => issue(30),
        "/token" => {
            if r.form("grant_type") == ["refresh_token"] {
                rotations.fetch_add(1, Ordering::SeqCst);
            }
            token(3600)
        }
        "/account/status" => account(),
        "/tracks/42/similar" => {
            assert!(r.authorized);
            if requests.fetch_add(1, Ordering::SeqCst) < 2 {
                Reply::bad(401, "expired")
            } else {
                Reply::result(json!({"similarTracks":[{"id":42}]}))
            }
        }
        _ => panic!("unexpected route"),
    })
    .await;
    f.call("login", &[]).await.unwrap();
    f.wait("account").await;
    let args = [json!(42)];
    let (a, b) = tokio::join!(f.call("similar", &args), f.call("similar", &args));
    assert_eq!(a.unwrap()[0]["id"], "42");
    assert_eq!(b.unwrap()[0]["id"], "42");
    assert_eq!(seen(&renew), 1);
    assert_safe(&f.events);
}

#[test]
fn malformed_tokens_and_anonymous_uid_are_rejected() {
    for value in [Value::Null, json!(""), json!("\r\n"), json!("bad value")] {
        assert_eq!(
            Credentials::from_payload(json!({"access_token":value}), None)
                .err()
                .unwrap(),
            INVALID_TOKEN
        );
    }
    assert!(Session::default().uid().is_err());
}

#[tokio::test]
async fn shutting_down_cancels_read_and_preserves_session_for_relaunch() {
    let counter = Arc::<AtomicUsize>::default();
    let started = counter.clone();
    let f = Fixture::logged(move |_| {
        started.fetch_add(1, Ordering::SeqCst);
        Reply::slow()
    })
    .await;
    let result = tokio::join!(f.call("chart", &[]), async {
        until(&counter, 1).await;
        f.catalog.shutdown();
    })
    .0;
    assert_eq!(result.unwrap_err(), CHANGED);
    assert!(session_path(&f).exists());
    assert!(Credentials::load(f.dir.path()).unwrap().is_some());
}
