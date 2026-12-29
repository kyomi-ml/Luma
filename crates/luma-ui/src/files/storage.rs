use super::*;

pub(super) fn size(bytes: u64) -> String {
    let names = if english() {
        ["B", "KiB", "MiB", "GiB", "TiB"]
    } else {
        ["Б", "КиБ", "МиБ", "ГиБ", "ТиБ"]
    };
    let mut n = bytes as f64;
    let mut unit = 0;
    while n >= 1024. && unit < 4 {
        n /= 1024.;
        unit += 1
    }
    if unit == 0 {
        format!("{bytes} {}", names[0])
    } else {
        format!("{n:.1} {}", names[unit])
    }
}

fn date(ms: u64) -> String {
    if !(1..32_503_680_000_000).contains(&ms) {
        return "—".into();
    }
    let seconds = ms / 1000;
    let mut day = seconds / 86400;
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let mut year = 1970;
    loop {
        let n = 365 + u64::from(leap(year));
        if day < n {
            break;
        }
        day -= n;
        year += 1;
    }
    let mut month = 1;
    for days in [
        31,
        28 + u64::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ] {
        if day < days {
            break;
        }
        day -= days;
        month += 1;
    }
    format!(
        "{:02}.{:02}.{year} · {:02}:{:02} UTC",
        day + 1,
        month,
        (seconds / 3600) % 24,
        (seconds / 60) % 60
    )
}

#[derive(Default)]
pub(super) struct Copies {
    opened: bool,
    pending: bool,
    error: bool,
    snapshots: Value,
    snapshot: Value,
    playlists: Value,
    page: usize,
    confirm: Option<(&'static str, Value)>,
}

#[derive(Default)]
pub(super) struct Cache {
    report: Value,
    pending: bool,
    failed: bool,
    pinned: bool,
    confirm: bool,
}

fn backup_label(row: &Value) -> String {
    let label = if row["damaged"] == true {
        local("Повреждённая копия", "Damaged backup")
    } else if row["automatic"] == true {
        local("Перед восстановлением", "Before restore")
    } else {
        local("Ручная копия", "Manual backup")
    };
    format!(
        "{} · {label} · {}",
        date(row["createdAt"].as_u64().unwrap_or_default()),
        size(row["bytes"].as_u64().unwrap_or_default())
    )
}

impl Luma {
    pub(super) fn backup_command(&mut self, op: &'static str, item: Value) {
        if !self.interactive() || self.files.copies.pending || self.files.folder.applying {
            return;
        }
        self.files.copies.pending = true;
        self.files.copies.error = false;
        let restoring = matches!(op, "backupRestore" | "backupRestorePlaylist");
        let resume_metadata = !self.files.meta.paused;
        let epoch = self.epoch;
        let run = move |app: &mut Luma| {
            if epoch != app.epoch {
                return;
            }
            let args = match op {
                "backupPlaylists" | "backupRestore" | "backupDelete" => json!([item["id"]]),
                "backupRestorePlaylist" => {
                    json!([{"id":{"snapshot":app.files.copies.snapshot["id"],"slot":item["slot"],"playlist":item["id"]}}])
                }
                _ => json!([]),
            };
            // During a restore the database replaces the profile and increments
            // its epoch. Fence off writes from the old UI until a fresh open.
            if restoring {
                app.ready = false;
                app.loading = true
            }
            app.call(op, args, move |app, reply| {
                if epoch != app.epoch {
                    return;
                }
                app.files.copies.pending = false;
                let Ok(out) = reply else {
                    if restoring {
                        app.ready = true;
                        app.loading = false;
                        app.storage.switching = false;
                        if resume_metadata {
                            app.metadata_restart();
                        }
                    }
                    app.files.copies.error = true;
                    return;
                };
                app.files.copies.confirm = None;
                match op {
                    "backupList" => {
                        app.files.copies.snapshots = out;
                        app.files.copies.opened = true;
                    }
                    "backupPlaylists" => {
                        app.files.copies.playlists = out;
                        app.files.copies.snapshot = item;
                        app.files.copies.page = 0;
                    }
                    "backupCreate" | "backupDelete" => {
                        app.notice(if op == "backupCreate" {
                            local("Резервная копия создана", "Backup created")
                        } else {
                            local("Копия удалена", "Backup deleted")
                        });
                        app.backup_command("backupList", Value::Null);
                    }
                    "backupRestore" | "backupRestorePlaylist" => app.load(),
                    _ => {}
                }
            })
        };
        if restoring {
            self.profile_after_save(move |app, decision| match decision {
                crate::ProfileDecision::Apply => run(app),
                crate::ProfileDecision::Stay => {
                    app.files.copies.pending = false;
                    app.files.copies.confirm = None;
                    if resume_metadata {
                        app.metadata_restart();
                    }
                }
            });
        } else if op == "backupCreate" {
            self.after_save(run)
        } else {
            run(self)
        }
    }

    fn backup_confirm(&mut self, ui: &mut Ui, op: &'static str, item: Value) {
        let remove = op == "backupDelete";
        let label = if op == "backupRestorePlaylist" {
            title_of(&item).to_owned()
        } else {
            backup_label(&item)
        };
        card(ui, |ui| {
            heading(ui, &label);
            note(
                ui,
                match op {
                    "backupRestorePlaylist" => local(
                        "Заменить этот плейлист его сохранённой версией? Остальные списки сохранятся. Будет создана резервная копия.",
                        "Restore the saved version of this playlist? Other playlists are preserved. A safety backup will be created.",
                    ),
                    "backupRestore" => local(
                        "Восстановить профиль из этой копии? Воспроизведение остановится. Текущее состояние сохранится в отдельной копии.",
                        "Restore this profile? Playback will stop. The current state will be backed up first.",
                    ),
                    _ => local(
                        "Удалить эту резервную копию? Отменить удаление нельзя.",
                        "Delete this backup? This cannot be undone.",
                    ),
                },
            );
            ui.horizontal_wrapped(|ui| {
                if button(ui, "X", local("Отмена", "Cancel"), false, true) {
                    self.files.copies.confirm = None
                }
                if button(
                    ui,
                    if remove { "Trash2" } else { "RotateCcw" },
                    if remove {
                        local("Удалить копию", "Delete backup")
                    } else {
                        local("Восстановить", "Restore")
                    },
                    true,
                    !self.files.folder.applying,
                ) {
                    self.backup_command(op, item)
                }
            });
        })
    }

    fn backup_playlists(&mut self, ui: &mut Ui) {
        let state = &mut self.files.copies;
        let lists = rows(&state.playlists);
        heading(ui, &backup_label(&state.snapshot));
        if lists.is_empty() {
            note(
                ui,
                local("Плейлистов в копии нет", "No playlists in this backup"),
            )
        }
        for item in lists.iter().skip(state.page * 15).take(15) {
            card(ui, |ui| {
                heading(ui, &format!("{} · {}", title_of(item), item["count"]));
                let sample = rows(&item["sample"])
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" · ");
                if !sample.is_empty() {
                    note(ui, &sample)
                }
                if button(
                    ui,
                    "RotateCcw",
                    local("Восстановить плейлист", "Restore playlist"),
                    false,
                    item["count"].as_u64().unwrap_or_default() > 0,
                ) {
                    state.confirm = Some(("backupRestorePlaylist", item.clone()));
                }
            });
        }
        let count = lists.len();
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                "ArrowLeft",
                local("К копиям", "Back to backups"),
                false,
                true,
            ) {
                state.playlists = Value::Null;
                state.snapshot = Value::Null;
                state.page = 0;
            }
            if count > 15 {
                if button(
                    ui,
                    "ChevronLeft",
                    local("Назад", "Previous"),
                    false,
                    state.page > 0,
                ) {
                    state.page = state.page.saturating_sub(1)
                }
                note(ui, &format!("{} / {}", state.page + 1, count.div_ceil(15)));
                if button(
                    ui,
                    "ChevronRight",
                    local("Далее", "Next"),
                    false,
                    (state.page + 1) * 15 < count,
                ) {
                    state.page += 1
                }
            }
        });
    }

    pub(super) fn backup_panel(&mut self, ui: &mut Ui) {
        let state = &self.files.copies;
        if state.pending {
            note(ui, local("Работаем с копиями…", "Processing backups…"));
            return;
        }
        if state.error {
            note(
                ui,
                local(
                    "Не удалось выполнить операцию. Проверьте копию и свободное место.",
                    "Operation failed. Check the backup and free space.",
                ),
            )
        }
        if let Some((op, item)) = state.confirm.clone() {
            self.backup_confirm(ui, op, item);
            return;
        }
        if state.playlists.is_array() {
            self.backup_playlists(ui);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                "Archive",
                local("Создать копию", "Create backup"),
                false,
                !self.files.folder.applying,
            ) {
                self.backup_command("backupCreate", Value::Null)
            }
            if button(
                ui,
                "History",
                if self.files.copies.opened {
                    local("Обновить список", "Refresh list")
                } else {
                    local("Просмотреть копии", "View backups")
                },
                false,
                true,
            ) {
                self.backup_command("backupList", Value::Null)
            }
            if button(
                ui,
                "FolderOpen",
                local("Папка профиля", "Profile folder"),
                false,
                true,
            ) {
                self.action("showProfileFolder", json!([]))
            }
        });
        if !self.files.copies.opened {
            return;
        }
        let mut selected = None;
        let mut open = None;
        let list = rows(&self.files.copies.snapshots);
        if list.is_empty() {
            note(ui, local("Копий пока нет", "No backups yet"))
        }
        for item in list {
            let healthy = item["damaged"] != true;
            card(ui, |ui| {
                heading(ui, &backup_label(item));
                if healthy {
                    let stats = [
                        ("lists", local("Плейлисты", "Playlists")),
                        ("files", local("Файлы", "Files")),
                        ("queue", local("Очередь", "Queue")),
                        ("likes", local("Лайки", "Likes")),
                    ];
                    note(
                        ui,
                        &stats
                            .iter()
                            .map(|(key, label)| format!("{label} {}", item[*key]))
                            .collect::<Vec<_>>()
                            .join(" · "),
                    )
                }
                ui.horizontal_wrapped(|ui| {
                    if healthy
                        && item["lists"].as_u64().unwrap_or_default() > 0
                        && button(
                            ui,
                            "ListMusic",
                            local("Плейлисты", "Playlists"),
                            false,
                            true,
                        )
                    {
                        open = Some(item.clone())
                    }
                    if healthy
                        && button(
                            ui,
                            "RotateCcw",
                            local("Восстановить", "Restore"),
                            false,
                            true,
                        )
                    {
                        selected = Some(("backupRestore", item.clone()))
                    }
                    if button(ui, "Trash2", local("Удалить", "Delete"), false, true) {
                        selected = Some(("backupDelete", item.clone()))
                    }
                });
            });
        }
        if let Some(item) = open {
            self.backup_command("backupPlaylists", item)
        }
        self.files.copies.confirm = selected;
    }

    fn pinned_cache(&self) -> bool {
        !self.player.active["audio"].is_null()
            || self.data["choices"]
                .as_object()
                .is_some_and(|map| map.values().any(|v| v == "original"))
            || rows(&self.data["lists"]).iter().any(|l| {
                l["pinned"] == true && rows(&l["tracks"]).iter().any(|t| !t["audio"].is_null())
            })
    }

    pub(super) fn cache_request(&mut self, clear: bool) {
        if self.files.cache.pending {
            return;
        }
        let pinned = self.pinned_cache();
        let state = &mut self.files.cache;
        if clear
            && (!state.confirm
                || state.pinned != pinned
                || !state.report["token"].is_string()
                || state.report["reclaim"].as_u64().unwrap_or_default() == 0)
        {
            state.confirm = false;
            state.failed = true;
            return;
        }
        state.pending = true;
        state.failed = false;
        state.confirm = false;
        state.pinned = pinned;
        let (op, args) = if clear {
            ("clearCache", json!([state.report["token"], pinned]))
        } else {
            ("cacheReport", json!([pinned]))
        };
        self.call(op, args, |app, result| {
            let state = &mut app.files.cache;
            state.pending = false;
            if let Ok(value) = result
                && value["token"].is_string()
            {
                state.report = value
            } else {
                state.failed = true;
                state.report = Value::Null
            }
        });
    }

    pub(super) fn cache_panel(&mut self, ui: &mut Ui) {
        let s = &self.files.cache;
        if s.pending {
            note(ui, local("Проверяем хранилище…", "Checking storage…"));
            return;
        }
        if s.failed {
            note(
                ui,
                local(
                    "Обновите отчёт перед очисткой.",
                    "Refresh the report before cleanup.",
                ),
            )
        }
        if s.report.is_null() || s.failed {
            if button(
                ui,
                "Database",
                local("Оценить занятое место", "Check storage usage"),
                false,
                true,
            ) {
                self.cache_request(false)
            }
            return;
        }
        let amount = |field: &str| s.report[field].as_u64().unwrap_or_default();
        heading(
            ui,
            &format!("{} · {}", local("Занято", "Used"), size(amount("bytes"))),
        );
        let info = [
            ("catalog", local("Каталог", "Catalog")),
            ("covers", local("Обложки", "Artwork")),
            ("temp", local("Временные файлы", "Temporary files")),
            ("copies", local("Личные копии", "Personal copies")),
        ];
        for (field, name) in info {
            note(ui, &format!("{name} · {}", size(amount(field))))
        }
        if s.report["freed"].is_number() {
            note(
                ui,
                &format!(
                    "{} · {}",
                    local("Освобождено", "Freed"),
                    size(amount("freed"))
                ),
            )
        }
        if s.pinned && amount("catalog") > 0 {
            note(
                ui,
                local(
                    "Кэш оригиналов используется и защищён.",
                    "Originals in use are protected.",
                ),
            )
        }
        note(
            ui,
            local(
                "Личные копии, добавленные вами файлы и резервные копии останутся на месте.",
                "Personal copies, your own files and backups are kept.",
            ),
        );
        let reclaim = amount("reclaim");
        if s.confirm {
            heading(
                ui,
                &format!("{} {}?", local("Освободить", "Reclaim"), size(reclaim)),
            );
            ui.horizontal_wrapped(|ui| {
                if button(ui, "X", local("Отмена", "Cancel"), false, true) {
                    self.files.cache.confirm = false
                }
                if button(
                    ui,
                    "Trash2",
                    local("Очистить кэш", "Clear cache"),
                    true,
                    true,
                ) {
                    self.cache_request(true)
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                if button(ui, "RefreshCw", local("Обновить", "Refresh"), false, true) {
                    self.cache_request(false)
                }
                if reclaim > 0
                    && button(
                        ui,
                        "Trash2",
                        &format!("{} · {}", local("Освободить", "Reclaim"), size(reclaim)),
                        false,
                        true,
                    )
                {
                    self.files.cache.confirm = true
                }
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, request};
    use super::*;
    use crate::Event as HostEvent;
    #[test]
    fn staying_after_a_failed_pre_restore_save_never_overwrites_the_active_profile() {
        let mut app = fixture();
        app.changed("lists");
        app.backup_command("backupRestore", json!({"id":"snapshot"}));
        let save = request(&mut app, "storageWrite");
        assert!(!app.interactive());
        app.receive(HostEvent::Result(save.id, Err("fixture".into())));
        assert_eq!(app.nav.modal, "save-error");
        app.stay_after_save_error();
        app.nav.modal.clear();
        assert!(app.interactive());
        assert!(!app.files.copies.pending);
        app.storage.failed = None;
        app.tick_save();
        let retry = request(&mut app, "storageWrite");
        app.receive(HostEvent::Result(retry.id, Ok(true.into())));
        assert!(app.requests().iter().all(|r| r.name != "backupRestore"));
        app.backup_command("backupRestore", json!({"id":"new"}));
        let request = request(&mut app, "backupRestore");
        assert_eq!(request.args, json!(["new"]));
        app.receive(HostEvent::Result(request.id, Err("damaged backup".into())));
        assert!(app.interactive());
        assert!(app.files.copies.error);
    }
    #[test]
    fn cache_confirmation_is_invalid_when_playback_pins_change() {
        let mut app = fixture();
        app.cache_request(false);
        ok(
            &mut app,
            "cacheReport",
            json!({"token":"approved","reclaim":1024}),
        );
        app.files.cache.confirm = true;
        app.data["choices"]["42"] = "original".into();
        app.cache_request(true);
        assert!(app.requests().is_empty());
        assert!(app.files.cache.failed);
        app.cache_request(false);
        ok(
            &mut app,
            "cacheReport",
            json!({"token":"fresh","reclaim":500}),
        );
        app.files.cache.confirm = true;
        app.cache_request(true);
        let req = request(&mut app, "clearCache");
        assert_eq!(req.args, json!(["fresh", true]));
        assert_eq!(date(1_709_164_800_000), "29.02.2024 · 00:00 UTC");
    }
}
