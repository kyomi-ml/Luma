//! One-off import of the background chosen in Luma 3.4 or of pre-SQLite
//! library data. The hidden reader runs only for an uninitialized legacy
//! library or when SQLite references an asset with no corresponding file.
//! JSON packets travel over inherited handles, never a port or the command
//! line. The native process owns the SQLite check and final file publication.

use super::{Core, appearance::migrate_background};
use crate::Reply;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{WebviewUrl, WebviewWindowBuilder};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

const MODE: &str = "--read-v3-background";
const INVALID: &str = "Не удалось перенести фон из предыдущей версии.";
const MAX_LINE: u64 = 265_000;
enum Source<'a> {
    Library,
    Background { owner: i64, id: &'a str },
}

pub fn requested() -> bool {
    std::env::args_os().nth(1).is_some_and(|s| s == MODE)
}

#[tauri::command]
fn material_packet(window: tauri::WebviewWindow, packet: Value) -> Reply {
    if window.label() != "reader" {
        return Err(INVALID.into());
    }
    let mut message = serde_json::to_vec(&packet).map_err(|_| INVALID)?;
    if message.len() + 1 > MAX_LINE as usize {
        return Err(INVALID.into());
    }
    message.push(b'\n');
    let mut send = std::io::stdout().lock();
    send.write_all(&message)
        .and_then(|_| send.flush())
        .map_err(|_| INVALID)?;
    if packet["op"] == "done" {
        use tauri::Manager;
        window.app_handle().exit(0);
        return Ok(Value::Null);
    }
    let mut reply = String::new();
    std::io::stdin()
        .lock()
        .take(2048)
        .read_line(&mut reply)
        .map_err(|_| INVALID)?;
    if !reply.ends_with('\n') {
        return Err(INVALID.into());
    }
    serde_json::from_str(&reply).map_err(|_| INVALID.into())
}

pub fn reader(dir: PathBuf) {
    // No inherited pipe means no request. Ordinary activation must never
    // cause a second player, a login attempt, or even a visible window.
    if std::env::var("LUMA_READER_CHILD").as_deref() != Ok("1") || !dir.join("web").is_dir() {
        return;
    }
    #[cfg(feature = "qa")]
    {
        let root = PathBuf::from(std::env::var_os("LUMA_QA_ROOT").expect("test marker"));
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(root.join("reader-count"))
            .unwrap();
        file.write_all(b"1").unwrap();
    }
    let _ = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![material_packet])
        .setup(move |app| {
            let builder =
                WebviewWindowBuilder::new(app, "reader", WebviewUrl::App("background.html".into()))
                    .title("Luma")
                    .visible(false)
                    .skip_taskbar(true)
                    .focused(false)
                    .data_directory(dir.join("web"))
                    .additional_browser_args(
                        "--mute-audio --disable-features=HardwareMediaKeyHandling",
                    )
                    .on_navigation(|url| {
                        url.host_str() == Some("tauri.localhost")
                            && url.path() == "/background.html"
                    });
            #[cfg(feature = "qa")]
            let builder = if std::env::var("LUMA_QA_BACKGROUND").as_deref() == Ok("1") {
                builder.initialization_script(include_str!("qa/background.js"))
            } else {
                builder
            };
            builder.build()?;
            Ok(())
        })
        .run(crate::application_context());
}

impl Core {
    async fn read_legacy(&self, epoch: u64, source: Source<'_>) -> Reply {
        use tokio::{io::BufReader, process::Command};
        let (library, owner, id) = match source {
            Source::Library => (true, 0, ""),
            Source::Background { owner, id } => (false, owner, id),
        };
        let mut snapshot = Vec::new();
        let exe = std::env::current_exe().map_err(|_| INVALID)?;
        let root = self.profile.with_file_name("v6");
        let mut reader = Command::new(exe)
            .arg(MODE)
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .env("LUMA_READER_CHILD", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| INVALID)?;
        let mut ipc = BufReader::new(reader.stdout.take().ok_or(INVALID)?);
        let mut sender = reader.stdin.take().ok_or(INVALID)?;
        let mut ticket = Value::Null;
        let mut committed = false;
        for i in 0..350 {
            if self.epoch.load(Ordering::Acquire) != epoch {
                return Err(INVALID.into());
            }
            let mut line = String::new();
            (&mut ipc)
                .take(MAX_LINE)
                .read_line(&mut line)
                .await
                .map_err(|_| INVALID)?;
            if !line.ends_with('\n') {
                return Err(INVALID.into());
            }
            let packet: Value = serde_json::from_str(&line).map_err(|_| INVALID)?;
            let response = match packet["op"].as_str() {
                Some("identity") if i == 0 => {
                    json!({"owner":owner,"epoch":epoch,"marker":id,"library":library})
                }
                Some("snapshot") if library && i > 0 && packet["offset"] == snapshot.len() => {
                    let chunk = STANDARD
                        .decode(packet["data"].as_str().ok_or(INVALID)?)
                        .map_err(|_| INVALID)?;
                    if chunk.is_empty() || snapshot.len() + chunk.len() > 16 * 1024 * 1024 {
                        return Err(INVALID.into());
                    }
                    snapshot.extend_from_slice(&chunk);
                    json!(snapshot.len())
                }
                Some("begin")
                    if !library
                        && i == 1
                        && packet["owner"] == owner
                        && packet["epoch"] == epoch
                        && packet["marker"] == id =>
                {
                    ticket = migrate_background(self.db.clone(), root.clone(), packet).await?;
                    ticket.clone()
                }
                Some("chunk" | "cancel" | "finish")
                    if ticket.is_string() && packet["ticket"] == ticket =>
                {
                    let finish = packet["op"] == "finish";
                    let reply = migrate_background(self.db.clone(), root.clone(), packet).await?;
                    if finish {
                        committed = reply == true;
                    }
                    reply
                }
                Some("done") => {
                    let _ = tokio::time::timeout(Duration::from_secs(2), reader.wait()).await;
                    if library && packet["ok"] == true {
                        let state: Value =
                            serde_json::from_slice(&snapshot).map_err(|_| INVALID)?;
                        if !state.is_object() {
                            return Err(INVALID.into());
                        }
                        return Ok(state);
                    }
                    return if committed && packet["ok"] == true {
                        Ok(json!(true))
                    } else {
                        Err(INVALID.into())
                    };
                }
                _ => return Err(INVALID.into()),
            };
            sender
                .write_all(format!("{response}\n").as_bytes())
                .await
                .map_err(|_| INVALID)?;
        }
        Err(INVALID.into())
    }

    pub(super) async fn library_snapshot(&self) -> Reply {
        if !self.profile.join("web").try_exists().map_err(|_| INVALID)? {
            return Ok(json!({}));
        }
        let epoch = self.epoch.load(Ordering::Acquire);
        tokio::time::timeout(Duration::from_secs(45),self.read_legacy(epoch,Source::Library)).await
            .ok().and_then(Result::ok)
            .ok_or_else(||"Не удалось прочитать старую медиатеку WebView2. Проверьте установку WebView2 и повторите попытку. Исходные данные сохранены.".to_owned())
    }

    pub(super) async fn import_v3_background(&self, epoch: u64, owner: i64, id: &str) {
        if !self.profile.join("web").is_dir() || self.epoch.load(Ordering::Acquire) != epoch {
            return;
        }
        let validated = self
            .db
            .lock()
            .is_ok_and(|db| db.matches_material(epoch, owner, id));
        if !validated {
            return;
        }
        // One reader at a time for this WebView2 data directory. On error
        // the unchanged marker remains recoverable in the classic player.
        static READ: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _guard = READ.lock().await;
        if self.epoch.load(Ordering::Acquire) == epoch {
            let _ = tokio::time::timeout(
                Duration::from_secs(105),
                self.read_legacy(epoch, Source::Background { owner, id }),
            )
            .await;
        }
    }
}
