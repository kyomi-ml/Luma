//! Borrow library sources by slot. Rebuilding the view must not copy a user's
//! entire collection or resolve a stale index against a new profile.
use super::*;
use std::borrow::Cow;

const SLICE: Duration = Duration::from_micros(1400);
const BUCKET: u64 = 1 << 62;

#[derive(Default)]
pub(super) struct Collections {
    source: Option<Source>,
    collecting: Option<Collect>,
    filter: Option<Filter>,
    playback: Option<Playback>,
}
struct Playback {
    page: String,
    target: String,
    epoch: u64,
    source: String,
    visible: usize,
    selected: usize,
    tracks: Vec<Value>,
    local: bool,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Device,
    Library,
}
#[derive(PartialEq, Eq)]
struct Source {
    kind: Kind,
    epoch: u64,
    files: usize,
    copies: usize,
    lists: usize,
    favorites: usize,
    revision: u64,
    likes: u64,
    oldest: bool,
    english: bool,
    owner: String,
}
#[derive(Default)]
struct Collect {
    phase: usize,
    next: usize,
    list: usize,
    seen: HashSet<Box<str>>,
    slots: Vec<Value>,
    copies: Vec<Value>,
}
#[derive(Default)]
struct Filter {
    signature: String,
    next: usize,
    matches: Vec<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    File(usize),
    Favorite(usize),
    Copy(usize),
    List(usize, usize),
}
impl Slot {
    /// This is a private in-memory index, not an external JSON number.
    fn encode(self) -> Value {
        Value::from(match self {
            Self::File(i) => i as u64,
            Self::Favorite(i) => BUCKET + i as u64,
            Self::Copy(i) => 2 * BUCKET + i as u64,
            Self::List(list, n) => 3 * BUCKET + ((list as u64) << 32) + n as u64,
        })
    }
    fn decode(value: &Value) -> Option<Self> {
        let id = value.as_u64()?;
        let n = id % BUCKET;
        Some(match id / BUCKET {
            0 => Self::File(n as usize),
            1 => Self::Favorite(n as usize),
            2 => Self::Copy(n as usize),
            _ => Self::List((n >> 32) as usize, (n as u32) as usize),
        })
    }
}

impl Collect {
    fn push(&mut self, row: &Value, slot: Slot) {
        let id = match &row["id"] {
            Value::String(s) => Cow::Borrowed(s.as_str()),
            Value::Number(n) => Cow::Owned(n.to_string()),
            _ => return,
        };
        if !id.is_empty() && self.seen.insert(id.as_ref().into()) {
            self.slots.push(slot.encode());
        }
    }
    fn step(&mut self, app: &Luma, source: &Source) -> bool {
        let start = Instant::now();
        for n in 0..8192 {
            match (source.kind, self.phase) {
                (Kind::Library, 0) if self.next < source.favorites => {
                    self.push(app.favorite_track(self.next), Slot::Favorite(self.next));
                    self.next += 1;
                }
                (Kind::Library, 1) if self.next < source.files => {
                    self.push(&app.data["files"][self.next], Slot::File(self.next));
                    self.next += 1;
                }
                (Kind::Library, 2) if self.list < source.lists => {
                    let tracks = rows(&app.data["lists"][self.list]["tracks"]);
                    if let Some(t) = tracks.get(self.next) {
                        self.push(t, Slot::List(self.list, self.next));
                        self.next += 1;
                    } else {
                        self.next = 0;
                        self.list += 1;
                    }
                }
                (Kind::Device, 0) if self.next < source.files => {
                    let row = &app.data["files"][self.next];
                    if let Some(digest) = row["digest"].as_str().filter(|s| s.len() == 64) {
                        self.seen.insert(digest.into());
                    }
                    self.slots.push(Slot::File(self.next).encode());
                    self.next += 1;
                }
                (Kind::Device, 1) if self.next < source.copies => {
                    let row = &app.remote["copies"][self.next];
                    if let Some(copy) = app.file_private_copy(row)
                        && self.seen.insert(string(&copy["digest"]).into())
                    {
                        self.slots.push(Slot::Copy(self.copies.len()).encode());
                        self.copies.push(copy);
                    }
                    self.next += 1;
                }
                (Kind::Device, 1) | (Kind::Library, 2) => return true,
                _ => {
                    self.phase += 1;
                    self.next = 0;
                }
            }
            if n % 128 == 127 && start.elapsed() >= SLICE {
                return false;
            }
        }
        false
    }
}

impl Luma {
    pub(super) fn cancel_table_playback(&mut self) -> bool {
        if let Some(job) = self.catalog_state.collections.playback.take() {
            self.catalog_state.worker.retire(job.tracks.len(), job);
            return true;
        }
        false
    }
    fn cancel_collection_index(&mut self) {
        if let Some(job) = self.catalog_state.collections.collecting.take() {
            self.catalog_state.worker.retire(job.seen.len(), job);
        }
    }
    fn source_kind(&self) -> Option<Kind> {
        match self.nav.page.as_str() {
            "library" if self.temp["libraryTab"] == "tracks" => Some(Kind::Library),
            "tools" if self.nav.target == "quality" => Some(Kind::Library),
            "files" if !rows(&self.remote["copies"]).is_empty() => Some(Kind::Device),
            _ => None,
        }
    }
    fn source_stamp(&self, kind: Kind) -> Source {
        Source {
            kind,
            epoch: self.epoch,
            files: rows(&self.data["files"]).len(),
            lists: rows(&self.data["lists"]).len(),
            copies: rows(&self.remote["copies"]).len(),
            favorites: rows(self.favorite_rows()).len(),
            revision: self.temp["catalogRevision"].as_u64().unwrap_or_default(),
            likes: self.catalog_state.provider.revision,
            oldest: self.settings()["oldestLikes"] == true,
            english: english(),
            owner: key(&self.remote["account"]["uid"]),
        }
    }
    pub(super) fn release_collections(&mut self) {
        if self
            .catalog_state
            .collections
            .playback
            .as_ref()
            .is_some_and(|job| {
                job.page != self.nav.page
                    || job.target != self.nav.target
                    || job.epoch != self.epoch
                    || job.source != self.playback_table_key(job.local)
            })
        {
            self.cancel_table_playback();
        }
        if self.source_kind().is_none() && self.catalog_state.collections.source.take().is_some() {
            self.cancel_collection_index();
            self.temp["librarySlots"] = Value::Null;
            self.temp["libraryCopies"] = Value::Null;
        }
        if self.nav.filter.is_empty() || self.temp["filterKey"].is_null() {
            self.catalog_state.collections.filter = None;
        }
    }
    pub(super) fn playback_table_key(&self, local: bool) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            local,
            self.temp["filterKey"],
            self.temp["catalogRevision"],
            self.temp["historyRevision"],
            self.temp["queueRevision"],
            self.temp["libraryTab"],
            self.temp["catalogSearchTab"],
            self.temp["queryId"],
            self.catalog_state.provider.revision,
            self.player.serial
        )
    }

    pub(crate) fn play_all_files(&mut self, selected: usize) {
        self.cancel_table_playback();
        let Some(files) = self.data.guard("files").and_then(|guard| guard.upgrade()) else {
            return;
        };
        self.start_catalog_queue(files, selected, None, true);
    }

    pub(crate) fn table_playback(&mut self, visible: usize, start: Option<usize>, local: bool) {
        if let Some(selected) = start.filter(|i| *i < visible) {
            self.cancel_catalog_queue();
            if (local
                || (self.nav.page == "files"
                    && !self.indexed_library()
                    && self.nav.filter.trim().is_empty()
                    && self.temp["filtered"].is_null()))
                && rows(&self.data["files"]).len() == visible
                && let Some(files) = self.data.guard("files").and_then(|guard| guard.upgrade())
            {
                self.start_catalog_queue(files, selected, Some(local), true);
                return;
            }
            self.catalog_state.collections.playback = Some(Playback {
                page: self.nav.page.clone(),
                target: self.nav.target.clone(),
                epoch: self.epoch,
                source: self.playback_table_key(local),
                visible,
                selected,
                tracks: Vec::with_capacity(visible),
                local,
            });
        }
        let Some(mut job) = self.catalog_state.collections.playback.take() else {
            return;
        };
        if job.page != self.nav.page
            || job.target != self.nav.target
            || job.epoch != self.epoch
            || job.source != self.playback_table_key(local)
            || job.visible != visible
        {
            self.catalog_state.worker.retire(job.tracks.len(), job);
            return;
        }
        let begin = Instant::now();
        while job.tracks.len() < visible {
            let slot = job.tracks.len();
            let track = if local {
                &self.data["files"][slot]
            } else {
                let i = self.temp["filtered"][slot].as_u64().unwrap_or(slot as u64) as usize;
                self.track_at(i)
            };
            if track["id"].is_null() {
                self.notice(say(
                    "Список изменился. Выберите трек ещё раз.",
                    "This list changed. Select the track again.",
                ));
                self.catalog_state.worker.retire(job.tracks.len(), job);
                return;
            }
            job.tracks.push(track.clone());
            if job.tracks.len().is_multiple_of(32) && begin.elapsed() >= SLICE {
                break;
            }
        }
        if job.tracks.len() == visible {
            self.start_catalog_queue(
                Value::Array(job.tracks).into(),
                job.selected,
                Some(local),
                false,
            );
        } else {
            self.catalog_state.collections.playback = Some(job);
            self.context.request_repaint();
        }
    }
    pub(crate) fn track_preparation(&mut self, ui: &mut Ui) {
        let progress = self
            .catalog_state
            .collections
            .playback
            .as_ref()
            .map(|job| (job.tracks.len(), job.visible))
            .or_else(|| self.queue_size_pending().map(|total| (total, total)));
        let Some((count, total)) = progress else {
            return;
        };
        let cancel = ui
            .horizontal_wrapped(|ui| {
                ui.spinner();
                message(
                    ui,
                    &format!(
                        "{} · {count} / {total}",
                        say("Готовлю очередь", "Preparing queue")
                    ),
                );
                pill(ui, "X", say("Отменить", "Cancel"), false)
            })
            .inner;
        if cancel {
            self.cancel_catalog_queue();
        }
    }
    pub(crate) fn table_collect(&mut self, ui: &mut Ui) -> bool {
        let Some(kind) = self.source_kind() else {
            return true;
        };
        if kind == Kind::Library && !self.catalog_state.favorites.current {
            self.catalog_favorite_view();
        }
        if kind == Kind::Library && self.arranging_favorites() {
            ui.spinner();
            return false;
        }
        let source = self.source_stamp(kind);
        if self.catalog_state.collections.source.as_ref() != Some(&source) {
            self.cancel_collection_index();
            let mut work = Collect::default();
            let reserve = source.files
                + if kind == Kind::Library {
                    source.favorites
                } else {
                    source.copies
                };
            work.slots.reserve_exact(reserve);
            work.seen.reserve(reserve);
            self.catalog_state.collections.source = Some(source);
            self.catalog_state.collections.collecting = Some(work);
            self.temp["librarySlots"] = Value::Null;
            self.temp["libraryCopies"] = Value::Null;
            self.temp["filterKey"] = Value::Null;
        }
        if let Some(mut work) = self.catalog_state.collections.collecting.take() {
            let Some(source) = self.catalog_state.collections.source.as_ref() else {
                return false;
            };
            if !work.step(self, source) {
                self.catalog_state.collections.collecting = Some(work);
                ui.horizontal(|ui| {
                    ui.spinner();
                    message(ui, say("Собираю медиатеку…", "Loading your library…"));
                });
                self.context.request_repaint();
                return false;
            }
            self.catalog_state.worker.retire(work.seen.len(), work.seen);
            self.temp["librarySlots"] = Value::Array(work.slots);
            self.temp["libraryCopies"] = Value::Array(work.copies);
        }
        true
    }
    pub(crate) fn indexed_library(&self) -> bool {
        self.source_kind().is_some()
    }
    pub(crate) fn library_track(&self, i: usize) -> &Value {
        match Slot::decode(&self.temp["librarySlots"][i]) {
            Some(Slot::File(n)) => &self.data["files"][n],
            Some(Slot::Copy(n)) => &self.temp["libraryCopies"][n],
            Some(Slot::Favorite(n)) => self.favorite_track(n),
            Some(Slot::List(l, n)) => &self.data["lists"][l]["tracks"][n],
            _ => &Value::Null,
        }
    }

    fn filter_match(&self, index: usize, query: &str) -> bool {
        let t = self.track_at(index);
        let id = string(&t["id"]);
        let file = string(&t["file"]);
        let needs_display = (!file.is_empty()
            && (!matches!(self.nav.page.as_str(), "files" | "search")
                || self.data["fileTags"].get(file).is_some()
                || self.data["fileMatches"]["entries"].get(file).is_some()))
            || self.data["edits"].get(id).is_some()
            || self.data["trackAppearance"].get(id).is_some()
            || self.data["choices"].get(id).is_some()
            || self.remote["versions"]["tracks"].get(id).is_some();
        let resolved;
        let item = if needs_display {
            resolved = self.resolve(t);
            &resolved
        } else {
            t
        };
        ["title", "artist", "album", "genre"]
            .into_iter()
            .any(|field| {
                let value = string(&item[field]);
                value.contains(query) || (!value.is_empty() && value.to_lowercase().contains(query))
            })
    }
    pub(crate) fn filter_tracks(&mut self, ui: &mut Ui, count: usize, query: &str) -> bool {
        let signature = format!(
            "{:?}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
            (&self.nav.page, &self.nav.target, self.epoch),
            query,
            count,
            self.temp["libraryTab"],
            self.temp["catalogSearchTab"],
            self.temp["queryId"],
            self.temp["catalogRevision"],
            self.temp["queueRevision"],
            self.temp["historyRevision"],
            self.temp["listsRevision"],
            self.catalog_state.provider.revision,
            self.settings()["oldestLikes"]
        );
        if self.temp["filterKey"] != signature {
            self.temp["filterKey"] = Value::String(signature.clone());
            self.temp["filtered"] = Value::Null;
            self.catalog_state.collections.filter = (!query.is_empty()).then(|| Filter {
                signature,
                ..Default::default()
            });
        }
        let Some(mut job) = self.catalog_state.collections.filter.take() else {
            return true;
        };
        if job.signature != self.temp["filterKey"] {
            return false;
        }
        let start = Instant::now();
        let stop = (job.next + 8192).min(count);
        while job.next < stop {
            if self.filter_match(job.next, query) {
                job.matches.push(Value::from(job.next));
            }
            job.next += 1;
            if job.next.is_multiple_of(32) && start.elapsed() >= SLICE {
                break;
            }
        }
        if job.next < count {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                message(
                    ui,
                    &format!("{} · {} / {count}", say("Фильтрую", "Filtering"), job.next),
                );
            });
            self.catalog_state.collections.filter = Some(job);
            self.context.request_repaint();
            false
        } else {
            self.temp["filtered"] = Value::Array(job.matches);
            true
        }
    }
}

#[cfg(test)]
mod tests;
