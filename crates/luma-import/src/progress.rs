//! Version-compatible progress markers. Only two SHA-256 values and one
//! character per input row are persisted. Titles, links and filenames are
//! never written to the marker itself.
use crate::{INVALID, MAX_ROWS, Result, array, limited, string, truthy};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn valid_slots(slots: &str, count: usize) -> bool {
    !slots.is_empty()
        && slots.len() <= MAX_ROWS
        && slots.bytes().all(|b| matches!(b, b'+' | b'-' | b'?'))
        && slots.bytes().filter(|b| *b == b'+').count() == count
}

fn hash_finish(sha: Sha256) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(64);
    for byte in sha.finalize() {
        result.push(char::from(HEX[usize::from(byte >> 4)]));
        result.push(char::from(HEX[usize::from(byte & 15)]));
    }
    result
}

// JSON.stringify uses fixed decimal notation between 1e-6 and 1e21, and no
// trailing ".0" on integral durations. Keep that representation across hosts.
fn numeric(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if (1e-6..1e21).contains(&v.abs()) {
        return v.to_string();
    }
    let text = format!("{v:e}");
    if v.abs() >= 1e21 {
        text.replace('e', "e+")
    } else {
        text
    }
}

fn value(sha: &mut Sha256, v: &Value, normalize: bool) -> Result<()> {
    match v {
        Value::String(s) if normalize => {
            sha.update(json!(s.nfc().collect::<String>()).to_string().as_bytes())
        }
        Value::Number(n) => sha.update(numeric(n.as_f64().ok_or(INVALID)?)),
        Value::Array(_) | Value::Object(_) => return Err(INVALID),
        _ => sha.update(v.to_string()),
    }
    Ok(())
}

pub fn source(rows: &[Value], index: usize) -> Result<String> {
    let mut sha = Sha256::new();
    sha.update(format!("[{index},["));
    for (i, row) in limited(rows)?.iter().enumerate() {
        if i != 0 {
            sha.update(b",");
        }
        sha.update(b"[");
        for (i, field) in [
            "title",
            "artist",
            "album",
            "duration",
            "explicit",
            "live",
            "editionConflict",
            "reference",
            "position",
        ]
        .iter()
        .enumerate()
        {
            if i != 0 {
                sha.update(b",");
            }
            value(&mut sha, &row[field], i < 3)?;
        }
        sha.update(b"]");
    }
    sha.update(b"]]");
    Ok(hash_finish(sha))
}

#[derive(Hash, PartialEq, Eq)]
enum Recording<'a> {
    File(&'a str),
    Id(std::borrow::Cow<'a, str>),
}

fn recording(track: &Value) -> Option<Recording<'_>> {
    if truthy(&track["file"]) {
        return track["file"].as_str().map(Recording::File);
    }
    let id = match &track["id"] {
        Value::String(id) => std::borrow::Cow::Borrowed(id.as_str()),
        Value::Number(n) => std::borrow::Cow::Owned(numeric(n.as_f64()?)),
        _ => return None,
    };
    Some(Recording::Id(id))
}

pub fn same_recording(a: &Value, b: &Value) -> bool {
    let Some(left) = recording(a) else {
        return false;
    };
    recording(b).is_some_and(|right| left == right)
}

pub fn same_title(a: &Value, b: &Value) -> bool {
    let (Some(a), Some(b)) = (a["title"].as_str(), b["title"].as_str()) else {
        return false;
    };
    a.trim().nfc().eq(b.trim().nfc())
}

fn order_key(source: &str, slots: &str, tracks: &[Value]) -> Result<String> {
    let mut sha = Sha256::new();
    // Both strings have been checked against the restricted alphabets above.
    sha.update(format!("[\"{source}\",\"{slots}\",["));
    for (i, track) in tracks.iter().enumerate() {
        if i != 0 {
            sha.update(b",");
        }
        let (kind, id) = match recording(track).ok_or(INVALID)? {
            Recording::File(file) => ("file", std::borrow::Cow::Borrowed(file)),
            Recording::Id(id) => ("id", id),
        };
        sha.update(json!([kind, id]).to_string());
    }
    sha.update(b"]]");
    Ok(hash_finish(sha))
}

enum Previous<'a> {
    None,
    Conflict(&'a Value),
    Found(&'a Value, String),
}

fn unique_id(lists: &[Value], list: &Value) -> bool {
    truthy(&list["id"])
        && lists
            .iter()
            .filter(|l| l["id"] == list["id"])
            .take(2)
            .count()
            == 1
}

fn previous<'a>(lists: &'a [Value], source: &str, size: usize) -> Result<Previous<'a>> {
    if !valid_hash(source) {
        return Ok(Previous::None);
    }
    let mut found = lists
        .iter()
        .filter(|list| list["importProgress"]["source"] == source);
    let Some(list) = found.next() else {
        return Ok(Previous::None);
    };
    let marker = &list["importProgress"];
    let slots = string(&marker["slots"]);
    let order = string(&marker["order"]);
    let Some(tracks) = list["tracks"].as_array() else {
        return Ok(Previous::Conflict(list));
    };
    if found.next().is_some()
        || !unique_id(lists, list)
        || string(&list["title"]).trim().is_empty()
        || !valid_slots(slots, tracks.len())
        || slots.len() != size
        || !valid_hash(order)
        || tracks.iter().any(|t| recording(t).is_none())
        || order != order_key(source, slots, tracks)?
    {
        return Ok(Previous::Conflict(list));
    }
    Ok(Previous::Found(list, slots.into()))
}

pub fn progress(lists: &[Value], source: &str, size: usize) -> Result<Value> {
    Ok(match previous(lists, source, size)? {
        Previous::None => Value::Null,
        Previous::Conflict(list) => json!({"list":list,"conflict":true}),
        Previous::Found(list, slots) => json!({"list":list,"slots":slots}),
    })
}

// A two-sided subsequence check disambiguates repeated tracks. Index the new
// recording positions once so each old playlist only visits its own entries.
fn older<'a>(lists: &'a [Value], candidate: &Value, slots: &str) -> Result<Previous<'a>> {
    let tracks = limited(array(&candidate["tracks"])?)?;
    let mut positions = HashMap::<Recording<'_>, Vec<usize>>::new();
    for (i, track) in tracks.iter().enumerate() {
        if let Some(key) = recording(track) {
            positions.entry(key).or_default().push(i);
        }
    }
    let mut prior = Previous::None;
    'lists: for list in lists {
        if !same_title(list, candidate) {
            continue;
        }
        let Some(old) = list["tracks"]
            .as_array()
            .filter(|a| a.len() >= 2 && a.len() < tracks.len())
        else {
            continue;
        };
        let mut matched = Vec::with_capacity(old.len());
        let mut cursor = 0;
        for track in old {
            let Some(indices) = recording(track).and_then(|id| positions.get(&id)) else {
                continue 'lists;
            };
            let Some(&next) = indices.get(indices.partition_point(|v| *v < cursor)) else {
                continue 'lists;
            };
            matched.push(next);
            cursor = next + 1;
        }
        if !matches!(prior, Previous::None)
            || truthy(&list["importProgress"])
            || !unique_id(lists, list)
            || slots.len() != tracks.len()
            || matched[0] != 0
            || matched.last() != Some(&(tracks.len() - 1))
        {
            return Ok(Previous::Conflict(list));
        }
        let mut cursor = tracks.len();
        for (track, &expected) in old.iter().zip(&matched).rev() {
            let indices = recording(track)
                .and_then(|id| positions.get(&id))
                .ok_or(INVALID)?;
            let pos = indices.partition_point(|v| *v < cursor);
            if pos == 0 || indices[pos - 1] != expected {
                return Ok(Previous::Conflict(list));
            }
            cursor = expected;
        }
        let mut marker = vec![b'?'; tracks.len()];
        for i in matched {
            marker[i] = b'+';
        }
        prior = Previous::Found(list, String::from_utf8(marker).map_err(|_| INVALID)?);
    }
    Ok(prior)
}

pub fn legacy(lists: &[Value], candidate: &Value, slots: &str) -> Result<Value> {
    Ok(match older(lists, candidate, slots)? {
        Previous::None => Value::Null,
        Previous::Conflict(_) => json!({"possible":true}),
        Previous::Found(list, slots) => {
            json!({"possible":true,"legacy":{"list":list,"slots":slots,"legacy":true}})
        }
    })
}

pub fn prepare(candidate: &Value, options: &Value, lists: &[Value]) -> Result<Value> {
    prepare_with_target(candidate, options, lists, &options["target"])
}

pub fn prepare_with_target(
    candidate: &Value,
    options: &Value,
    lists: &[Value],
    target: &Value,
) -> Result<Value> {
    let source = string(&options["source"]);
    let slots = string(&options["slots"]);
    let tracks = array(&candidate["tracks"])?;
    if !valid_hash(source)
        || !valid_slots(slots, tracks.len())
        || tracks.iter().any(|t| recording(t).is_none())
    {
        return Ok(Value::Null);
    }
    let prior = if options["legacy"] == true {
        older(lists, candidate, slots)?
    } else {
        previous(lists, source, slots.len())?
    };
    let mut list = match prior {
        Previous::None if target.is_null() && options["legacy"] != true => {
            if !slots.contains(['?', '-']) {
                return Ok(candidate.clone());
            }
            candidate.clone()
        }
        // JSON crosses a process boundary, so compare the entire saved
        // snapshot in place of JavaScript reference identity.
        Previous::Found(existing, before)
            if std::ptr::eq(existing, target) || existing == target =>
        {
            let old = array(&existing["tracks"])?;
            let mut merged = Vec::with_capacity(tracks.len());
            let mut next = tracks.iter();
            let mut original = old.iter();
            for (prev, new) in before.bytes().zip(slots.bytes()) {
                if prev == b'+' {
                    let saved = original.next().ok_or(INVALID)?;
                    if new != b'+'
                        || !next
                            .next()
                            .is_some_and(|track| same_recording(saved, track))
                    {
                        return Ok(Value::Null);
                    }
                    merged.push(saved.clone());
                } else if new == b'+' {
                    merged.push(next.next().ok_or(INVALID)?.clone());
                }
            }
            if merged.len() <= old.len() {
                return Ok(Value::Null);
            }
            let mut result = Value::Object(
                existing
                    .as_object()
                    .ok_or(INVALID)?
                    .iter()
                    .filter(|(k, _)| *k != "tracks")
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            );
            result["tracks"] = Value::Array(merged);
            result
        }
        _ => return Ok(Value::Null),
    };
    let order = order_key(source, slots, array(&list["tracks"])?)?;
    list["importProgress"] = json!({"source":source,"slots":slots,"order":order});
    Ok(list)
}
