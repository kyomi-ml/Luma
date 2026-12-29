//! JSON adapter. Only explicitly mapped fields cross the player boundary.
use crate::Result;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
pub fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn id_text(v: &Value) -> String {
    if let Some(number) = v.as_u64() {
        number.to_string()
    } else {
        text(v).to_owned()
    }
}
pub fn digits(s: &str, len: usize) -> bool {
    !s.is_empty() && s.len() <= len && s.bytes().all(|c| c.is_ascii_digit())
}
pub fn id(v: &Value) -> Result<String> {
    let id = id_text(v);
    if digits(&id, 18) {
        Ok(id)
    } else {
        Err("Некорректный номер".into())
    }
}
pub fn valid_track(s: &str) -> bool {
    digits(s, 18)
        || (s.len() == 36
            && s.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            }))
}
pub fn track_id(v: &Value) -> Result<String> {
    let id = id_text(v);
    if valid_track(&id) {
        Ok(id)
    } else {
        Err("Некорректный трек".into())
    }
}

pub fn sensitive(s: &str) -> bool {
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Cf}").unwrap());
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)(?:[a-z][a-z0-9+.-]*:/|file:|[\\]|(?:^|\s)(?:www\.|[\p{L}0-9.-]+\.[\p{L}]{2,24}(?:[/?#:]|\s|$)|/|[a-z]:)|[?&](?:token|oauth|key|secret)|[\x00-\x1f\x7f])",
        r#"|(?:^|[^\p{L}\p{N}])(?:authorization|cookie|bearer|oauth|(?:access|refresh|id|oauth|csrf)?[ _-]?token|password|signature|secret|пароль|api[ _-]?key|session(?:[ _-]?id)?)['"]?\s*[:=]"#,
        r"|(?:^|\s)(?:bearer|oauth)\s+\S+|(?:^|\s)basic\s+[a-z0-9+/]{20,}={0,2}\b"
    )).unwrap()
    });
    if s.encode_utf16().count() > 2048 {
        return true;
    }
    let normalized: String = s.nfkc().collect();
    PRIVATE.is_match(&FORMAT.replace_all(&normalized, ""))
}

pub fn present(v: &Value) -> bool {
    !matches!(v, Value::Null | Value::Bool(false))
        && v.as_str() != Some("")
        && v.as_f64() != Some(0.)
}
pub fn compact(mut v: Value) -> Value {
    if let Some(map) = v.as_object_mut() {
        map.retain(|_, v| !v.is_null());
    }
    v
}
pub fn seconds(ms: &Value) -> Value {
    match ms.as_u64().unwrap_or_default() {
        n if n % 1000 == 0 => json!(n / 1000),
        n => json!(n as f64 / 1000.),
    }
}
pub fn cover(v: &Value) -> String {
    let Some(uri) = [
        &v["coverUri"],
        &v["cover"]["uri"],
        &v["cover"]["itemsUri"][0],
        &v["ogImage"],
    ]
    .into_iter()
    .map(text)
    .find(|u| !u.is_empty()) else {
        return String::new();
    };
    let raw = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("http://"))
        .or_else(|| uri.strip_prefix("//"))
        .unwrap_or(uri);
    format!("https://{}", raw.replacen("%%", "400x400", 1))
}
pub fn artists(v: &Value) -> String {
    rows(&v["artists"])
        .iter()
        .map(|a| text(&a["name"]))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn album(v: &Value) -> Value {
    let released = text(&v["releaseDate"]);
    let date = released.get(..10).filter(|s| {
        s.bytes().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
    });
    let year = if present(&v["year"]) {
        v["year"].clone()
    } else {
        json!(released.get(..4))
    };
    compact(json!({
        "id":id_text(&v["id"]), "title":v["title"], "artist":artists(v), "cover":cover(v),
        "year":year, "releaseDate":date, "artistId":v["artists"][0]["id"], "kind":"album",
    }))
}
pub fn artist(v: &Value) -> Value {
    compact(json!({"id":id_text(&v["id"]), "title":v["name"], "cover":cover(v), "kind":"artist"}))
}
pub fn owner(v: &Value) -> &Value {
    if present(&v["owner"]["uid"]) {
        &v["owner"]["uid"]
    } else {
        &v["uid"]
    }
}
pub fn playlist(v: &Value) -> Value {
    compact(
        json!({"id":id_text(&v["kind"]), "uid":owner(v), "title":v["title"], "count":v["trackCount"],
        "cover":cover(v), "artist":v["owner"]["name"], "kind":"playlist"}),
    )
}
pub fn track(t: &Value) -> Value {
    track_in(t, &Value::Null)
}
pub fn track_in(t: &Value, parent: &Value) -> Value {
    let a = rows(&t["albums"])
        .first()
        .filter(|v| !v.is_null())
        .unwrap_or(parent);
    let artist = [t, a]
        .into_iter()
        .map(artists)
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "Неизвестный исполнитель".to_owned());
    let artist_id = [t, a]
        .into_iter()
        .map(|v| &v["artists"][0]["id"])
        .find(|id| present(id));
    let image = cover(t);
    let title = t["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("Без названия");
    let explicit = if t["contentWarning"] == "explicit" {
        Some(true)
    } else {
        t["explicit"].as_bool()
    };
    compact(json!({
        "id":id_text(&t["id"]), "title":title,
        "version":t["version"].as_str().map(str::trim).filter(|s|!s.is_empty()),
        "genre":a["genre"].as_str().filter(|s|!s.is_empty()),
        "bpm":present(&t["bpm"]).then_some(&t["bpm"]), "mood":t["mood"].as_str(),
        "artist":artist,"artistId":artist_id,"album":a["title"],"albumId":a["id"],
        "year":a["year"].as_i64(),"cover":if image.is_empty(){cover(a)}else{image},
        "seconds":seconds(&t["durationMs"]), "explicit":explicit,"unavailable":t["available"]==false
    }))
}
