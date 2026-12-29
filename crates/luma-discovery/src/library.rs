//! Library keys and smart filters. The only possible network inputs are
//! returned to the caller as short search terms; this module has no I/O.
use crate::util::*;
use chrono::{Local, TimeZone, Timelike};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};
use unicode_normalization::UnicodeNormalization;

pub fn normalize(s: &str) -> String {
    static NON_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}0-9]+").unwrap());
    if s.is_ascii()
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b' ')
        && !s.contains("  ")
    {
        return s.trim().to_ascii_lowercase();
    }
    let lower = s
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .replace('ё', "е");
    NON_WORD.replace_all(&lower, " ").trim().to_owned()
}
pub fn fingerprint(t: &Value) -> String {
    let mut name = normalize(text(&t["artist"]));
    name.push('|');
    name.push_str(&normalize(text(&t["title"])));
    name
}
pub fn duplicates(items: &[Value]) -> Vec<Value> {
    let mut slots = HashMap::new();
    let mut groups = Vec::<Vec<usize>>::new();
    for (i, t) in items.iter().enumerate() {
        let n = *slots.entry(fingerprint(t)).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[n].push(i);
    }
    groups
        .into_iter()
        .filter(|v| v.len() > 1)
        .map(|indices| Value::Array(indices.into_iter().map(|n| items[n].clone()).collect()))
        .collect()
}
pub(crate) fn recent(journal: &[Value], days: f64, now: i64, inclusive: bool) -> HashSet<String> {
    if days == 0. {
        return HashSet::new();
    }
    let cutoff = now as f64 - days * DAY as f64;
    journal
        .iter()
        .filter(|t| {
            !truth(&t["failed"])
                && t["at"]
                    .as_f64()
                    .is_some_and(|at| at > cutoff || (inclusive && at == cutoff))
        })
        .map(fingerprint)
        .collect()
}
pub fn fresh(items: &[Value], history: &[Value], days: f64, now: i64) -> Vec<Value> {
    let recent = recent(history, days, now, false);
    items
        .iter()
        .filter(|t| recent.is_empty() || !recent.contains(&fingerprint(t)))
        .cloned()
        .collect()
}
/// Compile the search once when evaluating a large local collection in chunks.
pub struct SmartFilter<'a> {
    keywords: Vec<String>,
    limit: f64,
    mode: &'a str,
    quality: &'a Value,
}
impl<'a> SmartFilter<'a> {
    pub fn new(rule: &'a Value, quality: &'a Value) -> Self {
        Self {
            keywords: normalize(text(&rule["term"]))
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            limit: num(&rule["duration"]) * 60.,
            mode: text(&rule["mode"]),
            quality,
        }
    }
    pub fn matches(&self, t: &Value) -> bool {
        if self.limit != 0. && !t["seconds"].as_f64().is_some_and(|s| s <= self.limit) {
            return false;
        }
        let matches = match self.mode {
            "" => true,
            "local" => truth(&t["file"]),
            "explicit" => truth(&t["explicit"]),
            "clean" => !truth(&t["explicit"]),
            _ => {
                let format = if truth(&t["format"]) {
                    text(&t["format"])
                } else {
                    text(&self.quality[string(&t["id"])])
                };
                format.contains("Lossless") || format.contains("Hi-Res")
            }
        };
        if !matches || self.keywords.is_empty() {
            return matches;
        }
        let haystack = normalize(&joined(t, &["title", "artist", "album"], " "));
        self.keywords.iter().all(|word| haystack.contains(word))
    }
}
pub fn smart(items: &[Value], rule: &Value, quality: &Value) -> Vec<Value> {
    let rule = SmartFilter::new(rule, quality);
    items.iter().filter(|t| rule.matches(t)).cloned().collect()
}

const STYLES: &[(&str, &str)] = &[
    ("джаз|jazz", "jazz"),
    ("хип хоп|рэп|реп|rap|hip hop", "hip hop"),
    ("рок|rock", "rock"),
    ("метал|metal", "metal"),
    ("фонк|phonk", "phonk"),
    ("техно|techno", "techno"),
    ("хаус|house", "house"),
    ("лоу фай|lo fi|lofi", "lofi"),
    ("поп|pop", "pop"),
    ("классич|фортепиано", "piano"),
    ("электрон", "electronic"),
    ("инди", "indie"),
];
const MOODS: &[(&str, &str)] = &[
    ("дожд|осен|rain", "rain"),
    ("ноч|дорог|машин|поезд|рулем", "night drive"),
    ("трен|зал|бег|спорт", "workout"),
    ("весел|вечерин|танц", "dance"),
    ("груст|меланх|печал", "sad"),
    ("сон|спать|сна", "sleep"),
    ("учеб|работ|концентраци", "focus"),
    ("споко|отдых|тих|расслаб", "chill"),
    ("бас", "bass"),
];
fn hints<'a>(patterns: &'a [(&str, &str)], s: &'a str) -> impl Iterator<Item = &'a str> {
    patterns.iter().filter_map(move |(terms, label)| {
        terms
            .split('|')
            .any(|term| s.contains(term))
            .then_some(*label)
    })
}
pub fn describe(raw: &str) -> Vec<String> {
    let s = normalize(raw);
    let tags = hints(STYLES, &s)
        .take(1)
        .chain(hints(MOODS, &s))
        .collect::<Vec<_>>();
    let Some(first) = tags.first() else {
        return vec![raw.to_owned()];
    };
    let prefix = if s.contains("русск") {
        "русский "
    } else {
        ""
    };
    let terms = tags.iter().copied().take(2).collect::<Vec<_>>().join(" ");
    let mut results = Vec::new();
    for q in [format!("{prefix}{terms}"), format!("{prefix}{first}")]
        .into_iter()
        .chain(tags.iter().skip(1).take(2).map(|t| (*t).to_owned()))
    {
        if !results.contains(&q) {
            results.push(q);
        }
    }
    results.truncate(3);
    results
}
pub fn discover(
    pages: &[Value],
    history: &[Value],
    days: f64,
    now: i64,
) -> crate::Result<Vec<Value>> {
    let lists = pages
        .iter()
        .filter_map(|p| p.as_array().or_else(|| p["tracks"].as_array()))
        .collect::<Vec<_>>();
    if lists.is_empty() {
        return Err("Поиск недоступен. Проверьте подключение.".into());
    }
    let mut seen = recent(history, days, now, false);
    let mut out = Vec::new();
    let max = lists.iter().map(|l| l.len()).max().unwrap_or_default();
    for i in 0..max {
        for t in lists.iter().filter_map(|v| v.get(i)) {
            if t.is_object() && !truth(&t["unavailable"]) && seen.insert(fingerprint(t)) {
                out.push(t.clone());
            }
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Top {
    index: HashMap<String, usize>,
    values: Vec<(Value, u64)>,
}
impl Top {
    fn push(&mut self, label: Value) {
        let i = *self.index.entry(key(&label)).or_insert_with(|| {
            self.values.push((label, 0));
            self.values.len() - 1
        });
        self.values[i].1 += 1;
    }
    fn finish(mut self) -> Value {
        self.values.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        self.values.truncate(8);
        json!(self.values)
    }
}
pub fn summary(items: &[Value], from: i64, to: i64) -> Value {
    let mut total = 0;
    let (mut tracks, mut artists, mut hours) = (Top::default(), Top::default(), Top::default());
    let mut distinct = HashSet::new();
    let mut days = HashSet::new();
    for t in items {
        if truth(&t["failed"]) {
            continue;
        }
        let Some(at) = integer(&t["at"]).filter(|n| *n >= from && *n < to) else {
            continue;
        };
        let Some(date) = Local.timestamp_millis_opt(at).single() else {
            continue;
        };
        total += 1;
        tracks.push(json!(joined(t, &["title", "artist"], " · ")));
        artists.push(t["artist"].clone());
        hours.push(json!(date.hour()));
        days.insert(date.date_naive());
        distinct.insert(fingerprint(t));
    }
    json!({"total":total,"tracks":tracks.finish(),"artists":artists.finish(),"hours":hours.finish(),"distinct":distinct.len(),"days":days.len()})
}
pub fn catalog_version(t: &Value) -> Value {
    let mut out = t.clone();
    if let Some(fields) = out.as_object_mut()
        && (truth(&t["audio"]) || truth(&t["changed"]))
    {
        fields.remove("audio");
        fields.remove("changed");
    }
    out
}
fn merge(base: &Value, patch: &Value) -> Value {
    let mut fields = base.as_object().cloned().unwrap_or_default();
    if let Some(extra) = patch.as_object() {
        for (k, v) in extra {
            if v.as_str() != Some("") && v.as_f64() != Some(0.) {
                fields.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(fields)
}
pub fn select_version(t: &Value, choice: &str, base: &Value, patch: &Value) -> Value {
    if choice == "catalog" {
        return catalog_version(t);
    }
    let base = if truth(&t["file"]) {
        &Value::Null
    } else {
        base
    };
    let extra = match choice {
        "original" => base.clone(),
        "custom" => patch.clone(),
        _ if truth(patch) => merge(base, patch),
        _ => base.clone(),
    };
    if extra.as_object().is_none_or(|o| o.is_empty()) {
        return if truth(&t["file"]) && truth(&t["audio"]) {
            catalog_version(t)
        } else {
            t.clone()
        };
    }
    let mut version = merge(t, &extra);
    version["id"] = t["id"].clone();
    if truth(&version["file"])
        && let Some(obj) = version.as_object_mut()
    {
        obj.remove("audio");
    }
    version["changed"] = json!(true);
    version
}
