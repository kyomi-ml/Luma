//! UI rows hold compact references into local, provider and extra results.
//! Combining large results and applying display tags are split across frames.
use super::*;
use rank::{Exact, Terms, Top};
use std::collections::HashSet;

const EXTRA: i64 = 1_i64 << 40;
const SUPPLEMENT: i64 = 2 * EXTRA;
const SLICE: Duration = Duration::from_micros(1700);

#[derive(Default)]
pub(super) struct Suggestions {
    pub(super) title: String,
    terms: Terms,
    pub(super) files: Top,
    pub(super) renamed: Top,
    pub(super) lists: Top,
    index: usize,
    named: usize,
    list: usize,
    pub(super) done: bool,
    pub(super) due: Option<Instant>,
    revision: u64,
}
impl Suggestions {
    pub(super) fn start(app: &Luma, text: &str, online: bool) -> Self {
        Self {
            terms: Terms::new(text),
            title: text.to_owned(),
            due: online.then(|| Instant::now() + Duration::from_millis(210)),
            revision: app.temp["catalogRevision"].as_u64().unwrap_or_default(),
            ..Default::default()
        }
    }
    pub(super) fn advance(&mut self, app: &Luma) {
        if self.title.is_empty() {
            return;
        }
        if self.revision != app.temp["catalogRevision"].as_u64().unwrap_or_default() {
            let due = self.due.take();
            *self = Self::start(app, &self.title, false);
            self.due = due;
        }
        if self.done || self.terms.is_empty() {
            self.done = true;
            return;
        }
        let files = rows(&app.data["files"]);
        let lists = rows(&app.data["lists"]);
        let since = Instant::now();
        for n in 0..4096 {
            if self.list < lists.len() {
                self.lists
                    .collect(&self.terms, self.list, &lists[self.list], 3);
                self.list += 1;
            } else if self.named < app.renamed_count() {
                if let Some(track) = app.renamed_source(self.named) {
                    let mut display = track.clone();
                    app.apply_track_appearance(&mut display);
                    self.renamed.collect(&self.terms, self.named, &display, 5);
                }
                self.named += 1;
            } else if self.index < files.len() {
                let item = &files[self.index];
                if has_tags(app, item) {
                    let mut t = item.clone();
                    app.file_display(&mut t);
                    self.files.collect(&self.terms, self.index, &t, 12);
                } else {
                    self.files.collect(&self.terms, self.index, item, 12);
                }
                self.index += 1;
            } else {
                self.done = true;
                break;
            }
            if n % 8 == 7 && since.elapsed() >= SLICE {
                break;
            }
        }
        if !self.done {
            app.context.request_repaint();
        }
    }
}
fn has_tags(app: &Luma, row: &Value) -> bool {
    let key = string(&row["file"]);
    !key.is_empty()
        && (app.data["fileTags"].get(key).is_some()
            || app.data["trackAppearance"]
                .get(string(&row["id"]))
                .is_some()
            || app.data["fileMatches"]["entries"].get(key).is_some())
}

pub(super) struct Scan {
    query: Exact,
    next: usize,
    edited: Option<Vec<usize>>,
    buckets: Vec<Vec<usize>>,
    ranked_rows: Vec<Value>,
    digest: HashSet<String>,
    copy: usize,
    extras: Vec<Value>,
    named: usize,
    copy_start: usize,
    matching: bool,
    seen: HashSet<usize>,
}
impl Scan {
    fn new(query: Exact, edited: Option<Vec<usize>>, ranked_rows: Vec<Value>) -> Self {
        Self {
            query,
            next: 0,
            edited,
            buckets: Vec::new(),
            ranked_rows,
            digest: HashSet::new(),
            copy: 0,
            extras: Vec::new(),
            named: 0,
            copy_start: 0,
            matching: true,
            seen: HashSet::new(),
        }
    }
    fn advance(&mut self, app: &Luma) -> bool {
        let files = rows(&app.data["files"]);
        let since = Instant::now();
        let copies = rows(&app.remote["copies"]);
        for k in 0..4096 {
            if self.matching {
                let next = if let Some(edits) = &self.edited {
                    edits.get(self.next).copied().or_else(|| {
                        self.ranked_rows
                            .get(self.next.saturating_sub(edits.len()))
                            .and_then(Value::as_u64)
                            .map(|n| n as usize)
                    })
                } else {
                    (self.next < files.len()).then_some(self.next)
                };
                if let Some(i) = next {
                    self.next += 1;
                    if let Some(row) = files.get(i)
                        && (self.edited.is_none() || self.seen.insert(i))
                    {
                        let score = if has_tags(app, row) {
                            let mut display = row.clone();
                            app.file_display(&mut display);
                            self.query.rank(&display)
                        } else {
                            self.query.rank(row)
                        };
                        if let Some(rank) = score {
                            if self.buckets.len() <= rank {
                                self.buckets.resize_with(rank + 1, Vec::new);
                            }
                            self.buckets[rank].push(i);
                        }
                    }
                } else {
                    self.matching = false;
                    self.ranked_rows.clear();
                    self.seen.clear();
                }
            } else if self.named < app.renamed_count() {
                if let Some(track) = app.renamed_source(self.named) {
                    let mut display = track.clone();
                    app.apply_track_appearance(&mut display);
                    if self.query.rank(&display).is_some() {
                        // Keep a compact profile reference, not a second catalog.
                        self.extras.push(Value::String(id_of(track)));
                    }
                }
                self.named += 1;
            } else if copies.is_empty() {
                return true;
            } else if let Some(row) = files.get(self.copy_start) {
                if let Some(digest) = row["digest"].as_str().filter(|s| s.len() == 64) {
                    self.digest.insert(digest.to_owned());
                }
                self.copy_start += 1;
            } else if let Some(copy) = copies.get(self.copy) {
                if let Some(mut track) = app.file_private_copy(copy)
                    && self.digest.insert(string(&track["digest"]).to_owned())
                {
                    app.apply_track_appearance(&mut track);
                    if self.query.rank(&track).is_some() {
                        Luma::strip_track_appearance(&mut track);
                        self.extras.push(track);
                    }
                }
                self.copy += 1;
            } else {
                return true;
            }
            if k % 16 == 15 && since.elapsed() >= SLICE {
                break;
            }
        }
        false
    }
    fn finish(mut self) -> (Value, Value) {
        if self.edited.is_some() {
            for bucket in &mut self.buckets {
                bucket.sort_unstable();
            }
        }
        let count = self.buckets.iter().map(Vec::len).sum();
        let mut ordered = Vec::with_capacity(count);
        for bucket in self.buckets {
            ordered.extend(bucket.into_iter().map(Value::from));
        }
        (Value::Array(ordered), Value::Array(self.extras))
    }
}

#[derive(Default)]
pub(super) struct Merge {
    cursor: usize,
    entries: Vec<Value>,
    known: HashSet<String>,
}
impl Merge {
    fn add(&mut self, t: &Value, index: i64) {
        let key = id_of(t);
        if !key.is_empty() && self.known.insert(key) {
            self.entries.push(Value::from(index));
        }
    }
    fn advance(&mut self, app: &Luma) -> bool {
        let local = rows(&app.remote["local"]);
        let copies = rows(&app.temp["searchCopies"]);
        let remote = rows(&app.remote["search"]["tracks"]);
        let supplemental = rows(&app.temp["searchExtras"]["tracks"]);
        let n = (local.len() + copies.len()).max(remote.len());
        let since = Instant::now();
        for k in 0..8192 {
            let i = self.cursor;
            if i >= n {
                let Some(id) = supplemental.get(i - n) else {
                    return true;
                };
                if let Some(row) = app.remote["versions"]["tracks"].get(string(id)) {
                    self.add(row, SUPPLEMENT + (i - n) as i64);
                }
            } else if let Some(id) = local.get(i).and_then(Value::as_u64) {
                if let Some(t) = rows(&app.data["files"]).get(id as usize) {
                    self.add(t, id as i64);
                }
            } else if i >= local.len()
                && let Some(t) = copies.get(i - local.len())
            {
                self.add(app.search_extra_track(t), EXTRA + (i - local.len()) as i64);
            }
            if let Some(t) = remote.get(i) {
                self.add(t, -1 - i as i64);
            }
            self.cursor += 1;
            if k % 64 == 63 && since.elapsed() >= SLICE {
                break;
            }
        }
        false
    }
}

impl Luma {
    pub(super) fn local_cancel(&mut self) {
        if let Some(ticket) = self.search_state.sqlite.take() {
            self.fire("searchLocal", json!([{"cancel":ticket}]));
        }
        self.search_state.scan = None;
        self.search_state.merge = None;
        self.temp["localBusy"] = json!(false);
    }
    pub(super) fn local_lookup_start(&mut self) {
        self.local_cancel();
        let Some(active) = self.search_state.full.as_ref() else {
            return;
        };
        let matcher = Exact::new(&active.text);
        let id = self.channel.next + 1;
        self.temp["localBusy"] = json!(true);
        self.temp["localSearchError"] = Value::Null;
        if rows(&self.data["files"]).len() >= 1500
            && let Some(request) = matcher.sqlite_request(id)
        {
            self.search_state.sqlite = Some(id);
            self.call("searchLocal", json!([request]), move |app, response| {
                if app.search_state.sqlite != Some(id) {
                    return;
                }
                app.search_state.sqlite = None;
                match response {
                    Ok(Value::Array(hits)) => {
                        let edited: Vec<_> = app.file_edited_indices().collect();
                        if edited.is_empty()
                            && rows(&app.remote["copies"]).is_empty()
                            && app.renamed_count() == 0
                        {
                            app.remote["local"] = Value::Array(hits);
                            app.temp["localBusy"] = json!(false);
                            app.rebuild_matches();
                        } else {
                            app.search_state.scan = Some(Scan::new(matcher, Some(edited), hits));
                        }
                    }
                    _ => {
                        app.temp["localSearchError"] = json!(say(
                            "Индекс недоступен. Ищу по файлам.",
                            "Index unavailable. Searching file tags."
                        ));
                        app.search_state.scan = Some(Scan::new(matcher, None, vec![]));
                    }
                }
            });
        } else {
            self.search_state.scan = Some(Scan::new(matcher, None, vec![]));
        }
        self.advance_search_local();
    }
    pub(super) fn advance_search_local(&mut self) {
        if let Some(mut work) = self.search_state.scan.take() {
            if work.advance(self) {
                (self.remote["local"], self.temp["searchCopies"]) = work.finish();
                self.temp["localBusy"] = json!(false);
                self.temp["localSearchError"] = Value::Null;
                self.rebuild_matches();
            } else {
                self.search_state.scan = Some(work);
                self.context.request_repaint();
            }
        } else if self.search_state.merge.is_some() {
            self.advance_merge();
        }
    }
    pub(super) fn rebuild_matches(&mut self) {
        self.search_state.merge = Some(Merge::default());
        self.advance_merge();
    }
    fn advance_merge(&mut self) {
        let Some(mut merge) = self.search_state.merge.take() else {
            return;
        };
        if merge.advance(self) {
            self.temp["searchResults"] = Value::Array(merge.entries);
            self.temp["filterKey"] = Value::Null;
        } else {
            self.search_state.merge = Some(merge);
            self.context.request_repaint();
        }
    }

    fn search_extra_track<'a>(&'a self, row: &'a Value) -> &'a Value {
        if let Some(id) = row.as_str() {
            &self.data["trackAppearance"][id]["track"]
        } else {
            row
        }
    }

    pub fn search_track(&self, index: usize) -> &Value {
        match self.temp["searchResults"][index].as_i64() {
            Some(i) if i >= SUPPLEMENT => {
                let id = &self.temp["searchExtras"]["tracks"][(i - SUPPLEMENT) as usize];
                &self.remote["versions"]["tracks"][string(id)]
            }
            Some(i) if i >= EXTRA => {
                self.search_extra_track(&self.temp["searchCopies"][(i - EXTRA) as usize])
            }
            Some(i) if i >= 0 => &self.data["files"][i as usize],
            Some(i) => {
                &self.remote["search"]["tracks"][i.unsigned_abs().saturating_sub(1) as usize]
            }
            _ => &Value::Null,
        }
    }
}
