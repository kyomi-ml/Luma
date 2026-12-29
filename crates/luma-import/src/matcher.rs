//! Match only a unique recording with compatible edition, duration and
//! release metadata. Similar titles may be offered for manual review.
use crate::{
    Result, array, compact,
    labels::{clean, fits},
    limited, string, truthy,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const CANDIDATES: usize = 8;
const POOL: usize = 48;
const SEARCH: usize = 30;

fn unknown_artist(s: &str) -> bool {
    matches!(
        s,
        "локальный файл"
            | "неизвестный исполнитель"
            | "неизвестный артист"
            | "разные исполнители"
            | "разные артисты"
            | "без исполнителя"
            | "неизвестен"
            | "unknown"
            | "unknown artist"
            | "various artists"
    )
}

fn unknown_title(s: &str) -> bool {
    matches!(s, "без названия" | "unknown title" | "untitled")
}

fn key(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let text = s
        .replace(['\'', '’'], "")
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .replace('ё', "е");
    let plain = re!(r"[^\p{L}0-9]+").replace_all(&text, " ");
    let mut result = String::with_capacity(plain.len());
    for c in plain.trim().chars() {
        if matches!(c,'à'..='ž'|'Ḁ'..='ỿ') {
            result.extend(std::iter::once(c).nfd().filter(|c| !is_combining_mark(*c)));
        } else {
            result.push(c);
        }
    }
    result
}

fn credit(s: &str) -> String {
    key(&re!(r"(?i)(?-u:\b)(?:feat(?:uring)?|ft)\.?\s+").replace_all(s, " "))
}

fn unsafe_query(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if re!(r"[^\p{L}\p{M}\p{N} \p{Pd}.,!?+$&'’“”«»()\[\]]").is_match(s)
        || re!(r"(?i)[\p{L}0-9]\.(?:\p{L}{2,}|mp[34]|m4a|[0-9])").is_match(s)
        || re!(r"(?i)(?:^|\s)(?:cookie|bearer|oauth|authorization|(?:access|refresh|id)?[ -]?token|password|signature|secret|пароль|api[ -]?key|session[ -]?id)\s+").is_match(s)
        || re!(r"(?i)^(?:[0-9]+|id[ -]?[0-9]+|(?:local|personal|cloud|youtube|spotify|yt)-[a-z0-9-]+)$").is_match(s)
        || re!(r"(?-u:\b)(?:[0-9]{6,}|[A-Za-z0-9-]{20,})(?-u:\b)").is_match(s) { return true; }
    // Rust regex has no lookaround. Check mixed opaque ID tokens separately.
    for token in s.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
        if token.len() >= 11 && token.bytes().any(|b| b.is_ascii_digit()) {
            return true;
        }
        if token.split('-').any(|word| {
            word.len() == 11
                && word.bytes().all(|b| b.is_ascii_alphabetic())
                && word
                    .as_bytes()
                    .windows(2)
                    .any(|p| p[0].is_ascii_lowercase() && p[1].is_ascii_uppercase())
        }) {
            return true;
        }
    }
    false
}

pub fn safe_query(text: &str) -> bool {
    !text.is_empty() && fits(text, 250) && re!(r"\p{L}").is_match(text) && !unsafe_query(text)
}

pub fn query(row: &Value) -> String {
    let raw = clean(&row["title"]).nfkc().collect::<String>();
    if re!(r"(?i)(?:^|\s)(?:[a-z]|file|https?|ftp|data|blob|spotify|youtube|apple|yandex|track|id):|(?:^|\s)[a-z][a-z0-9+.-]*:\S").is_match(&raw){
        return String::new();
    }
    let title = re!(r": +").replace_all(&raw, " ");
    if !row["artist"].is_null() && row["artist"].as_str().is_none_or(|s| !fits(s, 512)) {
        return String::new();
    }
    let artist = clean(&row["artist"]).nfkc().collect::<String>();
    if title.is_empty()
        || !re!(r"\p{L}").is_match(&title)
        || unknown_title(&key(&title))
        || unsafe_query(&title)
        || unsafe_query(&artist)
    {
        return String::new();
    }
    let reference = clean(&row["reference"]);
    if !reference.is_empty()
        && (title == reference || artist == reference || reference.ends_with(&format!(":{title}")))
    {
        return String::new();
    }
    let combined = if unknown_artist(&key(&artist)) {
        title.into_owned()
    } else {
        format!("{artist} {title}")
    };
    let text = re!(r" +").replace_all(combined.trim(), " ");
    if safe_query(&text) {
        text.into_owned()
    } else {
        String::new()
    }
}

#[derive(Default)]
struct Edition {
    explicit: Option<bool>,
    live: Option<bool>,
    conflict: bool,
}

impl Edition {
    fn mark(&mut self, tag: &str) -> bool {
        let (part, flag) = match tag {
            "explicit"
            | "uncensored"
            | "без цензуры"
            | "explicit version"
            | "uncensored version"
            | "без цензуры version" => (&mut self.explicit, true),
            "clean"
            | "censored"
            | "с цензурой"
            | "clean version"
            | "censored version"
            | "с цензурой version" => (&mut self.explicit, false),
            "live"
            | "live version"
            | "live recording"
            | "концерт"
            | "концертная версия"
            | "концертная запись" => (&mut self.live, true),
            "studio"
            | "studio version"
            | "studio recording"
            | "студийная версия"
            | "студийная запись" => (&mut self.live, false),
            _ => return false,
        };
        if part.is_some_and(|prior| prior != flag) {
            self.conflict = true;
        } else {
            *part = Some(flag);
        }
        true
    }

    fn key(&self) -> Option<&'static str> {
        if self.conflict {
            return None;
        }
        Some(match (self.explicit, self.live) {
            (None, None) => "",
            (Some(true), None) => " explicit",
            (Some(false), None) => " clean",
            (None, Some(true)) => " live",
            (None, Some(false)) => " studio",
            (Some(true), Some(true)) => " explicit live",
            (Some(true), Some(false)) => " explicit studio",
            (Some(false), Some(true)) => " clean live",
            (Some(false), Some(false)) => " clean studio",
        })
    }
}

struct Fields {
    title: String,
    artist: String,
    album: String,
    seconds: f64,
    edition: Option<&'static str>,
}

fn fields(v: &Value, duration: &str) -> Option<Fields> {
    let mut title = clean(&v["title"]);
    if title.is_empty() {
        return None;
    }
    let mut artist = credit(clean(&v["artist"]));
    if unknown_artist(&artist) {
        artist.clear();
    }
    let mut edition = Edition {
        explicit: v["explicit"].as_bool(),
        live: v["live"].as_bool(),
        conflict: v["editionConflict"] == true,
    };
    while title.ends_with([')', ']'])
        || title.contains(" - ")
        || title.contains(" – ")
        || title.contains(" — ")
    {
        let Some(m) = re!(r"(?:\(([^()]{1,32})\)|\[([^\[\]]{1,32})\]| [-–—] ([^()\[\]]{1,32}))$")
            .captures(title)
        else {
            break;
        };
        let suffix = m.iter().skip(1).flatten().next()?;
        let i = m.get(0)?.start();
        if i == 0 || !edition.mark(&key(suffix.as_str())) {
            break;
        }
        title = title[..i].trim_end();
    }
    if !artist.is_empty()
        && let Some(m) =
            re!(r"(?i)\s+[(\[]?(?:feat(?:uring)?|ft)\.?\s+([^)\]]+)[)\]]?$").captures(title)
    {
        let guest = credit(&m[1]);
        if !guest.is_empty() && !artist.ends_with(&format!(" {guest}")) {
            artist.push(' ');
            artist.push_str(&guest);
        }
        title = &title[..m.get(0)?.start()];
    }
    let mut title = key(title);
    if title.is_empty() || unknown_title(&title) {
        return None;
    }
    let version = key(clean(&v["version"]));
    if !version.is_empty() && !edition.mark(&version) && !title.ends_with(&format!(" {version}")) {
        title.push(' ');
        title.push_str(&version);
    }
    Some(Fields {
        title,
        artist,
        album: key(clean(&v["album"])),
        seconds: v[duration]
            .as_f64()
            .filter(|v| *v > 0.0)
            .unwrap_or_default(),
        edition: edition.key(),
    })
}

struct Recording<'a> {
    row: &'a Value,
    index: usize,
    fields: Fields,
}

impl Recording<'_> {
    fn result(&self, indices: bool) -> Value {
        if indices {
            Value::from(self.index)
        } else {
            self.row.clone()
        }
    }
}

fn recordings(tracks: &[Value]) -> Vec<Recording<'_>> {
    let mut seen = HashSet::with_capacity(tracks.len());
    let mut all = Vec::with_capacity(tracks.len());
    for (index, row) in tracks.iter().enumerate() {
        if truthy(&row["unavailable"]) {
            continue;
        }
        let id = if let Some(id) = row["id"]
            .as_f64()
            .filter(|v| *v > 0.0 && *v <= 9_007_199_254_740_991.0 && v.fract() == 0.0)
        {
            (id as u64).to_string()
        } else {
            clean(&row["id"]).to_owned()
        };
        if id.is_empty() || seen.contains(&id) {
            continue;
        }
        let Some(fields) = fields(row, "seconds") else {
            continue;
        };
        seen.insert(id);
        all.push(Recording { row, index, fields });
    }
    all
}

fn similar(a: &str, b: &str) -> bool {
    if a.strip_prefix(b).is_some_and(|s| s.starts_with(' '))
        || b.strip_prefix(a).is_some_and(|s| s.starts_with(' '))
    {
        return true;
    }
    let words = a.split(' ');
    let count = words.clone().count();
    if count > 1
        && words
            .filter(|w| w.encode_utf16().count() > 1 && b.contains(w))
            .count()
            > count / 2
    {
        return true;
    }
    if a.bytes().chain(b.bytes()).any(|b| b.is_ascii_digit()) {
        return false;
    }
    let a: Vec<_> = a.encode_utf16().collect();
    let b: Vec<_> = b.encode_utf16().collect();
    if a.len().min(b.len()) < 4 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let i = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    if i + 1 < a.len()
        && i + 1 < b.len()
        && a[i] == b[i + 1]
        && a[i + 1] == b[i]
        && a[i + 2..] == b[i + 2..]
    {
        return true;
    }
    let a_start = (i + usize::from(a.len() >= b.len())).min(a.len());
    let b_start = (i + usize::from(b.len() >= a.len())).min(b.len());
    a[a_start..] == b[b_start..]
}

fn empty() -> Value {
    json!({"track":null,"candidates":[]})
}

fn rank<'a>(
    wanted: &Fields,
    pool: impl Iterator<Item = &'a Recording<'a>>,
    indices: bool,
) -> Value {
    let mut best = None;
    let mut release = None;
    let (mut exact_count, mut releases) = (0, 0);
    let mut ranked = Vec::with_capacity(CANDIDATES + 1);
    for entry in pool {
        let candidate = &entry.fields;
        let title = candidate.title == wanted.title;
        if !title && !similar(&wanted.title, &candidate.title) {
            continue;
        }
        let artist = !wanted.artist.is_empty() && candidate.artist == wanted.artist;
        let album = !wanted.album.is_empty() && candidate.album == wanted.album;
        let both = wanted.seconds > 0.0 && candidate.seconds > 0.0;
        let close = both && (wanted.seconds - candidate.seconds).abs() <= 3.0;
        let edition = candidate.edition.is_some() && candidate.edition == wanted.edition;
        let exact = title
            && artist
            && edition
            && (!both || close)
            && (candidate.album.is_empty() || wanted.album.is_empty() || album);
        if exact {
            exact_count += 1;
            best = Some(entry);
            if album {
                releases += 1;
                release = Some(entry);
            }
        }
        let score = 50 * i32::from(title)
            + 30 * i32::from(artist)
            + 10 * i32::from(album)
            + if close {
                5
            } else if both {
                -20
            } else {
                0
            };
        let place = ranked.partition_point(|(key, _)| *key >= (exact, score));
        if place < CANDIDATES {
            ranked.insert(place, ((exact, score), entry));
            ranked.truncate(CANDIDATES);
        }
    }
    let selected = match (releases, exact_count) {
        (1, _) => release,
        (0, 1) => best,
        _ => None,
    };
    let mut output = empty();
    output["track"] = selected.map_or(Value::Null, |e| e.result(indices));
    output["candidates"] =
        Value::Array(ranked.into_iter().map(|(_, e)| e.result(indices)).collect());
    output
}

pub fn candidates(row: &Value, tracks: &[Value], indices: bool) -> Value {
    let Some(wanted) = fields(row, "duration") else {
        return empty();
    };
    rank(&wanted, recordings(tracks).iter(), indices)
}

// Most neighborhoods consist of one recording. Limit fuzzy neighborhoods to
// 48 plus a single overflow sentinel. Manual search retains the full prefix.
enum Bucket {
    One(usize),
    Many(Vec<usize>),
}
impl Bucket {
    fn items(&self) -> &[usize] {
        match self {
            Self::One(i) => std::slice::from_ref(i),
            Self::Many(v) => v,
        }
    }
    fn add(&mut self, index: usize, limit: usize) {
        match self {
            Self::One(i) if *i != index => *self = Self::Many(vec![*i, index]),
            Self::Many(v) if v.len() <= limit && v.last() != Some(&index) => v.push(index),
            _ => {}
        }
    }
}

fn insert<K: Eq + std::hash::Hash>(
    map: &mut HashMap<K, Bucket>,
    key: K,
    index: usize,
    limit: usize,
) {
    map.entry(key)
        .and_modify(|b| b.add(index, limit))
        .or_insert(Bucket::One(index));
}

fn prefix(word: &str) -> Option<[u16; 2]> {
    let mut chars = word.encode_utf16();
    Some([chars.next()?, chars.next()?])
}

struct Index<'a> {
    all: &'a [Recording<'a>],
    titles: HashMap<&'a str, Bucket>,
    identities: HashMap<(&'a str, &'a str), Bucket>,
    words: HashMap<&'a str, Bucket>,
    prefixes: HashMap<[u16; 2], Bucket>,
}

impl<'a> Index<'a> {
    fn new(all: &'a [Recording<'a>]) -> Self {
        let mut this = Self {
            all,
            titles: HashMap::with_capacity(all.len()),
            identities: HashMap::new(),
            words: HashMap::new(),
            prefixes: HashMap::new(),
        };
        for (i, t) in all.iter().enumerate() {
            let f = &t.fields;
            insert(&mut this.titles, f.title.as_str(), i, POOL);
            for part in [
                f.title.as_str(),
                f.edition.unwrap_or(""),
                &f.artist,
                &f.album,
            ] {
                for word in part.split(' ').filter(|s| !s.is_empty()) {
                    insert(&mut this.words, word, i, POOL);
                    if let Some(prefix) = prefix(word) {
                        insert(&mut this.prefixes, prefix, i, usize::MAX);
                    }
                }
            }
        }
        for (i, t) in all.iter().enumerate() {
            let f = &t.fields;
            if this.titles[f.title.as_str()].items().len() > POOL {
                insert(
                    &mut this.identities,
                    (f.artist.as_str(), f.title.as_str()),
                    i,
                    POOL,
                );
            }
        }
        this
    }

    fn find(&self, row: &Value, indices: bool) -> Value {
        let Some(wanted) = fields(row, "duration") else {
            return empty();
        };
        let mut pool = None;
        if let Some(group) = self.titles.get(wanted.title.as_str()) {
            let direct = if group.items().len() > POOL && !wanted.artist.is_empty() {
                self.identities
                    .get(&(wanted.artist.as_str(), wanted.title.as_str()))
                    .unwrap_or(group)
            } else {
                group
            };
            if direct.items().len() > POOL {
                let mut result = empty();
                result["candidates"] = Value::Array(
                    direct.items()[..CANDIDATES]
                        .iter()
                        .map(|&i| self.all[i].result(indices))
                        .collect(),
                );
                return result;
            }
            pool = Some(direct.items());
        } else {
            for word in wanted.title.split(' ').chain(wanted.artist.split(' ')) {
                if let Some(bucket) = self.words.get(word) {
                    let entries = bucket.items();
                    if entries.len() <= POOL && pool.is_none_or(|p| p.len() > entries.len()) {
                        pool = Some(entries);
                    }
                }
            }
            if pool.is_none() && wanted.title.encode_utf16().count() >= 4 {
                pool = prefix(&wanted.title)
                    .and_then(|p| self.prefixes.get(&p))
                    .map(Bucket::items)
                    .filter(|v| v.len() <= POOL);
            }
        }
        match pool {
            Some(entries) => rank(&wanted, entries.iter().map(|&i| &self.all[i]), indices),
            None => empty(),
        }
    }

    fn search(&self, query: &str, indices: bool) -> Value {
        let text = if fits(query, 512) {
            key(query.trim())
        } else {
            String::new()
        };
        if text.is_empty() {
            return Value::Array(Vec::new());
        }
        let mut pool: Option<&[usize]> = None;
        let parts: Vec<_> = text.split(' ').collect();
        for part in &parts {
            let Some(prefix) = prefix(part) else { continue };
            let Some(bucket) = self.prefixes.get(&prefix) else {
                return Value::Array(Vec::new());
            };
            if pool.is_none_or(|p| p.len() > bucket.items().len()) {
                pool = Some(bucket.items());
            }
        }
        let mut matches = Vec::new();
        if let Some(same) = self.titles.get(text.as_str()) {
            matches.extend(
                same.items()
                    .iter()
                    .take(SEARCH)
                    .map(|&i| self.all[i].result(indices)),
            );
        }
        for i in 0..pool.map_or(self.all.len(), <[usize]>::len) {
            if matches.len() >= SEARCH {
                break;
            }
            let item = &self.all[pool.map_or(i, |p| p[i])];
            let f = &item.fields;
            if f.title != text
                && parts.iter().all(|&part| {
                    f.title.contains(part)
                        || f.edition.is_some_and(|e| e.contains(part))
                        || f.artist.contains(part)
                        || f.album.contains(part)
                })
            {
                matches.push(item.result(indices));
            }
        }
        Value::Array(matches)
    }
}

pub fn match_rows(tracks: &[Value], rows: &[Value], indices: bool) -> Result<Value> {
    let rows = limited(rows)?;
    let records = recordings(tracks);
    let index = Index::new(&records);
    Ok(Value::Array(
        rows.iter().map(|row| index.find(row, indices)).collect(),
    ))
}

pub fn selected(tracks: &[Value], rows: Vec<&Value>) -> Vec<Value> {
    let records = recordings(tracks);
    let index = Index::new(&records);
    rows.into_iter().map(|row| index.find(row, false)).collect()
}

pub fn search(tracks: &[Value], query: &str, indices: bool) -> Value {
    let records = recordings(tracks);
    Index::new(&records).search(query, indices)
}

pub fn create(tracks: &[Value], request: &Value) -> Result<Value> {
    let all = recordings(tracks);
    let index = Index::new(&all);
    let indices = compact(request);
    let mut result = json!({"count":all.len()});
    if let Some(rows) = request.get("rows") {
        let rows = limited(array(rows)?)?;
        result["matches"] = Value::Array(rows.iter().map(|row| index.find(row, indices)).collect());
    }
    if let Some(query) = request.get("query") {
        result["search"] = index.search(string(query), indices);
    }
    if let Some(row) = request.get("row") {
        result["match"] = index.find(row, indices);
    }
    Ok(result)
}
