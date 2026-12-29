//! Wall-clock timing shared by scenario planning and timed mixes.
use crate::util::*;
use serde_json::{Value, json};
use std::collections::HashSet;

pub fn local_recording(t: &Value) -> bool {
    let file = text(&t["file"]);
    file_key(file)
        && text(&t["id"]).strip_prefix("local-") == Some(file)
        && !file.starts_with("cloud-")
        && !truth(&t["audio"])
        && !truth(&t["changed"])
}
pub fn marker(t: &Value) -> String {
    let digest = text(&t["digest"]);
    if digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()) && local_recording(t) {
        format!("pcm1:{}", digest.to_ascii_lowercase())
    } else {
        joined(t, &["id", "file", "audio", "seconds", "digest"], "/")
    }
}
pub fn play_rate(s: &Value) -> f64 {
    if truth(&s["slowed"]) {
        0.8
    } else {
        numeric(&s["rate"])
            .filter(|n| *n != 0.)
            .unwrap_or(1.)
            .clamp(0.5, 2.)
    }
}
fn measured(t: &Value, analyses: &Value) -> f64 {
    analyses
        .as_object()
        .filter(|o| !o.is_empty())
        .and_then(|o| o.get(&marker(t)))
        .and_then(|entry| entry["bpm"].as_f64())
        .unwrap_or_default()
}
pub fn tempo(t: &Value, analyses: &Value) -> f64 {
    let n = numeric(&t["bpm"])
        .filter(|n| *n != 0.)
        .unwrap_or_else(|| measured(t, analyses));
    if (30.0..=300.).contains(&n) { n } else { 0. }
}
pub fn same_album(a: &Value, b: &Value) -> bool {
    if !a.is_object() || !b.is_object() || a["id"] == b["id"] {
        return false;
    }
    if truth(&a["albumId"]) && truth(&b["albumId"]) {
        return string(&a["albumId"]) == string(&b["albumId"]);
    }
    truth(&a["album"])
        && a["album"] == b["album"]
        && truth(&a["artist"])
        && a["artist"] == b["artist"]
}
pub fn album_edge_key(t: &Value) -> String {
    if truth(&t["albumId"]) {
        format!("id:{}", string(&t["albumId"]))
    } else if truth(&t["album"]) && truth(&t["artist"]) {
        json!([t["artist"], t["album"]]).to_string()
    } else {
        String::new()
    }
}
pub fn keeps_album_edges(t: &Value, settings: &Value) -> bool {
    let key = album_edge_key(t);
    !key.is_empty() && rows(&settings["keepAlbumEdges"]).iter().any(|k| k == &key)
}
pub fn album_pair(left: &Value, right: &Value, settings: &Value) -> bool {
    let wav = |t: &Value| {
        local_recording(t)
            && matches!(
                text(&t["format"])
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_uppercase()
                    .as_str(),
                "WAV" | "WAVE"
            )
    };
    (truth(&settings["gapless"]) || truth(&settings["adaptiveTransition"]))
        && play_rate(settings) == 1.
        && wav(left)
        && wav(right)
        && same_album(left, right)
        && (!(truth(&settings["trimLong"]) || truth(&settings["skipSilence"]))
            || (keeps_album_edges(left, settings) && keeps_album_edges(right, settings)))
}

#[derive(Clone, Copy)]
pub(crate) struct Clip<'a> {
    pub row: &'a Value,
    pub seconds: f64,
    pub start: f64,
    pub end: f64,
    pub bpm: f64,
}

pub(crate) struct Timing<'a> {
    pub rate: f64,
    analyses: &'a Value,
    kept: HashSet<&'a str>,
    trim: bool,
    skip: bool,
    fade: f64,
    gapless: bool,
    adaptive: bool,
}
impl<'a> Timing<'a> {
    pub fn new(s: &'a Value, analyses: &'a Value) -> Self {
        Self {
            analyses,
            rate: play_rate(s),
            kept: rows(&s["keepAlbumEdges"])
                .iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .collect(),
            trim: truth(&s["trimLong"]),
            skip: truth(&s["skipSilence"]),
            gapless: truth(&s["gapless"]),
            adaptive: truth(&s["adaptiveTransition"]),
            fade: num(&s["fade"]).clamp(0., 8.),
        }
    }
    pub fn clip<'t>(&self, track: &'t Value) -> Clip<'t> {
        let length = track["seconds"].as_f64().unwrap_or_default().max(0.);
        let use_edges = (self.trim || self.skip)
            && (self.kept.is_empty() || !self.kept.contains(album_edge_key(track).as_str()));
        let mut start = 0.;
        let mut end = length;
        if use_edges
            && let Some(data) = self
                .analyses
                .as_object()
                .filter(|o| !o.is_empty())
                .and_then(|o| o.get(&marker(track)))
        {
            let from = num(&data[if self.trim { "intro" } else { "first" }]);
            let to = num(&data[if self.trim { "outro" } else { "last" }]);
            if from > 0.5 && from < length {
                start = from;
            }
            if to > start && to < length && length > 8. {
                end = to;
            }
        }
        Clip {
            row: track,
            seconds: (end - start) / self.rate,
            start,
            end,
            bpm: tempo(track, self.analyses),
        }
    }
    pub fn overlap(&self, left: Option<Clip<'_>>, right: Clip<'_>) -> f64 {
        let Some(left) = left else {
            return 0.;
        };
        let length = num(&left.row["seconds"]);
        if (length > 0. && length <= 8.)
            || ((self.gapless || self.adaptive) && same_album(left.row, right.row))
        {
            return 0.;
        }
        let mut fade = if self.gapless {
            self.fade.max(0.38)
        } else {
            self.fade
        };
        if self.adaptive {
            let (a, b) = (left.bpm, right.bpm);
            let beats = if a > 0. && b > 0. && (a - b).abs() > a.min(b) * 0.15 {
                2.
            } else {
                8.
            };
            let tempo = if a > 0. { a } else { b };
            if tempo > 0. {
                fade = beats * 60. / (tempo * self.rate);
            } else if fade == 0. {
                fade = 2.;
            }
        }
        for seconds in [left.seconds, right.seconds] {
            if seconds > 0. {
                fade = fade.min(seconds / 3.);
            }
        }
        fade.min(8.)
    }
    pub fn remaining(&self, rows: &[Value], elapsed: f64, duration: f64) -> f64 {
        let mut prev = None;
        let mut total: f64 = 0.;
        for row in rows {
            let part = self.clip(row);
            if prev.is_none() {
                let end = if duration != 0. && part.end == num(&row["seconds"]) {
                    duration
                } else {
                    part.end
                };
                total = (end - elapsed.max(part.start)).max(0.) / self.rate;
            } else {
                total += part.seconds - total.min(self.overlap(prev, part));
            }
            prev = Some(part);
        }
        total
    }
}
pub fn media_window(t: &Value, s: &Value, analyses: &Value) -> Value {
    let clip = Timing::new(s, analyses).clip(t);
    json!({"start":number(clip.start),"end":number(clip.end),"seconds":number(clip.seconds)})
}
pub fn transition_seconds(settings: &Value, left: &Value, right: &Value, analyses: &Value) -> f64 {
    if !left.is_object() || !right.is_object() {
        return 0.;
    }
    let timing = Timing::new(settings, analyses);
    timing.overlap(Some(timing.clip(left)), timing.clip(right))
}
pub fn seconds_left(
    rows: &[Value],
    settings: &Value,
    analyses: &Value,
    elapsed: f64,
    duration: f64,
) -> f64 {
    Timing::new(settings, analyses).remaining(rows, elapsed, duration)
}
