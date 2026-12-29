use super::*;
use std::collections::HashSet;

pub(super) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

#[derive(Clone, Copy)]
enum Location {
    File(usize),
    List(usize, usize),
}
impl Location {
    fn read<'a>(self, files: &'a Value, lists: &'a Value) -> &'a Value {
        match self {
            Self::File(i) => &files[i],
            Self::List(n, i) => &lists[n]["tracks"][i],
        }
    }
}

#[derive(Default, Clone, Copy)]
enum Stage {
    #[default]
    Copies,
    Files,
    Playlists,
    Missing,
}

const PAGE_KEYS: usize = 1024;
type Digest = [u8; 64];

/// Keep positions into a stable profile, not a second catalog of titles,
/// artwork, lyrics and tags. At most one page is with the host at a time.
#[derive(Default)]
pub(super) struct Audit {
    id: String,
    files: Option<std::sync::Weak<Value>>,
    lists: Option<std::sync::Weak<Value>>,
    stage: Stage,
    cursor: usize,
    list: usize,
    checked: usize,
    batch: Vec<Location>,
    pending: bool,
    known: HashSet<String>,
    personal: HashSet<String>,
    present: HashSet<Digest>,
    missing: Vec<Location>,
    groups: [Vec<Location>; 3],
    finished: bool,
    failed: bool,
    selected: usize,
    page: usize,
}

#[derive(Default)]
pub(super) struct Reindex {
    job: String,
    next: usize,
    total: usize,
    skipped: usize,
    busy: bool,
    failed: bool,
    changes: Vec<Patch>,
    counts: [usize; 6],
}

struct Patch {
    index: usize,
    id: Value,
    file: Value,
    digest: Value,
    additions: Value,
}

const EXTRA: [&str; 6] = [
    "albumArtist",
    "compilation",
    "discNumber",
    "trackNumber",
    "year",
    "mbReleaseId",
];

impl Patch {
    fn apply(self, item: &mut Value) -> bool {
        if self.id != item["id"] || self.file != item["file"] || self.digest != item["digest"] {
            return false;
        }
        let mut changed = false;
        for k in EXTRA {
            if item[k].is_null() && !self.additions[k].is_null() {
                item[k] = self.additions[k].clone();
                changed = true
            }
        }
        changed
    }
}

impl Audit {
    fn current(&self, files: &Value, lists: &Value) -> bool {
        let same = |stamp: &Option<std::sync::Weak<Value>>, value: &Value| {
            stamp
                .as_ref()
                .map_or_else(|| value.is_null(), |v| std::ptr::eq(v.as_ptr(), value))
        };
        same(&self.files, files) && same(&self.lists, lists)
    }
    fn transition(&mut self, stage: Stage) {
        self.stage = stage;
        self.cursor = 0;
    }
    fn collect(&mut self, origin: Location, files: &Value, lists: &Value) {
        let t = origin.read(files, lists);
        let k = string(&t["file"]);
        if k.is_empty() || !self.known.insert(k.to_owned()) {
            return;
        }
        if let Some(id) = k.strip_prefix("cloud-") {
            self.checked += 1;
            if digest(id) && !self.personal.contains(id) {
                self.groups[2].push(origin);
            }
            return;
        }
        self.batch.push(origin);
    }
    fn response(&mut self, missing: Vec<Value>, files: &Value, lists: &Value) {
        let keys: HashSet<&str> = missing.iter().filter_map(Value::as_str).collect();
        self.checked += self.batch.len();
        for origin in self.batch.drain(..) {
            let t = origin.read(files, lists);
            if keys.contains(string(&t["file"])) {
                self.missing.push(origin);
            } else {
                let key = string(&t["digest"]);
                if digest(key)
                    && let Ok(bytes) = Digest::try_from(key.as_bytes())
                {
                    self.present.insert(bytes);
                }
            }
        }
    }
    fn finish(&mut self) {
        self.selected = self
            .groups
            .iter()
            .position(|g| !g.is_empty())
            .unwrap_or_default();
        self.finished = true;
        self.known = HashSet::new();
        self.personal = HashSet::new();
        self.present = HashSet::new();
        self.missing = Vec::new();
        self.batch = Vec::new();
    }
    fn progress(
        &self,
        files: &Value,
        lists: &Value,
        copies: &Value,
    ) -> (&'static str, usize, usize) {
        match self.stage {
            Stage::Copies => (
                local("Проверяем копии", "Checking copies"),
                self.cursor,
                rows(copies).len(),
            ),
            Stage::Files => (
                local("Мои файлы", "My files"),
                self.cursor,
                rows(files).len(),
            ),
            Stage::Playlists => (
                local("Плейлисты", "Playlists"),
                self.list,
                rows(lists).len(),
            ),
            Stage::Missing => (
                local("Проверяем совпадения", "Checking matches"),
                self.cursor,
                self.missing.len(),
            ),
        }
    }
    /// Return true only when the file check has a nonempty page to send.
    fn advance(&mut self, files: &Value, lists: &Value, copies: &Value) -> bool {
        let until = Instant::now() + Duration::from_millis(2);
        for n in 0..4096usize {
            if n > 0 && n.is_multiple_of(32) && Instant::now() >= until {
                break;
            }
            match self.stage {
                Stage::Copies => {
                    if let Some(t) = rows(copies).get(self.cursor) {
                        if let Some(k) = t["id"].as_str().or_else(|| t.as_str()) {
                            self.personal.insert(k.to_owned());
                        }
                        self.cursor += 1;
                    } else {
                        self.transition(Stage::Files);
                    }
                }
                Stage::Files => {
                    if self.cursor < rows(files).len() {
                        self.collect(Location::File(self.cursor), files, lists);
                        self.cursor += 1;
                    } else {
                        self.transition(Stage::Playlists);
                    }
                }
                Stage::Playlists => {
                    if let Some(list) = rows(lists).get(self.list) {
                        if self.cursor < rows(&list["tracks"]).len() {
                            self.collect(Location::List(self.list, self.cursor), files, lists);
                            self.cursor += 1;
                        } else {
                            self.list += 1;
                            self.cursor = 0;
                        }
                    } else {
                        if !self.batch.is_empty() {
                            return true;
                        }
                        self.transition(Stage::Missing);
                    }
                }
                Stage::Missing => {
                    if let Some(&origin) = self.missing.get(self.cursor) {
                        let t = origin.read(files, lists);
                        let found = Digest::try_from(string(&t["digest"]).as_bytes())
                            .is_ok_and(|digest| self.present.contains(&digest));
                        self.groups[usize::from(found)].push(origin);
                        self.cursor += 1;
                    } else {
                        self.finish();
                        break;
                    }
                }
            }
            if self.batch.len() >= PAGE_KEYS {
                return true;
            }
        }
        false
    }
}

impl Luma {
    pub(super) fn checks_stop(&mut self) {
        if !self.files.audit.id.is_empty() && !self.files.audit.finished {
            self.fire("cancelAvailability", json!([self.files.audit.id]));
        }
        self.files.audit = Audit::default();
        self.files.reindex = Reindex::default();
    }
    pub(super) fn files_audit(&mut self) {
        self.checks_stop();
        let size = rows(&self.data["files"]).len().min(250_000);
        self.files.audit = Audit {
            id: uuid::Uuid::new_v4().to_string(),
            files: self.data.guard("files"),
            lists: self.data.guard("lists"),
            known: HashSet::with_capacity(size),
            present: HashSet::with_capacity(size),
            ..Audit::default()
        };
        self.audit_next();
    }
    fn audit_next(&mut self) {
        let s = &mut self.files.audit;
        let files = &self.data["files"];
        let lists = &self.data["lists"];
        if s.id.is_empty() || s.failed || s.pending {
            return;
        }
        if !s.current(files, lists) {
            s.failed = true;
            return;
        }
        if s.finished {
            return;
        }
        if !s.advance(files, lists, &self.remote["copies"]) {
            if !s.finished {
                self.context.request_repaint();
            }
            return;
        }
        let keys = s
            .batch
            .iter()
            .map(|pos| pos.read(files, lists)["file"].clone())
            .collect();
        let id = s.id.clone();
        let args = Value::Array(vec![Value::from(id.as_str()), Value::Array(keys)]);
        s.pending = true;
        self.call("offlineAvailability", args, move |app, res| {
            let s = &mut app.files.audit;
            if s.id != id {
                return;
            }
            s.pending = false;
            let files = &app.data["files"];
            let lists = &app.data["lists"];
            if let Ok(Value::Array(missing)) = res
                && s.current(files, lists)
            {
                s.response(missing, files, lists);
                app.context.request_repaint();
            } else {
                s.failed = true;
            }
        });
    }

    pub(super) fn audit_panel(&mut self, ui: &mut Ui) {
        self.audit_next();
        let state = &mut self.files.audit;
        if state.failed {
            note(
                ui,
                local(
                    "Не удалось проверить доступность файлов.",
                    "Could not check file availability.",
                ),
            );
            if button(ui, "RefreshCw", local("Повторить", "Retry"), false, true) {
                self.files_audit()
            }
            return;
        }
        if !state.finished {
            let (label, value, total) = state.progress(
                &self.data["files"],
                &self.data["lists"],
                &self.remote["copies"],
            );
            ui.add(
                egui::ProgressBar::new(value as f32 / total.max(1) as f32)
                    .fill(white(80))
                    .text(format!("{label} · {value} / {total}")),
            );
            note(
                ui,
                &format!(
                    "{} · {}",
                    local("Проверено записей", "Checked tracks"),
                    state.checked
                ),
            );

            if button(ui, "X", local("Отменить", "Cancel"), false, true) {
                self.file_page(Page::Folders)
            }
            return;
        }
        let labels = [
            local("Недоступны", "Missing"),
            local("Перемещены", "Moved"),
            local("Нет локальной копии", "No local copy"),
        ];
        if state.groups.iter().all(Vec::is_empty) {
            note(
                ui,
                if state.checked == 0 {
                    local("Нет файлов для проверки", "No files to check")
                } else {
                    local("Все записи доступны", "All tracks are available")
                },
            );
        } else {
            note(
                ui,
                local(
                    "Проверены файлы из медиатеки и плейлистов. Записи остались без изменений.",
                    "Checked library and playlist files. No records have been changed.",
                ),
            );
            ui.horizontal_wrapped(|ui| {
                for (i, name) in labels.iter().enumerate() {
                    if state.groups[i].is_empty() {
                        continue;
                    }
                    if button(
                        ui,
                        "",
                        &format!("{name} {}", state.groups[i].len()),
                        state.selected == i,
                        true,
                    ) {
                        state.selected = i;
                        state.page = 0
                    }
                }
            });
            let group = &state.groups[state.selected];
            paginate(ui, &mut state.page, group.len(), 32);
            for &i in group.iter().skip(state.page * 32).take(32) {
                let t = i.read(&self.data["files"], &self.data["lists"]);
                let text = format!("{} · {}", string(&t["title"]), string(&t["artist"]));

                ui.add(egui::Label::new(text).truncate());
            }
            if state.selected < 2
                && button(
                    ui,
                    "FolderSearch",
                    local("Найти перемещённые", "Locate moved files"),
                    false,
                    true,
                )
            {
                self.file_page(Page::Folders);
                self.folder_choose(true);
            }
        }
        if button(
            ui,
            "RefreshCw",
            local("Проверить заново", "Check again"),
            false,
            true,
        ) {
            self.files_audit()
        }
    }

    pub(super) fn files_reindex(&mut self) {
        self.checks_stop();
        self.files.reindex = Reindex {
            job: uuid::Uuid::new_v4().to_string(),
            total: rows(&self.data["files"]).len(),
            ..Reindex::default()
        };
        self.reindex_next();
    }

    fn reindex_next(&mut self) {
        let state = &mut self.files.reindex;
        if state.busy || state.failed || state.next >= state.total || state.job.is_empty() {
            return;
        }
        let next = state.next;
        let size = (state.total - next).min(8);
        let files = rows(&self.data["files"]);
        if files.len() != state.total {
            state.failed = true;
            return;
        }
        let selected = &files[next..next + size];
        let keys = selected
            .iter()
            .map(|t| t["file"].clone())
            .collect::<Vec<_>>();
        let before: Vec<_> = selected
            .iter()
            .map(|t| (t["id"].clone(), t["file"].clone(), t["digest"].clone()))
            .collect();
        let job = state.job.clone();
        state.busy = true;
        self.call(
            "readCatalogTags",
            Value::Array(vec![Value::Array(keys)]),
            move |app, result| {
                let state = &mut app.files.reindex;
                if state.job != job {
                    return;
                }
                state.busy = false;
                let Ok(Value::Array(rows)) = result else {
                    state.failed = true;
                    return;
                };
                if rows.len() != size {
                    state.failed = true;
                    return;
                }
                for (p, (id, file, digest)) in before.into_iter().enumerate() {
                    let t = &app.data["files"][next + p];
                    if t["id"] != id
                        || t["file"] != file
                        || t["digest"] != digest
                        || rows[p].is_null()
                    {
                        state.skipped += 1;
                        continue;
                    }
                    let mut additions = json!({});
                    let mut changed = false;
                    for (i, field) in EXTRA.iter().copied().enumerate() {
                        if t[field].is_null() && !rows[p][field].is_null() {
                            state.counts[i] += 1;
                            additions[field] = rows[p][field].clone();
                            changed = true;
                        }
                    }
                    if changed {
                        state.changes.push(Patch {
                            index: next + p,
                            id,
                            file,
                            digest,
                            additions,
                        })
                    }
                }
                state.next += size;
                app.reindex_next();
            },
        )
    }

    pub(super) fn apply_reindex(&mut self) {
        let s = &mut self.files.reindex;
        if s.failed || s.busy || s.next != s.total || self.files.folder.applying {
            return;
        }
        let Some(items) = self.data["files"].as_array_mut() else {
            return;
        };
        let index = &self.temp["filesIndex"];

        let mut changed = 0;
        for patch in std::mem::take(&mut s.changes) {
            let mut slot = patch.index;
            if items.get(slot).is_none_or(|t| t["id"] != patch.id) {
                let Some(i) = index[key(&patch.id)]
                    .as_u64()
                    .map(|n| n as usize)
                    .filter(|&n| n < items.len())
                else {
                    continue;
                };
                slot = i;
            }

            if patch.apply(&mut items[slot]) {
                changed += 1
            }
        }
        self.file_page(Page::Folders);
        if changed > 0 {
            self.files_indexed()
        }
        self.after_save(move |app| {
            app.notice(format!(
                "{} · {changed}",
                local("Обновлено записей", "Updated tracks")
            ))
        });
    }

    pub(super) fn reindex_panel(&mut self, ui: &mut Ui) {
        let s = &self.files.reindex;
        note(
            ui,
            local(
                "Добавим только отсутствующие сведения об альбомах. Названия, исполнители и личные правки сохранятся.",
                "Only missing album metadata will be added. Titles, artists and personal edits are preserved.",
            ),
        );
        if s.failed {
            note(
                ui,
                local("Не удалось получить все теги.", "Could not read all tags."),
            );
            if button(ui, "RefreshCw", local("Повторить", "Retry"), false, true) {
                self.files_reindex()
            }
            return;
        }
        if s.next < s.total {
            ui.add(
                egui::ProgressBar::new(s.next as f32 / s.total as f32)
                    .fill(white(80))
                    .text(format!("{} / {}", s.next, s.total)),
            );
        } else {
            let labels = [
                local("Исполнитель альбома", "Album artist"),
                local("Сборник", "Compilation"),
                local("Диск", "Disc"),
                local("Номер трека", "Track number"),
                local("Год", "Year"),
                local("Идентификатор издания", "Release ID"),
            ];
            for (i, label) in labels.iter().enumerate() {
                if s.counts[i] > 0 {
                    note(ui, &format!("{} · {}", label, s.counts[i]))
                }
            }
            note(
                ui,
                &format!(
                    "{} {} · {} {}",
                    local("К обновлению", "To update"),
                    s.changes.len(),
                    local("Пропущено", "Skipped"),
                    s.skipped
                ),
            );
            if button(
                ui,
                "Check",
                local("Применить изменения", "Apply changes"),
                true,
                !s.changes.is_empty() && !self.files.folder.applying,
            ) {
                self.apply_reindex()
            }
        }
        if button(ui, "X", local("Отменить", "Cancel"), false, true) {
            self.file_page(Page::Folders)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    use crate::Event;

    #[test]
    fn stale_audit_cannot_apply_missing_indices_to_another_playlist() {
        let mut app = fixture();
        app.file_page(Page::Audit);
        let req = super::super::tests::request(&mut app, "offlineAvailability");
        app.data["lists"][0]["tracks"] = json!([{"id":"local-x","file":"x"}]);
        app.receive(Event::Result(req.id, Ok(json!(["one"]))));
        assert!(app.files.audit.failed);
        assert!(app.files.audit.groups.iter().all(Vec::is_empty));
        app.files_audit();
        let req = super::super::tests::request(&mut app, "offlineAvailability");
        assert_eq!(req.args[1], json!(["one", "two", "three", "x"]));
        app.receive(Event::Result(req.id, Ok(json!(["x"]))));
        app.audit_next();
        assert!(app.files.audit.finished);
        let missing = app.files.audit.groups[0][0];
        assert_eq!(
            missing.read(&app.data["files"], &app.data["lists"])["id"],
            "local-x"
        );
        app.data["lists"][0]["tracks"] = json!([]);
        app.audit_next();
        assert!(app.files.audit.failed);
    }

    #[test]
    fn reindex_uses_the_current_slot_and_never_uses_an_unverified_replacement() {
        let mut app = fixture();
        let mut changed = Patch {
            index: 0,
            id: "local-one".into(),
            file: "one".into(),
            digest: "a".repeat(64).into(),
            additions: json!({"year":2007}),
        };
        app.data["files"].as_array_mut().unwrap().swap(0, 2);
        app.reindex();
        app.files.reindex.changes.push(changed);
        app.apply_reindex();
        assert_eq!(app.data["files"][2]["year"], 2007);
        assert!(app.data["files"][0]["year"].is_null());
        changed = Patch {
            index: 0,
            id: "local-one".into(),
            file: "one".into(),
            digest: "another".into(),
            additions: json!({"trackNumber":97}),
        };
        app.files.reindex.changes.push(changed);
        app.apply_reindex();
        assert!(app.data["files"][2]["trackNumber"].is_null());
    }

    #[test]
    #[ignore = "explicit timing of the 100k local file audit and minimal tag change"]
    fn large_file_audit_keeps_groups_and_consumes_each_source_key_once() {
        let mut app = fixture();
        app.data["files"]=Value::Array((0..100_001).map(|i|{
            json!({"file":format!("k{i}"),"id":format!("local-k{i}"),"title":"Synth","artist":"Nova",
                "digest":format!("{:064x}",if i==2{1}else{i})})
        }).collect());
        app.reindex();
        app.data["lists"] = json!([{"id":"a","tracks":[
            {"file":"k1"},{"file":"k2"},{"file":"k5"},{"file":"extra"},
            {"file":format!("cloud-{}","b".repeat(64))},{"file":format!("cloud-{}","c".repeat(64))}
        ]}]);
        app.remote["copies"] = json!([{"id":"b".repeat(64)}]);
        let start = Instant::now();
        app.file_page(Page::Audit);
        let prepare = start.elapsed();
        let mut seen = HashSet::new();
        let mut slowest = Duration::ZERO;
        let mut requests = 0;
        while !app.files.audit.finished {
            let Some(req) = app
                .requests()
                .into_iter()
                .find(|r| r.name == "offlineAvailability")
            else {
                assert!(!app.files.audit.failed);
                let begin = Instant::now();
                app.audit_next();
                slowest = slowest.max(begin.elapsed());
                continue;
            };

            let keys = rows(&req.args[1]);
            assert!(!keys.is_empty() && keys.len() <= 2048);
            for k in keys {
                assert!(!string(k).starts_with("cloud-"));
                assert!(seen.insert(string(k).to_owned()));
            }
            requests += 1;
            let missing = keys
                .iter()
                .filter(|k| matches!(string(k), "k2" | "k5"))
                .cloned()
                .collect();
            let begin = Instant::now();
            app.receive(Event::Result(req.id, Ok(Value::Array(missing))));
            slowest = slowest.max(begin.elapsed());
        }
        assert_eq!(seen.len(), 100_002);
        assert!(app.files.audit.groups.iter().all(|g| g.len() == 1));
        app.file_page(Page::Folders);
        app.files.reindex = Reindex {
            total: 100_001,
            next: 100_001,
            changes: vec![Patch {
                index: 5,
                id: "local-k5".into(),
                file: "k5".into(),
                digest: format!("{:064x}", 5).into(),
                additions: json!({"year":2005}),
            }],
            ..Default::default()
        };
        let begin = Instant::now();
        app.apply_reindex();
        let update = begin.elapsed();
        assert_eq!(app.data["files"][5]["year"], 2005);
        eprintln!(
            "100k audit preparation {prepare:?}, {requests} requests, max callback {slowest:?}, apply one album field {update:?}"
        );
    }
}
