#![windows_subsystem = "windows"]
mod desktop;
mod distribution;
mod native;
use desktop::Desktop;
mod documents;
mod library;
mod media_export;
mod player_tray;
mod playlists;
mod replay;
mod resources;
mod service;
mod startup;
mod store;
mod updater;
mod window_motion;
mod window_placement;
mod windows_media;
use std::sync::Arc;
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
type Database = Arc<Mutex<store::profiles::Hub>>;
async fn database(app: &AppHandle, op: &str, data: Value) -> Reply {
    let store = app.state::<Database>().inner().clone();
    let dir = app.state::<Ui>().dir.clone();
    query(store, dir, op, data).await
}
async fn query(store: Database, dir: PathBuf, op: &str, data: Value) -> Reply {
    let op = op.to_owned();
    tokio::task::spawn_blocking(move || {
        store.lock().map_err(|_| "Хранилище недоступно".to_string())?
            .run(&dir, &op, data).map_err(|_| match op.as_str() {
                "importSelected" | "profileOpen" => "Не удалось открыть данные профиля. Проверьте исходную медиатеку и свободное место.".to_string(),
                "backupRestore" | "backupRestorePlaylist" => "Не удалось восстановить данные. Проверьте целостность копии и свободное место.".to_string(),
                "backupPlaylists" | "backupList" | "backupCreate" | "backupDelete" => "Копия недоступна. Проверьте место на диске и права на папку профиля.".to_string(),
                "yandexContext" => "Войдите в Яндекс и выберите файлы своего профиля.".to_string(),
                "playlistBindings" => "Не удалось получить файлы текущего профиля. Откройте плейлист заново.".to_string(),
                "ownedRecording" => "Выберите локальную запись, добавленную в этом профиле.".to_string(),
                "libraryCommit" => "Файлы изменились после проверки. Отмените задачу и повторите поиск.".to_string(),
                "storageRead" => "Не удалось проверить базу медиатеки. Сохраните копию профиля перед восстановлением.".to_string(),
                _ => "Не удалось сохранить данные. Проверьте свободное место и доступ к профилю.".to_string(),
            })
    }).await.map_err(|_| "Хранилище недоступно")?
}
use serde_json::{Value, json};
use service::Service;
use std::{
    env, fs,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
const WEB_ARGS: &str = "--disable-accelerated-video-decode --disable-accelerated-video-encode --autoplay-policy=no-user-gesture-required --disk-cache-size=67108864 --js-flags=--optimize-for-size";

// Both windows share one WebView2 environment. Let Luma own the Windows
// transport when available, even when an HTML audio element is playing.
// Keep the browser's media controls on machines without native SMTC.
static BROWSER_ARGS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    if *windows_media::USE_NATIVE_TRANSPORT {
        format!("{WEB_ARGS} --disable-features=HardwareMediaKeyHandling")
    } else {
        WEB_ARGS.to_owned()
    }
});

type Reply = Result<Value, String>;
#[derive(Default)]
struct Ui {
    searches: store::profiles::SearchJobs,
    tray: AtomicBool,
    tray_ready: AtomicBool,
    tray_session: player_tray::Session,
    started_hidden: AtomicBool,
    profile_read: AtomicBool,
    placement: window_placement::Persistence,
    ready: AtomicBool,
    suspended: AtomicBool,
    return_to_normal: AtomicBool,
    exit_on_restore: AtomicBool,
    dir: PathBuf,
}
fn send(app: &AppHandle, event: &str, data: Value) {
    let _ = app.emit_to("main", "music", json!({"event":event,"data":data}));
}
fn reveal(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        app.state::<Ui>()
            .started_hidden
            .store(false, Ordering::Release);
        let _ = w.show();
        let _ = w.unminimize();
        window_placement::ensure_accessible(&w);
        window_motion::sync_visibility(&w);
        let _ = w.set_focus();
        send(app, "sound", json!("tray_show"))
    }
}
fn bind(app: &AppHandle, bindings: &Value) -> Result<(), String> {
    let mut parsed = Vec::new();
    for action in [
        "prev",
        "toggle",
        "next",
        "mute",
        "like",
        "sound",
        "back10",
        "forward10",
    ] {
        if let Some(key) = bindings[action].as_str().filter(|x| !x.is_empty()) {
            if !key.contains('+') || key.len() > 60 {
                return Err("Добавьте клавишу-модификатор".into());
            }
            let key = key
                .parse::<Shortcut>()
                .map_err(|_| "Проверьте сочетание клавиш")?;
            if parsed.iter().any(|(_, k)| *k == key) {
                return Err("Сочетания должны различаться".into());
            }
            parsed.push((action, key));
        }
    }
    let g = app.global_shortcut();
    g.unregister_all()
        .map_err(|_| "Не удалось освободить клавиши")?;
    for (action, key) in parsed {
        if g.on_shortcut(key, move |app, _, ev| {
            if ev.state == ShortcutState::Pressed {
                send(app, "control", json!(action))
            }
        })
        .is_err()
        {
            let _ = g.unregister_all();
            return Err(format!("Сочетание {key} занято"));
        }
    }
    Ok(())
}
fn default_output() -> Reply {
    use windows::Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize, STGM_READ,
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
        },
    };

    // Read the default endpoint's existing ID for saved EQ and volume
    // profiles. No audio client is opened and the mixer stays in control.
    // SAFETY: this command runs on a blocking worker, with balanced COM
    // lifetime on that same worker even when device lookup fails.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .map_err(|_| "Аудиосистема недоступна")?;
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: balances the successful call above on this thread, after all devices drop.
            unsafe { CoUninitialize() }
        }
    }
    let _apartment = Apartment;
    // SAFETY: both string producers below allocate a nul-terminated COM
    // string for the caller. Release each allocation after copying it.
    let take = |text: windows::core::PWSTR| unsafe {
        let value = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        value
    };
    // SAFETY: all interfaces remain in the apartment and the property
    // variant is cleared even when string conversion fails.
    let read = || -> windows::core::Result<Value> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let id = take(device.GetId()?);
            let name = device
                .OpenPropertyStore(STGM_READ)
                .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName))
                .and_then(|mut value| {
                    let name = PropVariantToStringAlloc(&value).map(take);
                    let _ = PropVariantClear(&mut value);
                    name
                })
                .unwrap_or_default();
            Ok(json!({"name":name, "id":id}))
        }
    };
    read().map_err(|_| "Устройство недоступно".to_owned())
}
#[tauri::command]
async fn music(window: WebviewWindow, name: String, mut args: Value) -> Reply {
    if window.label() != "main" {
        return Err("Недоступно".into());
    }
    let app = window.app_handle();
    let ui = app.state::<Ui>();
    let svc = app.state::<Service>();
    let arg = args[0].as_str().unwrap_or("");
    match name.as_str() {
        "resourceHint" => return Ok(resources::hint()),
        "rendererMemory" => return Ok(resources::memory(&window).await),
        "migrateBackground" => {
            if !ui.profile_read.load(Ordering::Acquire) {
                return Err("Медиатека ещё не открыта.".to_string());
            }
            return native::appearance::migrate_background(
                app.state::<Database>().inner().clone(),
                ui.dir.with_file_name("v6"),
                args.get_mut(0).map(Value::take).unwrap_or_default(),
            )
            .await;
        }
        "mediaSync" => return windows_media::sync(&window, args[0].take()).await,
        "mediaArt" => return windows_media::art(&window, args[0].take()).await,
        "updateStatus" | "updateDownload" | "updateCancel" | "updateInstall" => {
            if name == "updateStatus"
                && arg == "profileReady"
                && (!ui.ready.load(Ordering::Acquire) || !ui.profile_read.load(Ordering::Acquire))
            {
                return Err("Медиатека ещё не открыта.".to_string());
            }
            if name == "updateStatus"
                && arg == "recovery"
                && ui.started_hidden.swap(false, Ordering::AcqRel)
            {
                reveal(app);
            }
            return updater::call(name, arg.to_string(), args.get(1).is_none_or(|v| v == true))
                .await;
        }
        "profileOpen" => {
            ui.searches.reset(0);
            ui.profile_read.store(false, Ordering::Release);
            player_tray::reset(app, 0);
            let account = svc.request("__identity", json!([])).await?;
            let mut info = database(
                app,
                "profileOpen",
                json!({"account":account,"snapshot":args[0]}),
            )
            .await?;
            info["account"] = account;
            ui.searches
                .reset(info["epoch"].as_u64().unwrap_or_default());
            player_tray::reset(app, info["epoch"].as_u64().unwrap_or_default());
            windows_media::reset(app, info["epoch"].as_u64().unwrap_or_default());
            return Ok(info);
        }
        "storageRead" => {
            let result = database(app, &name, Value::Null).await?;
            ui.profile_read
                .store(ui.ready.load(Ordering::Acquire), Ordering::Release);
            return Ok(result);
        }
        "searchLocal" => {
            let request = args[0].take();
            let Some(stopped) = ui
                .searches
                .receive(&request)
                .map_err(|_| "Неверный запрос поиска")?
            else {
                return Ok(Value::Null);
            };
            let store = app.state::<Database>().inner().clone();
            return tauri::async_runtime::spawn_blocking(move || {
                store
                    .lock()
                    .map_err(|_| "Хранилище недоступно".to_string())?
                    .search_local(&request, &stopped)
                    .map_err(|_| "Поиск по медиатеке прерван".to_string())
            })
            .await
            .map_err(|_| "Хранилище недоступно")?;
        }
        "listenSummary" | "storageWrite" | "profileInfo" | "chooseLocal" | "deferImport"
        | "importSelected" => {
            return database(
                app,
                &name,
                args.get_mut(0).map(Value::take).unwrap_or_default(),
            )
            .await;
        }
        "catalogPreview" | "upload" => {
            let context = database(
                app,
                "yandexContext",
                json!({"epoch":args[2],"op":"owned","export":true}),
            )
            .await?;
            return svc.request(&name, json!([args[0], args[1], context])).await;
        }
        "ownedFiles" => {
            let mut scope = json!({"epoch":args[0]["epoch"],"op":"owned"});
            if let Some(keys) = args[0].get("keys") {
                scope["keys"] = keys.clone();
            }
            let mut context = database(app, "yandexContext", scope).await?;
            return Ok(context["keys"].take());
        }
        "yandexFiles" => {
            let req = &args[0]["request"];
            let mut scope = json!({"epoch":args[0]["epoch"],"op":req["op"],"key":req["key"],
                "automatic":req["automatic"]});
            if req["op"] == "owned" && req["sizes"] == true {
                scope["keys"] = req["keys"].clone();
            }
            let context = database(app, "yandexContext", scope).await?;
            return svc.request("__yandexFiles", json!([context, req])).await;
        }
        "storageMount" => {
            let paths = database(app, "mount", Value::Null).await?;
            let result = svc.request("__mount", json!([paths])).await?;
            ui.ready.store(true, Ordering::Release);
            return Ok(result);
        }
        "backupList"
        | "backupCreate"
        | "backupDelete"
        | "backupRestore"
        | "backupPlaylists"
        | "backupRestorePlaylist" => {
            return database(
                app,
                &name,
                args.get_mut(0).map(Value::take).unwrap_or_default(),
            )
            .await;
        }
        n if n.starts_with("library") => {
            return library::run(
                Desktop::Classic(&window),
                n,
                args.get_mut(0).map(Value::take).unwrap_or_default(),
            )
            .await;
        }
        n if n.starts_with("__") => return Err("Недоступно".into()),
        "serviceRetry" => return Ok(json!(false)),
        "checkVersion" => return updater::latest().await,
        "showProfileFolder" => {
            // Resolve the fixed directory exactly as Hub does, without accepting
            // a path from the webview or creating an empty replacement profile.
            let folder = ui.dir.with_file_name("v6");
            if !folder.is_dir() {
                return Err("Не удалось открыть папку профиля.".into());
            }
            open::that_detached(folder).map_err(|_| "Не удалось открыть папку профиля.")?;
            return Ok(json!(true));
        }
        "exitAfterSave" => {
            let target = window.clone();
            let _ =
                tauri::async_runtime::spawn_blocking(move || window_placement::save(&target)).await;
            svc.stop().await;
            updater::after_save();
            app.exit(0)
        }
        "showSaveError" => {
            ui.tray.store(false, Ordering::Relaxed);
            reveal(app);
        }
        "window" => {
            let operation = if arg == "tray" && !ui.tray_ready.load(Ordering::Acquire) {
                "min"
            } else {
                arg
            };
            return window_motion::change(&window, operation, args[1] != false).await;
        }
        "tray" => ui.tray.store(args[0] == true, Ordering::Relaxed),
        "trayUpdate" => player_tray::apply(app, args[0].take()),
        "startupStatus" | "startupSet" => {
            let change = (name == "startupSet").then(|| args[0].take());
            return startup::call(change, ui.tray_ready.load(Ordering::Acquire)).await;
        }
        "device" => {
            return tauri::async_runtime::spawn_blocking(default_output)
                .await
                .map_err(|_| "Устройство недоступно")?;
        }
        "hotkeys" => bind(app, &args[0])?,
        "copyCode" => {
            let code = svc.request("copyCode", args).await?;
            arboard::Clipboard::new()
                .and_then(|mut c| c.set_text(code.as_str().unwrap_or_default()))
                .map_err(|_| "Буфер обмена занят")?;
            return Ok(json!(true));
        }
        "copyMoment" => {
            documents::copy_moment(arg)?;
            return Ok(json!(true));
        }
        "saveDocument" => {
            return documents::save(Desktop::Classic(&window), args[0].take()).await;
        }
        "exportTagged" => {
            return media_export::run(Desktop::Classic(&window), args[0].take()).await;
        }
        "open" => {
            let url = match arg {
                "releases" | "msi" => distribution::url(arg, args[1].as_str())
                    .ok_or("Не удалось открыть релиз. Повторите проверку обновлений.")?,
                "login" => "https://ya.ru/device".to_owned(),
                "report" => {
                    let id = args[1].as_str().unwrap_or("");
                    if !id.chars().all(|c| c.is_ascii_digit()) {
                        return Err("Ошибка номера".into());
                    }
                    format!("https://github.com/S4YN3X/F_ckCensor/issues/new?title=Track%20{id}")
                }
                _ => return Err("Недоступно".into()),
            };
            open::that_detached(url).map_err(|_| "Не удалось открыть браузер")?;
        }
        "overlay" => {
            if args[0] == false {
                if let Some(w) = app.get_webview_window("lyrics") {
                    w.destroy().ok();
                }
            } else if app.get_webview_window("lyrics").is_none() {
                WebviewWindowBuilder::new(app, "lyrics", WebviewUrl::App("lyrics.html".into()))
                    .title("Luma · Текст")
                    .data_directory(ui.dir.join("web"))
                    .additional_browser_args(&BROWSER_ARGS)
                    .inner_size(660., 100.)
                    .min_inner_size(340., 70.)
                    .decorations(false)
                    .always_on_top(true)
                    .skip_taskbar(true)
                    .focused(false)
                    .build()
                    .map_err(|e| format!("Не удалось открыть окно текста. {e}"))?;
            }
        }
        "caption" => {
            let _ = app.emit_to(
                "lyrics",
                "caption",
                arg.chars().take(350).collect::<String>(),
            );
        }
        "pick" => {
            let epoch = args[1].clone();
            let dialog = rfd::AsyncFileDialog::new().set_parent(&window);
            let files = if arg == "cover" {
                dialog
                    .add_filter("Обложка", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                    .await
                    .into_iter()
                    .collect()
            } else {
                let dialog = dialog.add_filter(
                    "Музыка",
                    &["mp3", "m4a", "aac", "wav", "ogg", "opus", "flac", "webm"],
                );
                if arg == "files" {
                    dialog.pick_files().await.unwrap_or_default()
                } else {
                    dialog.pick_file().await.into_iter().collect()
                }
            };
            args = json!([arg, files.iter().map(|f| f.path()).collect::<Vec<_>>()]);
            let mut picked = svc.request("pick", args).await?;
            database(
                app,
                "bind",
                json!({"epoch":epoch,"value":picked["bindings"]}),
            )
            .await?;
            svc.request("__mount", json!([picked["bindings"].take(), true]))
                .await?;
            return Ok(picked["items"].take());
        }
        "playlistImport" | "playlistExport" => {
            return playlists::run(
                Desktop::Classic(&window),
                name == "playlistExport",
                args[0].clone(),
            )
            .await;
        }
        "exportPrefs" => {
            if let Some(f) = rfd::AsyncFileDialog::new()
                .set_parent(&window)
                .set_file_name(if args[1] == "home" {
                    "Luma-home.json"
                } else {
                    "Luma.json"
                })
                .add_filter("JSON", &["json"])
                .save_file()
                .await
            {
                if !f
                    .path()
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("json"))
                    || arg.len() > 100000
                {
                    return Err("Выберите файл .json".into());
                }
                f.write(arg.as_bytes())
                    .await
                    .map_err(|_| "Не удалось записать файл")?;
                return Ok(json!(true));
            }
        }
        "importPrefs" => {
            if let Some(f) = rfd::AsyncFileDialog::new()
                .set_parent(&window)
                .add_filter("JSON", &["json"])
                .pick_file()
                .await
            {
                if !f
                    .path()
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("json"))
                    || f.path().metadata().map_err(|_| "Нет доступа")?.len() > 100000
                {
                    return Err("Выберите небольшой JSON настроек".into());
                }
                return serde_json::from_slice(&f.read().await)
                    .map_err(|_| "Неверный формат".into());
            }
        }

        _ => return svc.request(&name, args).await,
    }
    Ok(Value::Null)
}
#[tauri::command]
fn close_overlay(window: WebviewWindow) {
    if window.label() == "lyrics" {
        send(window.app_handle(), "overlayClosed", Value::Null);
        let _ = window.destroy();
    }
}
fn application_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}
fn main() {
    if updater::helper() {
        return;
    }
    let dir = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .map(|root| root.join("nosociety-music").join("profile").join("v5"));
    let Some(dir) = dir.filter(|path| fs::create_dir_all(path).is_ok()) else {
        rfd::MessageDialog::new()
            .set_title("Luma")
            .set_description("Не удалось открыть папку профиля. Проверьте свободное место и доступ к %LOCALAPPDATA%\\nosociety-music. Не удаляйте папку с медиатекой.")
            .show();
        return;
    };
    if native::legacy::requested() {
        #[cfg(feature = "qa")]
        native::qa::init(&dir);
        native::legacy::reader(dir);
        return;
    }
    let instance = match native::Instance::first(&dir) {
        Ok(Some(guard)) => Arc::new(Mutex::new(guard)),
        Ok(None) => return,
        Err(_) => {
            let _ = rfd::MessageDialog::new()
                .set_title("Luma")
                .set_description("Не удалось открыть сеанс приложения.")
                .show();
            return;
        }
    };
    #[cfg(feature = "qa")]
    native::qa::init(&dir);
    let classic = env::args_os().any(|arg| arg == "--classic");
    if !classic {
        let result = native::run(dir.clone(), instance.clone());
        if result.is_ok() {
            return;
        }
        #[cfg(feature = "qa")]
        panic!("Native initialization failed: {result:?}");
        #[cfg(not(feature = "qa"))]
        {
            // Winit and WebView2 both own the UI message loop. Restart cleanly
            // if creating the GPU adapter failed, before the user loaded a view.
            let choice = rfd::MessageDialog::new()
                .set_title("Luma")
                .set_description(
                    "Не удалось запустить нативное окно. Открыть плеер в режиме совместимости?",
                )
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if choice == rfd::MessageDialogResult::Yes
                && let Ok(exe) = env::current_exe()
            {
                drop(instance);
                let _ = std::process::Command::new(exe).arg("--classic").spawn();
            }
            return;
        }
    }
    let root = env::current_exe().unwrap().parent().unwrap().to_path_buf();
    if tauri::webview_version().is_err() && env::var_os("NOSOCIETY_FIXED").is_none() {
        use std::{os::windows::process::CommandExt, process::Command};
        let fixed = root.join("Microsoft.WebView2.FixedVersionRuntime.159.0.4402.78.x64");
        if !fixed.join("msedgewebview2.exe").is_file() {
            if !root.join("webview.cab").is_file() {
                let choice = rfd::MessageDialog::new()
                    .set_title("Luma")
                    .set_description("Для запуска Luma нужен Microsoft Edge WebView2 Runtime. Установите Evergreen Runtime и снова откройте Luma. Открыть страницу загрузки Microsoft?")
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show();
                if choice == rfd::MessageDialogResult::Yes
                    && open::that_detached(
                        "https://developer.microsoft.com/microsoft-edge/webview2/#download",
                    )
                    .is_err()
                {
                    rfd::MessageDialog::new()
                            .set_title("Luma")
                            .set_description("Не удалось открыть браузер. Скачайте WebView2 Runtime на странице developer.microsoft.com/microsoft-edge/webview2/")
                            .show();
                }
                return;
            }
            let exe = PathBuf::from(env::var_os("SystemRoot").unwrap())
                .join("System32")
                .join("expand.exe");
            if !Command::new(exe)
                .arg("-F:*")
                .arg(root.join("webview.cab"))
                .arg(&root)
                .creation_flags(0x08000000)
                .status()
                .is_ok_and(|s| s.success())
            {
                rfd::MessageDialog::new()
                    .set_title("Luma")
                    .set_description("Не удалось распаковать WebView2. Проверьте свободное место.")
                    .show();
                return;
            }
        }
        drop(instance);
        if Command::new(root.join("noctlume.exe"))
            .arg("--classic")
            .env("NOSOCIETY_FIXED", "1")
            .env("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", fixed)
            .spawn()
            .is_err()
        {
            rfd::MessageDialog::new()
                .set_title("Luma")
                .set_description("Не удалось запустить режим совместимости. Повторите запуск Luma.")
                .show();
        }
        return;
    }
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| reveal(app)))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(Database::default())
        .manage(Ui {
            dir: dir.clone(),
            ..Ui::default()
        })
        .invoke_handler(tauri::generate_handler![
            music,
            close_overlay,
            replay::export_replay,
            replay::copy_replay
        ])
        .setup(move |app| {
            let activation = app.handle().clone();
            if let Ok(mut gate) = instance.lock() {
                gate.listen(move || reveal(&activation));
            }
            let h = app.handle().clone();
            app.manage(Service::start(h.clone(), &dir)?);
            let tray = player_tray::setup(&h).is_ok();
            let hidden = tray && startup::hidden();
            h.state::<Ui>().tray_ready.store(tray, Ordering::Release);
            h.state::<Ui>()
                .started_hidden
                .store(hidden, Ordering::Release);
            let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Luma")
                .inner_size(1330., 875.)
                .min_inner_size(870., 600.)
                .center()
                .visible(false)
                .decorations(false)
                .background_color(tauri::window::Color(9, 9, 9, 255))
                .data_directory(dir.join("web"))
                .additional_browser_args(&BROWSER_ARGS)
                .on_navigation(|url| {
                    url.host_str() == Some("tauri.localhost") || url.scheme() == "tauri"
                })
                .build()?;
            window_placement::restore(&win);
            windows_media::install(&win);
            if !hidden {
                win.show()?;
            }
            window_motion::sync_visibility(&win);
            let w = win.clone();
            win.on_window_event(move |e| {
                if matches!(
                    e,
                    tauri::WindowEvent::Moved(_)
                        | tauri::WindowEvent::Resized(_)
                        | tauri::WindowEvent::ScaleFactorChanged { .. }
                ) {
                    window_placement::changed(
                        &w,
                        matches!(e, tauri::WindowEvent::ScaleFactorChanged { .. }),
                    );
                }
                if matches!(
                    e,
                    tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Focused(_)
                ) {
                    window_motion::sync_visibility(&w);
                }
                if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                    let ui = h.state::<Ui>();
                    if ui.tray.load(Ordering::Relaxed) {
                        // Explorer can be unavailable at launch. Honour the
                        // preference without leaving an unreachable window.
                        let hidden = ui.tray_ready.load(Ordering::Acquire) && w.hide().is_ok();
                        if hidden || (!w.is_minimized().unwrap_or(false) && w.minimize().is_ok()) {
                            api.prevent_close();
                            window_motion::sync_visibility(&w);
                            return;
                        }
                    }
                    if ui.ready.load(Ordering::Acquire) {
                        api.prevent_close();
                        send(&h, "request-close", Value::Null)
                    }
                }
            });
            Ok(())
        })
        .run(application_context());
    if result.is_err() {
        rfd::MessageDialog::new()
            .set_title("Luma")
            .set_description("Не удалось запустить Luma. Проверьте доступ к папке профиля и наличие Microsoft Edge WebView2 Runtime. Если ошибка повторится, запустите MSI той же версии и выберите восстановление.")
            .show();
    }
}
