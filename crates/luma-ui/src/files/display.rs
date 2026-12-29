//! Manual profile tags and catalog suggestions overlay the device rows only
//! for display. A saved playlist, upload and audio export use the source row.
use super::*;
use luma_links::media;
use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

pub(super) const PERSONAL: [&str; 6] = [
    "album",
    "albumArtist",
    "artist",
    "year",
    "discNumber",
    "trackNumber",
];

pub(super) fn valid_field(field: &str, value: &Value) -> bool {
    if matches!(field, "year" | "trackNumber" | "discNumber") {
        value.as_u64().is_some_and(|n| (1..=9999).contains(&n))
    } else {
        value.as_str().is_some_and(|s| {
            !s.trim().is_empty() && s.encode_utf16().count() <= 256 && !s.chars().any(|c| c < ' ')
        })
    }
}

pub(super) fn normalize(s: &str) -> String {
    static SEP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[^\p{L}0-9]+").expect("fixed terms"));
    SEP.replace_all(
        &s.nfkc()
            .collect::<String>()
            .to_lowercase()
            .replace('ё', "е"),
        " ",
    )
    .trim()
    .to_owned()
}

pub(super) fn fingerprint(t: &Value) -> String {
    format!(
        "{}|{}",
        normalize(string(&t["artist"])),
        normalize(string(&t["title"]))
    )
}

pub(super) fn numeric_id(t: &Value) -> bool {
    t["id"].as_str().is_some_and(|s| {
        !s.is_empty()
            && s.len() <= 18
            && !s.starts_with('0')
            && s.bytes().all(|c| c.is_ascii_digit())
    })
}

pub(super) fn query(t: &Value) -> Option<String> {
    let file = string(&t["file"]);
    if file.is_empty()
        || file.starts_with("cloud-")
        || string(&t["digest"]).is_empty()
        || media::hidden(t)
        || !t["seconds"].as_f64().is_some_and(|s| s > 0.)
        || media::text(&t["artist"]).is_empty()
    {
        return None;
    }
    let query = luma_import::call("importQuery", std::slice::from_ref(t)).ok()?;
    let title = luma_import::call("importQuery", &[json!({"title":t["title"]})]).ok()?;
    if query == title || string(&query).is_empty() {
        return None;
    }
    Some(string(&query).to_owned())
}

/// Keep every privacy and version signal used by the matcher while leaving
/// embedded lyrics, full artwork and paths on the device row.
pub(super) fn lookup_fields(t: &Value) -> Value {
    let mut row = json!({});
    for k in [
        "id",
        "file",
        "digest",
        "private",
        "title",
        "titleFromFile",
        "artist",
        "album",
        "year",
        "reference",
        "seconds",
        "version",
        "explicit",
        "live",
        "editionConflict",
    ] {
        if let Some(value) = t.get(k) {
            row[k] = value.clone();
        }
    }
    row
}

// Title guessed from a file name can only be used to compare against already
// loaded chart/likes. The caller must not send this derived title to search.
pub(super) fn named(t: &Value) -> Option<Value> {
    static SEP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r" +[-–—] +").expect("fixed separator"));
    let title = t["title"].as_str()?;
    if t["titleFromFile"] != true || title.encode_utf16().count() > 250 {
        return None;
    }
    let mut parts = SEP.split(title);
    let artist = parts.next()?;
    let title = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let credit = string(&t["artist"]);
    if !credit.is_empty() && credit != "Локальный файл" && normalize(credit) != normalize(artist)
    {
        return None;
    }
    let mut track = lookup_fields(t);
    track["artist"] = artist.into();
    track["title"] = title.into();
    track["titleFromFile"] = false.into();
    query(&track)?;
    Some(track)
}

pub(super) fn revision(t: &Value) -> String {
    let title = if media::hidden(t) {
        Value::String(
            named(t)
                .map(|v| fingerprint(&v))
                .unwrap_or_else(|| "|".to_owned()),
        )
    } else {
        t["title"].clone()
    };
    let duration = match t["seconds"].as_f64() {
        Some(n) if n.fract() == 0. && n >= 0. => Value::from(n as u64),
        _ => t["seconds"].clone(),
    };
    json!([
        t["digest"],
        title,
        t["titleFromFile"],
        t["artist"],
        t["album"],
        duration,
        t["version"],
        t["explicit"],
        t["live"]
    ])
    .to_string()
}

pub(super) fn details(track: &Value) -> Value {
    if !numeric_id(track) {
        return Value::Null;
    }
    let mut info = json!({"id":track["id"]});
    if let Some(url) = media::cover(&track["cover"]) {
        info["cover"] = url.into()
    }
    for key in ["album", "genre"] {
        let text = media::text(&track[key]);
        if !text.is_empty() {
            info[key] = text.into()
        }
    }
    if let Some(year) = track["year"].as_u64().filter(|n| (1000..=9999).contains(n)) {
        info["year"] = year.into()
    }
    info
}

pub(super) fn match_track(local: &Value, tracks: &[Value]) -> Value {
    let candidates: Vec<_> = tracks
        .iter()
        .filter(|v| numeric_id(v) && v["seconds"].as_f64().is_some_and(|n| n > 0.))
        .cloned()
        .collect();
    let mut t = local.clone();
    t["duration"] = local["seconds"].clone();
    let result =
        luma_import::call("matchCandidates", &[t, Value::Array(candidates)]).unwrap_or_default();
    details(&result["track"])
}

impl Luma {
    pub(super) fn file_uid(&self) -> Option<String> {
        let a = &self.remote["account"];
        let uid = key(&a["uid"]);
        (!uid.is_empty()
            && uid != "0"
            && a["offline"] != true
            && self.settings()["privateMode"] != true
            && !self.player.private)
            .then_some(uid)
    }

    pub(super) fn file_manual(&self, row: &mut Value) {
        let Some(k) = row["file"].as_str() else {
            return;
        };
        let saved = &self.data["fileTags"][k];
        if saved["digest"] != row["digest"] || !saved["patch"].is_object() {
            return;
        }
        for field in PERSONAL {
            if valid_field(field, &saved["patch"][field]) {
                row[field] = saved["patch"][field].clone()
            }
        }
    }

    pub(crate) fn file_display(&self, row: &mut Value) {
        Self::strip_track_appearance(row);
        self.file_metadata(row);
        self.apply_track_appearance(row);
    }

    pub(crate) fn file_metadata(&self, row: &mut Value) {
        if !row["file"].is_string() || row["pinned"] == true {
            return;
        }
        self.file_manual(row);
        if self.settings()["autoFileMetadata"] == false {
            return;
        }
        let Some(uid) = self.file_uid() else { return };
        let cache = &self.data["fileMatches"];
        if cache["uid"] != uid {
            return;
        }
        let entry = &cache["entries"][string(&row["file"])];
        if entry["match"].is_null() || entry["revision"] != revision(row) {
            return;
        }
        let info = details(&entry["match"]);
        if info.is_null() {
            return;
        }
        if row["titleFromFile"] == true {
            let Some(title) = named(row) else { return };
            row["title"] = title["title"].clone();
            if matches!(string(&row["artist"]), "" | "Локальный файл") {
                row["artist"] = title["artist"].clone()
            }
        }
        row["lyricCatalogId"] = info["id"].clone();
        for field in ["cover", "album", "genre", "year"] {
            if (row[field].is_null() || row[field] == "" || row[field] == 0)
                && !info[field].is_null()
            {
                row[field] = info[field].clone()
            }
        }
    }

    pub(crate) fn file_lyric_catalog(&self, t: &Value) -> Value {
        if !t["file"].is_string() {
            return t["id"].clone();
        }
        if self.file_uid().is_none() || self.settings()["autoFileMetadata"] == false {
            return Value::Null;
        }
        // Never trust a catalog ID embedded in a playlist or picked local file.
        let id = id_of(t);
        let Some(i) = self.temp["filesIndex"][&id].as_u64() else {
            return Value::Null;
        };
        let raw = &self.data["files"][i as usize];
        if raw["file"] != t["file"] || raw["id"] != t["id"] {
            return Value::Null;
        }
        let mut row = raw.clone();
        if let Some(map) = row.as_object_mut() {
            map.remove("lyricCatalogId");
        }
        self.file_display(&mut row);
        row["lyricCatalogId"].take()
    }

    /// Include potential overrides from both manual tags and automated matches.
    /// file_display still verifies the active account and revision for each row.
    pub(crate) fn file_edited_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.files.overrides.iter().copied()
    }

    pub(super) fn file_overrides(&mut self) {
        self.files.overrides.clear();
        let index = &self.temp["filesIndex"];
        if let Some(items) = self.data["trackAppearance"].as_object() {
            for id in items.keys() {
                if let Some(i) = index[id].as_u64() {
                    self.files.overrides.insert(i as usize);
                }
            }
        }
        let matches = &self.data["fileMatches"]["entries"];
        let tags = &self.data["fileTags"];
        let total =
            matches.as_object().map_or(0, |m| m.len()) + tags.as_object().map_or(0, |m| m.len());
        if total == 0 {
            return;
        }
        let files = rows(&self.data["files"]);
        // The vast majority of libraries have only a handful of personal
        // overrides. Resolve those keys directly. Older rows may use a
        // non-canonical id, so fall back to a scan on the first mismatch.
        if total <= files.len() / 4 && index.as_object().is_some_and(|m| m.len() == files.len()) {
            let manual = tags.as_object().into_iter().flat_map(|m| m.keys());
            let auto = matches
                .as_object()
                .into_iter()
                .flat_map(|m| m.iter())
                .filter_map(|(k, t)| t["match"].is_object().then_some(k));
            let matched = manual.chain(auto).all(|key| {
                let Some(i) = index[format!("local-{key}")].as_u64().map(|n| n as usize) else {
                    return false;
                };
                if files.get(i).is_none_or(|t| t["file"] != *key) {
                    return false;
                }
                self.files.overrides.insert(i);
                true
            });
            if matched {
                return;
            }
        }
        for (i, t) in files.iter().enumerate() {
            let k = string(&t["file"]);
            if tags.get(k).is_some() || matches[k]["match"].is_object() {
                self.files.overrides.insert(i);
            }
        }
    }
}
