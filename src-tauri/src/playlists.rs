//! Only the native picker supplies paths. The WebView sees media keys, the selected stem and counts.
#[path = "playlists/codec.rs"]
mod codec;
use super::{Reply, database};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Manager, WebviewWindow};

fn read(path: &Path, bindings: &Value) -> Reply {
    let bad = "Выберите обычный файл плейлиста до 8 МиБ.";
    codec::format(path)?;
    let meta = fs::symlink_metadata(path).map_err(|_| bad)?;
    if !meta.is_file() || meta.len() > codec::MAX_BYTES as u64 {
        return Err(bad.into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(codec::MAX_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| "Не удалось прочитать плейлист.")?;
    Ok(codec::decode(path, &bytes, bindings)?)
}

pub(super) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => return Err(io::ErrorKind::InvalidInput.into()),
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => (),
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = path.with_file_name(format!(".noctlume-{}-{nonce}.tmp", std::process::id()));
    let mut file = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub async fn run(window: &WebviewWindow, export: bool, mut request: Value) -> Reply {
    let data = request
        .get_mut("value")
        .map(Value::take)
        .unwrap_or_default();
    let dialog = rfd::AsyncFileDialog::new().set_parent(window);
    let selected = if export {
        let format = match data["format"].as_str() {
            Some(ext @ ("m3u8" | "m3u" | "xspf")) => ext,
            _ => return Err("Выберите формат плейлиста.".into()),
        };
        if !data["keys"]
            .as_array()
            .is_some_and(|v| !v.is_empty() && v.len() <= codec::MAX_ROWS)
        {
            return Err("Выберите от 1 до 50 000 файлов из медиатеки.".into());
        }
        dialog
            .add_filter(format.to_ascii_uppercase(), &[format])
            .set_file_name(format!("noctlume.{format}"))
            .save_file()
            .await
    } else {
        dialog
            .add_filter("Плейлисты", &["m3u", "m3u8", "xspf"])
            .pick_file()
            .await
    };
    let Some(selected) = selected else {
        return Ok(Value::Null);
    };
    let path = selected.path().to_path_buf();
    let extension = codec::format(&path)?;
    if export && data["format"] != extension {
        return Err("Расширение файла должно совпадать с выбранным форматом.".into());
    }
    let bindings = database(
        window.app_handle(),
        "playlistBindings",
        json!({"epoch": request["epoch"]}),
    )
    .await?;
    tauri::async_runtime::spawn_blocking(move || {
        if !export {
            return read(&path, &bindings);
        }
        let keys = data["keys"].as_array().ok_or("Не выбран плейлист")?;
        let (text, count) = codec::encode(&path, keys, &bindings)?;
        write(&path, text.as_bytes())
            .map_err(|_| "Не удалось сохранить плейлист. Проверьте доступ и свободное место.")?;
        Ok(json!({"count":count}))
    })
    .await
    .map_err(|_| "Не удалось обработать плейлист.")?
}
