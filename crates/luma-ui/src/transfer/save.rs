use super::export::Mounted;
use super::*;
use std::sync::Weak;

struct Sources {
    epoch: u64,
    lists: Option<Weak<Value>>,
    files: Option<Weak<Value>>,
    likes: Option<Weak<Value>>,
    favorites: (usize, usize),
    account: String,
}

impl Sources {
    fn new(app: &Luma) -> Self {
        let favorites = rows(&app.remote["favorites"]);
        Self {
            epoch: app.epoch,
            lists: app.data.guard("lists"),
            files: app.data.guard("files"),
            likes: app.data.guard("likes"),
            favorites: (favorites.as_ptr() as usize, favorites.len()),
            account: key(&app.remote["account"]["uid"]),
        }
    }

    fn validate(&self, app: &Luma) -> Result<(), &'static str> {
        let same = |guard: &Option<Weak<Value>>, name: &str| {
            guard.as_ref().map_or_else(
                || app.data[name].is_null(),
                |v| std::ptr::eq(v.as_ptr(), &app.data[name]),
            )
        };
        if self.epoch != app.epoch || !same(&self.lists, "lists") {
            return Err("changed");
        }
        let favorites = rows(&app.remote["favorites"]);
        if !same(&self.files, "files")
            || !same(&self.likes, "likes")
            || self.favorites != (favorites.as_ptr() as usize, favorites.len())
            || self.account != key(&app.remote["account"]["uid"])
        {
            return Err("changedFiles");
        }
        Ok(())
    }
}

/// A large import can refer to local files, network rows and saved partial
/// results at the same time. Resolve the real tracks in slices. Content stays
/// available for retries until the checked SQLite write is acknowledged.
pub(super) struct Commit {
    copy: bool,
    sources: Sources,
    title: String,
    tracks: Vec<Value>,
    slots: String,
    cover: Value,
    mounted: Mounted,
}

impl Commit {
    fn new(app: &Luma, copy: bool) -> Result<Self, &'static str> {
        let review = &app.transfer.review;
        let title = review.title.trim();
        let count = review.count(Filter::Ready);
        if title.is_empty() || count == 0 {
            return Err("IMPORT_EMPTY");
        }
        if review.entries.len() > luma_import::MAX_ROWS {
            return Err("IMPORT_TOO_MANY_ROWS");
        }
        if (!review.progress.is_null() || app.transfer.confirm["legacy"]["list"].is_object())
            && review
                .target_guard
                .as_ref()
                .is_some_and(|snapshot| !std::ptr::eq(snapshot.as_ptr(), &app.data["lists"]))
        {
            return Err("changed");
        }
        Ok(Self {
            copy,
            sources: Sources::new(app),
            title: title.into(),
            tracks: Vec::with_capacity(count),
            slots: String::with_capacity(review.entries.len()),
            cover: Value::Null,
            mounted: Mounted::default(),
        })
    }

    pub(super) fn processed(&self) -> usize {
        self.slots.len() + self.mounted.processed()
    }

    fn step(&mut self, app: &Luma) -> Result<bool, &'static str> {
        self.sources.validate(app)?;
        let review = &app.transfer.review;
        let start = Instant::now();
        for _ in 0..8 {
            let mut steps = 32;
            while steps > 0 && self.slots.len() < review.entries.len() {
                let entry = &review.entries[self.slots.len()];
                match Filter::status(entry) {
                    Filter::Skip => self.slots.push('-'),
                    Filter::Ready => {
                        let track = review.item(app, &entry["track"]).ok_or("changedFiles")?;
                        if (self.copy || entry["saved"] != true) && track["file"].is_string() {
                            match self.mounted.check(app, track, &mut steps) {
                                Some(true) => {}
                                Some(false) => return Err("changedFiles"),
                                None => break,
                            }
                        }
                        if self.cover.is_null() && !string(&track["cover"]).is_empty() {
                            self.cover = track["cover"].clone()
                        }
                        self.tracks.push(track.clone());
                        self.slots.push('+');
                    }
                    _ => self.slots.push('?'),
                }
                steps = steps.saturating_sub(1);
            }
            if self.slots.len() == review.entries.len() {
                return Ok(true);
            }
            if start.elapsed() >= Duration::from_millis(2) {
                break;
            }
        }
        Ok(false)
    }

    fn submit(self, app: &mut Luma) {
        let review = &app.transfer.review;
        let prior = &review.progress["list"];
        let legacy = &app.transfer.confirm["legacy"]["list"];
        let original = if prior.is_object() { prior } else { legacy };
        let target = original["id"].clone();
        let source = &review.source_key;
        let mut options = Value::Null;
        if !source.is_empty() {
            options = json!({"source":source,"slots":self.slots,"legacy":legacy.is_object()});
            if original.is_object()
                && !target.is_null()
                && review.target_guard.is_some()
                && app.data.snapshot("lists").is_some()
            {
                options["targetId"] = target.clone();
            } else {
                options["target"] = original.clone();
            }
        }
        let mut list = app.build_playlist(&self.title, Vec::new());
        list["cover"] = self.cover;
        list["tracks"] = Value::Array(self.tracks);
        let args = vec![list, options, Value::Null, self.copy.into()];
        let sources = self.sources;
        let title = self.title;
        app.transfer_lists_job(Phase::Check, "checkImport", args, move |app, mut out| {
            if out["changed"] == true {
                app.transfer.fail("changed");
                return;
            }
            if let Err(code) = sources.validate(app) {
                app.transfer.fail(code);
                return;
            }
            if out["duplicate"] == true || out["possible"] == true {
                app.transfer.review.target_guard = app.data.guard("lists");
                app.transfer.confirm = out;
                app.transfer.show(View::Confirm);
                return;
            }
            let list = out["list"].take();
            let id = id_of(&list);
            let added = out["added"].as_u64().unwrap_or_default();
            if id.is_empty() || added == 0 {
                app.transfer.fail("changed");
                return;
            }
            let Some(lists) = app.data["lists"].as_array_mut() else {
                app.transfer.fail("changed");
                return;
            };
            if out["replace"] == true {
                let Some(row) = lists.iter_mut().find(|row| row["id"] == target) else {
                    app.transfer.fail("changed");
                    return;
                };
                *row = list;
            } else {
                lists.insert(0, list);
            }
            let ticket = app.channel.next;
            let epoch = app.epoch;
            app.transfer.request = Some((ticket, Phase::Write));
            app.changed("lists");
            app.after_save(move |app| {
                if app.epoch != epoch {
                    return;
                }
                let msg = if english() {
                    format!("Added {added} tracks to “{title}”")
                } else {
                    format!("Добавлено в «{title}» · {added}")
                };
                app.notice(msg);
                // A late commit must never pull the user back from another page.
                if app.nav.page == "transfer"
                    && app.transfer.request == Some((ticket, Phase::Write))
                {
                    app.transfer.request = None;
                    app.go("list", &id);
                }
            });
        })
    }
}

impl Luma {
    pub(super) fn transfer_save(&mut self, copy: bool) {
        if self.transfer.busy().is_some() {
            return;
        }
        if !self.transfer.review.progress.is_null() && self.transfer.view != View::Confirm {
            self.transfer.confirm = json!({"resume":true});
            self.transfer.show(View::Confirm);
            return;
        }
        match Commit::new(self, copy) {
            Err(code) => self.transfer.fail(code),
            Ok(commit) => {
                self.transfer.commit = Some(commit);
                self.transfer_commit_step();
            }
        }
    }
    pub(super) fn transfer_commit_step(&mut self) {
        if let Some(mut pending) = self.transfer.commit.take() {
            match pending.step(self) {
                Err(code) => self.transfer.fail(code),
                Ok(true) => pending.submit(self),
                Ok(false) => {
                    self.transfer.commit = Some(pending);
                    self.context.request_repaint();
                }
            }
        }
    }
}
