use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::oneshot;

type Reply = Result<Value, String>;
type Pending = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Reply>>>>>;

// WebView2's command-line PAC would replace a manually configured Windows
// proxy for *all* origins. Leave WebView2 in system mode in that case, or if
// settings cannot be read. Never persist or report addresses from Windows.
fn reserve_widget_port(explicit_proxy: bool) -> u16 {
    if explicit_proxy {
        return 0;
    }
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|socket| socket.local_addr())
        .map(|addr| addr.port())
        .unwrap_or(0)
}

fn uses_custom_proxy() -> bool {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        Networking::WinHttp::{
            WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WinHttpGetIEProxyConfigForCurrentUser,
        },
    };
    if std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_ok_and(|flags| {
        flags
            .split_whitespace()
            .any(|flag| flag.starts_with("--proxy-") || flag == "--no-proxy-server")
    }) {
        return true;
    }
    let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    // SAFETY: config is zero-initialized, writable for the duration of the call.
    if unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut config) } == 0 {
        return true;
    }
    let custom = !config.lpszProxy.is_null() || !config.lpszAutoConfigUrl.is_null();
    for ptr in [
        config.lpszAutoConfigUrl,
        config.lpszProxy,
        config.lpszProxyBypass,
    ] {
        if !ptr.is_null() {
            // SAFETY: WinHTTP returns three separately owned GlobalAlloc buffers.
            // Neither these pointers nor any borrowed data escape this function.
            unsafe { GlobalFree(ptr.cast()) };
        }
    }
    custom
}

// The local service never terminates TLS. Only the embedded browser sees
// this rule and the script selects a fixed set of HTTPS origins.
fn browser_arguments(port: u16) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    if port == 0 {
        return super::WEB_ARGS.to_owned();
    }
    let pac = include_str!("widget.pac").replace("{{PORT}}", &port.to_string());
    format!(
        "{} --proxy-pac-url=data:application/x-ns-proxy-autoconfig;base64,{}",
        super::WEB_ARGS,
        STANDARD.encode(pac)
    )
}

const OFFLINE: &str = "Фоновая служба недоступна. Повторите действие после восстановления.";
const TIMEOUT: &str = "Время ожидания истекло";
const RETRY_MS: [u64; 5] = [300, 750, 1500, 3000, 6000];
const STABLE: Duration = Duration::from_secs(30);

enum Signal {
    Lost(u64),
    Retry,
    Stop,
}

// Each child has its own request IDs and channel. Neither queued writes nor their
// replies can reach a replacement process. Only startup and mounting are replayed.
struct Worker {
    tx: SyncSender<String>,
    pending: Pending,
    next: AtomicU64,
    generation: u64,
}

impl Worker {
    fn launch(
        app: AppHandle,
        root: &Path,
        profile: &Path,
        signal: &Sender<Signal>,
        generation: u64,
        widget_port: u16,
    ) -> std::io::Result<(Child, Arc<Self>)> {
        let mut child = Command::new(root.join("node.exe"))
            .arg("--max-semi-space-size=2")
            .arg(root.join("service.cjs"))
            .arg(profile)
            .env("NOCTLUME_WIDGET_PORT", widget_port.to_string())
            .current_dir(root)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().expect("piped stdin");
        let output = child.stdout.take().expect("piped stdout");
        let (tx, rx) = sync_channel::<String>(64);
        let write_signal = signal.clone();
        thread::spawn(move || {
            for line in rx {
                if writeln!(input, "{line}").is_err() {
                    let _ = write_signal.send(Signal::Lost(generation));
                    break;
                }
            }
        });
        let pending: Pending = Arc::new(Mutex::new(Some(HashMap::new())));
        let reader = pending.clone();
        let read_signal = signal.clone();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let Ok(mut msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let Some(id) = msg["id"].as_u64() {
                    let tx = reader.lock().unwrap().as_mut().and_then(|m| m.remove(&id));
                    if let Some(tx) = tx {
                        let _ = tx.send(match msg["error"].as_str() {
                            Some(e) => Err(e.into()),
                            None => Ok(msg["value"].take()),
                        });
                    }
                } else if msg["event"].is_string() && reader.lock().unwrap().is_some() {
                    let _ = app.emit_to("main", "music", msg);
                }
            }
            reader.lock().unwrap().take();
            let _ = read_signal.send(Signal::Lost(generation));
        });
        Ok((
            child,
            Arc::new(Self {
                tx,
                pending,
                next: AtomicU64::new(1),
                generation,
            }),
        ))
    }

    async fn request(&self, name: &str, args: Value, seconds: u64) -> Reply {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap();
            let map = pending.as_mut().ok_or(OFFLINE)?;
            if map.len() >= 64 {
                return Err("Слишком много запросов".into());
            }
            map.insert(id, tx);
        }
        let msg = json!({"name":name,"id":id,"args":args}).to_string();
        let result = if self.tx.try_send(msg).is_err() {
            Err("Сервис не отвечает".into())
        } else {
            match tokio::time::timeout(Duration::from_secs(seconds), rx).await {
                Ok(Ok(reply)) => return reply,
                Ok(Err(_)) => Err(OFFLINE.into()),
                Err(_) => Err(TIMEOUT.into()),
            }
        };
        if let Some(map) = self.pending.lock().unwrap().as_mut() {
            map.remove(&id);
        }
        result
    }

    async fn restore(&self, app: &AppHandle) -> Reply {
        let base = self.request("init", json!([]), 15).await?;
        if app.state::<super::Ui>().ready.load(Ordering::Acquire) {
            let paths = super::database(app, "mount", Value::Null).await?;
            self.request("__mount", Value::Array(vec![paths]), 30)
                .await?;
        }
        Ok(base)
    }
}

struct Supervisor {
    app: AppHandle,
    widget_port: u16,
    root: PathBuf,
    profile: PathBuf,
    active: Arc<Mutex<Option<Arc<Worker>>>>,
    exhausted: Arc<AtomicBool>,
    signal: Sender<Signal>,
    commands: Receiver<Signal>,
}

impl Supervisor {
    // During backoff, ignore duplicate notifications from both pipes of an old child.
    fn should_restart(&self, attempt: usize) -> bool {
        let delay = RETRY_MS.get(attempt);
        self.exhausted.store(delay.is_none(), Ordering::Release);
        super::send(
            &self.app,
            "service-down",
            json!({
                "attempt": (attempt + 1).min(RETRY_MS.len()), "retrying": delay.is_some()
            }),
        );
        let deadline = delay.map(|ms| Instant::now() + Duration::from_millis(*ms));
        loop {
            let message = if let Some(end) = deadline {
                match self
                    .commands
                    .recv_timeout(end.saturating_duration_since(Instant::now()))
                {
                    Err(mpsc::RecvTimeoutError::Timeout) => return true,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return false,
                    Ok(signal) => signal,
                }
            } else {
                let Ok(signal) = self.commands.recv() else {
                    return false;
                };
                signal
            };
            match message {
                Signal::Stop => return false,
                Signal::Retry if deadline.is_none() => return true,
                _ => {}
            }
        }
    }

    fn run(self, mut child: Child) {
        let mut generation = 1;
        let mut attempt = 0;
        loop {
            let connected = Instant::now();
            loop {
                match self.commands.recv() {
                    Ok(Signal::Lost(id)) if id == generation => break,
                    Ok(Signal::Stop) | Err(_) => {
                        // Closing stdin lets Node clean up the inference process and audio output.
                        self.active.lock().unwrap().take();
                        return;
                    }
                    _ => {}
                }
            }
            if let Some(old) = self.active.lock().unwrap().take() {
                old.pending.lock().unwrap().take();
            }
            let _ = child.kill();
            let _ = child.wait();
            if connected.elapsed() >= STABLE {
                attempt = 0;
            }
            loop {
                if !self.should_restart(attempt) {
                    return;
                }
                if attempt == RETRY_MS.len() {
                    attempt = 0;
                }
                attempt += 1;
                generation += 1;
                let Ok((mut replacement, worker)) = Worker::launch(
                    self.app.clone(),
                    &self.root,
                    &self.profile,
                    &self.signal,
                    generation,
                    self.widget_port,
                ) else {
                    continue;
                };
                match tauri::async_runtime::block_on(worker.restore(&self.app)) {
                    Ok(base) => {
                        child = replacement;
                        *self.active.lock().unwrap() = Some(worker);
                        super::send(&self.app, "service-ready", json!({"base":base}));
                        break;
                    }
                    Err(_) => {
                        let _ = replacement.kill();
                        let _ = replacement.wait();
                    }
                }
            }
        }
    }
}

pub struct Service {
    pub web_args: String,
    active: Arc<Mutex<Option<Arc<Worker>>>>,
    exhausted: Arc<AtomicBool>,
    signal: Sender<Signal>,
}

impl Service {
    pub fn start(app: AppHandle, root: &Path, profile: &Path) -> std::io::Result<Self> {
        let (signal, commands) = mpsc::channel();
        let widget_port = reserve_widget_port(uses_custom_proxy());
        let (child, worker) = Worker::launch(app.clone(), root, profile, &signal, 1, widget_port)?;
        let service = Self {
            web_args: browser_arguments(widget_port),
            active: Arc::new(Mutex::new(Some(worker))),
            exhausted: Arc::new(AtomicBool::new(false)),
            signal,
        };
        let supervisor = Supervisor {
            app,
            widget_port,
            root: root.into(),
            profile: profile.into(),
            active: service.active.clone(),
            exhausted: service.exhausted.clone(),
            signal: service.signal.clone(),
            commands,
        };
        thread::spawn(move || supervisor.run(child));
        Ok(service)
    }

    pub fn retry(&self) -> Reply {
        if !self.exhausted.swap(false, Ordering::AcqRel) {
            // A restart may already be in progress. The caller must wait for
            // service-ready in that case, without scheduling another child.
            return Ok(json!(self.active.lock().unwrap().is_none()));
        }
        self.signal.send(Signal::Retry).map_err(|_| OFFLINE)?;
        Ok(json!(true))
    }

    pub fn stop(&self) {
        let _ = self.signal.send(Signal::Stop);
    }

    pub async fn request(&self, name: &str, args: Value) -> Reply {
        let worker = self.active.lock().unwrap().clone().ok_or(OFFLINE)?;
        let seconds = if name == "upload" || name == "__cloud" {
            1800
        } else {
            120
        };
        let result = worker.request(name, args, seconds).await;
        // A slow remote operation should not interrupt healthy local playback.
        if result.as_ref().is_err_and(|e| e == TIMEOUT)
            && worker.request("init", json!([]), 5).await.is_err()
        {
            let _ = self.signal.send(Signal::Lost(worker.generation));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_explicit_windows_proxy_or_missing_local_service() {
        assert_eq!(reserve_widget_port(true), 0);
        assert_eq!(browser_arguments(0), super::super::WEB_ARGS);
        assert!(browser_arguments(55001).contains(" --proxy-pac-url=data:"));
    }

    #[test]
    fn disconnected_writer_rejects_pending_and_future_requests() {
        let (tx, rx) = sync_channel::<String>(1);
        let worker = Worker {
            tx,
            pending: Arc::new(Mutex::new(Some(HashMap::new()))),
            next: AtomicU64::new(1),
            generation: 1,
        };
        let pending = worker.pending.clone();
        let reader = thread::spawn(move || {
            let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let message: Value = serde_json::from_str(&first).unwrap();
            assert_eq!(message["name"], "upload");
            // Simulate EOF before the response, after the write was accepted.
            pending.lock().unwrap().take();
            rx
        });
        for action in ["upload", "like"] {
            let reply = tauri::async_runtime::block_on(worker.request(action, json!([]), 10));
            assert_eq!(reply, Err(OFFLINE.into()));
        }
        assert!(reader.join().unwrap().try_recv().is_err());
    }
}
