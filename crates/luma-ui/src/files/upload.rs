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
    end: Option<usize>,
    previous: Option<Value>,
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
    selection: Selection,
    excluded: BTreeMap<&'static str, usize>,
    bytes: u64,
    uncertain: bool,
    started: bool,
    issues: HashSet<String>,
    issue_slots: Vec<usize>,
    completed: HashSet<usize>,
}

// A 100k-file preview must not clone all keys just to change "select all".
#[derive(Default)]
struct Selection {
    only_marked: bool,
    keys: HashSet<String>,
    bytes: u64,
}

impl Selection {
    fn includes(&self, row: &Pending) -> bool {
        self.keys.contains(&row.key) == self.only_marked
    }

    fn toggle(&mut self, row: &Pending) {
        if self.keys.remove(&row.key) {
            self.bytes = self.bytes.saturating_sub(row.size);
        } else {
            self.keys.insert(row.key.clone());
            self.bytes += row.size;
        }
    }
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
    fn selected(&self) -> (usize, u64) {
        let s = &self.selection;
        if s.only_marked {
            (s.keys.len(), s.bytes)
        } else {
            (
                self.pending.len().saturating_sub(s.keys.len()),
                self.bytes.saturating_sub(s.bytes),
            )
        }
    }

    fn confirm(&mut self) -> bool {
        let (count, bytes) = self.selected();
        if count == 0 {
            return false;
        }
        if count != self.pending.len() {
            self.pending.retain(|row| self.selection.includes(row));
            self.bytes = bytes;
        }
        self.selection = Selection::default();
        true
    }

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
                if self.selection.keys.remove(&row.key) {
                    self.selection.bytes = self.selection.bytes.saturating_sub(row.size);
                }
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
    pub(super) fn file_upload_open(&mut self, track: Option<&Value>) {
        let target = match track {
            Some(t) => {
                if self.file_index(t).is_none() {
                    self.notice(local(
                        "Добавьте файл в медиатеку.",
                        "Add this file to your library first.",
                    ));
                    return;
                }
                Some(id_of(t))
            }
            None => None,
        };
        let running = self.files.upload.busy;
        if !running {
            self.files.upload_target = target;
            self.files.upload.ready = None;
            self.files.upload.report.clear();
            self.files.upload.error.clear();
        }
        self.nav.modal.clear();
        self.nav.drawer.clear();
        self.file_page(Page::Uploads);
        if !running && self.file_uid().is_some() && !self.files.catalog.sending {
            self.upload_begin(false, false, None);
        }
    }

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
        if (failed || s.failures > 0) && s.error.is_empty() {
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
            self.refresh_catalog_lists()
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
            || s.ready
                .as_ref()
                .is_some_and(|plan| !plan.pending.is_empty())
            || self.files.catalog.sending
            || matches!(self.files.page, Page::Catalog | Page::Uploads)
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
        let target = if !send && !automatic && self.files.page == Page::Uploads {
            self.files.upload_target.clone()
        } else {
            None
        };
        let s = &mut self.files.upload;
        if s.busy
            || self.files.catalog.sending
            || (automatic && !allowed)
            || (send && (s.ready.is_none() || s.account != account))
        {
            return;
        }
        if send
            && let Some(plan) = &mut s.ready
            && !plan.confirm()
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
                        let mut offset = 0;
                        let mut end = None;
                        let mut previous = None;
                        if let Some(id) = target {
                            let Some(n) = app.temp["filesIndex"][&id]
                                .as_u64()
                                .map(|n| n as usize)
                                .filter(|&n| app.data["files"][n]["id"] == id)
                            else {
                                app.upload_finish(true);
                                app.files.upload.error = local(
                                    "Трек удалён или перемещён. Выберите его заново.",
                                    "This track was moved or removed. Select it again.",
                                )
                                .into();
                                return;
                            };
                            offset = n;
                            end = Some(n + 1);
                            previous = files
                                .iter()
                                .find(|row| {
                                    row["accepted"] == 1
                                        && row["id"] == app.data["files"][n]["digest"]
                                })
                                .cloned();
                        }
                        app.files.upload.preparing = Some(Prepare {
                            offset,
                            end,
                            previous,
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
        let limit = p.end.unwrap_or(files.len()).min(files.len());
        if p.offset >= limit {
            s.ready = s.preparing.take().map(|p| p.plan);
            if s.automatic {
                self.upload_next()
            } else {
                s.busy = false;
            }
            return;
        }
        let end = (p.offset + PREVIEW_BATCH).min(limit);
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
                let accepted = p.previous.take().and_then(|row| {
                    let key = batch.first()?["file"].as_str()?;
                    entries
                        .iter()
                        .any(|e| e["key"] == key && e["issue"].is_null())
                        .then(|| (s.account.clone(), key.to_owned(), row))
                });
                p.append(batch, &entries, s.automatic);
                if let Some((uid, key, receipt)) = accepted
                    && app.bind_upload(&uid, &key, &receipt)
                {
                    app.changed("edits");
                }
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
                    let mut link = None;
                    if let Ok(value) = &result
                        && value["id"].as_str().is_some_and(digest)
                        && plan.pending.get(i).is_some_and(|item| {
                            item.digest.is_empty() || item.digest == value["id"]
                        })
                    {
                        s.sent += 1;
                        plan.completed.insert(i);
                        plan.issues.remove(&key);
                        link = Some((s.account.clone(), key, value));
                    } else {
                        s.failures += 1;
                        if let Err(error) = &result {
                            s.error = upload_error(error).into();
                        }
                        plan.issues.insert(key);
                    }
                    let failed = s.failures >= 3;
                    if let Some((uid, key, receipt)) = link
                        && app.bind_upload(&uid, &key, receipt)
                    {
                        app.changed("edits");
                    }
                    if failed {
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
        let manual = self.files.page == Page::Uploads && self.nav.page == "tools";
        if self.remote["account"].is_null() {
            if manual {
                note(
                    ui,
                    local(
                        "Войдите в Яндекс Музыку и выберите файлы, добавленные в этом профиле.",
                        "Sign in to Yandex Music and select files added in this profile.",
                    ),
                );
                if button(
                    ui,
                    "UserRound",
                    local("Войти через Яндекс", "Sign in with Yandex"),
                    true,
                    true,
                ) {
                    self.begin_login();
                }
            }
            return;
        }
        if !manual {
            heading(ui, local("Файлы в Яндекс Музыке", "Files in Yandex Music"));
        }
        let mut auto = self.settings()["yandexFilesAuto"] == true;
        if !manual
            && check(
                ui,
                local("Автозагрузка файлов", "Automatic uploads"),
                &mut auto,
            )
        {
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
        if self.files.catalog.sending {
            note(
                ui,
                local(
                    "Дождитесь завершения экспорта плейлиста.",
                    "Wait for the playlist export to finish.",
                ),
            );
            return;
        }
        let single = manual && self.files.upload_target.is_some();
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
            } else if let Some(preview) = &s.preparing
                && preview.end.is_none()
            {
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
        let Some(plan) = &mut s.ready else {
            if button(
                ui,
                "CloudUpload",
                if single {
                    local("Проверить трек", "Review track")
                } else {
                    local("Выбрать файлы для отправки", "Review uploads")
                },
                false,
                !self.files.catalog.sending,
            ) {
                self.upload_begin(false, false, None)
            }
            return;
        };
        let count = plan.pending.len();
        let (chosen, bytes) = plan.selected();
        heading(
            ui,
            &format!(
                "{} · {chosen} · {}",
                local("К отправке", "Ready to upload"),
                size(bytes)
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
            if single {
                note(ui, single_reason(r))
            } else {
                note(ui, &format!("{} · {n}", reason(r)))
            }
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
        } else if count > 0 {
            if !single && count > 1 {
                let mut all = chosen == count;
                let mixed = chosen > 0 && !all;
                if ui
                    .add(
                        egui::Checkbox::new(&mut all, local("Выбрать все", "Select all"))
                            .indeterminate(mixed),
                    )
                    .changed()
                {
                    plan.selection = Selection {
                        only_marked: !all,
                        ..Default::default()
                    };
                }
            }
            paginate(ui, &mut s.page, count, 10);
            for row in plan.pending.iter().skip(s.page * 10).take(10) {
                let caption = format!("{} · {} · {}", row.title, row.artist, size(row.size));
                if single {
                    ui.add(egui::Label::new(&caption).truncate())
                        .on_hover_text(&caption);
                } else {
                    let mut included = plan.selection.includes(row);
                    ui.push_id(&row.key, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        if ui
                            .checkbox(&mut included, caption.as_str())
                            .on_hover_text(&caption)
                            .changed()
                        {
                            plan.selection.toggle(row);
                        }
                    });
                }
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
                    !self.files.catalog.sending && plan.selected().0 > 0,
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
            s.ready = None;
            if manual {
                if self.nav.previous.is_empty() {
                    self.navigate("files");
                } else {
                    self.history_go(false);
                }
            }
        } else if send || retry.is_some() {
            self.upload_begin(false, true, retry)
        }
    }
}
fn single_reason(reason: &str) -> &'static str {
    match reason {
        "owner" => local(
            "Отправить файл может только профиль, который его добавил. Переключитесь на этот профиль.",
            "Only the profile that added the file can upload it. Switch to that profile.",
        ),
        "already" => local(
            "Трек уже загружен в Яндекс Музыку.",
            "This track is already in Yandex Music.",
        ),
        "missing" => local(
            "Файл не найден. Проверьте папку в «Моих файлах».",
            "Source file missing. Check the folder in My Files.",
        ),
        "reindex" | "changedFile" => local(
            "Файл изменился. Обновите папку и повторите проверку.",
            "File changed. Rescan the folder and try again.",
        ),
        _ => local(
            "Формат не поддерживается или размер файла больше 1 ГиБ.",
            "Unsupported format or file larger than 1 GiB.",
        ),
    }
}

fn upload_error(error: &str) -> &'static str {
    match error {
        "Файл не принадлежит этому профилю." => single_reason("owner"),
        "Запись изменилась. Пересканируйте папку." => {
            single_reason("changedFile")
        }
        "Файл потерян" => single_reason("missing"),
        "Проверьте приватность плейлиста «Luma · Мои файлы» в Яндекс Музыке." => {
            local(
                "Верните плейлисту «Luma · Мои файлы» статус приватного и повторите отправку.",
                "Make “Luma · Мои файлы” private again, then retry.",
            )
        }
        "Яндекс отклонил загрузку файла" => local(
            "Яндекс отклонил файл. Проверьте формат и ограничения аккаунта.",
            "Yandex rejected the file. Check its format and your account limits.",
        ),
        _ => local(
            "Загрузка не подтверждена. Проверьте подключение и плейлист перед повтором.",
            "Upload not confirmed. Check your connection and playlist before retrying.",
        ),
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, request};
    use super::*;
    use crate::Event;

    #[test]
    fn empty_preview_does_not_suspend_automatic_uploads() {
        let mut a = fixture();
        a.data["settings"]["yandexFilesAuto"] = true.into();
        let hash = "a".repeat(64);
        a.data["files"] = json!([{"file":"stored","id":"local-stored","digest":hash}]);
        a.upload_tick();
        a.upload_begin(false, false, None);
        ok(&mut a, "yandexFiles", json!({"files":[{"id":hash}]}));
        ok(
            &mut a,
            "yandexFiles",
            json!([{"key":"stored","size":1000,"modified":17.5}]),
        );
        a.upload_tick();
        assert!(!a.files.upload.busy);
        assert_eq!(a.files.upload.ready.as_ref().unwrap().pending.len(), 0);
        assert!(a.files.upload.ready.is_some());
        a.nav.page = "home".into();
        a.files_enter();
        a.data["files"]
            .as_array_mut()
            .unwrap()
            .push(json!({"file":"new","id":"local-new","digest":"b".repeat(64)}));
        a.reindex();
        a.uploads_changed();
        a.upload_tick();
        a.requests();
        for _ in 0..3 {
            a.files.upload.next_auto = Some(Instant::now());
            a.upload_tick();
        }
        assert!(
            a.requests().iter().any(|r| r.name == "yandexFiles"),
            "manual draft still blocks auto"
        );
    }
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
    fn batch_review_respects_deselection_and_never_implicitly_reselects_changed_files() {
        let mut a = fixture();
        start(&mut a);
        let plan = a.files.upload.ready.as_mut().unwrap();
        plan.selection.toggle(&plan.pending[0]);
        assert_eq!(plan.selected(), (1, 2000));
        plan.selection.toggle(&plan.pending[1]);
        assert_eq!(plan.selected(), (0, 0));
        a.upload_begin(false, true, None);
        assert!(a.requests().is_empty());
        let plan = a.files.upload.ready.as_mut().unwrap();
        plan.selection = Selection {
            only_marked: true,
            ..Default::default()
        };
        plan.selection.toggle(&plan.pending[1]);
        assert_eq!(plan.selected(), (1, 2000));
        a.data["files"][0]["title"] = "Changed".into();
        a.uploads_changed();
        assert_eq!(a.files.upload.ready.as_ref().unwrap().selected(), (1, 2000));
        a.upload_begin(false, true, None);
        ok(&mut a, "yandexFiles", json!({"files":[]}));
        let send = request(&mut a, "yandexFiles");
        assert_eq!(send.args[0]["key"], "two");
        a.receive(Event::Result(
            send.id,
            Ok(json!({"id":"b".repeat(64),"track":"55"})),
        ));
        assert!(a.requests().iter().all(|r| r.name != "yandexFiles"));
        assert_eq!(a.files.upload.sent, 1);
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

#[cfg(test)]
mod targeted {
    use super::super::tests::{fixture, ok, request};
    use super::*;
    use crate::Event;

    fn start(a: &mut Luma, inventory: Value) {
        let t = a.data["files"][1].clone();
        a.file_upload_open(Some(&t));
        assert_eq!(a.files.page, Page::Uploads);
        let q = request(a, "yandexFiles");
        assert_eq!(q.args[0]["op"], "files");
        a.receive(Event::Result(q.id, Ok(inventory)));
        let sizes = request(a, "yandexFiles");
        assert_eq!(
            sizes.args[0],
            json!({"op":"owned","sizes":true,"keys":["two"]})
        );
        a.receive(Event::Result(
            sizes.id,
            Ok(json!([{"key":"two","size":720,"modified":12.}])),
        ));
    }
    #[test]
    fn one_selected_file_requires_consent_and_ack_before_it_is_linked() {
        let mut a = fixture();
        a.data["trackAppearance"] = json!({"local-two":{"title":"Private title"}});
        start(&mut a, json!({"files":[]}));
        let plan = a.files.upload.ready.as_ref().unwrap();
        assert_eq!(plan.pending.len(), 1);
        assert_eq!(plan.pending[0].index, 1);
        assert_eq!(plan.pending[0].title, "Cloud");
        assert!(!a.files.upload.busy);
        assert!(a.requests().is_empty());
        a.upload_begin(false, true, None);
        a.upload_begin(false, true, None);
        ok(&mut a, "yandexFiles", json!({"files":[]}));
        let upload = request(&mut a, "yandexFiles");
        assert_eq!(upload.args[0]["op"], "upload");
        assert_eq!(upload.args[0]["key"], "two");
        assert_eq!(upload.args[0]["automatic"], false);
        assert_eq!(upload.args[0]["title"], "Cloud");
        assert!(!upload.args.to_string().contains("Private title"));
        let track = json!({"id":"274","title":"Uploaded","artist":"Nova"});
        assert_eq!(a.resolve(&track), track);
        a.receive(Event::Result(
            upload.id,
            Ok(json!({"id":"b".repeat(64),"track":"274"})),
        ));
        assert_eq!(a.files.upload.sent, 1);
        assert!(a.files.upload.ready.is_none());
        assert_eq!(a.data["edits"]["274"]["localId"], "local-two");
        assert_eq!(a.data["edits"]["274"]["uploader"], "18");
        a.remote["account"]["offline"] = true.into();
        let mut local = a.resolve(&track);
        assert_eq!(local["file"], "two");
        assert_eq!(local["title"], track["title"]);
        assert_eq!(local["uploadedSource"], true);
        assert_eq!(local["changed"], true);
        Luma::strip_track_appearance(&mut local);
        assert_eq!(local, track);
        a.data["choices"]["274"] = "catalog".into();
        assert_eq!(a.resolve(&track), track);
        a.data["choices"]["274"] = "auto".into();
        a.remote["account"]["uid"] = "19".into();
        assert_eq!(a.resolve(&track), track);
        a.remote["account"]["uid"] = "18".into();
        a.data["files"][1]["digest"] = "e".repeat(64).into();
        assert_eq!(a.resolve(&track), track);
    }

    #[test]
    fn a_previous_receipt_links_without_a_second_upload_or_replacing_manual_edits() {
        let mut a = fixture();
        let receipt = json!({"id":"b".repeat(64),"track":"456","accepted":1});
        start(&mut a, json!({"files":[receipt]}));
        assert_eq!(a.data["edits"]["456"]["file"], "two");
        assert_eq!(
            a.files.upload.ready.as_ref().unwrap().excluded["already"],
            1
        );
        assert!(a.requests().iter().all(|r| r.name != "yandexFiles"));
        let track = json!({"id":"456","title":"Cloud"});
        a.data["edits"]["456"] = json!({"file":"custom"});
        assert!(!a.bind_upload("18", "two", &receipt));
        assert_eq!(a.resolve(&track)["file"], "custom");
        a.data["edits"] = json!({});
        assert!(!a.bind_upload("18", "one", &receipt));
        assert!(!a.bind_upload("19", "two", &receipt));
        assert!(!a.bind_upload(
            "18",
            "two",
            &json!({"track":"456","accepted":0,"id":"b".repeat(64)})
        ));
    }

    #[test]
    fn private_offline_unowned_missing_and_stale_targets_never_widen_to_the_library() {
        for mode in ["private", "offline", "signed-out"] {
            let mut a = fixture();
            match mode {
                "private" => a.data["settings"]["privateMode"] = true.into(),
                "offline" => a.remote["account"]["offline"] = true.into(),
                _ => a.remote["account"] = Value::Null,
            }
            let t = a.data["files"][0].clone();
            a.file_upload_open(Some(&t));
            assert!(a.requests().iter().all(|r| r.name != "yandexFiles"));
        }
        let mut a = fixture();
        let t = a.data["files"][0].clone();
        a.file_upload_open(Some(&t));
        a.data["files"].as_array_mut().unwrap().remove(0);
        a.reindex();
        ok(&mut a, "yandexFiles", json!({"files":[]}));
        assert!(!a.files.upload.busy);
        assert!(!a.files.upload.error.is_empty());
        assert!(a.requests().is_empty());
        for (result, reason) in [
            (json!([]), "owner"),
            (json!([{"key":"one","issue":"missing"}]), "missing"),
        ] {
            let mut a = fixture();
            a.file_upload_open(Some(&t));
            ok(&mut a, "yandexFiles", json!({"files":[]}));
            ok(&mut a, "yandexFiles", result);
            let plan = a.files.upload.ready.as_ref().unwrap();
            assert!(plan.pending.is_empty());
            assert_eq!(plan.excluded[reason], 1);
            assert!(a.requests().is_empty());
        }
    }
}
