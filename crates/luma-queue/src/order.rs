//! An occurrence identifies a slot in the list, even when its song appears
//! elsewhere. Checkpoints retain the v1 signature and permutation used in 3.4.
use crate::truth;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque, hash_map::RandomState};
use std::hash::BuildHasher;

const HISTORY_LIMIT: usize = 1024;
const ABSENT: u32 = u32::MAX;

fn seed() -> u32 {
    // Playback order only. The seed is deliberately recorded in checkpoints.
    (RandomState::new().hash_one("Luma playback order") as u32).max(1)
}

pub(crate) fn draw(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

fn permutation(n: usize, mut state: u32) -> Vec<u32> {
    let mut list = Vec::with_capacity(n);
    for i in 0..n {
        let at = draw(&mut state) as usize % (i + 1);
        list.push(i as u32);
        list.swap(i, at);
    }
    list
}

#[derive(Clone, Copy)]
struct Key {
    end: usize,
    manual: bool,
    automatic: bool,
    valid: bool,
}

/// One packed UTF-8 string stores only id|file|. Avoid retaining songs, URLs,
/// nested metadata, artwork or one heap allocation per row.
#[derive(Clone, Default)]
struct Keys {
    data: String,
    info: Vec<Key>,
    stamp: i32,
}
impl Keys {
    fn with_capacity(len: usize) -> Self {
        Self {
            data: String::with_capacity(len * 12),
            info: Vec::with_capacity(len),
            stamp: 0,
        }
    }
    fn capture(rows: &[Value]) -> Self {
        let mut keys = Self::with_capacity(rows.len());
        keys.append(rows);
        keys
    }

    fn append(&mut self, rows: &[Value]) {
        let start = self.data.len();
        for track in rows {
            match track.get("id") {
                Some(Value::String(id)) => self.data.push_str(id),
                Some(Value::Number(id)) => {
                    self.data.push_str(&id.as_f64().unwrap_or(0.).to_string())
                }
                Some(id) => self.data.push_str(&id.to_string()),
                None => self.data.push_str("undefined"),
            }
            self.data.push('|');
            if let Some(file) = track["file"].as_str() {
                self.data.push_str(file);
            }
            self.data.push('|');
            self.info.push(Key {
                end: self.data.len(),
                manual: truth(&track["queuedByHand"]),
                automatic: truth(&track["suggestion"]),
                valid: truth(track),
            });
        }
        self.add_stamp(start);
    }

    fn add_stamp(&mut self, start: usize) {
        // JavaScript's charCodeAt consumes UTF-16 code units, not UTF-8 bytes.
        let data = &self.data[start..];
        self.stamp = if data.is_ascii() {
            data.bytes().fold(self.stamp, |stamp, c| {
                stamp.wrapping_mul(31).wrapping_add(i32::from(c))
            })
        } else {
            data.encode_utf16().fold(self.stamp, |stamp, c| {
                stamp.wrapping_mul(31).wrapping_add(i32::from(c))
            })
        };
    }

    fn key(&self, i: usize) -> &str {
        let start = if i == 0 { 0 } else { self.info[i - 1].end };
        &self.data[start..self.info[i].end]
    }

    fn keep(&self, indices: &[usize]) -> Self {
        let mut keys = Self::with_capacity(indices.len());
        for &index in indices {
            keys.data.push_str(self.key(index));
            keys.info.push(Key {
                end: keys.data.len(),
                ..self.info[index]
            });
        }
        keys.add_stamp(0);
        keys
    }

    fn prior(&self, slot: usize, next: &Self, active: usize) -> Vec<u32> {
        // Match identical duplicate keys in order while reserving the active
        // occurrence first. Explicit drag maps always take precedence.
        let protected = slot < self.info.len()
            && active < next.info.len()
            && self.key(slot) == next.key(active);
        let mut heads = HashMap::with_capacity(self.info.len());
        let mut older = vec![ABSENT; self.info.len()];
        for i in (0..self.info.len()).rev() {
            if i == slot && protected {
                continue;
            }
            older[i] = heads.insert(self.key(i), i as u32).unwrap_or(ABSENT);
        }
        (0..next.info.len())
            .map(|i| {
                if protected && i == active {
                    return slot as u32;
                }
                let Some(head) = heads.get_mut(next.key(i)) else {
                    return ABSENT;
                };
                let before = *head;
                if before != ABSENT {
                    *head = older[before as usize];
                }
                before
            })
            .collect()
    }
}

#[derive(Default, Clone)]
struct Bits(Vec<u32>);
impl Bits {
    fn new(n: usize) -> Self {
        Self(vec![0; n.div_ceil(32)])
    }
    fn has(&self, i: usize) -> bool {
        self.0.get(i / 32).is_some_and(|v| v & (1 << (i % 32)) != 0)
    }
    fn set(&mut self, i: usize, enabled: bool) {
        if let Some(word) = self.0.get_mut(i / 32) {
            let bit = 1 << (i % 32);
            if enabled {
                *word |= bit;
            } else {
                *word &= !bit;
            }
        }
    }
    fn load(v: &Value, count: usize) -> Option<Self> {
        let words = v.as_array()?;
        if words.len() != count.div_ceil(32) {
            return None;
        }
        words
            .iter()
            .map(u32_value)
            .collect::<Option<Vec<_>>>()
            .map(Self)
    }
}

fn u32_value(v: &Value) -> Option<u32> {
    v.as_u64()?.try_into().ok()
}

fn history(v: &Value, n: usize) -> Option<VecDeque<usize>> {
    let rows = v.as_array()?;
    if rows.len() > HISTORY_LIMIT {
        return None;
    }
    rows.iter()
        .map(|v| {
            let i = u32_value(v)? as usize;
            (i < n).then_some(i)
        })
        .collect()
}

fn push(path: &mut VecDeque<usize>, i: usize) {
    if path.len() == HISTORY_LIMIT {
        path.pop_front();
    }
    path.push_back(i);
}

fn id_runs(ids: &[u32]) -> Vec<u32> {
    let mut runs = Vec::new();
    let mut i = 0;
    while i < ids.len() {
        let start = i;
        i += 1;
        while i < ids.len() && ids[i - 1].checked_add(1) == Some(ids[i]) {
            i += 1;
        }
        runs.push(ids[start]);
        runs.push((i - start) as u32);
    }
    runs
}

fn restore_ids(v: &Value, n: usize) -> Option<(Vec<u32>, u32)> {
    let next = u32_value(&v["nextId"])?;
    if next < n as u32 || next > u32::MAX - n as u32 {
        return None;
    }
    let runs = v["ids"].as_array()?;
    if runs.len() > 2 * n || runs.len() % 2 != 0 {
        return None;
    }
    let mut ids = Vec::with_capacity(n);
    for pair in runs.chunks_exact(2) {
        let start = u32_value(&pair[0])?;
        let size = u32_value(&pair[1])?;
        let end = start.checked_add(size)?;
        if size == 0 || end > next || size as usize > n - ids.len() {
            return None;
        }
        ids.extend(start..end);
    }
    if ids.len() != n || (runs.len() > 2 && ids.iter().copied().collect::<HashSet<_>>().len() != n)
    {
        return None;
    }
    Some((ids, next))
}

#[derive(Clone)]
struct Rollover {
    seed: u32,
    bag: Vec<u32>,
    selected: Option<usize>,
}

/// Navigation state without a second copy of the metadata array.
#[derive(Clone)]
pub struct QueueOrder {
    keys: Keys,
    slot: usize,
    shuffle: bool,
    revision: u64,
    next_id: u32,
    seed: u32,
    heard: bool,
    wave: bool,
    past: VecDeque<usize>,
    forward: VecDeque<usize>,
    seen: Bits,
    priority: Bits,
    cursor: usize,
    next_manual: usize,
    ids: Vec<u32>,
    bag: Vec<u32>,
    rollover: Option<Rollover>,
}

impl Default for QueueOrder {
    fn default() -> Self {
        Self::new(&[], 0, false, &Value::Null)
    }
}

impl QueueOrder {
    pub fn new(rows: &[Value], slot: usize, shuffle: bool, saved: &Value) -> Self {
        Self::from_keys(Keys::capture(rows), slot, shuffle, saved)
    }

    /// Build a queue from borrowed rows on a worker. Cancellation is checked
    /// before allocation, after every 512 rows and before returning a result.
    pub fn new_cancellable(
        rows: &[Value],
        slot: usize,
        shuffle: bool,
        saved: &Value,
        active: impl Fn() -> bool,
    ) -> Option<Self> {
        if !active() {
            return None;
        }
        let mut keys = Keys::with_capacity(rows.len());
        for part in rows.chunks(512) {
            keys.append(part);
            if !active() {
                return None;
            }
        }
        let order = Self::from_keys(keys, slot, shuffle, saved);
        active().then_some(order)
    }

    fn from_keys(keys: Keys, slot: usize, shuffle: bool, saved: &Value) -> Self {
        let mut order = Self::fresh(keys, slot, shuffle, seed());
        if slot < order.len() {
            let _ = order.restore(saved);
        }
        order.seen.set(order.slot, true);
        order.priority.set(order.slot, false);
        order
    }

    fn fresh(keys: Keys, slot: usize, shuffle: bool, seed: u32) -> Self {
        let n = keys.info.len();
        let slot = slot.min(n.saturating_sub(1));
        Self {
            keys,
            slot,
            shuffle,
            revision: 0,
            next_id: n as u32,
            seed,
            heard: true,
            wave: false,
            past: VecDeque::new(),
            forward: VecDeque::new(),
            seen: Bits::new(n),
            priority: Bits::new(n),
            cursor: 0,
            next_manual: 0,
            ids: (0..n as u32).collect(),
            bag: Vec::new(),
            rollover: None,
        }
    }

    fn restore(&mut self, v: &Value) -> Option<()> {
        let n = self.len();
        if v["v"] != 1
            || v["length"] != n
            || v["stamp"] != self.keys.stamp
            || v["slot"] != self.slot
            || v["shuffle"] != self.shuffle
        {
            return None;
        }
        // Validate every field first, then replace the entire state together.
        let seed = u32_value(&v["seed"]).filter(|n| *n != 0)?;
        let past = history(&v["past"], n)?;
        let forward = history(&v["forward"], n)?;
        let seen = Bits::load(&v["seen"], n)?;
        let priority = Bits::load(&v["priority"], n)?;
        let (ids, next_id) = restore_ids(v, n)?;
        self.seed = seed;
        self.past = past;
        self.forward = forward;
        self.seen = seen;
        self.priority = priority;
        self.ids = ids;
        self.next_id = next_id;
        self.heard = v["heard"] != false;
        self.wave = v["wave"] == true;
        Some(())
    }

    pub fn snapshot(&self, wave: bool) -> Value {
        json!({
            "v":1,"stamp":self.keys.stamp,"length":self.len(),"slot":self.slot,
            "ids":id_runs(&self.ids),"nextId":self.next_id,"shuffle":self.shuffle,
            "seed":self.seed,"wave":wave,"seen":self.seen.0,"priority":self.priority.0,
            "past":self.past,"forward":self.forward,"heard":self.heard,
        })
    }

    pub fn slot(&self) -> Option<usize> {
        (!self.is_empty()).then_some(self.slot)
    }
    pub fn ids(&self) -> &[u32] {
        &self.ids
    }
    pub fn occurrence(&self) -> Option<u32> {
        self.ids.get(self.slot).copied()
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
    pub fn is_shuffle(&self) -> bool {
        self.shuffle
    }
    pub fn heard(&self) -> bool {
        self.heard
    }
    pub fn set_heard(&mut self, heard: bool) {
        self.heard = heard;
    }
    pub fn wave(&self) -> bool {
        self.wave
    }

    pub fn set_shuffle(&mut self, enabled: bool) {
        if self.shuffle == enabled {
            return;
        }
        self.shuffle = enabled;
        self.past.clear();
        self.forward.clear();
        self.seen.0.fill(0);
        self.seen.set(self.slot, true);
        self.seed = seed();
        self.bag = Vec::new();
        self.rollover = None;
        self.cursor = 0;
        self.revision += 1;
    }

    pub fn prioritize(&mut self, index: usize, enabled: bool) {
        if index == self.slot || !self.keys.info.get(index).is_some_and(|k| k.valid) {
            return;
        }
        self.priority.set(index, enabled);
        if enabled {
            self.forward.clear();
        }
        self.next_manual = self.next_manual.min(index);
        self.revision += 1;
    }

    pub fn previous(&self) -> Option<usize> {
        if self.is_empty() {
            return None;
        }
        if self.shuffle {
            self.past.back().copied()
        } else {
            Some(self.slot.checked_sub(1).unwrap_or(self.len() - 1))
        }
    }

    /// Preview only. Calling this twice gives the same answer until select,
    /// priority, eligibility or the list changes. Repeat modes 0/1/2 mean
    /// disabled, whole queue and one entry respectively.
    pub fn next(
        &mut self,
        repeat: u8,
        automatic: bool,
        mut eligible: impl FnMut(usize) -> bool,
    ) -> Option<usize> {
        let n = self.len();
        if n == 0 {
            return None;
        }
        while self.next_manual < n && !self.priority.has(self.next_manual) {
            self.next_manual += 1;
        }
        if let Some(&next) = self.forward.back() {
            return Some(next);
        }
        if self.next_manual < n {
            return Some(self.next_manual);
        }
        if repeat == 2 && automatic {
            return Some(self.slot);
        }
        let mut allow = |i: usize| self.keys.info[i].manual || eligible(i);
        if !self.shuffle {
            if let Some(next) = (self.slot + 1..n).find(|&i| allow(i)) {
                return Some(next);
            }
            return if repeat == 1 {
                (0..=self.slot).find(|&i| allow(i))
            } else {
                None
            };
        }
        if self.bag.is_empty() {
            self.bag = permutation(n, self.seed);
        }
        while self.cursor < n && self.seen.has(self.bag[self.cursor] as usize) {
            self.cursor += 1;
        }
        for &index in &self.bag[self.cursor..] {
            let i = index as usize;
            if !self.seen.has(i) && allow(i) {
                return Some(i);
            }
        }
        if repeat != 1 {
            return None;
        }
        let next_seed = self.seed.wrapping_add(0x9e3779b9).max(1);
        let rollover = self.rollover.get_or_insert_with(|| Rollover {
            seed: next_seed,
            bag: permutation(n, next_seed),
            selected: None,
        });
        rollover.selected = rollover
            .bag
            .iter()
            .map(|&i| i as usize)
            .find(|&i| (i != self.slot || n == 1) && allow(i));
        rollover.selected
    }

    /// Preview the entry after the one just returned by `next`. Do not clone
    /// a large queue or commit a new shuffle cycle until it is actually heard.
    /// The caller can exclude additional recordings (e.g. the next wave item).
    pub fn after_next(
        &self,
        first: usize,
        repeat: u8,
        mut eligible: impl FnMut(usize) -> bool,
    ) -> Option<usize> {
        let n = self.len();
        if first >= n || !self.keys.info[first].valid {
            return None;
        }
        if self.shuffle
            && first != self.slot
            && self.forward.back() == Some(&first)
            && let Some(&next) = self.forward.iter().rev().nth(1)
        {
            return Some(next);
        }
        if let Some(i) = (self.next_manual..n).find(|&i| i != first && self.priority.has(i)) {
            return Some(i);
        }
        if repeat == 2 {
            return Some(first);
        }
        let mut allow = |i: usize| self.keys.info[i].manual || eligible(i);
        if !self.shuffle {
            return (first + 1..n)
                .chain(0..if repeat == 1 { first + 1 } else { 0 })
                .find(|&i| allow(i));
        }
        // A pending rollover consumes the first item of a *fresh* bag.
        let rollover = self.rollover.as_ref().filter(|r| r.selected == Some(first));
        let new_bag;
        let current = if let Some(r) = rollover {
            &r.bag[..]
        } else if self.bag.is_empty() {
            // `next` can return a manual priority slot before the first shuffle.
            new_bag = permutation(n, self.seed);
            &new_bag[..]
        } else {
            &self.bag[self.cursor..]
        };
        let pending = current
            .iter()
            .map(|&i| i as usize)
            .find(|&i| i != first && (rollover.is_some() || !self.seen.has(i)) && allow(i));
        if pending.is_some() || repeat != 1 {
            return pending;
        }
        let seed = rollover.map_or(self.seed, |r| r.seed);
        permutation(n, seed.wrapping_add(0x9e3779b9).max(1))
            .into_iter()
            .map(|i| i as usize)
            .find(|&i| (i != first || n == 1) && allow(i))
    }

    /// Reserve immediately. A pending attempt only enters Back/Forward
    /// history after the player signals successful playback via set_heard.
    pub fn select(&mut self, index: usize, direction: &str, pending: bool) {
        if !self.keys.info.get(index).is_some_and(|k| k.valid) {
            return;
        }
        if let Some(next) = self.rollover.take()
            && direction == "next"
            && next.selected == Some(index)
        {
            self.seed = next.seed;
            self.bag = next.bag;
            self.cursor = 0;
            self.seen.0.fill(0);
        }
        if self.shuffle && self.slot != index {
            if direction == "back" && self.past.back() == Some(&index) {
                self.past.pop_back();
                if self.heard {
                    push(&mut self.forward, self.slot);
                }
            } else {
                if self.heard {
                    push(&mut self.past, self.slot);
                }
                if direction == "next" && self.forward.back() == Some(&index) {
                    self.forward.pop_back();
                } else {
                    self.forward.clear();
                }
            }
        }
        if !self.shuffle && matches!(direction, "select" | "jump") {
            // A direct jump skips earlier Play Next occurrences, even if a
            // later entry has the same recording ID.
            for skipped in self.next_manual..index {
                self.priority.set(skipped, false);
            }
            self.next_manual = self.next_manual.max(index);
        }
        self.heard = !pending || (self.heard && self.slot == index);
        self.slot = index;
        self.seen.set(index, true);
        self.priority.set(index, false);
        self.revision += 1;
    }

    /// Source maps new positions to their old indices. None in that map
    /// allocates a fresh occurrence. With no map, fall back to stable keys.
    pub fn rebase(&mut self, rows: &[Value], slot: usize, source: Option<&[Option<usize>]>) {
        let next = Keys::capture(rows);
        if let Some(source) = source {
            self.rebuild(next, slot, |i| source.get(i).copied().flatten());
        } else {
            let prior = self.keys.prior(self.slot, &next, slot);
            self.rebuild(next, slot, |i| {
                (prior[i] != ABSENT).then_some(prior[i] as usize)
            });
        }
    }

    fn rebuild(&mut self, keys: Keys, slot: usize, source: impl Fn(usize) -> Option<usize>) {
        let mut next = Self::fresh(keys, slot, self.shuffle, self.seed);
        next.wave = self.wave;
        next.revision = self.revision + 1;
        next.seen.set(next.slot, true);
        let mut moved = vec![ABSENT; self.len()];
        let compact = self.next_id > u32::MAX - next.len() as u32;
        if !compact {
            next.next_id = self.next_id;
        }
        for i in 0..next.len() {
            let old = source(i)
                .filter(|&j| j < moved.len() && moved[j] == ABSENT && self.keys.info[j].valid);
            if let Some(j) = old {
                moved[j] = i as u32;
                if !compact {
                    next.ids[i] = self.ids[j];
                }
                if self.seen.has(j) {
                    next.seen.set(i, true);
                }
                if i != next.slot && self.priority.has(j) {
                    next.priority.set(i, true);
                }
            } else if !compact {
                next.ids[i] = next.next_id;
                next.next_id += 1;
            }
        }
        let path = |slots: &VecDeque<usize>| {
            slots
                .iter()
                .filter_map(|&i| {
                    let new = *moved.get(i)?;
                    (new != ABSENT).then_some(new as usize)
                })
                .collect()
        };
        next.past = path(&self.past);
        next.forward = path(&self.forward);
        next.heard = self.heard && moved.get(self.slot) == Some(&(next.slot as u32));
        *self = next;
    }

    /// Return the old indices retained by the new order. The caller should
    /// apply the same indices to the actual queue, without a second rebase.
    pub fn clear(&mut self, automatic_only: bool) -> Vec<usize> {
        let back: HashSet<_> = self.past.iter().copied().collect();
        let forward: HashSet<_> = self.forward.iter().copied().collect();
        let kept: Vec<_> = self
            .keys
            .info
            .iter()
            .enumerate()
            .filter_map(|(i, k)| {
                let past = if self.shuffle {
                    back.contains(&i) || (self.seen.has(i) && !forward.contains(&i))
                } else {
                    i < self.slot
                };
                (i == self.slot || past || (automatic_only && (!k.automatic || k.manual)))
                    .then_some(i)
            })
            .collect();
        if kept.len() != self.len() {
            let next = self.keys.keep(&kept);
            let slot = kept.binary_search(&self.slot).unwrap_or(0);
            self.rebuild(next, slot, |i| Some(kept[i]));
        }
        kept
    }
}
