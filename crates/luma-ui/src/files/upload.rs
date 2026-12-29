//! Transfers to the owner's private Yandex playlist. One file at a time.
//! A manual preview can shrink after edits, but never expand without consent.
//! SQLite rechecks ownership, private mode, path and digest for every upload.
use super::*;
use super::{catalog::reason, checks::digest, storage::size};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_FILE: u64 = 1024 * 1024 * 1024;
const INTERVAL: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(super) struct Uploads {
    account: String,
    next_auto: Option<Instant>,
    scheduled: bool,
    sequence: u64,
    pub(super) busy: bool,
    automatic: bool,
    ready: Option<Plan>,
    preparing: Option<Prepare>,
    active: Option<usize>,
    only: Option<usize>,
    cursor: usize,
    checked: usize,
    sent: usize,
    failures: usize,
    report: String,
    error: String,
    page: usize,
}

// Authorizing an upload inspects only this page of keys in the host. The
// native picker can return over 100,000 rows, so never materialize an entire
// second JSON library or transfer its worksheet in a single frame.
const PREVIEW_BATCH: usize = 1024;

#[derive(Default)]
struct Prepare {
    offset: usize,
    waiting: bool,
    revision: u64,
    known: HashSet<String>,
    seen: HashSet<String>,
    plan: Plan,
}

struct Pending {
    index: usize,
    id: String,
    key: String,
    digest: String,
    title: String,
    artist: String,
    seconds: Option<f64>,
    size: u64,
    modified: Option<f64>,
}

impl Pending {
    fn valid(&self, files: &Value, by_id: &Value) -> bool {
        let mut t = &files[self.index];
        if t["id"] != self.id {
            let Some(i) = by_id[&self.id].as_u64() else {
                return false;
            };
            t = &files[i as usize];
        }
        t["file"] == self.key
            && t["id"] == self.id
            && string(&t["digest"]) == self.digest
            && string(&t["title"]) == self.title
            && string(&t["artist"]) == self.artist
            && t["seconds"].as_f64() == self.seconds
    }
    fn payload(&self) -> Value {
        let mut row = json!({
            "key":self.key,"expectedSize":self.size,"digest":(!self.digest.is_empty()).then_some(&self.digest),
            "title":self.title,"artist":self.artist,"seconds":self.seconds
        });
        if let Some(t) = self.modified {
            row["modified"] = t.into();
        }
        row
    }
}

#[derive(Default)]
struct Plan {
    pending: Vec<Pending>,
    excluded: BTreeMap<&'static str, usize>,
    bytes: u64,
    uncertain: bool,
    started: bool,
    issues: HashSet<String>,
    issue_slots: Vec<usize>,
    completed: HashSet<usize>,
}

impl Prepare {
    fn append(&mut self, files: &[Value], sizes: &[Value], automatic: bool) {
        let sizes: HashMap<_, _> = sizes
            .iter()
            .filter_map(|row| row["key"].as_str().map(|k| (k, row)))
            .collect();
        let plan = &mut self.plan;
        for (i, t) in files.iter().enumerate() {
            let key = string(&t["file"]);
            let hash = string(&t["digest"]);
            if automatic && !hash.is_empty() && self.known.contains(hash) {
                plan.skip("already");
                continue;
            }
            if key.is_empty() || key.starts_with("cloud-") || !t["id"].is_string() {
                plan.skip("owner");
                continue;
            }
            let Some(info) = sizes.get(key) else {
                plan.skip("owner");
                continue;
            };
            if !hash.is_empty() && self.known.contains(hash) {
                plan.skip("already");
                continue;
            }
            if self.seen.contains(key) {
                plan.skip("duplicate");
                continue;
            }
            let size = info["size"].as_u64().unwrap_or_default();
            if !info["issue"].is_null() || size == 0 || size > MAX_FILE {
                plan.skip(if info["issue"] == "missing" {
                    "missing"
                } else {
                    "format"
                });
                continue;
            }
            if !digest(hash) && (automatic || !hash.is_empty()) {
                plan.skip("reindex");
                continue;
            }
            if !hash.is_empty() {
                self.known.insert(hash.to_owned());
            }
            self.seen.insert(key.to_owned());
            plan.bytes = plan.bytes.saturating_add(size);
            plan.pending.push(Pending {
                index: self.offset + i,
                id: string(&t["id"]).to_owned(),
                key: key.to_owned(),
                digest: hash.to_owned(),
                title: string(&t["title"]).to_owned(),
                artist: string(&t["artist"]).to_owned(),
                seconds: t["seconds"].as_f64(),
                size,
                modified: info["modified"].as_f64(),
            });
        }
        self.offset += files.len();
    }
}

impl Plan {
    fn skip(&mut self, id: &'static str) {
        *self.excluded.entry(id).or_default() += 1;
    }
    fn prune(&mut self, files: &Value, index: &Value) {
        let size = self.pending.len();
        self.issue_slots.clear();
        let mut slot = 0;
        let mut kept = 0;
        self.bytes = 0;
        self.pending.retain(|row| {
            let i = slot;
            slot += 1;
            if self.completed.contains(&i) || !row.valid(files, index) {
                self.issues.remove(&row.key);
                return false;
            }
            if self.issues.contains(&row.key) {
                self.issue_slots.push(kept);
            }
            kept += 1;
            self.bytes = self.bytes.saturating_add(row.size);
            true
        });
        let stale = size.saturating_sub(self.pending.len() + self.completed.len());
        if stale > 0 {
            *self.excluded.entry("changedFile").or_default() += stale;
        }
        self.completed.clear();
    }
}

impl Luma {
    fn upload_authorized(&self, revision: u64) -> bool {
        let s = &self.files.upload;
        s.busy
            && s.sequence == revision
            && self.file_uid().as_deref() == Some(&s.account)
            && (!s.automatic || self.settings()["yandexFilesAuto"] == true)
    }

    fn upload_finish(&mut self, failed: bool) {
        let s = &mut self.files.upload;
        let has_plan = s.ready.is_some();
        if let Some(plan) = &mut s.ready {
            plan.prune(&self.data["files"], &self.temp["filesIndex"]);
            if s.sent > 0 || s.checked > 0 {
                plan.started = true
            }
        }
        if failed || s.failures > 0 {
            s.error = local(
                "Часть файлов не отправлена. Проверьте подключение и плейлист перед повтором.",
                "Some files were not sent. Check the connection and playlist before retrying.",
            )
            .into();
        }
        s.sequence += 1;
        s.busy = false;
        s.preparing = None;
        s.active = None;
        s.only = None;
        if has_plan {
            s.report = if english() {
                format!("Checked {} · Sent {}", s.checked, s.sent)
            } else {
                format!("Проверено {} · Отправлено {}", s.checked, s.sent)
            };
        }
        if s.automatic
            || s.ready
                .as_ref()
                .is_some_and(|p| p.pending.is_empty() && p.started)
        {
            s.ready = None
        }
        if s.sent > 0 {
            self.fetch("playlists", json!([]), "playlists")
        }
    }

    pub(super) fn upload_stop(&mut self) {
        let s = &self.files.upload;
        if !s.busy {
            return;
        }
        let upload = s
            .active
            .and_then(|n| s.ready.as_ref()?.pending.get(n))
            .map(|row| row.key.clone());
        if let Some(key) = upload {
            self.fire("yandexFiles", json!([{"op":"cancel","uploadKey":key}]))
        } else if s.preparing.as_ref().is_some_and(|p| p.waiting) {
            self.fire("yandexFiles", json!([{"op":"cancel"}]))
        }
        self.upload_finish(false);
        self.files.upload.report = local(
            "Передача остановлена. Уже загруженные файлы останутся в Яндексе.",
            "Transfer stopped. Files already uploaded remain in Yandex.",
        )
        .into();
    }

    pub(super) fn uploads_changed(&mut self) {
        if self.files.upload.preparing.is_some() {
            // A changed library cannot be mixed into an older preview.
            self.upload_stop();
        }
        let s = &mut self.files.upload;
        if let Some(plan) = &mut s.ready {
            if !s.busy {
                plan.prune(&self.data["files"], &self.temp["filesIndex"])
            } else if s
                .active
                .and_then(|i| plan.pending.get(i))
                .is_some_and(|row| !row.valid(&self.data["files"], &self.temp["filesIndex"]))
            {
                self.upload_stop();
            }
        }
        self.files.upload.scheduled = false;
    }

    pub(super) fn upload_tick(&mut self) {
        let account = self.file_uid().unwrap_or_default();
        let auto = !account.is_empty()
            && self.settings()["yandexFilesAuto"] == true
            && !rows(&self.data["files"]).is_empty();
        if self.files.upload.account != account {
            self.upload_stop();
            let sequence = self.files.upload.sequence + 1;
            self.files.upload = Uploads {
                account,
                sequence,
                ..Uploads::default()
            };
        }
        if self
            .files
            .upload
            .preparing
            .as_ref()
            .is_some_and(|p| !p.waiting)
            && (!self.files.upload.automatic || auto)
        {
            self.upload_sizes();
        }
        if !auto {
            if self.files.upload.busy && self.files.upload.automatic {
                self.upload_stop()
            }
            self.files.upload.next_auto = None;
            self.files.upload.scheduled = false;
            return;
        }
        let s = &mut self.files.upload;
        if !s.scheduled {
            s.next_auto = Some(Instant::now() + Duration::from_millis(2200));
            s.scheduled = true
        }
        let Some(when) = s.next_auto else { return };
        if when > Instant::now() {
            crate::motion::repaint_in(
                &self.context,
                when.saturating_duration_since(Instant::now()),
            );
            return;
        }
        if s.busy
            || s.ready.is_some()
            || self.files.catalog.sending
            || self.files.page == Page::Catalog
        {
            s.next_auto = Some(Instant::now() + Duration::from_secs(3));
            crate::motion::repaint_in(&self.context, Duration::from_secs(3));
            return;
        }
        s.next_auto = Some(Instant::now() + INTERVAL);
        crate::motion::repaint_in(&self.context, INTERVAL);
        self.upload_begin(true, false, None);
    }

    pub(super) fn upload_begin(&mut self, automatic: bool, send: bool, only: Option<usize>) {
        let Some(account) = self.file_uid() else {
            return;
        };
        let allowed = self.settings()["yandexFilesAuto"] == true;
        let s = &mut self.files.upload;
        if s.busy
            || self.files.catalog.sending
            || (automatic && !allowed)
            || (send && (s.ready.is_none() || s.account != account))
        {
            return;
        }
        s.account = account;
        s.sequence += 1;
        s.busy = true;
        s.automatic = automatic;
        s.active = None;
        s.only = only;
        s.cursor = 0;
        s.sent = 0;
        s.checked = 0;
        s.failures = 0;
        s.page = 0;
        s.report.clear();
        s.error.clear();
        if !send {
            s.ready = None
        }
        let revision = s.sequence;
        self.after_save(move |app| {
            if !app.upload_authorized(revision) {
                return;
            }
            app.call(
                "yandexFiles",
                json!([{"op":"files","destination":"yandex","automatic":automatic}]),
                move |app, result| {
                    if !app.upload_authorized(revision) {
                        return;
                    }
                    let Ok(inventory) = result else {
                        app.upload_finish(true);
                        return;
                    };
                    let Some(files) = inventory["files"].as_array() else {
                        app.upload_finish(true);
                        return;
                    };
                    let known: HashSet<String> = files
                        .iter()
                        .filter(|v| v["localOnly"] != true)
                        .filter_map(|v| v["id"].as_str().map(str::to_owned))
                        .collect();
                    let uncertain = inventory["uncertain"].as_u64().unwrap_or_default() > 0;
                    if send {
                        let Some(plan) = &mut app.files.upload.ready else {
                            app.upload_finish(true);
                            return;
                        };
                        for (n, item) in plan.pending.iter().enumerate() {
                            if known.contains(&item.digest) {
                                plan.completed.insert(n);
                                plan.issues.remove(&item.key);
                            }
                        }
                        app.upload_next();
                    } else {
                        app.files.upload.preparing = Some(Prepare {
                            revision: app.files_revision(),
                            known,
                            plan: Plan {
                                uncertain,
                                ..Plan::default()
                            },
                            ..Prepare::default()
                        });
                        app.upload_sizes();
                    }
                },
            )
        })
    }

    fn upload_sizes(&mut self) {
        let version = self.files_revision();
        let s = &mut self.files.upload;
        let Some(p) = &mut s.preparing else {
            return;
        };
        if p.waiting {
            return;
        }
        if p.revision != version {
            self.upload_stop();
            return;
        }
        let files = rows(&self.data["files"]);
        if p.offset >= files.len() {
            s.ready = s.preparing.take().map(|p| p.plan);
            if s.automatic {
                self.upload_next()
            } else {
                s.busy = false;
            }
            return;
        }
        let end = (p.offset + PREVIEW_BATCH).min(files.len());
        let batch = &files[p.offset..end];
        let keys: Vec<Value> = batch
            .iter()
            .filter_map(|t| {
                let k = t["file"].as_str()?;
                (!k.is_empty()
                    && !k.starts_with("cloud-")
                    && (!s.automatic || !p.known.contains(string(&t["digest"]))))
                .then(|| Value::from(k))
            })
            .collect();
        if keys.is_empty() {
            p.append(batch, &[], s.automatic);
            // Yield between pages even when every key was already synced.
            self.context.request_repaint();
            return;
        }
        let mut query = json!({"op":"owned","sizes":true});
        query["keys"] = Value::Array(keys);
        p.waiting = true;
        let revision = s.sequence;
        self.call(
            "yandexFiles",
            Value::Array(vec![query]),
            move |app, result| {
                if !app.upload_authorized(revision) {
                    return;
                }
                let Ok(Value::Array(entries)) = result else {
                    app.upload_finish(true);
                    return;
                };
                if app.files_revision() != version {
                    app.upload_stop();
                    return;
                }
                let s = &mut app.files.upload;
                let Some(p) = &mut s.preparing else {
                    return;
                };
                p.waiting = false;
                let files = rows(&app.data["files"]);
                let Some(batch) = files.get(p.offset..end) else {
                    app.upload_stop();
                    return;
                };
                p.append(batch, &entries, s.automatic);
                app.upload_sizes();
            },
        );
    }

    fn upload_next(&mut self) {
        let revision = self.files.upload.sequence;
        if !self.upload_authorized(revision) {
            self.upload_stop();
            return;
        }
        let s = &mut self.files.upload;
        let Some(plan) = &mut s.ready else {
            self.upload_finish(true);
            return;
        };
        while s.cursor < plan.pending.len() {
            let i = s.cursor;
            s.cursor += 1;
            if plan.completed.contains(&i) || s.only.is_some_and(|only| only != i) {
                continue;
            }
            let row = &plan.pending[i];
            if !row.valid(&self.data["files"], &self.temp["filesIndex"]) {
                continue;
            }
            let key = row.key.clone();
            let mut item = row.payload();
            item["op"] = "upload".into();
            item["destination"] = "yandex".into();
            item["automatic"] = s.automatic.into();
            item["retryUnconfirmed"] = Value::from(
                !s.automatic && (plan.started || plan.uncertain || plan.issues.contains(&key)),
            );
            s.active = Some(i);
            s.checked += 1;
            self.call(
                "yandexFiles",
                Value::Array(vec![item]),
                move |app, result| {
                    if !app.upload_authorized(revision) {
                        return;
                    }
                    let s = &mut app.files.upload;
                    if s.active != Some(i) {
                        return;
                    }
                    s.active = None;
                    let Some(plan) = &mut s.ready else {
                        app.upload_finish(true);
                        return;
                    };
                    if let Ok(value) = result
                        && value["id"].as_str().is_some_and(digest)
                    {
                        s.sent += 1;
                        plan.completed.insert(i);
                        plan.issues.remove(&key);
                    } else {
                        s.failures += 1;
                        plan.issues.insert(key);
                    }
                    if s.failures >= 3 {
                        app.upload_finish(true)
                    } else {
                        app.upload_next()
                    }
                },
            );
            return;
        }
        self.upload_finish(false)
    }

    pub(super) fn uploads_panel(&mut self, ui: &mut Ui) {
        if self.remote["account"].is_null() {
            return;
        }
        heading(ui, local("Файлы в Яндекс Музыке", "Files in Yandex Music"));
        let mut auto = self.settings()["yandexFilesAuto"] == true;
        if check(
            ui,
            local("Автозагрузка файлов", "Automatic uploads"),
            &mut auto,
        ) {
            if !auto {
                self.upload_stop()
            }
            self.set("yandexFilesAuto", auto.into());
            self.upload_tick();
        }
        note(
            ui,
            local(
                "Файлы этого профиля попадут в приватный плейлист «Luma · Мои файлы». Загружайте только записи, на которые у вас есть права.",
                "Files owned by this profile go to the private “Luma · Мои файлы” playlist. Only upload recordings you have permission to share.",
            ),
        );
        if self.file_uid().is_none() {
            note(
                ui,
                local(
                    "Передача приостановлена в офлайн- и приватном режимах.",
                    "Uploads are paused in offline and private mode.",
                ),
            );
            return;
        }
        let s = &mut self.files.upload;
        if !s.report.is_empty() {
            note(ui, &s.report)
        }
        if !s.error.is_empty() {
            note(ui, &s.error)
        }
        if s.busy {
            if let Some(plan) = &s.ready {
                note(
                    ui,
                    &format!(
                        "{} {} / {} · {} {}",
                        local("Проверено", "Checked"),
                        s.checked,
                        plan.pending.len(),
                        local("Отправлено", "Sent"),
                        s.sent
                    ),
                )
            } else if let Some(preview) = &s.preparing {
                note(
                    ui,
                    &format!(
                        "{} · {} / {}",
                        local("Проверено", "Checked"),
                        preview.offset,
                        rows(&self.data["files"]).len()
                    ),
                );
            } else {
                note(
                    ui,
                    local(
                        "Проверяем файлы и владельцев…",
                        "Checking files and owners…",
                    ),
                )
            }
            if button(ui, "X", local("Остановить", "Stop"), false, true) {
                self.upload_stop()
            }
            return;
        }
        let Some(plan) = &s.ready else {
            if button(
                ui,
                "CloudUpload",
                local("Выбрать файлы для отправки", "Review uploads"),
                false,
                !self.files.catalog.sending,
            ) {
                self.upload_begin(false, false, None)
            }
            return;
        };
        let count = plan.pending.len();
        heading(
            ui,
            &format!(
                "{} · {count} · {}",
                local("К отправке", "Ready to upload"),
                size(plan.bytes)
            ),
        );
        if plan.uncertain || plan.started {
            note(
                ui,
                local(
                    "Перед повтором проверьте плейлист в Яндексе. Часть загрузок могла завершиться без подтверждения.",
                    "Check Yandex before retrying. Some uploads may have completed without confirmation.",
                ),
            )
        }
        for (r, n) in &plan.excluded {
            note(ui, &format!("{} · {n}", reason(r)))
        }
        let mut retry = None;
        if !plan.issues.is_empty() {
            note(
                ui,
                &format!("{} · {}", local("С ошибками", "Failed"), plan.issues.len()),
            );
            paginate(ui, &mut s.page, plan.issues.len(), 10);
            for &i in plan.issue_slots.iter().skip(s.page * 10).take(10) {
                let Some(t) = plan.pending.get(i) else {
                    continue;
                };
                ui.horizontal_wrapped(|ui| {
                    if button(ui, "RefreshCw", local("Повторить", "Retry"), false, true) {
                        retry = Some(i)
                    }
                    ui.add(egui::Label::new(&t.title).truncate());
                });
            }
        }
        let mut send = false;
        let mut clear = false;
        ui.horizontal_wrapped(|ui| {
            if count > 0 {
                send = button(
                    ui,
                    "CloudUpload",
                    if plan.started {
                        local("Продолжить", "Resume")
                    } else {
                        local("Загрузить", "Upload")
                    },
                    true,
                    !self.files.catalog.sending,
                )
            }
            clear = button(
                ui,
                "X",
                if count > 0 {
                    local("Отмена", "Cancel")
                } else {
                    local("Закрыть", "Close")
                },
                false,
                true,
            );
        });
        if clear {
            s.ready = None
        } else if send || retry.is_some() {
            self.upload_begin(false, true, retry)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, request};
    use super::*;
    use crate::Event;

    #[test]
    fn preview_pages_are_bounded_and_cancel_discards_every_partial_row() {
        let mut app = fixture();
        app.data["files"] = Value::Array((0..PREVIEW_BATCH * 2 + 5).map(|i|
            json!({"file":format!("f{i}"),"id":format!("local-f{i}"),"title":"Synth","digest":format!("{i:064x}")})
        ).collect());
        app.reindex();
        app.upload_begin(false, false, None);
        ok(&mut app, "yandexFiles", json!({"files":[]}));
        for expected in [PREVIEW_BATCH, PREVIEW_BATCH, 5] {
            let r = request(&mut app, "yandexFiles");
            let keys = r.args[0]["keys"].as_array().unwrap();
            assert_eq!(keys.len(), expected);
            assert!(app.files.upload.ready.is_none());
            let reply = Value::Array(keys.iter().map(|k| json!({"key":k,"size":39})).collect());
            app.receive(Event::Result(r.id, Ok(reply)));
        }
        let plan = app.files.upload.ready.as_ref().unwrap();
        assert_eq!(plan.pending.len(), PREVIEW_BATCH * 2 + 5);
        assert_eq!(plan.pending[PREVIEW_BATCH].key, format!("f{PREVIEW_BATCH}"));
        assert!(app.requests().is_empty());
        app.upload_begin(false, false, None);
        ok(&mut app, "yandexFiles", json!({"files":[]}));
        let old = request(&mut app, "yandexFiles");
        app.files_suspend();
        let stop = request(&mut app, "yandexFiles");
        assert_eq!(stop.args[0]["op"], "cancel");
        app.receive(Event::Result(old.id, Ok(json!([{"key":"f1","size":50}]))));
        assert!(!app.files.upload.busy);
        assert!(app.files.upload.ready.is_none() && app.files.upload.preparing.is_none());
        assert!(app.requests().is_empty());
    }

    #[test]
    fn auto_skips_synced_pages_without_recursive_dispatch_or_more_owner_queries() {
        let mut app = fixture();
        app.data["settings"]["yandexFilesAuto"] = true.into();
        let hash = "a".repeat(64);
        app.data["files"] = Value::Array(vec![
            json!({"file":"stored","id":"local-stored","digest":hash});
            PREVIEW_BATCH * 3
        ]);
        app.upload_tick();
        app.upload_begin(true, false, None);
        ok(&mut app, "yandexFiles", json!({"files":[{"id":hash}]}));
        for _ in 0..3 {
            assert!(app.files.upload.busy);
            app.upload_tick();
        }
        assert!(!app.files.upload.busy);
        assert!(app.requests().is_empty());
    }

    fn start(app: &mut Luma) {
        app.upload_begin(false, false, None);
        ok(app, "yandexFiles", json!({"files":[],"uncertain":1}));
        let sizes = request(app, "yandexFiles");
        assert_eq!(sizes.args[0]["op"], "owned");
        assert!(sizes.args[0]["sizes"] == true);
        app.receive(Event::Result(
            sizes.id,
            Ok(json!([
                {"key":"one","size":1000,"modified":17.5},
                {"key":"two","size":2000,"modified":21.5}
            ])),
        ));
    }

    #[test]
    fn manual_review_checks_ownership_inventory_and_revision() {
        let mut app = fixture();
        start(&mut app);
        let plan = app.files.upload.ready.as_ref().unwrap();
        assert_eq!(plan.bytes, 3000);
        assert_eq!(plan.excluded["owner"], 1);
        assert!(app.requests().is_empty());
        app.data["files"][1]["title"] = "Corrected".into();
        app.uploads_changed();
        assert_eq!(app.files.upload.ready.as_ref().unwrap().bytes, 1000);
        app.upload_begin(false, true, None);
        ok(&mut app, "yandexFiles", json!({"files":[]}));
        let transfer = request(&mut app, "yandexFiles");
        assert_eq!(transfer.args[0]["key"], "one");
        assert_eq!(transfer.args[0]["expectedSize"], 1000);
        assert_eq!(transfer.args[0]["retryUnconfirmed"], true);
        assert_eq!(transfer.args[0]["destination"], "yandex");
        assert!(transfer.args[0]["path"].is_null());
        app.upload_stop();
        let cancel = request(&mut app, "yandexFiles");
        assert_eq!(cancel.args[0], json!({"op":"cancel","uploadKey":"one"}));
        app.receive(Event::Result(transfer.id, Ok(json!({"id":"a".repeat(64)}))));
        assert!(!app.files.upload.busy);
        assert_eq!(app.files.upload.sent, 0);
    }

    #[test]
    fn inactive_auto_never_dispatches_and_manual_retry_only_revisits_failed_item() {
        let mut app = fixture();
        app.upload_tick();
        assert!(app.files.upload.next_auto.is_none());
        assert!(app.requests().is_empty());
        start(&mut app);
        app.upload_begin(false, true, None);
        ok(
            &mut app,
            "yandexFiles",
            json!({"files":[{"id":"a".repeat(64)}]}),
        );
        let send = request(&mut app, "yandexFiles");
        assert_eq!(send.args[0]["key"], "two");
        app.receive(Event::Result(send.id, Err("temporary".into())));
        let remaining = app.files.upload.ready.as_ref().unwrap();
        assert_eq!(remaining.pending.len(), 1);
        assert!(remaining.issues.contains("two"));
        app.upload_begin(false, true, Some(0));
        ok(&mut app, "yandexFiles", json!({"files":[]}));
        let retry = request(&mut app, "yandexFiles");
        assert_eq!(retry.args[0]["key"], "two");
        assert_eq!(retry.args[0]["retryUnconfirmed"], true);
        app.receive(Event::Result(retry.id, Ok(json!({"id":"b".repeat(64)}))));
        assert!(app.files.upload.ready.is_none());
        assert_eq!(app.files.upload.sent, 1);
        request(&mut app, "playlists");
    }

    #[test]
    fn automatic_requires_valid_digest_never_writes_during_private_mode() {
        let mut app = fixture();
        app.data["settings"]["yandexFilesAuto"] = true.into();
        app.data["files"][0]["digest"] = Value::Null;
        app.upload_tick();
        app.files.upload.next_auto = Some(Instant::now());
        app.upload_tick();
        ok(&mut app, "yandexFiles", json!({"files":[]}));
        ok(
            &mut app,
            "yandexFiles",
            json!([{"key":"one","size":100},{"key":"two","size":180}]),
        );
        let op = request(&mut app, "yandexFiles");
        assert_eq!(op.args[0]["key"], "two");
        assert_eq!(op.args[0]["automatic"], true);
        assert_eq!(op.args[0]["retryUnconfirmed"], false);
        app.data["settings"]["privateMode"] = true.into();
        app.upload_tick();
        let stop = request(&mut app, "yandexFiles");
        assert_eq!(stop.args[0]["op"], "cancel");
        app.receive(Event::Result(op.id, Ok(json!({"id":"b".repeat(64)}))));
        app.upload_begin(false, false, None);
        assert!(app.requests().is_empty());
    }
}
