//! File rules and live search. FileIndex borrows the original library so a
//! 100k-file scan need not duplicate entire track objects for each filter.
use crate::{Result, normalize, util::*};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::atomic::AtomicBool};

const FIELDS: [&str; 3] = ["title", "artist", "album"];
fn labels(track: &Value) -> [&str; 3] {
    let mut tags = FIELDS.map(|k| text(&track[k]).trim());
    if tags[1] == "Локальный файл" {
        tags[1] = "";
    }
    tags
}
pub fn tags_of(track: &Value) -> Value {
    let [title, artist, album] = labels(track);
    json!({"title":title,"artist":artist,"album":album})
}
pub fn tag_patch(track: &Value, values: &Value) -> Value {
    let mut patch = json!({});
    for (field, before) in FIELDS.iter().zip(labels(track)) {
        if let Some(after) = values[*field].as_str().map(str::trim)
            && after != before
        {
            patch[*field] = json!(after);
        }
    }
    if patch.get("title").is_some() && truth(&track["titleFromFile"]) {
        patch["titleFromFile"] = json!(false);
    }
    patch
}
pub fn missing_tags(track: &Value) -> Vec<&'static str> {
    FIELDS
        .iter()
        .copied()
        .zip(labels(track))
        .filter_map(|(key, value)| {
            (value.is_empty() || key == "title" && truth(&track["titleFromFile"])).then_some(key)
        })
        .collect()
}
struct Entry<'a> {
    track: &'a Value,
    text: String,
    incomplete: bool,
}
impl Entry<'_> {
    fn value(&self) -> Value {
        json!({"track":self.track,"text":self.text,"incomplete":self.incomplete})
    }
}
pub struct FileIndex<'a> {
    entries: Vec<Entry<'a>>,
    duplicates: Vec<usize>,
}
impl<'a> FileIndex<'a> {
    pub fn build(files: &'a [Value], stop: &AtomicBool) -> Result<Self> {
        let mut entries = Vec::with_capacity(files.len());
        let mut first = HashMap::<String, (usize, Option<usize>)>::new();
        let mut groups = Vec::<Vec<usize>>::new();
        for (i, t) in files.iter().enumerate() {
            if i % 256 == 0 {
                check(stop)?;
            }
            let [raw_title, raw_artist, album] = labels(t);
            let title = normalize(raw_title);
            let artist = normalize(raw_artist);
            let incomplete = raw_title.is_empty()
                || raw_artist.is_empty()
                || album.is_empty()
                || truth(&t["titleFromFile"]);
            entries.push(Entry {
                track: t,
                text: format!(
                    "{title} {artist} {} {}",
                    normalize(album),
                    normalize(text(&t["format"]))
                ),
                incomplete,
            });
            if title.is_empty() || artist.is_empty() && num(&t["seconds"]) <= 0. {
                continue;
            }
            let name = if artist.is_empty() {
                format!("@{}", (num(&t["seconds"]) * 1000.).round())
            } else {
                artist
            };
            let key = format!("{name}|{title}");
            if let Some((original, group)) = first.get_mut(&key) {
                let index = *group.get_or_insert_with(|| {
                    groups.push(vec![*original]);
                    groups.len() - 1
                });
                groups[index].push(i);
            } else {
                first.insert(key, (i, None));
            }
        }
        check(stop)?;
        Ok(Self {
            entries,
            duplicates: groups.into_iter().flatten().collect(),
        })
    }
    pub fn snapshot(&self) -> Value {
        let mut index = json!({});
        index["rows"] = Value::Array(self.entries.iter().map(Entry::value).collect());
        index["duplicates"] = Value::Array(
            self.duplicates
                .iter()
                .map(|&index| self.entries[index].value())
                .collect(),
        );
        index
    }
    pub fn select(&self, rule: &Value) -> Vec<&'a Value> {
        let selection = Selection::new(rule);
        let select = |e: &Entry<'a>| {
            selection
                .matches(e.track, &e.text, e.incomplete)
                .then_some(e.track)
        };
        if rule["category"] == "duplicates" {
            self.duplicates
                .iter()
                .filter_map(|i| select(&self.entries[*i]))
                .collect()
        } else {
            self.entries.iter().filter_map(select).collect()
        }
    }
}
struct Selection<'a> {
    category: &'a str,
    terms: Vec<String>,
    length: f64,
}
impl<'a> Selection<'a> {
    fn new(rule: &'a Value) -> Self {
        Self {
            category: text(&rule["category"]),
            terms: normalize(text(&rule["query"]))
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            length: num(&rule["duration"]) * 60.,
        }
    }
    fn matches(&self, track: &Value, haystack: &str, incomplete: bool) -> bool {
        if self.category == "artwork" && !text(&track["cover"]).trim().is_empty() {
            return false;
        }
        if self.category == "tags" && !incomplete {
            return false;
        }
        let seconds = num(&track["seconds"]);
        if self.length != 0. && !(seconds > 0. && seconds <= self.length) {
            return false;
        }
        self.terms.iter().all(|word| haystack.contains(word))
    }
}
pub fn index_files(files: &[Value], stop: &AtomicBool) -> Result<Value> {
    Ok(FileIndex::build(files, stop)?.snapshot())
}
pub fn select_files(index: &Value, rule: &Value) -> Vec<Value> {
    let selection = Selection::new(rule);
    let source = if selection.category == "duplicates" {
        "duplicates"
    } else {
        "rows"
    };
    rows(&index[source])
        .iter()
        .filter(|e| selection.matches(&e["track"], text(&e["text"]), truth(&e["incomplete"])))
        .map(|e| e["track"].clone())
        .collect()
}
pub fn matches_filter(t: &Value, query: &str) -> bool {
    FIELDS.iter().any(|k| {
        t[*k]
            .as_str()
            .is_some_and(|s| s.to_lowercase().contains(query))
    })
}
pub fn filter_tracks(
    input: &[Value],
    query: &str,
    resolved: &Value,
    stop: &AtomicBool,
) -> Result<Vec<Value>> {
    let query = query.to_lowercase();
    let mut out = Vec::new();
    for (i, row) in input.iter().enumerate() {
        if i % 512 == 0 {
            check(stop)?;
        }
        let track = if resolved.is_array() {
            resolved.get(i)
        } else if resolved.is_object() {
            resolved.get(string(&row["id"]))
        } else {
            None
        };
        if matches_filter(track.unwrap_or(row), &query) {
            out.push(row.clone());
        }
    }
    check(stop)?;
    Ok(out)
}
