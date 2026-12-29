//! Favorite membership is indexed once, then patched on successful writes.
//! The favorites page borrows the source arrays whenever possible. A mixed
//! library stores only slot numbers, never a second copy of 100,000 songs.
use super::*;
use std::cmp::Reverse;
use std::collections::HashMap;

const SLICE: Duration = Duration::from_micros(1500);
const SMALL: usize = 96;
type Keys = HashSet<Box<str>>;

#[derive(Default)]
pub(super) struct Index {
    local: Members,
    remote: Members,
    incoming: Option<Incoming>,
    order: Order,
    build: Option<Arrange>,
    oldest: bool,
    pub(super) current: bool,
}
#[derive(Default)]
struct Members {
    keys: HashMap<Box<str>, usize>,
    slots: Vec<usize>,
    next: usize,
    count: usize,
    scanned: usize,
    unsorted: bool,
}
#[derive(Default, PartialEq)]
enum Order {
    #[default]
    Small,
    Local,
    Remote,
    Indexed,
    Building,
}
struct Incoming {
    rows: Vec<Value>,
    next: usize,
    unique: usize,
    members: Members,
}
#[derive(Default)]
struct Arrange {
    date: bool,
    position: usize,
    rows: Vec<(i64, i64)>,
    seen: Keys,
    sorting: Option<std::sync::mpsc::Receiver<Vec<Value>>>,
    published: Vec<Value>,
}

fn with_id<T>(row: &Value, f: impl FnOnce(&str) -> T) -> T {
    match &row["id"] {
        Value::String(id) => f(id),
        Value::Number(n) => f(&n.to_string()),
        _ => f(""),
    }
}

impl Members {
    fn write(&mut self, source: &mut Value, id: &str, track: &Value, add: bool) -> bool {
        let current = rows(source);
        let complete = self.count == current.len() && self.scanned == self.count;
        let serial = self.keys.get(id).copied();
        if !add && complete && serial.is_none() {
            return false;
        }
        let unique = complete && self.keys.len() == current.len();
        if !source.is_array() {
            *source = Value::Array(Vec::new());
        }
        let Some(items) = source.as_array_mut() else {
            return false;
        };
        let old_count = items.len();
        if unique {
            if let Some(serial) = serial {
                // Values never cross threads here. A dense numeric slot vector
                // avoids decoding and comparing thousands of JSON objects for
                // each removal from the middle of a large list.
                let position = self
                    .slots
                    .iter()
                    .position(|n| *n == serial)
                    .filter(|&i| items.get(i).is_some_and(|t| with_id(t, |key| key == id)))
                    .or_else(|| items.iter().position(|t| with_id(t, |key| key == id)));
                if let Some(i) = position {
                    items.remove(i);
                    self.slots.remove(i);
                }
                self.keys.remove(id);
            }
            if add {
                self.keys.insert(id.into(), self.next);
                self.slots.insert(0, self.next);
                self.next = self.next.wrapping_add(1);
            }
        } else {
            items.retain(|row| !with_id(row, |key| key == id));
        }
        if add {
            self.unsorted |= items.first().is_some_and(|first| {
                first["likedAt"].as_i64().unwrap_or_default()
                    > track["likedAt"].as_i64().unwrap_or_default()
            });
            items.insert(0, track.clone());
        }
        if unique {
            self.count = items.len();
            self.scanned = items.len();
        } else {
            *self = Self::default();
        }
        add || old_count != items.len()
    }
    fn has(&self, rows: &[Value], id: &str) -> bool {
        let start = if self.count == rows.len() {
            if self.keys.contains_key(id) {
                return true;
            }
            self.scanned
        } else {
            0
        };
        rows[start..].iter().any(|t| with_id(t, |s| s == id))
    }
    fn reserve(count: usize) -> Self {
        Self {
            count,
            keys: HashMap::with_capacity(count),
            slots: Vec::with_capacity(count),
            ..Self::default()
        }
    }
    fn add(&mut self, row: &Value) -> bool {
        let serial = self.next;
        let inserted = with_id(row, |id| {
            if id.is_empty() {
                return false;
            }
            if let std::collections::hash_map::Entry::Vacant(e) = self.keys.entry(id.into()) {
                e.insert(serial);
                return true;
            }
            false
        });
        if inserted {
            self.slots.push(serial);
            self.next += 1;
        }
        inserted
    }
    fn index(&mut self, rows: &[Value], start: Instant) -> bool {
        if self.count != rows.len() {
            *self = Self::reserve(rows.len());
        }
        while let Some(t) = rows.get(self.scanned) {
            if self.scanned > 0
                && rows[self.scanned - 1]["likedAt"]
                    .as_i64()
                    .unwrap_or_default()
                    < t["likedAt"].as_i64().unwrap_or_default()
            {
                self.unsorted = true;
            }
            self.add(t);
            self.scanned += 1;
            if self.scanned.is_multiple_of(128) && start.elapsed() >= SLICE {
                return false;
            }
        }
        true
    }
}

impl Arrange {
    fn sorted(mut entries: Vec<(i64, i64)>, sort: bool) -> Vec<Value> {
        if sort {
            entries.sort_by_key(|&(stamp, _)| Reverse(stamp));
        }
        entries
            .into_iter()
            .map(|(_, slot)| Value::from(slot))
            .collect()
    }
    fn step(
        &mut self,
        sources: (&[Value], &[Value]),
        members: (&Members, &Members),
        start: Instant,
        worker: &mut worker::Worker,
        ctx: &Context,
    ) -> bool {
        if let Some(receiver) = &self.sorting {
            match receiver.try_recv() {
                Ok(results) => {
                    self.published = results;
                    return true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => *self = Default::default(),
            }
        }
        let (remote, local) = sources;
        let (r_index, l_index) = members;
        // Negative slots reference Yandex, nonnegative ones reference local likes.
        while self.position < remote.len() + local.len() {
            let i = self.position;
            let (row, slot) = if i < remote.len() {
                (&remote[i], -(i as i64) - 1)
            } else {
                let j = i - remote.len();
                (&local[j], j as i64)
            };
            let unique = if slot < 0 && r_index.keys.len() == remote.len() {
                true
            } else {
                with_id(row, |id| {
                    !id.is_empty()
                        && (slot < 0 || !r_index.keys.contains_key(id))
                        && ((slot >= 0 && l_index.keys.len() == local.len())
                            || self.seen.insert(id.into()))
                })
            };
            if unique {
                let date = row["likedAt"].as_i64();
                if slot >= 0 && date.is_some() {
                    self.date = true;
                }
                self.rows.push((date.unwrap_or_default(), slot));
            }
            self.position += 1;
            if self.position.is_multiple_of(128) && start.elapsed() >= SLICE {
                return false;
            }
        }
        let entries = std::mem::take(&mut self.rows);
        let date = self.date;
        worker.retire(self.seen.len(), std::mem::take(&mut self.seen));
        if entries.len() <= 4096 {
            self.published = Self::sorted(entries, date);
            return true;
        }
        // The sort owns only integers. A new generation drops the receiver,
        // so an older job cannot replace the user's latest selection.
        let (tx, rx) = std::sync::mpsc::channel();
        self.sorting = Some(rx);
        let ctx = ctx.clone();
        worker.run(Box::new(move || {
            if tx.send(Self::sorted(entries, date)).is_ok() {
                ctx.request_repaint();
            }
        }));
        false
    }
}
impl Luma {
    pub(crate) fn catalog_liked(&self, t: &Value) -> bool {
        with_id(t, |id| {
            if id.is_empty() {
                return false;
            }
            if let Some(on) = self.temp["pendingLikes"][id].as_bool() {
                return on;
            }
            let fav = &self.catalog_state.favorites;
            fav.local.has(rows(&self.data["likes"]), id)
                || fav.remote.has(rows(&self.remote["favorites"]), id)
        })
    }

    pub(super) fn favorite_changed(&mut self, track: &Value, add: bool, provider: bool) {
        let key = id_of(track);
        let fav = &mut self.catalog_state.favorites;
        if provider {
            fav.remote
                .write(&mut self.remote["favorites"], &key, track, add);
        }
        let local =
            (!provider || !add) && fav.local.write(&mut self.data["likes"], &key, track, add);
        fav.build = None;
        if local {
            self.changed("likes");
        }
    }
    pub(super) fn start_incoming_favorites(&mut self, rows: Vec<Value>) {
        self.catalog_state.favorites.incoming = Some(Incoming {
            members: Members::reserve(rows.len()),
            rows,
            next: 0,
            unique: 0,
        });
        self.tick_favorites();
    }
    pub(super) fn cancel_incoming_favorites(&mut self) {
        if let Some(job) = self.catalog_state.favorites.incoming.take() {
            self.catalog_state.worker.retire(job.rows.len(), job);
        }
    }
    pub(super) fn tick_favorites(&mut self) {
        let start = Instant::now();
        if let Some(incoming) = self.catalog_state.favorites.incoming.as_mut() {
            while incoming.next < incoming.rows.len() {
                let n = incoming.next;
                if incoming.members.add(&incoming.rows[n]) {
                    if n != incoming.unique {
                        incoming.rows.swap(incoming.unique, n);
                    }
                    incoming.unique += 1;
                }
                incoming.next += 1;
                if incoming.next.is_multiple_of(128) && start.elapsed() >= SLICE {
                    self.context.request_repaint();
                    return;
                }
            }
            if let Some(mut job) = self.catalog_state.favorites.incoming.take() {
                job.rows.truncate(job.unique);
                job.members.count = job.unique;
                job.members.scanned = job.unique;
                let mut fresh = Value::Array(job.rows);
                for (row, add) in self.finish_favorites() {
                    job.members.write(&mut fresh, &id_of(&row), &row, add);
                }
                let old = std::mem::replace(&mut self.catalog_state.favorites.remote, job.members);
                let old_rows = std::mem::replace(&mut self.remote["favorites"], fresh);
                self.catalog_state
                    .worker
                    .retire(rows(&old_rows).len(), (old, old_rows));
                self.likes_changed();
            }
        }
        let fav = &mut self.catalog_state.favorites;
        let local = rows(&self.data["likes"]);
        let remote = rows(&self.remote["favorites"]);
        if !fav.local.index(local, start) || !fav.remote.index(remote, start) {
            self.context.request_repaint();
            return;
        }
        if let Some(job) = &mut fav.build {
            if remote.is_empty() && fav.local.keys.len() == local.len() && !fav.local.unsorted {
                fav.order = Order::Local;
                fav.build = None;
            } else if !job.step(
                (remote, local),
                (&fav.remote, &fav.local),
                start,
                &mut self.catalog_state.worker,
                &self.context,
            ) {
                if job.sorting.is_none() {
                    self.context.request_repaint();
                }
            } else {
                self.temp["likes"] = Value::Array(std::mem::take(&mut job.published));
                self.temp["filterKey"] = Value::Null;
                fav.build = None;
                fav.order = Order::Indexed;
            }
        }
    }

    pub(super) fn small_favorites(&self) -> bool {
        rows(&self.data["likes"]).len() + rows(&self.remote["favorites"]).len() <= SMALL
    }
    pub(crate) fn catalog_favorite_view(&mut self) {
        let oldest = self.settings()["oldestLikes"] == true;
        let local = rows(&self.data["likes"]);
        let remote = rows(&self.remote["favorites"]);
        self.temp["filterKey"] = Value::Null;
        let fav = &mut self.catalog_state.favorites;
        fav.current = true;
        fav.oldest = oldest;
        fav.build = None;
        self.temp["likes"] = Value::Null;
        if local.len() + remote.len() <= SMALL {
            fav.order = Order::Small;
            self.temp["likes"] = Value::Array(provider::merge_favorites(
                remote.to_vec(),
                local,
                &self.catalog_state.provider.pending,
                oldest,
            ));
        } else if local.is_empty() {
            fav.order = Order::Remote;
        } else if remote.is_empty()
            && fav.local.scanned == local.len()
            && fav.local.keys.len() == local.len()
            && !fav.local.unsorted
        {
            fav.order = Order::Local;
        } else {
            fav.order = Order::Building;
            fav.build = Some(Arrange {
                rows: Vec::with_capacity(local.len() + remote.len()),
                ..Default::default()
            });
            self.context.request_repaint();
        }
    }

    pub(crate) fn favorite_rows(&self) -> &Value {
        match self.catalog_state.favorites.order {
            Order::Remote => &self.remote["favorites"],
            Order::Local => &self.data["likes"],
            _ => &self.temp["likes"],
        }
    }
    pub(crate) fn favorites_busy(&self) -> bool {
        self.catalog_state.favorites.build.is_some()
            || self.catalog_state.favorites.incoming.is_some()
            || self.temp["retrieving"]["favorites"].is_string()
    }
    pub(super) fn arranging_favorites(&self) -> bool {
        self.catalog_state.favorites.build.is_some()
    }
    pub(crate) fn favorite_track(&self, index: usize) -> &Value {
        let fav = &self.catalog_state.favorites;
        let source = self.favorite_rows();
        let n = if fav.oldest && fav.order != Order::Small {
            let Some(i) = rows(source).len().checked_sub(index.saturating_add(1)) else {
                return &Value::Null;
            };
            i
        } else {
            index
        };
        if fav.order != Order::Indexed {
            return &source[n];
        }
        match source[n].as_i64() {
            Some(i) if i < 0 => {
                &self.remote["favorites"][i.unsigned_abs().saturating_sub(1) as usize]
            }
            Some(i) => &self.data["likes"][i as usize],
            _ => &Value::Null,
        }
    }
}

#[cfg(test)]
mod tests;
