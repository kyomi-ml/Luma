//! Separate labels displayed locally from provider references and the more
//! conservative online query created by the matcher.
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;
use url::Url;

pub fn fits(text: &str, max: usize) -> bool {
    text.len() <= max || (text.len() <= max * 4 && text.encode_utf16().count() <= max)
}

pub fn clean(value: &Value) -> &str {
    value
        .as_str()
        .filter(|v| fits(v, 512))
        .map(str::trim)
        .unwrap_or_default()
}

pub fn label(input: &str) -> String {
    if input.is_empty() || !fits(input, 512) {
        return String::new();
    }
    let text = re!(r"[\s\u{feff}]+").replace_all(input, " ");
    let text = text.trim();
    let normalized: String = text.nfkc().collect();
    if re!(r"(?i)[\x00-\x1f\x7f\u{200b}-\u{200f}\u{202a}-\u{202e}\u{2066}-\u{2069}\\]|%(?:25)*(?:2f|5c|3a)|\S@\S").is_match(&normalized)
        || re!(r"(?i)(?:^|\s)(?:\.{0,2}/\S|[a-z]:/)|/[^/ ]+/|\.(?:mp3|m4a|aac|ogg|opus|flac|wav|wma|aiff?|ape|mp4)(?:\s|$)").is_match(&normalized)
        || re!(r"(?i):/|(?:^|\s)(?:file|https?|ftp|spotify|youtube|data|blob|javascript):|(?:^|\s)[a-z][a-z0-9+.-]*:\S|(?:^|\s)(?:www\.|[a-z0-9_.-]+\.[a-z]{2,}/)").is_match(&normalized)
        || re!(r"(?i)(?:cookie|authorization|bearer|oauth|api[-_ ]?key|token|password|sessionid|signature|secret|пароль)\s*[:= ]|[a-z0-9_]=\S|[a-z0-9_-]{40,}").is_match(&normalized)
    { String::new() } else { text.to_owned() }
}

pub fn portable(input: &str) -> String {
    let label = label(input);
    let normalized: String = label.nfkc().collect();
    if re!(r"(?i)[\\/]|(?:^|\s)[a-z]+:/|(?-u:\b)(?:[a-f0-9]{32,}|[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12})(?-u:\b)").is_match(&normalized) {
        return String::new();
    }
    label
}

pub fn versioned(title: String, version: String) -> String {
    if title.is_empty() || version.is_empty() {
        return title;
    }
    let base = title.to_lowercase();
    let candidate = version.to_lowercase();
    if base.ends_with(&format!(" ({candidate})"))
        || base.ends_with(&format!(" [{candidate}]"))
        || base.ends_with(&format!(" {candidate}"))
    {
        return title;
    }
    let full = format!("{title} ({version})");
    if fits(&full, 512) {
        full
    } else {
        String::new()
    }
}

#[derive(Clone, Copy)]
pub enum RefKind {
    Url,
    Id,
    Video,
}

pub fn reference(value: &str, kind: RefKind) -> Option<String> {
    let s = value.trim();
    if s.is_empty() || !fits(s, 2048) {
        return None;
    }
    if re!(r"^spotify:track:[A-Za-z0-9]{1,32}$").is_match(s) {
        return Some(s.to_owned());
    }
    if matches!(kind, RefKind::Video) && re!(r"^[A-Za-z0-9_-]{1,24}$").is_match(s) {
        return Some(format!("youtube:{s}"));
    }
    if matches!(kind, RefKind::Id) && re!(r"^[A-Za-z0-9_-]{1,32}$").is_match(s) {
        return Some(s.to_owned());
    }
    if !re!(r"(?i)^https?://").is_match(s) || s.contains('\\') {
        return None;
    }
    let url = Url::parse(s).ok()?;
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }
    let host = url.host_str()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let path = url.path().strip_suffix('/').unwrap_or(url.path());
    let param = |name| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if matches!(
        host,
        "music.youtube.com" | "youtube.com" | "m.youtube.com" | "youtu.be"
    ) {
        let id = if path == "/watch" {
            param("v")?
        } else {
            path.strip_prefix("/shorts/")
                .or_else(|| path.strip_prefix('/'))?
                .to_owned()
        };
        return re!(r"^[a-zA-Z0-9_-]{11}$")
            .is_match(&id)
            .then(|| format!("youtube:{id}"));
    }
    if host == "music.apple.com" {
        let id = param("i")?;
        return re!(r"^[0-9]+$")
            .is_match(&id)
            .then(|| format!("apple:{id}"));
    }
    let valid = match host {
        "open.spotify.com" => {
            re!(r"^/(?:intl-[a-zA-Z0-9_]+/)?track/[a-zA-Z0-9]{1,32}$").is_match(path)
        }
        "music.yandex.ru" | "music.yandex.com" | "music.yandex.by" | "music.yandex.kz" => {
            re!(r"^/(?:album/[0-9]+/)?track/[0-9]+$").is_match(path)
        }
        "deezer.com" | "tidal.com" | "listen.tidal.com" => {
            re!(r"^/(?:[a-zA-Z0-9_]+/)?track/[0-9]+$").is_match(path)
        }
        "vk.com" => re!(r"^/audio-?[0-9]+_[0-9]+$").is_match(path),
        _ => false,
    };
    valid.then(|| format!("https://{host}{path}"))
}

pub fn yandex_link(input: &str) -> Option<Value> {
    if !fits(input, 2048) {
        return None;
    }
    let caps = re!(r"(?i)^https://(music\.yandex\.(?:ru|com|by|kz))/(?:users/([0-9]{1,18})/playlists/([0-9]{1,18})|playlists/([0-9]{1,18}):([0-9]{1,18}))/?(?:[?#][^\s\\]*)?$").captures(input.trim())?;
    let host = caps[1].to_ascii_lowercase();
    let uid = caps.get(2).or_else(|| caps.get(4))?.as_str();
    let id = caps.get(3).or_else(|| caps.get(5))?.as_str();
    if uid.trim_matches('0').is_empty() || id.trim_matches('0').is_empty() {
        return None;
    }
    Some(json!({"uid":uid, "id":id, "url":format!("https://{host}/users/{uid}/playlists/{id}")}))
}

pub fn file_source(input: &str) -> Option<&'static str> {
    if !fits(input, 2048) {
        return None;
    }
    let s = input.trim();
    if !re!(r"(?i)^https://[a-z0-9.-]+/").is_match(s) || re!(r"[\s\\\p{C}]").is_match(s) {
        return None;
    }
    let url = Url::parse(s).ok()?;
    let path = url.path();
    match url.host_str()? {
        "open.spotify.com"
            if re!(r"(?i)^/(?:intl-[a-z]{2}/)?playlist/[a-z0-9]+/?$").is_match(path) =>
        {
            Some("spotify")
        }
        "music.apple.com"
            if re!(r"(?i)^/(?:[a-z]{2}/)?playlist/(?:[^/]+/)?pl[.-][a-z0-9_-]+/?$")
                .is_match(path) =>
        {
            Some("apple")
        }
        "youtube.com" | "www.youtube.com" | "music.youtube.com" | "m.youtube.com"
            if re!(r"^/(?:playlist|watch)/?$").is_match(path)
                && url
                    .query_pairs()
                    .any(|(k, v)| k == "list" && re!(r"^[a-zA-Z0-9_-]+$").is_match(&v)) =>
        {
            Some("youtube")
        }
        "vk.com" | "vk.ru" | "m.vk.com" | "m.vk.ru"
            if re!(
                r"(?i)^/(?:music/playlist/|audio_playlist)-?[0-9]+_[0-9]+(?:_[a-z0-9_-]+)?/?$"
            )
            .is_match(path) =>
        {
            Some("vk")
        }
        "music.yandex.ru" | "music.yandex.com" | "music.yandex.by" | "music.yandex.kz"
            if re!(r"(?i)^/(?:users/[^/]+/playlists/[0-9]+|playlists/[a-z0-9-]+)/?$")
                .is_match(path) =>
        {
            Some("yandex")
        }
        _ => None,
    }
}
