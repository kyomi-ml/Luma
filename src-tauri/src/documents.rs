//! User-initiated exports. The renderer chooses the type, never a path or a command.
use super::{Reply, playlists};
use serde_json::{Value, json};
use tauri::WebviewWindow;
use url::Url;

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

pub fn soundcloud_address(action: &str, value: &str) -> Option<String> {
    if value.is_empty() || value.len() > 512 || value.chars().any(|c| c.is_control()) {
        return None;
    }
    if matches!(
        action,
        "soundcloudSearch" | "soundcloudPeople" | "soundcloudSets"
    ) {
        if value.trim().is_empty()
            || value.chars().count() > 160
            || value.contains(['/', '\\', '@', ':', '=', '?', '#', '%'])
        {
            return None;
        }
        let category = match action {
            "soundcloudPeople" => "people",
            "soundcloudSets" => "sets",
            _ => "sounds",
        };
        let mut url = Url::parse(&format!("https://soundcloud.com/search/{category}")).ok()?;
        url.query_pairs_mut().append_pair("q", value);
        return Some(url.into());
    }
    if !matches!(
        action,
        "soundcloud"
            | "soundcloudReposts"
            | "soundcloudReleases"
            | "soundcloudLikes"
            | "soundcloudTracks"
    ) {
        return None;
    }
    // Only canonical representation from soundCloudLink, no query/session pairs.
    let path = value.strip_prefix("https://soundcloud.com/")?;
    let slug = |s: &str| {
        s.len() <= 200
            && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    };
    let parts: Vec<_> = path.split('/').collect();
    if !matches!(parts.as_slice(), [_] | [_, _] | [_, "sets", _])
        || !parts.iter().all(|s| slug(s))
        || parts.last()?.to_ascii_lowercase().starts_with("s-")
    {
        return None;
    }
    let tab = match action {
        "soundcloudReposts" => "reposts",
        "soundcloudReleases" => "albums",
        "soundcloudLikes" => "likes",
        "soundcloudTracks" => "tracks",
        _ => return Some(value.to_owned()),
    };
    Some(format!("https://soundcloud.com/{}/{tab}", parts[0]))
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
    #[test]
    fn only_public_links_and_encoded_queries() {
        for good in [
            "https://soundcloud.com/a-b/c",
            "https://soundcloud.com/a/sets/b_2",
        ] {
            assert_eq!(
                soundcloud_address("soundcloud", good).as_deref(),
                Some(good)
            );
        }
        for bad in [
            "http://soundcloud.com/a/b",
            "https://soundcloud.com.evil/a/b",
            "https://soundcloud.com/a/b?s=x",
            "https://soundcloud.com/a/b/s-key",
            "https://soundcloud.com/a/../x",
            "https://soundcloud.com/a/%2e",
            "https://soundcloud.com/a/b&x",
            "https://other.invalid/a/b",
        ] {
            assert!(soundcloud_address("soundcloud", bad).is_none());
        }
        assert_eq!(
            soundcloud_address("soundcloudSearch", "A & B").as_deref(),
            Some("https://soundcloud.com/search/sounds?q=A+%26+B")
        );
        assert!(soundcloud_address("soundcloudSearch", "https://example.com/").is_none());
    }
}
