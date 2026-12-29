//! Public export and import worker boundary. Only explicitly named fields can
//! leave this module, and a raw provider reference never reaches the UI.
use crate::{
    INVALID, MAX_BYTES, Result, TOO_LARGE, UNSUPPORTED, array, index,
    labels::{fits, label, portable, versioned},
    limited, matcher, number, parse, progress, string, truthy,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

fn descriptive<'a>(track: &'a Value, field: &str) -> &'a str {
    let value = &track[field];
    if ["file", "id", "cover"].iter().any(|k| value == &track[k]) {
        return "";
    }
    value.as_str().filter(|s| fits(s, 512)).unwrap_or_default()
}

fn list_title(list: &Value) -> &str {
    if list["title"] == list["id"] {
        ""
    } else {
        string(&list["title"])
    }
}

/// Public playlist metadata, excluding ids, paths, progress and ownership.
pub fn document_header(list: &Value) -> Value {
    let mut result = json!({"title":list_title(list)});
    if let Some(count) = list["count"].as_u64() {
        result["count"] = Value::from(count);
    }
    result
}

/// One documentSource row. Native callers can project the visible fields in
/// bounded batches without copying embedded art or lyrics to a worker.
pub fn document_row(track: &Value) -> Value {
    if !truthy(track) {
        return Value::Null;
    }
    let mut row = json!({});
    for field in ["title", "artist", "album", "version"] {
        row[field] = Value::from(descriptive(track, field));
    }
    if track["seconds"].is_number() {
        row["seconds"] = track["seconds"].clone();
    }
    for field in ["explicit", "live"] {
        if let Some(v) = track[field].as_bool() {
            row[field] = Value::from(v);
        }
    }
    row
}

pub fn source(list: &Value) -> Result<Value> {
    let tracks = limited(array(&list["tracks"])?)?;
    let mut result = document_header(list);
    result["tracks"] = Value::Array(tracks.iter().map(document_row).collect());
    Ok(result)
}

fn metadata(track: &Value, public: bool) -> Option<Value> {
    let sanitize = if public { label } else { portable };
    let title = sanitize(descriptive(track, "title"));
    let version = sanitize(descriptive(track, "version"));
    if title.is_empty() || (truthy(&track["version"]) && version.is_empty()) {
        return None;
    }
    let title = versioned(title, version);
    if title.is_empty() {
        return None;
    }
    let artist = descriptive(track, "artist");
    let credit = label(artist);
    let artist = if credit.eq_ignore_ascii_case("AC/DC") {
        credit
    } else {
        sanitize(artist)
    };
    let mut row =
        json!({"title":title,"artist":artist,"album":sanitize(descriptive(track,"album"))});
    if let Some(seconds) = track["seconds"].as_f64().filter(|v| *v > 0.0) {
        row["duration"] = number(seconds);
    }
    for field in ["explicit", "live"] {
        if let Some(v) = track[field].as_bool() {
            row[field] = Value::from(v);
        }
    }
    Some(row)
}

pub fn public(list: &Value) -> Result<Value> {
    let tracks = limited(list["tracks"].as_array().ok_or("LINK_UNAVAILABLE")?)?;
    let mut rows = Vec::new();
    for (position, track) in tracks.iter().enumerate() {
        if let Some(mut item) = metadata(track, true) {
            item["position"] = Value::from(position);
            rows.push(item);
        }
    }
    if rows.is_empty() {
        return Err("LINK_UNAVAILABLE");
    }
    let total = list["count"]
        .as_u64()
        .filter(|n| *n <= 9_007_199_254_740_991)
        .unwrap_or(0)
        .max(tracks.len() as u64);
    let mut result = json!({"title":portable(list_title(list)),"skipped":total-rows.len() as u64});
    result["rows"] = Value::Array(rows);
    Ok(result)
}

fn csv_cell(output: &mut String, text: &str) {
    output.push('"');
    let normalized: String = text.nfkc().collect();
    if normalized.trim_start().starts_with(['=', '+', '-', '@']) {
        output.push('\'');
    }
    for c in text.chars() {
        if c == '"' {
            output.push('"');
        }
        output.push(c);
    }
    output.push('"');
}

fn json_row(out: &mut String, row: &Value) {
    out.push('{');
    for field in ["title", "artist", "album", "duration", "explicit", "live"] {
        if let Some(v) = row.get(field) {
            if field != "title" {
                out.push(',');
            }
            out.push('"');
            out.push_str(field);
            out.push_str("\":");
            out.push_str(&v.to_string());
        }
    }
    out.push('}');
}

pub fn portable_document(list: &Value, format: &str) -> Result<Value> {
    let csv = match format {
        "playlist-csv" => true,
        "playlist-json" => false,
        _ => return Err(UNSUPPORTED),
    };
    let tracks = limited(array(&list["tracks"])?)?;
    let editions = csv
        && tracks
            .iter()
            .any(|t| t["explicit"].is_boolean() || t["live"].is_boolean());
    let mut title = portable(list_title(list));
    if title.is_empty() {
        title = "playlist".into();
    }
    let mut out = if csv {
        format!(
            "\u{feff}Playlist,Title,Artist,Album,Duration{}\r\n",
            if editions { ",Explicit,Live" } else { "" }
        )
    } else {
        format!("{{\"title\":{},\"tracks\":[", json!(title))
    };
    let mut count = 0;
    let mut sample = Vec::new();
    for track in tracks {
        let Some(row) = metadata(track, false) else {
            continue;
        };
        if csv {
            csv_cell(&mut out, &title);
            for field in ["title", "artist", "album", "duration", "explicit", "live"] {
                if field == "explicit" && !editions {
                    break;
                }
                out.push(',');
                let v = &row[field];
                if v.is_null() {
                    csv_cell(&mut out, "");
                } else if let Some(text) = v.as_str() {
                    csv_cell(&mut out, text);
                } else {
                    csv_cell(&mut out, &v.to_string());
                }
            }
            out.push_str("\r\n");
        } else {
            if count != 0 {
                out.push(',');
            }
            json_row(&mut out, &row);
        }
        if out.len() > MAX_BYTES {
            return Err(TOO_LARGE);
        }
        if sample.len() < 3 {
            sample.push(row);
        }
        count += 1;
    }
    if count == 0 {
        return Err("EXPORT_EMPTY");
    }
    if !csv {
        out.push_str("]}");
    }
    if out.len() > MAX_BYTES {
        return Err(TOO_LARGE);
    }
    let mut result = json!({"bytes":out.len(),"count":count});
    result["sample"] = Value::Array(sample);
    result["text"] = Value::String(out);
    Ok(result)
}

pub fn transfer(job: &Value) -> Result<Value> {
    let source = &job["source"];
    if let Some(format) = job["format"].as_str().filter(|f| !f.is_empty()) {
        return portable_document(source, format);
    }
    let position = index(job.get("playlistIndex"))?;
    let mut result = if job["linked"] == true {
        public(source)?
    } else {
        let filename = job["name"]
            .as_str()
            .or_else(|| source["name"].as_str())
            .unwrap_or("playlist.txt");
        parse::parse(source, filename, position)?
    };
    let rows = result["rows"].as_array_mut().ok_or(INVALID)?;
    let source_key = progress::source(rows, position)?;
    for row in rows {
        let query = matcher::query(row);
        let object = row.as_object_mut().ok_or(INVALID)?;
        object.remove("reference");
        object.insert("query".into(), Value::String(query));
    }
    result["sourceKey"] = Value::String(source_key);
    Ok(result)
}

// The native M3U/XSPF dialog has already resolved paths against SQLite. Keep
// its key ordering (including repeats) and re-check availability on a copy.
pub fn resolve_local(result: &Value, files: &[Value], copy: bool) -> Result<Value> {
    if result.is_null() {
        return Ok(Value::Null);
    }
    let keys = limited(array(&result["keys"])?)?;
    let mounted: HashMap<_, _> = files
        .iter()
        .filter_map(|t| t["file"].as_str().map(|k| (k, t)))
        .collect();
    let tracks: Vec<_> = keys
        .iter()
        .filter_map(|key| mounted.get(key.as_str()?).copied().cloned())
        .collect();
    if copy && tracks.len() != keys.len() {
        return Err("changedFiles");
    }
    let skipped = result["skipped"]
        .as_u64()
        .unwrap_or(0)
        .saturating_add((keys.len() - tracks.len()) as u64);
    let mut output = json!({"title":string(&result["title"]),"skipped":skipped});
    output["tracks"] = Value::Array(tracks);
    Ok(output)
}
