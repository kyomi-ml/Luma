//! Metadata-only discovery. Hosts execute the approved requests and submit
//! one page of responses. Only catalogue IDs can cross that boundary.
use crate::{Result, fingerprint, library::recent, normalize, util::*};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, atomic::AtomicBool},
};

const PAGE: usize = 12;
const LIMIT: usize = 240;
const INVALID: &str = "Откройте подборку заново.";
const MISSING: &str = "Не удалось загрузить рекомендации.";

fn identity(input: &Value) -> String {
    static FEAT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?-u:\b)(?:feat|featuring|ft) ").unwrap());
    static EDITION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^| )(?:explicit|clean|uncensored|без цензуры|с цензурой|original version)$")
            .unwrap()
    });
    let name = normalize(text(input));
    let name = FEAT.replace_all(&name, "");
    EDITION.replace(&name, "").trim().to_owned()
}
pub fn discovery_key(t: &Value) -> String {
    let artist = identity(&t["artist"]);
    let mut title = identity(&t["title"]);
    let version = identity(&t["version"]);
    if artist.is_empty()
        || title.is_empty()
        || matches!(
            artist.as_str(),
            "локальный файл" | "неизвестный исполнитель" | "unknown artist"
        )
    {
        return format!(
            "id|{}",
            t.get("id")
                .map(string)
                .unwrap_or_else(|| "undefined".into())
        );
    }
    if !version.is_empty() && !title.ends_with(&format!(" {version}")) {
        title.push(' ');
        title.push_str(&version);
    }
    format!("{artist}|{title}")
}
pub fn preview_start(seconds: f64, analysis: &Value) -> f64 {
    if !seconds.is_finite() || seconds <= 10. {
        return 0.;
    }
    let clip = (seconds * 0.32).min(75.);
    let first = analysis["first"].as_f64().unwrap_or_default();
    let end = analysis["last"]
        .as_f64()
        .filter(|v| *v > first + 8.)
        .unwrap_or(seconds)
        .min(seconds);
    (end - 8.).min(first.max(clip)).max(0.).floor()
}
pub fn discovery_options(opts: &Value) -> Value {
    let source = match text(&opts["source"]) {
        "files" => "files",
        "catalog" => "catalog",
        _ => "all",
    };
    let minutes = integer(&opts["minutes"])
        .filter(|n| matches!(n, 3 | 5 | 10))
        .unwrap_or_default();
    let hidden = rows(&opts["hidden"])
        .iter()
        .filter(|item| {
            item["key"].as_str().is_some_and(|s| within(s, 640))
                && item["name"].as_str().is_some_and(|s| within(s, 180))
        })
        .take(100)
        .map(|item| json!({"key":item["key"],"name":item["name"]}))
        .collect::<Vec<_>>();
    json!({"source":source,"minutes":minutes,"hidden":hidden})
}
pub fn exclude_track(opts: &Value, track: &Value) -> Value {
    let key = discovery_key(track);
    let name = [text(&track["artist"]), text(&track["title"])]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" — ");
    let mut current = discovery_options(opts);
    if let Some(hidden) = current["hidden"].as_array_mut() {
        hidden.retain(|item| item["key"] != key);
        hidden.insert(0, json!({"key":key,"name":truncate(&name,180)}));
    }
    discovery_options(&current)
}
pub fn history_finds(
    history: &[Value],
    journal: &[Value],
    favorites: &[Value],
    mode: &str,
    one: bool,
    now: i64,
) -> Vec<Value> {
    let liked = favorites
        .iter()
        .map(|t| key(&t["id"]))
        .collect::<HashSet<_>>();
    let mut stats = HashMap::<String, usize>::new();
    if mode == "missed" {
        for t in journal
            .iter()
            .filter(|t| !truth(&t["failed"]) && !truth(&t["skipped"]))
        {
            *stats.entry(fingerprint(t)).or_default() += 1;
        }
    }
    let mut heard = HashSet::new();
    let cutoff = now.saturating_sub(30 * DAY);
    let mut picks = Vec::new();
    for t in history {
        if truth(&t["failed"]) || truth(&t["unavailable"]) || !truth(&t["id"]) {
            continue;
        }
        let id = key(&t["id"]);
        if !heard.insert(id.clone()) {
            continue;
        }
        let include = match mode {
            "long" => num(&t["seconds"]) >= 600.,
            "forgotten" => integer(&t["at"]).is_some_and(|at| at < cutoff),
            _ => {
                !liked.contains(&id) && stats.get(&fingerprint(t)).copied().unwrap_or_default() >= 3
            }
        };
        if include {
            picks.push(t);
        }
    }
    if mode == "missed" {
        picks.sort_by_cached_key(|t| std::cmp::Reverse(stats[&fingerprint(t)]));
    }
    if mode == "forgotten" {
        picks.sort_by_key(|t| integer(&t["at"]));
    }
    if one {
        let mut artists = HashSet::new();
        picks.retain(|t| {
            let a = normalize(text(&t["artist"]));
            a.is_empty() || artists.insert(a)
        });
    }
    picks.into_iter().cloned().collect()
}
pub fn unique_releases(items: &[Value]) -> Vec<Value> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter(|t| !t["id"].is_null() && seen.insert(string(&t["id"])))
        .cloned()
        .collect()
}
pub fn artist_releases(
    artist: &Value,
    albums: &[Value],
    seen: &mut HashSet<String>,
    now: i64,
) -> Value {
    let remembered = rows(&artist["known"]);
    let known = remembered.iter().map(string).collect::<HashSet<_>>();
    let mut latest = Vec::new();
    let mut added = HashSet::new();
    let mut fresh = Vec::new();
    for album in albums {
        if !truth(&album["id"]) || !truth(&album["title"]) {
            continue;
        }
        let id = string(&album["id"]);
        if added.insert(id.clone()) {
            latest.push(id.clone());
        }
        if known.contains(&id) || !seen.insert(id.clone()) {
            continue;
        }
        let mut entry = album.clone();
        entry["id"] = Value::String(id);
        entry["kind"] = json!("album");
        if !truth(&entry["artist"]) {
            entry["artist"] = artist["title"].clone();
        }
        entry["foundAt"] = json!(now);
        fresh.push(entry);
    }
    for id in remembered.iter().map(string) {
        if added.insert(id.clone()) {
            latest.push(id);
        }
    }
    latest.truncate(800);
    let mut result = json!({"known":latest});
    result["fresh"] = Value::Array(fresh);
    result
}
fn catalogue(t: &Value) -> bool {
    !truth(&t["file"]) && (t["id"].is_string() || t["id"].is_u64()) && public_id(&string(&t["id"]))
}
pub fn on_device(t: &Value) -> bool {
    t["file"]
        .as_str()
        .is_some_and(|s| !s.is_empty() && !s.starts_with("cloud-"))
        && !truth(&t["unavailable"])
}
pub fn seed_options(items: &[Value]) -> Vec<Value> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter(|row| {
            truth(&row["id"])
                && !truth(&row["unavailable"])
                && (catalogue(row) || on_device(row))
                && seen.insert(discovery_key(row))
        })
        .take(32)
        .cloned()
        .collect()
}

#[derive(Clone, Copy, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WheelGesture {
    last: Option<f64>,
    total: f64,
    sign: i8,
    fired: bool,
}
impl WheelGesture {
    pub fn step(&mut self, delta: f64, now: f64) -> i8 {
        if !delta.is_finite() || delta == 0. || !now.is_finite() {
            return 0;
        }
        let sign = if delta > 0. { 1 } else { -1 };
        if self.last.is_none_or(|last| now - last > 180.)
            || (sign != self.sign && delta.abs() >= 8.)
        {
            self.total = 0.;
            self.fired = false;
            self.sign = sign;
        }
        self.last = Some(now);
        if self.fired {
            return 0;
        }
        self.total += delta;
        if self.total.abs() < 28. {
            return 0;
        }
        self.fired = true;
        if self.total > 0. { 1 } else { -1 }
    }
}
pub fn wheel_gesture(state: &Value, delta: f64, now: f64) -> Value {
    let mut wheel: WheelGesture = serde_json::from_value(state.clone()).unwrap_or_default();
    let step = wheel.step(delta, now);
    json!({"state":wheel,"step":step})
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cursor {
    position: usize,
    remaining: usize,
    last: Option<Value>,
    catalogue_done: bool,
    now: i64,
    page: u64,
}
pub struct Discovery<'a> {
    files: &'a [Value],
    chart: &'a [Value],
    journal: &'a [Value],
    days: f64,
    selected: Vec<Value>,
    options: Value,
    catalogue: bool,
    account: bool,
    cursor: Cursor,
    ignored: HashSet<String>,
    recent: HashSet<String>,
    artists: HashSet<String>,
    genres: HashSet<String>,
    items: Vec<Value>,
    index: usize,
    complete: bool,
    outstanding: Option<u64>,
    serial: u64,
}
pub fn create_discovery(input: &Value) -> Discovery<'_> {
    create_discovery_from(
        input,
        rows(&input["files"]),
        rows(&input["chart"]),
        rows(&input["journal"]),
    )
}
/// Borrow the UI's existing library, without allocating a second copy for
/// every page of at most 12 recommendations.
pub fn create_discovery_from<'a>(
    input: &Value,
    library: &'a [Value],
    chart: &'a [Value],
    journal: &'a [Value],
) -> Discovery<'a> {
    let mut selected = seed_options(rows(&input["seeds"]));
    selected.truncate(4);
    let options = discovery_options(&input["options"]);
    let source = text(&options["source"]);
    let local = source == "files"
        || source == "all" && (selected.is_empty() || selected.iter().any(on_device));
    let online = source == "catalog"
        || source == "all" && (selected.is_empty() || selected.iter().any(catalogue));
    let files = if local { library } else { &[] };
    let now = now(&input["now"]);
    let days = if truth(&input["privateMode"]) {
        0.
    } else {
        num(&input["noRepeat"])
    };
    let recent = recent(journal, days, now, true);
    let position = (Random::from(input).draw() * files.len() as f64) as usize;
    let ignored = rows(&options["hidden"])
        .iter()
        .map(|t| text(&t["key"]).to_owned())
        .chain(selected.iter().map(discovery_key))
        .collect();
    let mut state = Discovery {
        files,
        chart,
        journal,
        days,
        options,
        catalogue: online,
        account: truth(&input["account"]),
        ignored,
        recent,
        items: Vec::new(),
        artists: selected
            .iter()
            .map(|t| normalize(text(&t["artist"])))
            .filter(|s| !s.is_empty())
            .collect(),
        genres: selected
            .iter()
            .map(|t| normalize(text(&t["genre"])))
            .filter(|s| !s.is_empty())
            .collect(),
        selected,
        index: 0,
        complete: false,
        serial: 0,
        outstanding: None,
        cursor: Cursor {
            remaining: files.len(),
            position,
            now,
            catalogue_done: false,
            last: None,
            page: 0,
        },
    };
    if state.files.is_empty() {
        state.cursor.position = 0;
    }
    state
}
impl Discovery<'_> {
    pub fn snapshot(&self) -> Value {
        json!({"items":self.items,"index":self.index,"options":self.options,"selected":self.selected,
            "complete":self.complete,"requests":self.requests(),"cursor":self.cursor})
    }
    pub fn requests(&self) -> Vec<Value> {
        if self.complete || !self.catalogue || self.cursor.catalogue_done {
            return Vec::new();
        }
        let seeds: Vec<_> = self.selected.iter().filter(|s| catalogue(s)).collect();
        if self.cursor.last.is_none() && !seeds.is_empty() {
            return seeds
                .iter()
                .map(|t| json!({"name":"similar","args":[t["id"]]}))
                .collect();
        }
        if !seeds.is_empty() || !self.account {
            let id = self.cursor.last.as_ref().or_else(|| {
                self.chart
                    .iter()
                    .find(|t| catalogue(t) && !truth(&t["unavailable"]))
                    .map(|t| &t["id"])
            });
            id.filter(|id| public_id(&string(id)))
                .map(|id| vec![json!({"name":"similar","args":[id]})])
                .unwrap_or_default()
        } else {
            vec![json!({"name":"wave","args":[self.cursor.last]})]
        }
    }
    /// Reserve one request generation. A late reply cannot mutate a later page.
    pub fn begin(&mut self) -> Option<(u64, Vec<Value>)> {
        if self.complete || self.outstanding.is_some() {
            return None;
        }
        self.serial = self.serial.wrapping_add(1);
        self.outstanding = Some(self.serial);
        Some((self.serial, self.requests()))
    }
    pub fn cancel(&mut self, ticket: u64) {
        if self.outstanding == Some(ticket) {
            self.outstanding = None;
        }
    }
    pub fn submit(&mut self, ticket: u64, pages: &[Value], stop: &AtomicBool) -> Result<()> {
        if self.outstanding != Some(ticket) {
            return Err(CANCELLED.into());
        }
        self.outstanding = None;
        self.more(pages, stop)
    }
    pub fn more(&mut self, pages: &[Value], stop: &AtomicBool) -> Result<()> {
        self.more_bounded(pages, stop, usize::MAX)
    }
    fn more_bounded(&mut self, pages: &[Value], stop: &AtomicBool, max_scan: usize) -> Result<()> {
        check(stop)?;
        if self.complete || self.outstanding.is_some() {
            return Ok(());
        }
        let expected = self.requests().len();
        if pages.len() != expected || pages.iter().any(|v| !v.is_array()) {
            return Err(MISSING.into());
        }
        // Stage a bounded page. Cancellation, host failure or a late response
        // leaves both the previous queue and its scan position intact.
        let mut cursor = self.cursor.clone();
        let mut seen = self.ignored.clone();
        let mut added = Vec::new();
        let limit = num(&self.options["minutes"]) * 60.;
        let used = self.items.len();
        let add = |added: &mut Vec<Value>, track: &Value, reason: &str| {
            if used + added.len() >= LIMIT || !truth(&track["id"]) || truth(&track["unavailable"]) {
                return false;
            }
            let length = num(&track["seconds"]);
            if limit > 0. && !(length > 0. && length <= limit) {
                return false;
            }
            let key = discovery_key(track);
            if seen.contains(&key)
                || (!self.recent.is_empty() && self.recent.contains(&fingerprint(track)))
            {
                return false;
            }
            added.push(json!({"track":track,"key":key,"reason":reason}));
            seen.insert(key);
            true
        };
        let mut add = add;
        let pages = pages
            .iter()
            .map(|p| {
                rows(p)
                    .iter()
                    .filter(|t| catalogue(t))
                    .take(40)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let mut next = None;
        let reason = if self.selected.iter().any(catalogue) {
            "seed"
        } else if self.account {
            "wave"
        } else {
            "chart"
        };
        for i in 0..40 {
            if added.len() >= PAGE {
                break;
            }
            for page in &pages {
                if let Some(t) = page.get(i)
                    && add(&mut added, t, reason)
                {
                    next = Some(t["id"].clone());
                }
            }
        }
        let mixed = next.is_some();
        if mixed {
            cursor.last = next;
        } else if self.catalogue && !cursor.catalogue_done {
            cursor.catalogue_done = true;
            if expected > 0 {
                for t in self
                    .chart
                    .iter()
                    .filter(|r| catalogue(r) && !truth(&r["unavailable"]))
                {
                    add(&mut added, t, "chart");
                    if added.len() >= PAGE {
                        break;
                    }
                }
            }
        }
        let target = LIMIT.min(used + added.len() + if mixed { 2 } else { PAGE });
        let boundary = cursor.remaining.saturating_sub(max_scan);
        while cursor.remaining > boundary && used + added.len() < target {
            if cursor.remaining.is_multiple_of(512) {
                check(stop)?;
            }
            let t = self.files.get(cursor.position).ok_or(INVALID)?;
            cursor.position = (cursor.position + 1) % self.files.len();
            cursor.remaining -= 1;
            if !on_device(t) || limit > 0. && num(&t["seconds"]) > limit {
                continue;
            }
            let reason = if self.artists.contains(&normalize(text(&t["artist"]))) {
                "artist"
            } else if self.genres.contains(&normalize(text(&t["genre"]))) {
                "genre"
            } else {
                "library"
            };
            if !self.selected.is_empty() && reason == "library" {
                continue;
            }
            add(&mut added, t, reason);
        }
        check(stop)?;
        self.items.extend(added);
        self.ignored = seen;
        cursor.page = cursor.page.saturating_add(1);
        self.complete = cursor.remaining == 0 && (!self.catalogue || cursor.catalogue_done)
            || self.items.len() >= LIMIT;
        self.cursor = cursor;
        Ok(())
    }
}

pub fn discovery_more(
    input: &Value,
    previous: &Value,
    replies: &[Value],
    stop: &AtomicBool,
) -> Result<Value> {
    let deck = create_discovery(input);
    discovery_page(deck, previous, replies, stop, usize::MAX)
}
/// Restore a validated page and bound work when scanning a large library.
/// A partial local scan can be continued from the returned cursor.
pub fn discovery_page(
    mut deck: Discovery<'_>,
    previous: &Value,
    replies: &[Value],
    stop: &AtomicBool,
    max_scan: usize,
) -> Result<Value> {
    if !previous.is_null() {
        let cursor: Cursor =
            serde_json::from_value(previous["cursor"].clone()).map_err(|_| INVALID)?;
        if cursor.remaining > deck.files.len()
            || cursor.position >= deck.files.len().max(1)
            || cursor
                .last
                .as_ref()
                .is_some_and(|id| (!id.is_string() && !id.is_u64()) || !public_id(&string(id)))
            || previous["options"] != deck.options
            || previous["selected"] != Value::Array(deck.selected.clone())
        {
            return Err(INVALID.into());
        }
        let items = previous["items"]
            .as_array()
            .filter(|items| items.len() <= LIMIT)
            .ok_or(INVALID)?;
        if cursor.now != deck.cursor.now {
            deck.recent = recent(deck.journal, deck.days, cursor.now, true);
        }
        deck.cursor = cursor;
        deck.items = items.clone();
        deck.index = previous["index"].as_u64().unwrap_or(0) as usize;
        deck.complete = truth(&previous["complete"]) || deck.items.len() >= LIMIT;
        deck.ignored.extend(
            deck.items
                .iter()
                .map(|entry| discovery_key(&entry["track"])),
        );
    }
    deck.more_bounded(replies, stop, max_scan.max(1))?;
    Ok(deck.snapshot())
}
