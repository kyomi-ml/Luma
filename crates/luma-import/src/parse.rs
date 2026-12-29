//! Text, CSV, provider exports, PLS and EXTINF. Media paths are only row
//! separators. No file or link mentioned in the document is ever opened.
mod table;
use crate::{
    EMPTY, INDEX, INVALID, MAX_BYTES, MAX_ROWS, Result, TOO_LARGE, TOO_MANY, UNSUPPORTED,
    labels::{RefKind, fits, label, reference, versioned},
    number, string, truthy, xml,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{borrow::Cow, collections::BTreeMap};

const ENCODING: &str = "IMPORT_ENCODING";

fn decode(input: &Value) -> Result<Cow<'_, str>> {
    let source = if let Some(text) = input.as_str() {
        if text.len() > MAX_BYTES {
            return Err(TOO_LARGE);
        }
        Cow::Borrowed(text)
    } else {
        let bytes = if let Some(array) = input.as_array() {
            if array.len() > MAX_BYTES {
                return Err(TOO_LARGE);
            }
            array
                .iter()
                .map(|n| n.as_u64().and_then(|b| u8::try_from(b).ok()).ok_or(INVALID))
                .collect::<Result<Vec<_>>>()?
        } else if let Some(encoded) = input["base64"].as_str() {
            if encoded.len() > MAX_BYTES.div_ceil(3) * 4 {
                return Err(TOO_LARGE);
            }
            STANDARD.decode(encoded).map_err(|_| ENCODING)?
        } else {
            return Err(INVALID);
        };
        if bytes.len() > MAX_BYTES {
            return Err(TOO_LARGE);
        }
        let text = if bytes.starts_with(&[255, 254]) || bytes.starts_with(&[254, 255]) {
            if bytes.len() % 2 != 0 {
                return Err(ENCODING);
            }
            let little = bytes[0] == 255;
            let words = bytes[2..].chunks_exact(2).map(|p| {
                if little {
                    u16::from_le_bytes([p[0], p[1]])
                } else {
                    u16::from_be_bytes([p[0], p[1]])
                }
            });
            char::decode_utf16(words)
                .collect::<std::result::Result<String, _>>()
                .map_err(|_| ENCODING)?
        } else {
            String::from_utf8(bytes).map_err(|_| ENCODING)?
        };
        Cow::Owned(text)
    };
    if source
        .bytes()
        .any(|b| b < 32 && !matches!(b, b'\t' | b'\r' | b'\n'))
    {
        return Err(ENCODING);
    }
    if source.trim_start_matches('\u{feff}').trim().is_empty() {
        return Err(EMPTY);
    }
    Ok(source)
}

pub fn parse(input: &Value, filename: &str, index: usize) -> Result<Value> {
    if !fits(filename, 4096) {
        return Err(INVALID);
    }
    let text = decode(input)?;
    let source = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let base = filename.rsplit(['\\', '/']).next().unwrap_or_default();
    let (stem, ext) = base.rsplit_once('.').unwrap_or((base, "txt"));
    let name = label(if ext.is_empty() { base } else { stem });
    let name = if name.is_empty() {
        "playlist".to_owned()
    } else {
        name
    };
    let ext = ext.to_ascii_lowercase();
    let txt = ext == "txt";
    if ext == "json" || (txt && re!(r#"^\s*(?:\{|\[\s*[\[{"0-9])"#).is_match(source)) {
        return json_list(source, &name, index);
    }
    if matches!(ext.as_str(), "xml" | "wpl")
        || (txt && re!(r"(?i)^\s*<(?:\?xml|\?wpl|plist\b|smil\b)").is_match(source))
    {
        let lists = xml::lists(source, MAX_ROWS, Some(index))?;
        return selected(
            lists.as_array().ok_or(INVALID)?.iter().collect(),
            &name,
            index,
        );
    }
    let m3u = txt && re!(r"(?i)^\s*#EXTM3U").is_match(source);
    let pls = txt && re!(r"(?i)^\s*\[playlist\]").is_match(source);
    if (matches!(ext.as_str(), "csv" | "tsv") || (txt && !m3u && !pls))
        && let Some(result) = table::parse(source, txt, &name, index)?
    {
        return Ok(result);
    }
    if index != 0 {
        return Err(INDEX);
    }
    match ext.as_str() {
        "m3u" | "m3u8" => extended(source, name),
        "pls" => winamp(source, name),
        "txt" if m3u => extended(source, name),
        "txt" if pls => winamp(source, name),
        "txt" => plain(source, name),
        _ => Err(UNSUPPORTED),
    }
}

fn lines(source: &str) -> impl Iterator<Item = &str> {
    source
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn duration(input: &str, ms: bool) -> Option<f64> {
    let raw = input.trim().replace(',', ".");
    if !re!(r"^(?:[0-9]{1,3}:){0,2}[0-9]{1,10}(?:\.[0-9]{1,6})?$").is_match(&raw) {
        return None;
    }
    let mut time = 0.0;
    for (i, p) in raw.split(':').enumerate() {
        let value = p.parse::<f64>().ok()?;
        if i > 0 && value >= 60.0 {
            return None;
        }
        time = time * 60.0 + value;
    }
    if !raw.contains(':') && (ms || time > 86_400.0) {
        time /= 1000.0;
    }
    (time > 0.0 && time <= 86_400.0).then_some(time)
}

fn flag(s: &str, yes: &str, no: &str) -> Option<bool> {
    if !fits(s, 32) {
        return None;
    }
    match s.trim().to_lowercase().as_str() {
        "true" | "yes" | "да" | "1" => Some(true),
        "false" | "no" | "нет" | "0" => Some(false),
        value if value == yes => Some(true),
        value if !no.is_empty() && value == no => Some(false),
        _ => None,
    }
}

#[derive(Default)]
struct Draft<'a> {
    title: &'a str,
    artist: Cow<'a, str>,
    album: &'a str,
    version: &'a str,
    duration: Option<f64>,
    reference: Option<String>,
    explicit: Option<bool>,
    rating: Option<bool>,
    clean: Option<bool>,
    live: Option<bool>,
    studio: Option<bool>,
}

impl<'a> Draft<'a> {
    fn split(text: &'a str) -> Self {
        if label(text).is_empty() {
            return Self {
                reference: reference(text, RefKind::Url),
                ..Default::default()
            };
        }
        let name = text.trim();
        let name = re!(r"^[0-9]{1,4}[.)]\s+")
            .find(name)
            .map_or(name, |m| &name[m.end()..]);
        let (artist, title) = re!(r"\s[-–—]\s")
            .find(name)
            .map_or(("", name), |m| (&name[..m.start()], &name[m.end()..]));
        Self {
            title: title.trim(),
            artist: Cow::Borrowed(artist.trim()),
            ..Default::default()
        }
    }

    fn finish(self) -> Option<Value> {
        let mut title = label(self.title);
        if !title.is_empty() && !self.version.trim().is_empty() {
            let version = label(self.version);
            title = if version.is_empty() {
                String::new()
            } else {
                versioned(title, version)
            };
        }
        if title.is_empty() && self.reference.is_none() {
            return None;
        }
        let artist = label(&self.artist);
        let artist = re!(r";\s*").replace_all(&artist, ", ");
        let mut row = json!({"title":title,"artist":artist});
        let album = label(self.album);
        if !album.is_empty() {
            row["album"] = Value::from(album);
        }
        if let Some(duration) = self.duration {
            row["duration"] = number(duration);
        }
        if let Some(id) = self.reference {
            row["reference"] = Value::from(id);
        }
        let mut edition = |name: &str, values: &[Option<bool>]| {
            let yes = values.contains(&Some(true));
            let no = values.contains(&Some(false));
            if yes && no {
                row["editionConflict"] = Value::Bool(true);
            } else if yes || no {
                row[name] = Value::Bool(yes);
            }
        };
        edition(
            "explicit",
            &[
                self.explicit,
                self.rating,
                (self.clean == Some(true)).then_some(false),
            ],
        );
        edition(
            "live",
            &[self.live, (self.studio == Some(true)).then_some(false)],
        );
        Some(row)
    }
}

#[derive(Default)]
struct Rows {
    values: Vec<Value>,
    skipped: usize,
}

impl Rows {
    fn add(&mut self, draft: Draft<'_>) -> Result<()> {
        if self.values.len() + self.skipped >= MAX_ROWS {
            return Err(TOO_MANY);
        }
        if let Some(row) = draft.finish() {
            self.values.push(row);
        } else {
            self.skipped += 1;
        }
        Ok(())
    }

    fn finish(self, title: String, names: Vec<String>, index: usize) -> Result<Value> {
        if self.values.is_empty() && names.len() <= 1 {
            return Err(EMPTY);
        }
        let mut result = json!({"title":title,"skipped":self.skipped});
        result["rows"] = Value::Array(self.values);
        if names.len() > 1 {
            result["playlists"] = Value::Array(names.into_iter().map(Value::from).collect());
            result["playlistIndex"] = Value::from(index);
        }
        Ok(result)
    }
}

fn plain(text: &str, name: String) -> Result<Value> {
    let mut rows = Rows::default();
    for line in lines(text).filter(|s| !s.starts_with('#')) {
        let draft = if line.contains('\t') {
            Draft::default()
        } else if re!(r"^(?:[a-zA-Z0-9_-]{11}|[a-zA-Z0-9]{22})$").is_match(line)
            && re!(r"[0-9_-]").is_match(line)
        {
            Draft {
                reference: Some(line.into()),
                ..Default::default()
            }
        } else {
            Draft::split(line)
        };
        rows.add(draft)?;
    }
    rows.finish(name, Vec::new(), 0)
}

fn extended(text: &str, mut name: String) -> Result<Value> {
    let mut rows = Rows::default();
    let mut current = Draft::default();
    for line in lines(text) {
        let directive = |prefix: &str| {
            line.get(..prefix.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        };
        if directive("#PLAYLIST:") {
            let n = label(&line[10..]);
            if !n.is_empty() {
                name = n;
            }
        } else if directive("#EXTINF:") {
            current = if let Some((time, title)) = line[8..].split_once(',') {
                Draft {
                    duration: duration(time, false),
                    ..Draft::split(title)
                }
            } else {
                Draft::default()
            };
        } else if directive("#EXTART:") {
            current.artist = Cow::Borrowed(&line[8..]);
        } else if directive("#EXTALB:") {
            current.album = &line[8..];
        } else if !line.starts_with('#') {
            current.reference = current.reference.or_else(|| reference(line, RefKind::Url));
            rows.add(std::mem::take(&mut current))?;
        }
    }
    rows.finish(name, Vec::new(), 0)
}

fn winamp(text: &str, name: String) -> Result<Value> {
    let mut entries = BTreeMap::<u32, Draft<'_>>::new();
    for line in lines(text) {
        let Some(m) = re!(r"(?i)^(file|title|length)([0-9]{1,8})\s*=\s*(.*)$").captures(line)
        else {
            continue;
        };
        let row = entries
            .entry(m[2].parse().map_err(|_| INVALID)?)
            .or_default();
        let body = m.get(3).ok_or(INVALID)?.as_str();
        match m[1].to_ascii_lowercase().as_str() {
            "file" => row.reference = reference(body, RefKind::Url),
            "length" => row.duration = duration(body, false),
            "title" => {
                let names = Draft::split(body);
                row.title = names.title;
                row.artist = names.artist;
                if names.reference.is_some() {
                    row.reference = names.reference;
                }
            }
            _ => {}
        }
        if entries.len() > MAX_ROWS {
            return Err(TOO_MANY);
        }
    }
    let mut rows = Rows::default();
    for entry in entries.into_values() {
        rows.add(entry)?;
    }
    rows.finish(name, Vec::new(), 0)
}

fn first<const N: usize>(values: [&Value; N]) -> &Value {
    values
        .into_iter()
        .find(|v| truthy(v))
        .unwrap_or(&Value::Null)
}

fn present<const N: usize>(values: [&Value; N]) -> &Value {
    values
        .into_iter()
        .find(|v| !v.is_null())
        .unwrap_or(&Value::Null)
}

fn json_ref(value: &Value, kind: RefKind) -> Option<String> {
    if let Some(text) = value.as_str() {
        return reference(text, kind);
    }
    let value = value
        .as_f64()
        .filter(|n| n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0)?;
    reference(&(value as i64).to_string(), kind)
}

fn json_flag(value: &Value, yes: &str, no: &str) -> Option<bool> {
    match value {
        Value::Bool(v) => Some(*v),
        Value::Number(v) if v.as_f64() == Some(1.0) => Some(true),
        Value::Number(v) if v.as_f64() == Some(0.0) => Some(false),
        Value::String(s) => flag(s, yes, no),
        _ => None,
    }
}

fn json_time(value: &Value, ms: bool) -> Option<f64> {
    if let Some(s) = value.as_str() {
        duration(s, ms)
    } else {
        duration(&value.as_f64()?.to_string(), ms)
    }
}

fn track(item: &Value) -> Draft<'_> {
    if let Some(text) = item.as_str() {
        return Draft::split(text);
    }
    if item.is_number() {
        return Draft {
            reference: json_ref(item, RefKind::Id),
            ..Default::default()
        };
    }
    if !item.is_object() || truthy(&item["episode"]) || item["type"] == "episode" {
        return Draft::default();
    }
    let nested = first([&item["song"], &item["track"]]);
    let wrapped = first([
        &item["localTrack"],
        &item["item"],
        if nested.is_object() { nested } else { item },
    ]);
    let t = first([&wrapped["attributes"], &wrapped["snippet"], wrapped]);
    let artists = first([
        &t["artistName"],
        &t["master_metadata_album_artist_name"],
        &t["artist"],
        &t["artists"],
        &t["videoOwnerChannelTitle"],
        &t["albumArtistName"],
    ]);
    let artist = if let Some(list) = artists.as_array() {
        Cow::Owned(
            list.iter()
                .take(32)
                .map(|v| label(string(present([&v["name"], v]))))
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
        )
    } else {
        Cow::Borrowed(string(first([&artists["name"], artists])))
    };
    let alias = if artist.is_empty() {
        &Value::Null
    } else {
        &t["name"]
    };
    let title = string(first([
        &t["trackName"],
        &t["master_metadata_track_name"],
        &t["title"],
        alias,
        &t["track"],
        &t["song"],
    ]));
    let album = string(first([
        &t["albumName"],
        &t["master_metadata_album_album_name"],
        &t["album"]["name"],
        &t["album"]["title"],
        &t["albums"][0]["title"],
        &t["album"],
    ]));
    let reference = json_ref(
        first([
            &t["trackUri"],
            &t["spotify_track_uri"],
            &t["external_urls"]["spotify"],
            &t["uri"],
        ]),
        RefKind::Url,
    )
    .or_else(|| json_ref(first([&t["url"], &t["link"]]), RefKind::Url))
    .or_else(|| {
        json_ref(
            first([&t["videoId"], &t["resourceId"]["videoId"]]),
            RefKind::Video,
        )
    })
    .or_else(|| {
        if title.is_empty() {
            json_ref(present([&t["trackId"], &t["id"]]), RefKind::Id)
        } else {
            None
        }
    });
    Draft {
        title,
        artist,
        album,
        version: string(&t["version"]),
        reference,
        explicit: json_flag(
            present([&t["explicit"], &t["isExplicit"], &t["is_explicit"]]),
            "explicit",
            "clean",
        ),
        rating: json_flag(
            present([&t["contentWarning"], &t["contentRating"]]),
            "explicit",
            "clean",
        ),
        clean: json_flag(present([&t["clean"], &t["isClean"]]), "clean", ""),
        live: json_flag(
            present([&t["live"], &t["isLive"], &t["is_live"]]),
            "live",
            "studio",
        ),
        studio: json_flag(present([&t["studio"], &t["isStudio"]]), "studio", ""),
        duration: json_time(
            present([&t["durationMs"], &t["duration_ms"], &t["durationInMillis"]]),
            true,
        )
        .or_else(|| json_time(&t["duration"], false)),
    }
}

fn selected(lists: Vec<&Value>, fallback: &str, index: usize) -> Result<Value> {
    if lists.is_empty() {
        return Err(EMPTY);
    }
    if lists.len() > MAX_ROWS {
        return Err(TOO_MANY);
    }
    let list = lists.get(index).ok_or(INDEX)?;
    let names: Vec<_> = lists
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let name = label(string(first([
                &p["name"],
                &p["title"],
                &p["attributes"]["name"],
            ])));
            if !name.is_empty() {
                name
            } else if lists.len() > 1 {
                format!("{} {}", fallback, i + 1)
            } else {
                fallback.to_owned()
            }
        })
        .collect();
    let tracks = present([
        &list["relationships"]["tracks"],
        &list["tracks"],
        &list["library"]["tracks"],
        list,
    ]);
    let items = present([&tracks["items"], &tracks["data"], tracks])
        .as_array()
        .ok_or(UNSUPPORTED)?;
    if items.len() > MAX_ROWS {
        return Err(TOO_MANY);
    }
    let mut rows = Rows::default();
    for entry in items {
        rows.add(track(entry))?;
    }
    rows.finish(names[index].clone(), names, index)
}

fn json_list(text: &str, fallback: &str, index: usize) -> Result<Value> {
    let (mut depth, mut count, mut quoted, mut escape) = (0_i32, 0_usize, false, false);
    for b in text.bytes() {
        if escape {
            escape = false;
            continue;
        }
        if quoted && b == b'\\' {
            escape = true;
            continue;
        }
        if b == b'"' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            continue;
        }
        match b {
            b'[' | b'{' => {
                depth += 1;
                count += 1;
            }
            b',' => count += 1,
            b']' | b'}' => depth -= 1,
            _ => {}
        }
        if !(0..=48).contains(&depth) || count > MAX_ROWS * 12 {
            return Err(INVALID);
        }
    }
    let data: Value = serde_json::from_str(text).map_err(|_| INVALID)?;
    let fallback_root = if data["playlist"].is_object() {
        &data["playlist"]
    } else {
        &data
    };
    let root = present([&data["result"], &data["response"], fallback_root]);
    let array = present([&root["data"], root]);
    let lists = if !root["playlists"].is_null() {
        root["playlists"]
            .as_array()
            .ok_or(UNSUPPORTED)?
            .iter()
            .collect()
    } else if let Some(group) = array.as_array().filter(|v| {
        !v.is_empty()
            && v.iter().all(|p| {
                truthy(&p["tracks"]) || truthy(&p["items"]) || truthy(&p["relationships"]["tracks"])
            })
    }) {
        group.iter().collect()
    } else {
        vec![root]
    };
    selected(lists, fallback, index)
}
