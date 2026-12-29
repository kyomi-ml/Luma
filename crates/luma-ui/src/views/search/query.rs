//! Search input is checked before it reaches history, SQLite, or Yandex.
//! Recognized links contribute only their canonical public identifiers.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Item(&'static str, String),
    Transfer {
        service: String,
        link: Option<String>,
    },
}

pub(super) fn destination(raw: &str) -> Option<Destination> {
    if raw.encode_utf16().count() > 2048 || !raw.trim().to_ascii_lowercase().starts_with("https://")
    {
        return None;
    }
    static MUSIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^https://music\.yandex\.(?:ru|com|by|kz)/(?:(?:album/[1-9][0-9]{0,17}/)?(track)|(artist|album))/([1-9][0-9]{0,17})/?(?:[?#][^\s\\]*)?$"
    ).expect("fixed public music link")
    });
    if let Some(matches) = MUSIC.captures(raw.trim()) {
        let kind = if matches.get(1).is_some() {
            "trackDetails"
        } else if matches[2].eq_ignore_ascii_case("artist") {
            "artist"
        } else {
            "album"
        };
        return Some(Destination::Item(kind, matches[3].to_owned()));
    }
    let input = [Value::String(raw.trim().to_owned())];
    if let Some(url) = luma_import::call("parseYandexPlaylistLink", &input)
        .ok()
        .and_then(|v| v["url"].as_str().map(str::to_owned))
    {
        return Some(Destination::Transfer {
            service: "yandex".into(),
            link: Some(url),
        });
    }
    let source = luma_import::call("playlistFileSource", &input).ok()?;
    Some(Destination::Transfer {
        service: source.as_str()?.to_owned(),
        link: None,
    })
}

pub(super) fn sensitive(s: &str) -> bool {
    static FORMAT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\p{Cf}").expect("unicode format"));
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)(?:[a-z][a-z0-9+.-]*:/|file:|[\\]|(?:^|\s)(?:www\.|[\p{L}0-9.-]+\.[\p{L}]{2,24}(?:[/?#:]|\s|$)|/|[a-z]:)|[?&](?:token|oauth|key|secret)|[\x00-\x1f\x7f])",
        r#"|(?:^|[^\p{L}\p{N}])(?:authorization|cookie|bearer|oauth|(?:access|refresh|id|oauth|csrf)?[ _-]?token|password|signature|secret|пароль|api[ _-]?key|session(?:[ _-]?id)?)['"]?\s*[:=]"#,
        r"|(?:^|\s)(?:bearer|oauth)\s+\S+|(?:^|\s)basic\s+[a-z0-9+/]{20,}={0,2}\b"
    )).expect("fixed search privacy rules")
    });
    if s.encode_utf16().count() > 2048 {
        return true;
    }
    let normalized: String = s.nfkc().collect();
    PRIVATE.is_match(&FORMAT.replace_all(&normalized, ""))
}

pub(super) fn keep_history(text: &str) -> bool {
    !text.trim().is_empty()
        && !text.trim_start().starts_with('>')
        && text.encode_utf16().count() <= 160
        && !sensitive(text)
}
pub(super) fn recent(list: &Value, limit: usize) -> Vec<Value> {
    let mut keys = std::collections::HashSet::new();
    rows(list)
        .iter()
        .filter(|entry| {
            let text = string(&entry["text"]);
            matches!(string(&entry["source"]), "Все" | "Яндекс" | "На устройстве")
                && keep_history(text)
                && keys.insert(text.trim().to_lowercase())
        })
        .take(limit)
        .cloned()
        .collect()
}
pub(super) fn history(list: &Value, text: &str, remove: bool) -> Value {
    if !keep_history(text) {
        return list.clone();
    }
    let text = text.trim();
    let mut entries = recent(list, 30);
    let normalized = text.to_lowercase();
    entries.retain(|entry| string(&entry["text"]).trim().to_lowercase() != normalized);
    if !remove {
        entries.insert(0, json!({"source":"Все","text":text}));
    }
    entries.truncate(30);
    Value::Array(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_validated_targets_survive_pasted_links() {
        assert_eq!(
            destination("https://music.yandex.kz/album/13/track/734?from=ignored"),
            Some(Destination::Item("trackDetails", "734".into()))
        );
        assert_eq!(
            destination("https://music.yandex.by/ARTIST/44#note"),
            Some(Destination::Item("artist", "44".into()))
        );
        assert_eq!(
            destination("https://music.yandex.ru/users/123/playlists/6?from=ignored"),
            Some(Destination::Transfer {
                service: "yandex".into(),
                link: Some("https://music.yandex.ru/users/123/playlists/6".into())
            })
        );
        assert_eq!(
            destination("https://open.spotify.com/playlist/AB123?from=ignored"),
            Some(Destination::Transfer {
                service: "spotify".into(),
                link: None
            })
        );
        for raw in [
            "https://music.yandex.ru.evil.example/track/1",
            "https://music.yandex.ru/track/00",
            "https://music.yandex.ru/track/1/extra",
            "http://music.yandex.ru/album/1",
        ] {
            assert!(destination(raw).is_none());
            assert!(sensitive(raw));
        }
    }
    #[test]
    fn sensitive_queries_and_commands_never_enter_recent_history() {
        for value in [
            r"C:\music\private.mp3",
            "/tmp/private",
            "https://example.test/x",
            "api-key=fake",
            "ＰＡＳＳＷＯＲＤ： example",
            "Пароль: пример",
            "cookie=example",
            "se\u{200b}cret=example",
            "Bearer synthetic",
            "line\nbreak",
            "> Commands",
        ] {
            assert!(!keep_history(value));
        }
        for normal in [
            "Password",
            "Токен",
            "AC/DC",
            "C++",
            "Night Bearers",
            "Тайна",
        ] {
            assert!(keep_history(normal), "{normal}");
        }
        let legacy = json!([{"source":"На устройстве","text":"old"},{"source":"Все","text":"OLD "},{"source":"Яндекс","text":"other"},{"source":"Все","text":"cookie=example"}]);
        let list = history(&legacy, " new ", false);
        assert_eq!(rows(&list).len(), 3);
        assert_eq!(list[1]["source"], "На устройстве");
        assert_eq!(history(&list, "OLD", true)[1]["text"], "other");
    }
}
