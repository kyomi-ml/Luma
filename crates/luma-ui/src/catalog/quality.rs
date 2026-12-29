//! Quality checks use the catalog's own edition, never a personal replacement.
//! Keep integer references to the same deduplicated table used by Library.
//! The service returns a format label only. No stream URL reaches the UI.
use super::*;
use luma_discovery::{fingerprint, normalize};
use std::collections::HashMap;
mod network;
mod view;

#[cfg(test)]
mod tests;

const BUDGET: Duration = Duration::from_micros(1400);

#[derive(Default)]
pub(super) struct Quality {
    owner: String,
    stamp: Option<Stamp>,
    result: Index,
    work: Option<Work>,
    alternate: Option<Alternate>,
    report: Option<String>,
    saving: bool,
}

#[derive(PartialEq, Eq)]
struct Stamp {
    epoch: u64,
    catalog: u64,
    likes: u64,
    oldest: bool,
    authority: bool,
    duplicates: bool,
    query: String,
}
#[derive(Clone, Copy)]
enum Row {
    Group(usize, usize),
    Track(usize),
}
#[derive(Default)]
struct Index {
    cursor: usize,
    flat: Vec<Row>,
    provider: Vec<usize>,
    lossless: usize,
    groups: usize,
    lookup: HashMap<String, usize>,
    records: Vec<Group>,
    group: usize,
    position: usize,
    done: bool,
}
struct Group {
    first: usize,
    others: Vec<usize>,
}
struct Work {
    request: Option<u64>,
    due: Instant,
    i: usize,
    failed: usize,
    next: Kind,
}
enum Kind {
    Catalog,
    Search(String),
    Alternatives(Vec<Value>),
    Save(Vec<Value>),
}
#[derive(Default)]
struct Alternate {
    slot: usize,
    title: String,
    id: String,
    found: Vec<Value>,
}
fn remote_id(row: &Value) -> Option<String> {
    if row["file"].is_string() {
        return None;
    }
    let id = id_of(row);
    service_id(&id).then_some(id)
}
fn format<'a>(app: &'a Luma, row: &'a Value) -> &'a str {
    if row["file"].is_string() {
        string(&row["format"])
    } else {
        string(&app.remote["formats"][id_of(row)])
    }
}
fn lossless(tag: &str) -> bool {
    tag.contains("Lossless") || tag.contains("Hi-Res") || tag.contains("FLAC")
}
fn pin(mut t: Value) -> Value {
    if let Some(fields) = t.as_object_mut() {
        if !fields.get("file").is_some_and(Value::is_string) {
            for k in ["audio", "changed", "suggestion", "queuedByHand"] {
                fields.remove(k);
            }
        }
        fields.insert("quality".into(), json!("best"));
        fields.insert("pinned".into(), Value::Bool(true));
    }
    t
}

impl Index {
    fn add(&mut self, app: &Luma, stamp: &Stamp, i: usize) {
        let t = app.library_track(i);
        if !t.is_object() {
            return;
        }
        if !stamp.query.is_empty() {
            let combined = format!("{} {}", string(&t["title"]), string(&t["artist"]));
            if !normalize(&combined).contains(&stamp.query) {
                return;
            }
        }
        if stamp.duplicates {
            let group = self.lookup.entry(fingerprint(t)).or_insert_with(|| {
                let n = self.records.len();
                self.records.push(Group {
                    first: i,
                    others: vec![],
                });
                n
            });
            let g = &mut self.records[*group];
            if g.first != i {
                g.others.push(i);
            }
        } else {
            self.flat.push(Row::Track(i));
            if remote_id(t).is_some() {
                self.provider.push(i);
            }
            self.lossless += usize::from(lossless(format(app, t)));
        }
    }

    fn advance(&mut self, app: &Luma, stamp: &Stamp) {
        if self.done {
            return;
        }
        let n = rows(&app.temp["librarySlots"]).len();
        let start = Instant::now();
        if self.cursor == 0 && stamp.query.is_empty() {
            // Avoid rehashing a six-figure collection in a single frame.
            if stamp.duplicates {
                self.lookup.reserve(n);
                self.records.reserve(n);
                self.flat.reserve(n + n / 2);
            } else {
                self.flat.reserve(n);
            }
        }
        for step in 0..8192 {
            if self.cursor < n {
                let i = self.cursor;
                self.cursor += 1;
                self.add(app, stamp, i);
            } else if let Some(g) = self.records.get(self.group) {
                if let Some(&next) = g.others.get(self.position) {
                    if self.position == 0 {
                        self.groups += 1;
                        self.flat.push(Row::Group(g.first, g.others.len() + 1));
                        self.flat.push(Row::Track(g.first));
                    }
                    self.flat.push(Row::Track(next));
                    self.position += 1;
                } else {
                    self.group += 1;
                    self.position = 0;
                }
            } else {
                self.done = true;
                return;
            }
            if step % 32 == 31 && start.elapsed() >= BUDGET {
                return;
            }
        }
    }
}

impl Luma {
    fn quality_stamp(&self) -> Stamp {
        Stamp {
            epoch: self.epoch,
            catalog: self.temp["catalogRevision"].as_u64().unwrap_or_default(),
            likes: self.catalog_state.provider.revision,
            oldest: self.settings()["oldestLikes"] == true,
            authority: !key(&self.remote["account"]["uid"]).is_empty()
                && self.remote["account"]["offline"] != true
                && self.settings()["privateMode"] != true,
            duplicates: self.temp["qualityTab"] == "duplicates",
            query: normalize(&self.nav.filter),
        }
    }
    fn quality_open(&self) -> bool {
        self.interactive() && self.nav.page == "tools" && self.nav.target == "quality"
    }
    fn quality_valid(&self) -> bool {
        let q = &self.catalog_state.quality;
        self.quality_open()
            && q.owner == key(&self.remote["account"]["uid"])
            && q.stamp.as_ref() == Some(&self.quality_stamp())
            && q.result.done
    }
    pub(crate) fn quality_reset(&mut self) {
        let old = std::mem::take(&mut self.catalog_state.quality);
        self.catalog_state.quality.saving = old.saving;
        let n = old.result.cursor;
        self.catalog_state.worker.retire(n, old);
    }
    fn quality_prepare(&mut self) -> bool {
        let stamp = self.quality_stamp();
        let owner = key(&self.remote["account"]["uid"]);
        if self.catalog_state.quality.owner != owner
            || self.catalog_state.quality.stamp.as_ref() != Some(&stamp)
        {
            self.quality_reset();
            self.catalog_state.quality.owner = owner;
            self.catalog_state.quality.stamp = Some(stamp);
        }
        if !self.catalog_state.quality.result.done {
            let mut index = std::mem::take(&mut self.catalog_state.quality.result);
            if let Some(stamp) = &self.catalog_state.quality.stamp {
                index.advance(self, stamp);
            }
            if index.done {
                self.catalog_state.worker.retire(
                    index.lookup.len(),
                    (
                        std::mem::take(&mut index.lookup),
                        std::mem::take(&mut index.records),
                    ),
                );
            } else {
                self.context.request_repaint();
            }
            self.catalog_state.quality.result = index;
        }
        self.catalog_state.quality.result.done
    }
    pub(super) fn quality_tick(&mut self) {
        let q = &self.catalog_state.quality;
        if q.stamp.is_none() {
            return;
        }
        if !self.quality_open()
            || q.owner != key(&self.remote["account"]["uid"])
            || q.stamp.as_ref() != Some(&self.quality_stamp())
        {
            self.quality_reset();
            return;
        }
        if q.work.is_some() {
            self.quality_step();
        }
    }
}
