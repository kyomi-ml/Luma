//! User-initiated exports. The renderer chooses the type, never a path or a command.
use super::{Reply, playlists};
use serde_json::{Value, json};
use tauri::WebviewWindow;

fn document(kind: &str) -> Option<(&'static str, &'static str, usize)> {
    let mib = 1024 * 1024;
    Some(match kind {
        "playlist-json" => ("noctlume-playlist", "json", 8 * mib),
        "playlist-csv" => ("noctlume-playlist", "csv", 8 * mib),
        "lyrics" => ("noctlume-lyrics", "lrc", mib),
        "stats" => ("noctlume-replay", "csv", 8 * mib),
        "lastfm" => ("noctlume-lastfm", "csv", 2 * mib),
        "listenbrainz" => ("noctlume-listenbrainz", "json", 2 * mib),
        "diagnostics" => ("noctlume-diagnostics", "txt", mib),
        "theme" => ("noctlume-appearance", "json", 64 * 1024),
        _ => return None,
    })
}

pub async fn save(window: &WebviewWindow, request: Value) -> Reply {
    let (name, ext, limit) = document(request["kind"].as_str().unwrap_or_default())
        .ok_or("Выберите формат документа.")?;
    let text = request["text"]
        .as_str()
        .ok_or("Нет данных для сохранения.")?;
    if text.is_empty() || text.len() > limit || text.contains('\0') {
        return Err("Проверьте размер и содержимое документа.".into());
    }
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .add_filter(ext.to_ascii_uppercase(), &[ext])
        .set_file_name(format!("{name}.{ext}"))
        .save_file()
        .await
    else {
        return Ok(Value::Bool(false));
    };
    let path = file.path().to_path_buf();
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
    {
        return Err("Расширение файла должно совпадать с выбранным форматом.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        playlists::write(
            &path,
            request["text"].as_str().unwrap_or_default().as_bytes(),
        )
    })
    .await
    .map_err(|_| "Не удалось записать файл.")?
    .map_err(|_| "Не удалось записать файл. Проверьте доступ и свободное место.")?;
    Ok(json!(true))
}

pub fn copy_moment(text: &str) -> Result<(), String> {
    if text.trim().is_empty() || text.chars().count() > 512 || text.chars().any(|c| c.is_control())
    {
        return Err("Проверьте название трека.".into());
    }
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .map_err(|_| "Буфер обмена занят".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_dedicated_document_formats() {
        for kind in [
            "playlist-json",
            "playlist-csv",
            "lyrics",
            "stats",
            "lastfm",
            "listenbrainz",
            "diagnostics",
            "theme",
        ] {
            assert!(document(kind).is_some());
        }
        assert!(document("file.exe").is_none());
    }
}
