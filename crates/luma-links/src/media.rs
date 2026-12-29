use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{C}\s]+").unwrap());
static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)[\\/@=]|(?:^|\s)[a-z]:|https?:|file:|www\.|\b(?:token|secret|bearer|password|cookie)\b|\.(?:mp3|wav|flac|ogg|opus|aac|m4[ab]|aiff?|ape|wma|webm|mp4)(?:\s|$)").unwrap()
});
static BAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bac/dc\b").unwrap());
static ART: LazyLock<Regex> = LazyLock::new(|| {
    // Restrict case folding to ASCII for both the hostname and opaque key.
    Regex::new(concat!(
        r"(?i-u)^https://(?:avatars\.yandex\.(?:net|ru)|avatars\.mds\.yandex\.net|",
        r"music-avatars\.music\.yandex\.net)/get-music-content/([0-9]+)/",
        r"([a-z0-9._-]+)/(?:[0-9]{2,4}x[0-9]{2,4}|orig|%%)$"
    ))
    .unwrap()
});

fn clean(value: &Value, line: bool) -> String {
    let Some(s) = value.as_str() else {
        return String::new();
    };
    if s.encode_utf16().count() > if line { 1024 } else { 512 } {
        return String::new();
    }
    let normalized: String = s.nfkc().collect();
    let reduced = SPACE.replace_all(&normalized, " ");
    let text = reduced.trim();
    if line {
        if PRIVATE.is_match(text) {
            return String::new();
        }
    } else if PRIVATE.is_match(&BAND.replace_all(text, "ACDC"))
        || text.contains(['%', '?', '#'])
        || matches!(
            text.to_lowercase().as_str(),
            "локальный файл" | "неизвестный исполнитель"
        )
    {
        return String::new();
    }
    text.chars().take(if line { 240 } else { 180 }).collect()
}

pub fn text(value: &Value) -> String {
    clean(value, false)
}
pub fn line(value: &Value) -> String {
    clean(value, true)
}
pub fn cover(value: &Value) -> Option<String> {
    let s = value.as_str().filter(|s| s.len() <= 384)?;
    let c = ART.captures(s)?;
    if matches!(&c[2], "." | "..") {
        return None;
    }
    Some(format!(
        "https://avatars.yandex.net/get-music-content/{}/{}/400x400",
        &c[1], &c[2]
    ))
}

pub fn hidden(value: &Value) -> bool {
    !value.is_object()
        || value["private"] == true
        || value["titleFromFile"] == true
        || ((!value["file"].is_null()
            || value["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("local-")))
            && value["titleFromFile"] != false)
}

/// This projection is also used at the native UI/SMTC boundary.
pub fn visible(value: &Value) -> Option<Value> {
    if hidden(value) {
        return None;
    }
    let title = text(&value["title"]);
    if title.is_empty() {
        return None;
    }
    Some(
        json!({"title":title,"artist":text(&value["artist"]),"album":text(&value["album"]),
        "cover":cover(&value["cover"]).unwrap_or_default(),"line":line(&value["line"])}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn music_cdn_projects_only_public_canonical_covers() {
        let canonical = "https://avatars.yandex.net/get-music-content/42/aa.1/400x400";
        let mirror = "https://music-avatars.music.yandex.net/get-music-content/42/aa.1/%%";
        for src in [
            mirror.to_owned(),
            mirror.replace("%%", "orig"),
            mirror.replace("%%", "100x100"),
            canonical.to_owned(),
            canonical.replace("avatars.", "avatars.mds."),
            canonical.replace(".net", ".ru"),
        ] {
            let song = json!({"title":"Sample","cover":src});
            assert_eq!(visible(&song).unwrap()["cover"], canonical);
        }
        assert!(visible(&json!({"title":"Sample","cover":mirror,"private":true})).is_none());
        for bad in [
            mirror.replace("https:", "http:"),
            mirror.replace("https://", "https://name@"),
            mirror.replace(".net/", ".net.other/"),
            mirror.replace(".net/", ".net:443/"),
            mirror.replace(".net/", ".net@other/"),
            mirror.replace("music-avatars", "music-avatarſ"),
            mirror.replace("get-music-content", "get-yapic"),
            mirror.replace("aa.1", ".."),
            mirror.replace("aa.1", "%2e%2e"),
            mirror.replace("aa.1", "x/y"),
            format!("{mirror}#extra"),
            format!("{mirror}?key=test"),
            format!("{mirror}\n"),
        ] {
            assert!(cover(&json!(bad)).is_none());
        }
    }

    #[test]
    fn no_file_data_or_signed_artwork() {
        for value in [
            "D:\\home\\demo",
            "MUSIC.FLAC",
            "ｈｔｔｐｓ：／／host",
            "token=abc",
            "file:1",
            "  Bearer xyz",
            "a@b",
        ] {
            assert_eq!(text(&json!(value)), "");
            assert_eq!(line(&json!(value)), "");
        }
        assert!(visible(&json!({"id":"local-81","title":"from path"})).is_none());
        assert!(visible(&json!({"file":"x","title":"tag","titleFromFile":false})).is_some());
        assert_eq!(text(&json!(" AC/DC ")), "AC/DC");
        assert_eq!(line(&json!("Как? \n  Где?!")), "Как? Где?!");
        let valid = "https://avatars.yandex.ru/get-music-content/123/a.1/%%";
        assert_eq!(
            cover(&json!(valid)).unwrap(),
            "https://avatars.yandex.net/get-music-content/123/a.1/400x400"
        );
        for bad in [
            valid.replace("a.1", ".."),
            valid.replace(".ru/", ".ru.other/"),
            format!("{valid}?x=2"),
        ] {
            assert!(cover(&json!(bad)).is_none());
        }
    }
}
