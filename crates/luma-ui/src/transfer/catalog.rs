//! Build a small matching projection in short time slices. Covers, local
//! paths, lyrics and tags outside the matcher's schema never cross this job.
//! A locator is checked against its original identity on every dereference.
use super::*;

#[derive(Clone, Copy)]
enum Origin {
    File(usize),
    Favorite(usize),
    Liked(usize),
    List(usize, usize),
}
impl Origin {
    fn read(self, app: &Luma) -> &Value {
        match self {
            Self::File(i) => &app.data["files"][i],
            Self::Favorite(i) => &app.remote["favorites"][i],
            Self::Liked(i) => &app.data["likes"][i],
            Self::List(j, i) => &app.data["lists"][j]["tracks"][i],
        }
    }
}

pub(super) struct Locator {
    origin: Origin,
    id: Value,
    file: Value,
}
impl Locator {
    fn new(origin: Origin, track: &Value) -> Self {
        Self {
            origin,
            id: track["id"].clone(),
            file: track["file"].clone(),
        }
    }
    pub(super) fn current<'a>(&self, app: &'a Luma) -> Option<&'a Value> {
        let row = self.origin.read(app);
        (row["id"] == self.id && row["file"] == self.file).then_some(row)
    }
}

#[derive(Default)]
struct Cursor {
    source: usize,
    item: usize,
}
impl Cursor {
    fn next(&mut self, app: &Luma) -> Option<Origin> {
        loop {
            let i = self.item;
            let (origin, size) = match self.source {
                0 => (Origin::File(i), rows(&app.data["files"]).len()),
                1 => (Origin::Favorite(i), rows(&app.remote["favorites"]).len()),
                2 => (Origin::Liked(i), rows(&app.data["likes"]).len()),
                n => {
                    let list = rows(&app.data["lists"]).get(n - 3)?;
                    (Origin::List(n - 3, i), rows(&list["tracks"]).len())
                }
            };
            if i < size {
                self.item += 1;
                return Some(origin);
            }
            self.source += 1;
            self.item = 0;
        }
    }
}

fn descriptor(app: &Luma, t: &Value) -> Value {
    let mut personal;
    let t = if let Some(k) = t["file"].as_str()
        && (app.data["fileTags"].get(k).is_some()
            || app.data["fileMatches"]["entries"].get(k).is_some())
    {
        personal = t.clone();
        app.file_display(&mut personal);
        &personal
    } else {
        t
    };
    let id = id_of(t);
    let edit = &app.data["edits"][&id];
    let choice = &app.data["choices"][&id];
    let custom = choice != "original" && choice != "catalog" && t["pinned"] != true;
    let mut row = json!({"id":t["id"]});
    if t["file"].is_string() {
        row["file"] = Value::Bool(true)
    }
    for field in [
        "title",
        "artist",
        "album",
        "version",
        "seconds",
        "explicit",
        "live",
        "editionConflict",
    ] {
        let value = if custom && !edit[field].is_null() && edit[field] != "" {
            &edit[field]
        } else {
            &t[field]
        };
        if !value.is_null() {
            row[field] = value.clone()
        }
    }
    row
}

enum Task {
    Review {
        source: Value,
        preview: Value,
        linked: Value,
    },
    Search(String),
    Local {
        result: Value,
        files: HashMap<String, usize>,
    },
}

pub(super) struct Build {
    task: Task,
    cursor: Cursor,
    seen: HashSet<String>,
    locators: Vec<Locator>,
    tracks: Vec<Value>,
    file_revision: Option<u64>,
}
impl Build {
    fn new(task: Task) -> Self {
        Self {
            task,
            cursor: Cursor::default(),
            seen: HashSet::new(),
            locators: Vec::new(),
            tracks: Vec::new(),
            file_revision: None,
        }
    }
    pub(super) fn review(source: Value, preview: Value, linked: Value) -> Self {
        Self::new(Task::Review {
            source,
            preview,
            linked,
        })
    }
    pub(super) fn local(result: Value) -> Self {
        Self::new(Task::Local {
            result,
            files: HashMap::new(),
        })
    }
    pub(super) fn search(query: String) -> Self {
        Self::new(Task::Search(query))
    }
    pub(super) fn phase(&self) -> Phase {
        if matches!(self.task, Task::Search(_)) {
            Phase::Search
        } else {
            Phase::Match
        }
    }
    pub(super) fn processed(&self) -> usize {
        match &self.task {
            Task::Local { result, .. } => {
                self.cursor.item + self.cursor.source * rows(&result["keys"]).len()
            }
            _ => self.tracks.len(),
        }
    }
    // Project in ~3ms slices, including duplicate elimination. All comparison,
    // parsing and hashing is dispatched to the host's blocking worker pool.
    fn ready(&mut self, app: &Luma) -> bool {
        let until = Instant::now() + Duration::from_millis(3);
        loop {
            for _ in 0..32 {
                match &mut self.task {
                    Task::Search(_) => {
                        let Some(reference) = app.transfer.review.locators.get(self.tracks.len())
                        else {
                            return true;
                        };
                        self.tracks.push(
                            reference
                                .current(app)
                                .map(|t| descriptor(app, t))
                                .unwrap_or_default(),
                        );
                    }
                    Task::Local { result, files } => {
                        let keys = rows(&result["keys"]);
                        let i = self.cursor.item;
                        self.cursor.item += 1;
                        match self.cursor.source {
                            0 => {
                                if let Some(key) = keys.get(i) {
                                    if let Some(k) = key.as_str().filter(|s| !s.is_empty()) {
                                        files.insert(k.to_owned(), usize::MAX);
                                    }
                                } else {
                                    self.cursor.source = 1;
                                    self.cursor.item = 0;
                                }
                            }
                            1 => {
                                if let Some(row) = rows(&app.data["files"]).get(i) {
                                    if let Some(slot) = files.get_mut(string(&row["file"])) {
                                        *slot = i;
                                    }
                                } else {
                                    self.cursor.source = 2;
                                    self.cursor.item = 0;
                                }
                            }
                            _ => {
                                let Some(key) = keys.get(i) else {
                                    return true;
                                };
                                let Some(&j) = files.get(string(key)) else {
                                    continue;
                                };
                                let Some(track) = rows(&app.data["files"])
                                    .get(j)
                                    .filter(|t| t["file"] == *key)
                                else {
                                    continue;
                                };
                                self.locators.push(Locator::new(Origin::File(j), track));
                                self.tracks.push(json!({"track":self.locators.len()}));
                            }
                        }
                    }
                    Task::Review { .. } => {
                        let Some(origin) = self.cursor.next(app) else {
                            return true;
                        };
                        let t = origin.read(app);
                        if !matches!(origin, Origin::File(_)) && t["file"].is_string() {
                            continue;
                        }
                        let id = id_of(t);
                        if id.is_empty() || t["unavailable"] == true || !self.seen.insert(id) {
                            continue;
                        }
                        self.locators.push(Locator::new(origin, t));
                        self.tracks.push(descriptor(app, t));
                    }
                }
            }
            if Instant::now() >= until {
                return false;
            }
        }
    }

    fn finish(self, app: &mut Luma) {
        match self.task {
            Task::Review {
                source,
                preview,
                linked,
            } => app.transfer_lists_job(
                Phase::Match,
                "reviewPlaylist",
                vec![preview, Value::Array(self.tracks), Value::Null, linked],
                move |app, out| {
                    app.transfer.review = Review::from_result(out, source, self.locators);
                    app.transfer.review.target_guard = app.data.guard("lists");
                    app.transfer.show(View::Review);
                },
            ),
            Task::Search(query) => app.transfer_job(
                Phase::Search,
                "searchPlaylist",
                vec![Value::Array(self.tracks), query.into(), true.into()],
                |app, out| {
                    app.transfer.editor.results = rows(&out)
                        .iter()
                        .filter_map(|x| x.as_u64().map(|n| Value::from(n + 1)))
                        .collect();
                    app.transfer.editor.remote = false;
                },
            ),
            Task::Local { result, .. } => {
                let locators = self.locators;
                let entries = self.tracks;
                let keys = rows(&result["keys"]);
                if entries.is_empty() {
                    app.transfer.fail("noFiles");
                    return;
                }
                let skipped = result["skipped"]
                    .as_u64()
                    .unwrap_or_default()
                    .saturating_add((keys.len() - entries.len()) as u64);
                let mut out = json!({"title":result["title"],"local":true,"skipped":skipped});
                out["entries"] = Value::Array(entries);
                app.transfer.review = Review::from_result(out, Value::Null, locators);
                app.transfer.show(View::Review);
            }
        }
    }
}

impl Luma {
    pub(super) fn transfer_build_tick(&mut self) {
        if let Some(mut build) = self.transfer.build.take() {
            let revision = self.files_revision();
            if *build.file_revision.get_or_insert(revision) != revision {
                self.transfer.fail("changedFiles");
                return;
            }
            if build.ready(self) {
                build.finish(self)
            } else {
                self.transfer.build = Some(build);
                self.context.request_repaint();
            }
        }
    }
}
