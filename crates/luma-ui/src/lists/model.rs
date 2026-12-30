//! Playlist positions are occurrence numbers, not track identities. A source
//! entry may occur twice and must stay editable and playable independently.
use super::*;
use std::collections::{HashMap, HashSet};

pub(super) fn shared_key(list: &Value) -> String {
    json!([list["owner"], list["id"]]).to_string()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Entry {
    Track(usize),
    File(usize),
    Unavailable(usize),
}
impl Entry {
    pub fn playable(self) -> bool {
        !matches!(self, Self::Unavailable(_))
    }
    pub fn get<'a>(self, tracks: &'a [Value], files: &'a [Value]) -> Option<&'a Value> {
        match self {
            Self::Track(i) | Self::Unavailable(i) => tracks.get(i),
            Self::File(i) => files.get(i),
        }
    }
}

fn digest(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
struct Access<'a> {
    by_digest: HashMap<&'a str, usize>,
    own: HashSet<&'a str>,
}
impl<'a> Access<'a> {
    fn new(files: &'a [Value], copies: &'a [Value]) -> Self {
        let by_digest = files
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                let path = f["file"].as_str()?;
                let hash = f["digest"].as_str()?;
                (!path.is_empty() && !path.starts_with("cloud-") && digest(hash))
                    .then_some((hash, i))
            })
            .collect();
        let own = copies
            .iter()
            .filter(|v| v["localOnly"] != true)
            .filter_map(|v| v.as_str().or_else(|| v["id"].as_str()))
            .filter(|id| digest(id))
            .collect();
        Self { by_digest, own }
    }
    fn entry(&self, i: usize, t: &Value) -> Entry {
        let Some(id) = string(&t["file"]).strip_prefix("cloud-") else {
            return Entry::Track(i);
        };
        if let Some(&j) = self.by_digest.get(id) {
            Entry::File(j)
        } else if self.own.contains(id) {
            Entry::Track(i)
        } else {
            Entry::Unavailable(i)
        }
    }
}

pub(super) fn missing_for_share<'a>(
    tracks: impl Iterator<Item = &'a Value>,
    files: &[Value],
) -> usize {
    let mut access = None;
    tracks
        .filter(|track| {
            string(&track["file"]).starts_with("cloud-")
                && !access
                    .get_or_insert_with(|| Access::new(files, &[]))
                    .entry(0, track)
                    .playable()
        })
        .count()
}

#[derive(Default)]
pub(super) struct Table {
    pub source: String,
    pub version: String,
    pub total: usize,
    pub unavailable: usize,
    pub shown: Vec<Entry>,
    pub playable: usize,
    pub active_key: String,
    pub active: Option<usize>,
    indexed: Vec<Entry>,
    filter: String,
    pub cursor: usize,
}
impl Table {
    pub fn build(tracks: &[Value], files: &[Value], copies: &[Value], shared: bool) -> Self {
        let mut table = Self {
            total: tracks.len(),
            ..Self::default()
        };
        if shared
            && tracks
                .iter()
                .any(|t| string(&t["file"]).starts_with("cloud-"))
        {
            let access = Access::new(files, copies);
            table.shown = tracks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let entry = access.entry(i, t);
                    table.unavailable += usize::from(!entry.playable());
                    entry
                })
                .collect();
        } else {
            table.shown = (0..tracks.len()).map(Entry::Track).collect();
        }
        table.playable = table.total - table.unavailable;
        table
    }

    /// Keep a positional index across keystrokes, never a second copy of the
    /// media rows. Clearing or replacing a query aborts the old scan instantly.
    pub fn filter(&mut self, text: &str) {
        self.active_key.clear();
        self.active = None;
        self.filter = text.trim().to_lowercase();
        self.cursor = 0;
        if self.filter.is_empty() {
            if !self.indexed.is_empty() {
                self.shown = std::mem::take(&mut self.indexed);
            }
            self.playable = self.total - self.unavailable;
        } else {
            if self.indexed.is_empty() {
                self.indexed = std::mem::take(&mut self.shown);
            }
            self.shown.clear();
            self.playable = 0;
        }
    }

    pub fn pending(&self) -> bool {
        self.cursor < self.indexed.len()
    }

    pub fn advance(
        &mut self,
        app: &Luma,
        tracks: &[Value],
        files: &[Value],
        deadline: std::time::Instant,
    ) {
        while let Some(&entry) = self.indexed.get(self.cursor) {
            self.cursor += 1;
            if let Some(t) = entry.get(tracks, files) {
                // Locked rows show the shared description. Other rows use
                // exactly the same personal metadata as the visible table.
                let resolved = entry.playable().then(|| app.resolve(t));
                let t = resolved.as_ref().unwrap_or(t);
                if ["title", "artist", "album", "genre"]
                    .into_iter()
                    .any(|key| string(&t[key]).to_lowercase().contains(&self.filter))
                {
                    self.shown.push(entry);
                    self.playable += usize::from(entry.playable());
                }
            }
            if self.cursor.is_multiple_of(64) && std::time::Instant::now() >= deadline {
                return;
            }
        }
    }

    pub fn playing(
        &self,
        tracks: &[Value],
        files: &[Value],
        queue: &[Value],
        index: usize,
    ) -> Option<usize> {
        let id = queue.get(index)?.get("id")?;
        if !id.is_string() && !id.is_number() {
            return None;
        }
        let mut occurrence = queue[..index].iter().filter(|t| t["id"] == *id).count();
        for (slot, &entry) in self.shown.iter().enumerate() {
            if entry.playable() && entry.get(tracks, files).is_some_and(|t| t["id"] == *id) {
                if occurrence == 0 {
                    return Some(slot);
                }
                occurrence -= 1;
            }
        }
        None
    }

    pub fn playable_rows(
        &self,
        tracks: &[Value],
        files: &[Value],
        selected: Option<usize>,
    ) -> (Vec<Value>, usize) {
        let mut result = Vec::with_capacity(self.playable);
        let mut start = 0;
        for (slot, &entry) in self.shown.iter().enumerate() {
            if entry.playable()
                && let Some(t) = entry.get(tracks, files)
            {
                if selected == Some(slot) {
                    start = result.len();
                }
                result.push(t.clone());
            }
        }
        (result, start)
    }
}

pub(super) fn inherited_cover(tracks: &[Value]) -> Value {
    tracks
        .iter()
        .find_map(|t| t["cover"].as_str().filter(|s| !s.is_empty()))
        .map(Value::from)
        .unwrap_or_default()
}

pub(super) fn new_list(title: &str, folder: &str, tracks: Vec<Value>) -> Value {
    let mut list = json!({
        "kind":"list","id":uuid::Uuid::new_v4().to_string(),"title":title.trim(),
        "shared":false,"pinned":false,"folder":folder,"created":crate::millis(),
        "cover":inherited_cover(&tracks)
    });
    list["tracks"] = Value::Array(tracks);
    list
}

pub(super) fn remove_slots(
    list: &mut Value,
    positions: &std::collections::BTreeSet<usize>,
) -> bool {
    let Some(tracks) = list["tracks"].as_array_mut() else {
        return false;
    };
    if positions.is_empty() || positions.last().is_some_and(|&i| i >= tracks.len()) {
        return false;
    }
    let mut sorted = positions.iter().copied().peekable();
    let mut i = 0;
    tracks.retain(|_| {
        let keep = sorted.next_if_eq(&i).is_none();
        i += 1;
        keep
    });
    true
}
