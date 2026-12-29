//! Local listening reports. This module has no network or filesystem access.
use crate::{Reply, list, text, truth};
use luma_links::media::text as public;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

const BATCH: usize = 1000;
const ERROR: &str = "Проверьте журнал и параметры отчёта";

fn mask(kind: &str) -> Option<u64> {
    match kind {
        "lastfm" => Some(1),
        "listenbrainz" => Some(2),
        _ => None,
    }
}

pub fn report_period(now: i64) -> Value {
    json!({"from":now.saturating_sub(14*86_400_000).max(0),"to":now,"events":true})
}

fn integer(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .filter(|n| n.unsigned_abs() <= 9_007_199_254_740_991)
}

fn key(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| {
        (1..=64).contains(&s.len())
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    })
}

fn safe_label(label: &str, csv: bool) -> bool {
    !label.is_empty() && (!csv || !label.starts_with(['+', '-', '=', '@']))
}

pub fn listen_report(kind: &str, journal: &[Value], summary: &Value, period: &Value) -> Reply {
    let bit = mask(kind).ok_or(ERROR)?;
    let from = integer(&period["from"]).ok_or(ERROR)?;
    let to = integer(&period["to"]).ok_or(ERROR)?;
    let history = summary["events"].as_array().ok_or(ERROR)?;
    let mut events = HashMap::with_capacity(history.len());
    for event in history {
        if let (Some(id), Some(at), Some(ms)) = (
            key(&event["id"]),
            integer(&event["at"]),
            integer(&event["ms"]),
        ) && (from..to).contains(&at)
        {
            events.insert(id, (at, ms));
        }
    }

    let mut candidates = Vec::new();
    for row in journal {
        let id = text(&row["eventId"]);
        let Some((at, ms)) = events.remove(id) else {
            continue;
        };
        let Some(start) = integer(&row["at"]) else {
            continue;
        };
        let Some(seconds) = row["seconds"].as_f64() else {
            continue;
        };
        if truth(&row["failed"])
            || truth(&row["private"])
            || truth(&row["titleFromFile"])
            || row["exported"].as_u64().unwrap_or(0) & bit != 0
            || start.abs_diff(at) > 5000
            || seconds <= 30.
            || seconds > 86400.
            || (ms as f64) < (seconds * 500.).min(240000.)
        {
            continue;
        }
        candidates.push((at, id, seconds, row));
    }
    candidates.sort_by_key(|t| t.0);
    let mut items = Vec::new();
    let mut more = truth(&summary["limited"]);
    for (at, id, seconds, row) in candidates {
        let title = public(&row["title"]);
        let artist = public(&row["artist"]);
        if !safe_label(&title, kind == "lastfm") || !safe_label(&artist, kind == "lastfm") {
            continue;
        }
        if items.len() == BATCH {
            more = true;
            break;
        }
        items.push(json!({"id":id,"title":title,"artist":artist,"at":at.div_euclid(1000),"duration":(seconds*1000.).round() as u64}));
    }
    Ok(json!({"kind":kind,"items":items,"more":more}))
}

/// Recheck all user-visible fields even for reports restored from a draft.
/// The internal event ID and saved path never enter either export.
pub fn report_document(report: &Value) -> Result<String, String> {
    let kind = text(&report["kind"]);
    let _ = mask(kind).ok_or(ERROR)?;
    let items = list(&report["items"]);
    if items.is_empty() || items.len() > BATCH {
        return Err(ERROR.into());
    }
    let csv = kind == "lastfm";
    let mut document = String::from("artist,track,timestamp,duration\r\n");
    let mut payload = Vec::new();
    for row in items {
        let title = public(&row["title"]);
        let artist = public(&row["artist"]);
        let at = integer(&row["at"]).filter(|n| *n >= 0).ok_or(ERROR)?;
        let duration = integer(&row["duration"])
            .filter(|v| (1..=86_400_000).contains(v))
            .ok_or(ERROR)?;
        if !safe_label(&title, csv) || !safe_label(&artist, csv) {
            return Err(ERROR.into());
        }
        if csv {
            write!(
                &mut document,
                "\"{}\",\"{}\",{at},{}\r\n",
                artist.replace('"', "\"\""),
                title.replace('"', "\"\""),
                (duration + 500) / 1000
            )
            .map_err(|_| ERROR)?;
        } else {
            payload.push(json!({"listened_at":at,"track_metadata":{
                "artist_name":artist,"track_name":title,
                "additional_info":{"duration_ms":duration,"media_player":"Luma"}
            }}));
        }
    }
    if !csv {
        document = json!({"listen_type":"import","payload":payload}).to_string();
    }
    if document.len() > 2 * 1024 * 1024 {
        return Err(ERROR.into());
    }
    Ok(document)
}

/// Apply only after the host confirms the requested file was saved.
pub fn receipt(journal: &mut [Value], report: &Value) {
    let Some(mask) = mask(text(&report["kind"])) else {
        return;
    };
    let items = list(&report["items"]);
    if items.is_empty() || items.len() > BATCH {
        return;
    }
    let ids: HashSet<_> = items.iter().filter_map(|row| key(&row["id"])).collect();
    for row in journal {
        if ids.contains(text(&row["eventId"])) {
            row["exported"] = json!(row["exported"].as_u64().unwrap_or(0) | mask);
        }
    }
}
