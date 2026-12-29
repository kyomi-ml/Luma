//! Compound jobs for the desktop assistant. Index references are 1-based so
//! the existing JS-compatible batch functions can distinguish track 0 from
//! an unmatched entry. Provider and previously saved records remain objects.
use crate::{INVALID, Result, array, limited, matcher, progress, string, truthy};
use serde_json::{Value, json};

fn indexed(v: &Value) -> Value {
    v.as_u64().map(|n| Value::from(n + 1)).unwrap_or_default()
}

pub fn review(input: &Value, catalog: &[Value], lists: &[Value], linked: &Value) -> Result<Value> {
    let rows = limited(array(&input["rows"])?)?;
    let progress = progress::progress(lists, string(&input["sourceKey"]), rows.len())?;
    let slots = string(&progress["slots"]).as_bytes();
    let mut before = 0;
    let mut matches = matcher::match_rows(catalog, rows, true)?;
    let mut entries = Vec::with_capacity(rows.len());
    for (i, (row, m)) in rows
        .iter()
        .zip(matches.as_array_mut().ok_or(INVALID)?)
        .enumerate()
    {
        let mut entry = json!({"row":row});
        if slots.get(i) == Some(&b'+') {
            entry["saved"] = Value::Bool(true);
            entry["track"] = progress["list"]["tracks"][before].clone();
            before += 1;
        } else {
            if slots.get(i) == Some(&b'-') {
                entry["excluded"] = Value::Bool(true)
            }
            let original = row["position"]
                .as_u64()
                .and_then(|i| linked["tracks"].get(i as usize))
                .filter(|t| truthy(&t["id"]) && !truthy(&t["unavailable"]));
            let matched = m["track"].as_u64().and_then(|n| catalog.get(n as usize));
            let mut candidates = Vec::new();
            if let Some(t) = original {
                candidates.push(t.clone());
                if !matched.is_some_and(|x| truthy(&x["file"])) {
                    entry["track"] = t.clone()
                }
            }
            if entry["track"].is_null() {
                entry["track"] = indexed(&m["track"])
            }
            for index in array(&m["candidates"])? {
                if let Some(t) = original
                    && index
                        .as_u64()
                        .and_then(|n| catalog.get(n as usize))
                        .is_some_and(|x| x["id"] == t["id"])
                {
                    continue;
                }
                candidates.push(indexed(index));
            }
            entry["candidates"] = Value::Array(candidates);
        }
        entries.push(entry);
        *m = Value::Null;
    }
    let mut out = json!({});
    for field in [
        "title",
        "sourceKey",
        "playlists",
        "playlistIndex",
        "skipped",
    ] {
        if let Some(value) = input.get(field) {
            out[field] = value.clone()
        }
    }
    out["entries"] = Value::Array(entries);
    out["progress"] = progress;
    Ok(out)
}

fn identical(a: &Value, b: &Value) -> bool {
    progress::same_title(a, b)
        && a["tracks"]
            .as_array()
            .zip(b["tracks"].as_array())
            .is_some_and(|(x, y)| {
                x.len() == y.len() && x.iter().zip(y).all(|(m, n)| progress::same_recording(m, n))
            })
}

/// Validate a draft against the latest snapshot. The caller must commit it
/// only while the profile and snapshot remain current. A duplicate is never
/// silently added, and a copy cannot claim another list's progress marker.
pub fn check(
    candidate: &Value,
    options: &Value,
    lists: &[Value],
    copy: bool,
    borrowed: bool,
) -> Result<Value> {
    let tracks = limited(array(&candidate["tracks"])?)?;
    if tracks.is_empty() || string(&candidate["title"]).trim().is_empty() {
        return Err(INVALID);
    }
    // The native caller checks the identity of the complete immutable
    // column before dispatch *and* before accepting the result. Resolve a
    // unique target within that snapshot; an inline job still requires the
    // original exact row and cannot use an ID as a substitute.
    let target = if !options["targetId"].is_null() {
        let id = &options["targetId"];
        if !borrowed || !options["target"].is_null() || !(id.is_string() || id.is_number()) {
            return Err(INVALID);
        }
        let mut found = lists.iter().filter(|list| list["id"] == *id);
        let Some(row) = found.next().filter(|_| found.next().is_none()) else {
            return Ok(json!({"changed": true}));
        };
        row
    } else {
        &options["target"]
    };
    let merge = !copy && !target.is_null();
    let transfer = !options["source"].is_null() && !(copy && !target.is_null());
    let list = if transfer {
        let prepared = progress::prepare_with_target(candidate, options, lists, target)?;
        if prepared.is_null()
            || lists.iter().any(|other| {
                other["importProgress"]["source"] == options["source"]
                    && (!merge || !(std::ptr::eq(other, target) || other == target))
            })
        {
            return Ok(json!({"changed":true}));
        }
        prepared
    } else if merge {
        return Ok(json!({"changed":true}));
    } else {
        candidate.clone()
    };
    if !copy && !merge {
        if lists.iter().any(|other| identical(other, &list)) {
            return Ok(json!({"duplicate":true}));
        }
        if transfer {
            let possible = progress::legacy(lists, &list, string(&options["slots"]))?;
            if !possible.is_null() {
                return Ok(possible);
            }
        }
    }
    let before = if merge {
        array(&target["tracks"])?.len()
    } else {
        0
    };
    let mut result = json!({"replace":merge,"added":tracks.len().saturating_sub(before)});
    result["list"] = list;
    Ok(result)
}
