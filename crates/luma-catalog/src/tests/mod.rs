//! All calls are routed to a loopback-only fixture inside Http::request.
//! Each test owns a temporary data tree and fabricated account identifiers.
mod catalogue;
#[cfg(windows)]
mod login;
#[cfg(windows)]
mod offline;
#[cfg(windows)]
mod transfers;
#[cfg(windows)]
mod uploads;

use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
    time::{sleep, timeout},
};

struct Request {
    method: String,
    host: String,
    path: String,
    query: String,
    authorized: bool,
    client: bool,
    body: Vec<u8>,
}
impl Request {
    fn form(&self, key: &str) -> Vec<String> {
        params(&self.body, key)
    }
    fn param(&self, key: &str) -> Vec<String> {
        params(self.query.as_bytes(), key)
    }
}
fn params(bytes: &[u8], key: &str) -> Vec<String> {
    url::form_urlencoded::parse(bytes)
        .filter(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .collect()
}
struct Reply {
    status: u16,
    body: Vec<u8>,
    delay: Duration,
}
impl Reply {
    fn bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            body: bytes.into(),
            delay: Duration::ZERO,
        }
    }
    fn json(value: Value) -> Self {
        Self::bytes(value.to_string())
    }
    fn result(value: Value) -> Self {
        Self::json(json!({"result":value}))
    }
    fn bad(status: u16, error: &str) -> Self {
        Self {
            status,
            ..Self::json(json!({"error":error,"error_description":"fixture-diagnostic-only"}))
        }
    }
    fn slow() -> Self {
        Self {
            delay: Duration::from_secs(30),
            ..Self::json(Value::Null)
        }
    }
}
type Handler = Arc<dyn Fn(Request) -> Reply + Send + Sync>;

async fn serve(mut stream: TcpStream, handler: Handler) -> std::io::Result<()> {
    let mut buffer = Vec::new();
    let mut block = [0; 8192];
    let end = loop {
        let n = stream.read(&mut block).await?;
        if n == 0 {
            return Ok(());
        }
        buffer.extend_from_slice(&block[..n]);
        if let Some(i) = buffer.windows(4).position(|s| s == b"\r\n\r\n") {
            break i + 4;
        }
        assert!(buffer.len() < 65536);
    };
    let header = String::from_utf8_lossy(&buffer[..end]);
    let headers: HashMap<_, _> = header
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.trim()))
        .collect();
    let mut start = header.lines().next().unwrap().split_whitespace();
    let method = start.next().unwrap().to_owned();
    let url = start.next().unwrap();
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or_default();
    assert!(len <= 4 * 1024 * 1024);
    let mut request = Request {
        method,
        host: headers["x-fixture-origin"].to_owned(),
        path: path.to_owned(),
        query: query.to_owned(),
        authorized: headers.contains_key("authorization"),
        client: headers.contains_key("x-yandex-music-client"),
        body: buffer[end..].to_vec(),
    };
    let offset = request.body.len();
    request.body.resize(len, 0);
    if offset < len {
        stream.read_exact(&mut request.body[offset..]).await?;
    }
    let reply = handler(request);
    if !reply.delay.is_zero() {
        sleep(reply.delay).await;
    }
    let line = format!(
        "HTTP/1.1 {} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.status,
        reply.body.len()
    );
    stream.write_all(line.as_bytes()).await?;
    stream.write_all(&reply.body).await
}

type Events = Arc<Mutex<Vec<(String, Value)>>>;
struct Fixture {
    catalog: Catalog,
    server: JoinHandle<()>,
    failed: Arc<AtomicBool>,
    events: Events,
    dir: TempDir,
}
impl Fixture {
    async fn new(handler: impl Fn(Request) -> Reply + Send + Sync + 'static) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::default();
        let catalog = Self::catalog(&dir, &events);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        catalog
            .core
            .http
            .use_fixture(listener.local_addr().unwrap());
        let handler: Handler = Arc::new(handler);
        let failed = Arc::new(AtomicBool::new(false));
        let errors = failed.clone();
        let server = tokio::spawn(async move {
            let mut active = JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                let handler = handler.clone();
                let failed = errors.clone();
                active.spawn(async move {
                    struct Check(Arc<AtomicBool>);
                    impl Drop for Check {
                        fn drop(&mut self) {
                            if std::thread::panicking() {
                                self.0.store(true, Ordering::SeqCst);
                            }
                        }
                    }
                    let _check = Check(failed);
                    let _ = serve(stream, handler).await;
                });
                while active.try_join_next().is_some() {}
            }
        });
        Self {
            catalog,
            failed,
            server,
            events,
            dir,
        }
    }
    fn catalog(dir: &TempDir, events: &Events) -> Catalog {
        let sink = events.clone();
        Catalog::new(
            dir.path().to_owned(),
            Files::default(),
            Arc::new(move |name, value| {
                sink.lock().unwrap().push((name.to_owned(), value));
            }),
        )
    }
    async fn call(&self, name: &str, args: &[Value]) -> Result<Value> {
        self.catalog.call(name, args).await
    }
    #[cfg(windows)]
    async fn logged(handler: impl Fn(Request) -> Reply + Send + Sync + 'static) -> Self {
        let test = Self::new(move |r| match r.path.as_str() {
            "/device/code" => issue(30),
            "/token" => token(3600),
            "/account/status" => account(),
            _ => handler(r),
        })
        .await;
        test.call("login", &[]).await.unwrap();
        test.wait("account").await;
        test
    }
    #[cfg(windows)]
    async fn wait(&self, name: &str) -> Value {
        timeout(Duration::from_secs(8), async {
            loop {
                if let Some((_, value)) =
                    self.events.lock().unwrap().iter().find(|(k, _)| k == name)
                {
                    return value.clone();
                }
                sleep(Duration::from_millis(5)).await;
                assert!(
                    !self.failed.load(Ordering::SeqCst),
                    "fixture validation failed"
                );
            }
        })
        .await
        .expect("expected event did not arrive")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
        if !std::thread::panicking() {
            assert!(
                !self.failed.load(Ordering::SeqCst),
                "fixture validation failed"
            );
        }
    }
}

#[cfg(windows)]
fn issue(expires: u64) -> Reply {
    Reply::json(
        json!({"user_code":"TEST","device_code":"test-only","expires_in":expires,"interval":1}),
    )
}
#[cfg(windows)]
fn token(ttl: i64) -> Reply {
    Reply::json(
        json!({"access_token":uuid::Uuid::new_v4().simple().to_string(),
        "refresh_token":uuid::Uuid::new_v4().simple().to_string(),"expires_in":ttl,"token_type":"bearer"}),
    )
}
#[cfg(windows)]
fn account() -> Reply {
    Reply::result(json!({"account":{"uid":321,"displayName":"QA"}}))
}
fn seen(counter: &Arc<AtomicUsize>) -> usize {
    counter.load(Ordering::SeqCst)
}
async fn until(counter: &Arc<AtomicUsize>, n: usize) {
    timeout(Duration::from_secs(4), async {
        while seen(counter) < n {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap()
}
#[test]
fn public_contract_is_send_and_sync() {
    fn shared<T: Send + Sync>() {}
    fn send<T: Send>(_: T) {}
    shared::<Catalog>();
    let service = Catalog::new(PathBuf::new(), Files::default(), Arc::new(|_, _| {}));
    send(service.call("chart", &[]));
    send(service.restore());
}
