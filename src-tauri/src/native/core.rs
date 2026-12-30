use super::audio::Audio;
mod cover;
use crate::{
    Database, Desktop, Reply, desktop::WindowId, distribution, documents, library, media_export,
    playlists, query, resources, startup, store::profiles::SearchJobs, updater,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use luma_runtime::{Notify, Runtime};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

pub struct Core {
    pub window: WindowId,
    pub notify: Notify,
    pub service: Runtime,
    pub audio: Audio,
    pub http: reqwest::Client,
    pub decoders: tokio::sync::Semaphore,
    pub epoch: AtomicU64,
    pub profile: PathBuf,
    pub(super) appearance: super::appearance::State,
    pub(super) statistics: super::statistics::State,
    pub(super) db: Database,
    pub tray: bool,
    searches: SearchJobs,
    tasks: tokio::sync::Semaphore,
}
impl Core {
    pub async fn new(
        window: WindowId,
        notify: Notify,
        profile: PathBuf,
        tray: bool,
    ) -> std::io::Result<Self> {
        let service = Runtime::start(&profile, notify.clone()).await?;
        let http = super::artwork::client()?;
        Ok(Self {
            window,
            notify,
            service,
            audio: Audio::new()?,
            http,
            decoders: tokio::sync::Semaphore::new(4),
            epoch: AtomicU64::default(),
            profile,
            appearance: Default::default(),
            statistics: Default::default(),
            db: Database::default(),
            tray,
            searches: SearchJobs::default(),
            tasks: tokio::sync::Semaphore::new(3),
        })
    }

    pub async fn db(&self, op: &str, data: Value) -> Reply {
        query(self.db.clone(), self.profile.clone(), op, data).await
    }
    pub(super) async fn write_snapshot(
        &self,
        epoch: u64,
        inline: Value,
        fields: luma_ui::SharedFields,
    ) -> Reply {
        let store = self.db.clone();
        tokio::task::spawn_blocking(move || {
            store
                .lock()
                .map_err(|_| "Хранилище недоступно".to_string())?
                .write_snapshot(epoch, inline, &fields)
                .map_err(|_| {
                    "Не удалось сохранить данные. Проверьте свободное место и доступ к профилю."
                        .to_string()
                })
        })
        .await
        .map_err(|_| "Хранилище недоступно")?
    }
    async fn open(&self) -> Reply {
        let started = std::time::Instant::now();
        let _ = self.audio.command("stop", &Value::Null);
        self.appearance.reset();
        self.statistics.reset();
        self.searches.reset(0);
        let account = self.service.request("__identity", json!([])).await?;
        let mut info = self.db("profileOpen", json!({"account":account})).await?;
        let first = info["needSnapshot"] == true;
        if first {
            // Existing SQLite installations never ask for this snapshot.
            // A read failure must not mark the legacy migration as complete.
            let mut initial = json!({"account":account});
            initial["snapshot"] = self.library_snapshot().await?;
            let warning = initial["snapshot"]
                .as_object_mut()
                .and_then(|state| state.remove("migrationWarning"));
            info = self.db("profileOpen", initial).await?;
            if let Some(Value::String(message)) = warning {
                info["migrationWarning"] = json!(message);
            }
        }
        let epoch = info["epoch"]
            .as_u64()
            .ok_or("Не удалось открыть профиль.")?;
        info["account"] = account;
        if self.epoch.swap(epoch, Ordering::AcqRel) != epoch {
            let _ = self.audio.command("stop", &Value::Null);
        }
        self.searches.reset(epoch);
        let profile_ms = started.elapsed().as_millis();
        (self.notify)("startup-stage", json!("mount"));
        let mounted = self.db("mount", Value::Null).await?;
        self.service
            .request("__mount", Value::Array(vec![mounted]))
            .await?;
        #[cfg(feature = "qa")]
        super::qa::fixture(self, epoch).await?;
        let library_ms = started.elapsed().as_millis() - profile_ms;
        (self.notify)("startup-stage", json!("restore"));
        let data = self.db("storageRead", Value::Null).await?;
        let (data, index) = prepare_file_index(data).await?;
        let welcome = first
            && info["account"].is_null()
            && info["unowned"].as_array().is_none_or(Vec::is_empty)
            && info["groups"].as_object().is_none_or(|o| o.is_empty())
            && data["homeLayout"].is_null();
        let mut result = json!({
            "firstLaunch": welcome,
            "tray": self.tray,
            "reduced": super::window::reduced(),
            "solid": super::window::reduced_transparency()
        });
        result["startupMs"] = json!({"profile":profile_ms,"library":library_ms,"storage":started.elapsed().as_millis()-profile_ms-library_ms,"total":started.elapsed().as_millis()});
        result["profile"] = info;
        result["data"] = data;
        if index.is_object() {
            result["filesIndex"] = index;
        }
        Ok(result)
    }
    async fn pick(&self, kind: &str, epoch: u64) -> Reply {
        let dialog = Desktop::Native(self).dialog();
        let files = if matches!(kind, "cover" | "personalCover") {
            dialog
                .add_filter("Обложка", &["png", "jpg", "jpeg", "webp"])
                .pick_file()
                .await
                .into_iter()
                .collect()
        } else {
            let dialog = dialog.add_filter(
                "Музыка",
                &[
                    "mp3", "m4a", "aac", "wav", "ogg", "opus", "flac", "webm", "aif", "aiff",
                ],
            );
            if kind == "files" {
                dialog.pick_files().await.unwrap_or_default()
            } else {
                dialog.pick_file().await.into_iter().collect()
            }
        };
        if files.is_empty() {
            return Ok(json!([]));
        }
        if kind == "personalCover" {
            return self
                .pick_personal_cover(epoch, files[0].path().to_owned())
                .await;
        }
        let mut selection = self
            .service
            .request(
                "pick",
                json!([kind, files.iter().map(|f| f.path()).collect::<Vec<_>>()]),
            )
            .await?;
        self.db("bind", json!({"epoch":epoch,"value":selection["bindings"]}))
            .await?;
        self.service
            .request(
                "__mount",
                Value::Array(vec![selection["bindings"].take(), Value::Bool(true)]),
            )
            .await?;
        Ok(selection["items"].take())
    }
    async fn search(&self, request: Value) -> Reply {
        let Some(stopped) = self
            .searches
            .receive(&request)
            .map_err(|_| "Неверный запрос поиска")?
        else {
            return Ok(Value::Null);
        };
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            db.lock()
                .map_err(|_| "Хранилище недоступно".to_string())?
                .search_local(&request, &stopped)
                .map_err(|_| "Поиск по медиатеке прерван".to_string())
        })
        .await
        .map_err(|_| "Поиск по медиатеке прерван")?
    }
    async fn read_data(&self, kind: &str) -> Reply {
        use tokio::io::AsyncReadExt;
        let (formats, limit): (&[&str], usize) = match kind {
            "playlist" => (
                &[
                    "xml", "txt", "csv", "json", "tsv", "m3u", "m3u8", "pls", "wpl",
                ],
                8 * 1024 * 1024,
            ),
            "apo" => (&["txt", "cfg", "apo"], 64 * 1024),
            "widget" => (&["json"], 100_000),
            "lyrics" => (&["txt", "lrc", "vtt", "srt"], 1024 * 1024),
            _ => (&["json"], 2 * 1024 * 1024),
        };
        let Some(f) = Desktop::Native(self)
            .dialog()
            .add_filter("Luma", formats)
            .pick_file()
            .await
        else {
            return Ok(Value::Null);
        };
        if kind == "widget"
            && !f
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            return Err("Выберите файл в формате JSON".into());
        }
        let file = tokio::fs::File::open(f.path())
            .await
            .map_err(|_| "Не удалось открыть выбранный файл")?;
        if !file
            .metadata()
            .await
            .is_ok_and(|m| m.is_file() && m.len() <= limit as u64)
        {
            return Err("Проверьте размер файла".into());
        }
        let mut raw = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut raw)
            .await
            .map_err(|_| "Ошибка чтения файла")?;
        if raw.len() > limit {
            return Err("Файл слишком большой".into());
        }
        if kind == "playlist" {
            return Ok(json!({"name":f.file_name(),"base64":STANDARD.encode(raw)}));
        }
        if kind == "apo" || kind == "lyrics" {
            return decode_text(&raw);
        }
        let bytes = raw.strip_prefix(&[239, 187, 191]).unwrap_or(&raw);
        serde_json::from_slice(bytes).map_err(|_| "Проверьте формат JSON".into())
    }
    pub(super) async fn task(
        &self,
        epoch: u64,
        name: &str,
        mut args: Value,
        mut fields: luma_ui::SharedFields,
    ) -> Reply {
        let _permit = self
            .tasks
            .acquire()
            .await
            .map_err(|_| "Приложение завершает работу")?;
        if epoch == 0 || self.epoch.load(Ordering::Acquire) != epoch {
            return Err("Профиль изменён".into());
        }
        if name == "continuation" {
            let plan = tokio::task::spawn_blocking(move || plan_next(&args[0], &fields))
                .await
                .map_err(|_| "Планирование прервано")?;
            if self.epoch.load(Ordering::Acquire) != epoch {
                return Err("Профиль изменён".into());
            }
            return Ok(plan);
        }
        let job = match name {
            "transfer" => luma_import::call as fn(&str, &[Value]) -> Reply,
            "discovery" => luma_discovery::call,
            _ => return Err("Неизвестная задача".into()),
        };
        let op = args[0].as_str().ok_or("Неверное имя задачи")?.to_owned();
        let Some(Value::Array(values)) = args.get_mut(1).map(Value::take) else {
            return Err("Неверные параметры".into());
        };
        let lists = if name == "transfer" && matches!(op.as_str(), "reviewPlaylist" | "checkImport")
        {
            fields.remove("lists")
        } else {
            None
        };
        let result = tokio::task::spawn_blocking(move || match lists {
            Some(shared) => luma_import::call_with_lists(&op, &values, &shared),
            None => job(&op, &values),
        })
        .await
        .map_err(|_| "Вычисление прервано")?;
        if self.epoch.load(Ordering::Acquire) != epoch {
            return Err("Профиль изменён".into());
        }
        result
    }
    pub async fn request(&self, epoch: u64, name: &str, mut args: Value) -> Reply {
        if !matches!(name, "open" | "showProfileFolder")
            && (epoch == 0 || self.epoch.load(Ordering::Acquire) != epoch)
        {
            return Err("Профиль изменён".into());
        }
        let desktop = Desktop::Native(self);
        let first = |args: &mut Value| args.get_mut(0).map(Value::take).unwrap_or_default();
        let scoped = |args: &mut Value| {
            let mut out = first(args);
            if !out.is_object() {
                out = json!({});
            }
            out["epoch"] = json!(epoch);
            out
        };
        let value = |args: &mut Value| {
            let mut out = json!({"epoch":epoch});
            out["value"] = first(args);
            out
        };
        let arg = args[0].as_str().unwrap_or_default();
        match name {
            "open" => self.open().await,
            op if op.starts_with("appearance.") => self.appearance(epoch, op, args).await,
            "profileInfo" | "storageRead" => self.db(name, Value::Null).await,
            "storageWrite" | "chooseLocal" | "deferImport" | "importSelected" => {
                self.db(name, value(&mut args)).await
            }
            "searchLocal" => self.search(scoped(&mut args)).await,
            "replayStats" | "replayCSV" | "replayExport" | "replayCopy" => {
                self.statistics(epoch, name, args, Default::default()).await
            }
            "listenSummary" => self.db(name, scoped(&mut args)).await,
            "backupList"
            | "backupCreate"
            | "backupRestore"
            | "backupDelete"
            | "backupRestorePlaylist"
            | "backupPlaylists" => {
                let mut req = if args[0].is_object() {
                    scoped(&mut args)
                } else {
                    json!({"epoch":epoch,"id":args[0]})
                };
                if req["id"].is_null() && args[1].is_string() {
                    req["id"] = args[1].take();
                }
                self.db(name, req).await
            }
            "pick" => self.pick(arg, epoch).await,
            "playlistImport" | "playlistExport" => {
                playlists::run(desktop, name == "playlistExport", value(&mut args)).await
            }
            "exportTagged" => media_export::run(desktop, value(&mut args)).await,
            "copyMoment" => {
                documents::copy_moment(arg)?;
                Ok(json!(true))
            }
            "copyCode" => {
                let code = self.service.request("copyCode", args).await?;
                arboard::Clipboard::new()
                    .and_then(|mut c| c.set_text(code.as_str().unwrap_or_default()))
                    .map_err(|_| "Буфер обмена занят")?;
                Ok(json!(true))
            }
            "saveDocument" => documents::save(desktop, first(&mut args)).await,
            "exportJson" => {
                let kind = match arg {
                    "home" => "home",
                    "theme" => "theme",
                    "settings" => "settings",
                    _ => return Err("Выберите формат документа".into()),
                };
                documents::save(desktop, json!({"kind":kind,"text":args[1].to_string()})).await
            }
            "openPlaylist" => self.read_data("playlist").await,
            "openLyrics" => self.read_data("lyrics").await,
            "pickApo" => self.read_data("apo").await,
            "importJson" if arg == "home" => self.read_data("widget").await,
            "importJson" => self.read_data("json").await,
            "openWidget" => self.read_data("widget").await,
            "showProfileFolder" => {
                let folder = self.profile.with_file_name("v6");
                if !folder.is_dir() {
                    return Err("Профиль ещё не открыт".into());
                }
                open::that_detached(folder).map_err(|_| "Не удалось открыть папку профиля.")?;
                Ok(json!(true))
            }
            "openLink" => {
                let url = match arg {
                    "login" => "https://ya.ru/device".to_owned(),
                    "releases" | "msi" => distribution::url(arg, args[1].as_str())
                        .ok_or("Не удалось открыть релиз.")?,
                    "report" => {
                        let key = args[1]
                            .as_str()
                            .filter(|s| {
                                !s.is_empty()
                                    && s.len() <= 18
                                    && s.bytes().all(|c| c.is_ascii_digit())
                            })
                            .ok_or("Ошибка номера")?;
                        format!(
                            "https://github.com/S4YN3X/F_ckCensor/issues/new?title=Track%20{key}"
                        )
                    }
                    _ => return Err("Недоступно".into()),
                };
                open::that_detached(url).map_err(|_| "Не удалось открыть браузер")?;
                Ok(json!(true))
            }
            "startupStatus" | "startupSet" => {
                startup::call((name == "startupSet").then(|| first(&mut args)), self.tray).await
            }
            "checkVersion" => updater::latest().await,
            "updateStatus" | "updateDownload" | "updateCancel" | "updateInstall" => {
                updater::call(
                    name.into(),
                    arg.into(),
                    args.get(1).is_none_or(|v| v == true),
                )
                .await
            }
            "resourceHint" => Ok(resources::hint()),
            "catalogPreview" | "upload" => {
                let context = self
                    .db(
                        "yandexContext",
                        json!({"epoch":epoch,"op":"owned","export":true}),
                    )
                    .await?;
                self.service
                    .request(name, json!([args[0], args[1], context]))
                    .await
            }
            "ownedFiles" => {
                let mut scope = json!({"epoch":epoch,"op":"owned"});
                if let Some(keys) = args[0].get("keys") {
                    scope["keys"] = keys.clone();
                }
                let mut context = self.db("yandexContext", scope).await?;
                Ok(context["keys"].take())
            }
            "yandexFiles" => {
                let req = &args[0];
                let mut scope = json!({"epoch":epoch,"op":req["op"],"key":req["key"],"automatic":req["automatic"]});
                if req["op"] == "owned" && req["sizes"] == true {
                    scope["keys"] = req["keys"].clone();
                }
                let context = self.db("yandexContext", scope).await?;
                self.service
                    .request("__yandexFiles", json!([context, req]))
                    .await
            }
            "continuation" | "transfer" | "discovery" => {
                self.task(epoch, name, args, Default::default()).await
            }
            "libraryApply" => {
                let result = library::run(desktop, name, scoped(&mut args)).await?;
                let (mut result, index) = prepare_file_index(result).await?;
                if index.is_object() {
                    result["filesIndex"] = index;
                }
                Ok(result)
            }
            n if n.starts_with("library") => library::run(desktop, n, scoped(&mut args)).await,
            _ => {
                self.service
                    .request(service_action(name, &args)?, args)
                    .await
            }
        }
    }
}

// Only the native core may map a publication to the internal queue command.
// Check the public action before translating it. Clears must still wait for
// the Discord actor to release its pipe, but lyrics must not wait for an ACK.
fn service_action<'a>(name: &'a str, args: &Value) -> Result<&'a str, String> {
    match name {
        n if n.starts_with("__") || n == "stream" => Err("Недоступно".into()),
        "presence" if !args[1].is_null() => Ok("__queuePresence"),
        _ => Ok(name),
    }
}

fn plan_next(input: &Value, fields: &luma_ui::SharedFields) -> Value {
    let rows = |key: &str| {
        fields
            .get(key)
            .map(|v| v.as_ref())
            .unwrap_or(&input[key])
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    luma_queue::plan_continuation_rows(input, rows("files"), rows("queue"), rows("journal"))
}

// Build large indexes on the worker that owns the returned profile, never
// on the render thread or while holding the SQLite connection. Move both
// values to the UI without cloning the music library or persisting an index.
async fn prepare_file_index(data: Value) -> Result<(Value, Value), String> {
    if data["files"].as_array().is_none_or(|rows| rows.len() < 512) {
        return Ok((data, Value::Null));
    }
    tokio::task::spawn_blocking(move || {
        let index = luma_ui::Luma::prepare_file_index(&data["files"]);
        (data, index)
    })
    .await
    .map_err(|_| "Не удалось построить индекс медиатеки".into())
}

fn decode_text(raw: &[u8]) -> Reply {
    let bad = "Сохраните профиль в UTF-8 или UTF-16";
    if raw.starts_with(&[255, 254]) || raw.starts_with(&[254, 255]) {
        if !raw.len().is_multiple_of(2) {
            return Err(bad.into());
        }
        let little = raw[0] == 255;
        let words: Vec<_> = raw[2..]
            .chunks_exact(2)
            .map(|p| {
                if little {
                    u16::from_le_bytes([p[0], p[1]])
                } else {
                    u16::from_be_bytes([p[0], p[1]])
                }
            })
            .collect();
        return String::from_utf16(&words)
            .map(Value::String)
            .map_err(|_| bad.into());
    }
    let text = std::str::from_utf8(raw).map_err(|_| bad)?;
    Ok(json!(text.trim_start_matches('\u{feff}')))
}

#[cfg(test)]
mod tests {
    #[test]
    fn public_presence_is_queued_only_after_checking_the_action() {
        use super::service_action;
        let line = serde_json::json!(["app", {"title":"fixture"}]);
        let clear = serde_json::json!(["app", null]);
        assert_eq!(
            service_action("presence", &line).unwrap(),
            "__queuePresence"
        );
        assert_eq!(service_action("presence", &clear).unwrap(), "presence");
        assert_eq!(service_action("revoke", &clear).unwrap(), "revoke");
        for forbidden in ["__queuePresence", "__identity", "stream"] {
            assert!(service_action(forbidden, &line).is_err());
        }
    }
    #[test]
    fn continuation_handles_mixed_inline_and_shared_profile_columns() {
        use serde_json::json;
        let input = json!({"source":"library","active":{"id":"a","artist":"X"},"queue":[{"id":"b"}],
            "files":[{"id":"a","file":"a"},{"id":"b","file":"b"},{"id":"c","file":"c","artist":"X"}],
            "days":1,"now":100,"journal":[]});
        let expected = luma_queue::plan_continuation(&input);
        assert_eq!(expected["rows"][0]["id"], "c");
        for mask in 0..8 {
            let mut inline = input.clone();
            let mut fields = luma_ui::SharedFields::new();
            for (i, key) in ["queue", "files", "journal"].iter().enumerate() {
                if mask & (1 << i) != 0 {
                    fields.insert((*key).to_owned(), std::sync::Arc::new(inline[*key].take()));
                }
            }
            assert_eq!(super::plan_next(&inline, &fields), expected);
        }
    }

    #[tokio::test]
    async fn transient_file_index_moves_original_rows_and_keeps_last_duplicate() {
        use serde_json::{Value, json};
        let small = json!({"files":[{"id":"local-q"}]});
        let (original, index) = super::prepare_file_index(small.clone()).await.unwrap();
        assert_eq!(original, small);
        assert!(index.is_null());
        let mut data = json!({"homeLayout":{"start":"files"}});
        data["files"] = Value::Array(
            (0..513)
                .map(|i| json!({"id":format!("local-{}",i%512)}))
                .collect(),
        );
        let address = data["files"].as_array().unwrap().as_ptr() as usize;
        let (data, index) = super::prepare_file_index(data).await.unwrap();
        assert_eq!(data["files"].as_array().unwrap().as_ptr() as usize, address);
        assert_eq!(index["local-0"], 512);
        assert_eq!(index["local-511"], 511);
        assert_eq!(index.as_object().unwrap().len(), 512);
        assert!(data.get("filesIndex").is_none());
    }

    #[test]
    fn apo_encodings() {
        for raw in [&[255u8, 254, 36, 0][..], &[254, 255, 0, 36], b"$"] {
            assert_eq!(super::decode_text(raw).unwrap(), "$");
        }
        assert!(super::decode_text(&[255, 254, 0]).is_err());
    }
}
