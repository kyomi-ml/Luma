use super::*;

#[derive(Default)]
pub(super) struct Folder {
    pub job: Value,
    pub applying: bool,
    pending: Option<(u64, &'static str)>,
    due: Option<Instant>,
    checked: HashSet<String>,
    verified: usize,
    error: String,
    page: usize,
}
impl Folder {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some() || self.applying
    }
    fn interactive(&self) -> bool {
        !self.busy() || self.pending.is_some_and(|(_, op)| op == "libraryStep")
    }
    fn receive(&mut self, job: Value) {
        if job["id"] != self.job["id"] || job["stage"] != self.job["stage"] {
            self.checked.clear();
            self.page = 0;
        }
        self.verified = rows(&job["matches"])
            .iter()
            .filter(|m| m["verified"] == true)
            .count();
        self.due = (job.is_object() && job["paused"] != true && job["stage"] != "review")
            .then(|| Instant::now() + Duration::from_millis(16));
        self.job = job;
    }
}

impl Luma {
    /// A playback error may point here, but opening an OS picker still
    /// requires an explicit action on the folder page.
    pub(crate) fn locate_audio_file(&mut self) {
        self.nav.stage = false;
        self.nav.drawer.clear();
        self.file_page(Page::Folders);
        self.temp["locateAudioFile"] = true.into();
        self.temp["locateAudioFocus"] = true.into();
        self.context.request_repaint();
    }

    pub(super) fn folder_load(&mut self) {
        if !self.files.folder.busy() {
            self.folder_request("libraryStatus", json!({}))
        }
    }
    pub(crate) fn folder_choose(&mut self, repair: bool) {
        if self.files.folder.busy() || self.files.folder.job.is_object() {
            self.navigate("tools");
            return;
        }
        self.temp["locateAudioFile"] = Value::Null;
        self.folder_request(
            "libraryChoose",
            json!({"mode":if repair{"repair"}else{"add"}}),
        )
    }
    pub(super) fn folder_tick(&mut self) {
        let s = &self.files.folder;
        if s.busy() || !s.error.is_empty() {
            return;
        }
        let Some(when) = s.due else { return };
        if when > Instant::now() {
            crate::motion::repaint_in(
                &self.context,
                when.saturating_duration_since(Instant::now()),
            );
            return;
        }
        self.folder_request("libraryStep", json!({}))
    }

    fn folder_request(&mut self, op: &'static str, mut data: Value) {
        let state = &mut self.files.folder;
        if state.busy() && !(matches!(op, "libraryPause" | "libraryCancel") && state.interactive())
        {
            return;
        }
        let id = self.channel.next + 1;
        let epoch = self.epoch;
        state.pending = Some((id, op));
        state.error.clear();
        state.due = None;
        data["id"] = state.job["id"].clone();
        self.call(op, Value::Array(vec![data]), move |app, result| {
            if app.epoch != epoch || app.files.folder.pending != Some((id, op)) {
                return;
            }
            app.files.folder.pending = None;
            let out = match result {
                Ok(value) => value,
                Err(_) => {
                    app.files.folder.error = local(
                        "Проверку выполнить не удалось. Проверьте доступ к папке и повторите.",
                        "Could not scan this folder. Check access and retry.",
                    )
                    .to_owned();
                    return;
                }
            };
            let ready = out["stage"] == "review" && app.files.folder.job["stage"] != "review";
            let open = op == "libraryChoose" && out.is_object();
            app.files.folder.receive(out);
            if ready {
                app.notice(local(
                    "Папка проверена. Откройте «Мои файлы» для просмотра.",
                    "Folder checked. Open My Files to review.",
                ))
            }
            if open {
                app.navigate("tools")
            }
            app.context.request_repaint();
        })
    }

    fn folder_apply(&mut self) {
        let scan = &mut self.files.folder;
        if scan.busy() || scan.job["stage"] != "review" || self.files.picking {
            return;
        }
        scan.applying = true;
        scan.error.clear();
        let data = json!([{"id":scan.job["id"],"allow":scan.checked}]);
        self.after_save(move |app| {
            app.call("libraryApply", data, |app, result| {
                app.files.folder.applying = false;
                match result {
                    Ok(mut out) if out["files"].is_array() => {
                        // libraryCommit already wrote these records in SQLite.
                        app.data.replace("files", out["files"].take());
                        // The count can stay the same after a move or a tag
                        // repair. Refresh view caches without a second write.
                        app.revise("files");
                        app.files_replaced(out["filesIndex"].take());
                        app.files.folder.receive(Value::Null);
                        let mut report = format!(
                            "{} · {}",
                            local("Обновлено записей", "Updated tracks"),
                            out["changed"]
                        );
                        if out["conflicts"].as_u64().unwrap_or_default() > 0 {
                            report.push_str(&format!(
                                " · {} {}",
                                local("Владелец сохранён", "Owner retained"),
                                out["conflicts"]
                            ))
                        }
                        app.notice(report);
                        if out["mounted"] != true {
                            app.reload()
                        }
                    }
                    _ => {
                        app.files.folder.error = local(
                            "Не удалось применить изменения. Обновите результаты проверки.",
                            "Could not apply changes. Refresh the scan results.",
                        )
                        .to_owned()
                    }
                }
            })
        })
    }

    pub(super) fn folder_panel(&mut self, ui: &mut Ui) {
        let locate = self.temp["locateAudioFile"] == true;
        if self.temp["locateAudioFocus"].take() == true {
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
        if locate {
            if self.files.folder.job.is_object() {
                note(
                    ui,
                    local(
                        "Завершите или отмените текущую проверку, затем выберите «Найти перемещённые».",
                        "Finish or cancel the current scan, then select Locate moved files.",
                    ),
                );
            } else {
                note(
                    ui,
                    local(
                        "Выберите папку, куда перенесли запись. Перед обновлением путей проверьте найденные совпадения.",
                        "Choose the folder where you moved the recording. Review the matches before updating file paths.",
                    ),
                );
            }
        }
        ui.horizontal_wrapped(|ui| {
            let can_add = !self.files.folder.busy() && !self.files.folder.job.is_object();
            if button(
                ui,
                "FolderPlus",
                local("Добавить папку", "Add folder"),
                false,
                can_add,
            ) {
                self.folder_choose(false)
            }
            if button(
                ui,
                "FolderSearch",
                local("Найти перемещённые", "Locate moved files"),
                locate,
                can_add,
            ) {
                self.folder_choose(true)
            }
        });
        if !self.files.folder.error.is_empty() {
            note(ui, &self.files.folder.error);
            if button(
                ui,
                "RefreshCw",
                local("Повторить", "Retry"),
                false,
                !self.files.folder.busy(),
            ) {
                self.folder_load()
            }
        }
        let job = &self.files.folder.job;
        if !job.is_object() {
            if self.files.folder.busy() {
                note(ui, local("Проверяем папку…", "Checking folder…"))
            }
            return;
        }
        let repair = job["mode"] == "repair";
        let review = job["stage"] == "review";
        let paused = job["paused"] == true;
        let stage = if paused {
            local("Приостановлено", "Paused")
        } else if review {
            local("Проверка завершена", "Scan complete")
        } else if job["stage"] == "list" {
            local("Ищем музыку", "Finding music")
        } else if job["stage"] == "compare" {
            local("Сверяем медиатеку", "Checking library")
        } else {
            local("Читаем файлы", "Reading files")
        };
        let count = |field: &str| job[field].as_u64().unwrap_or_default() as usize;
        let n = count("matched");
        let s = &self.files.folder;
        card(ui, |ui| {
            heading(ui, &format!("{} · {}", stage, string(&job["folder"])));
            if review {
                if repair {
                    note(
                        ui,
                        &format!(
                            "{} {} · {} {}",
                            local("Недоступно", "Missing"),
                            count("missing"),
                            local("Проверено по содержимому", "Verified by content"),
                            s.verified
                        ),
                    );
                } else {
                    note(
                        ui,
                        &format!(
                            "{} {n} · {} {}",
                            local("Новых треков", "New tracks"),
                            local("Уже добавлено", "Already added"),
                            count("duplicates")
                        ),
                    );
                    if n > 0 {
                        note(
                            ui,
                            if job["inherited"] == true {
                                local(
                                    "Владелец папки останется прежним.",
                                    "The existing folder owner will be retained.",
                                )
                            } else {
                                local(
                                    "Новые файлы закрепятся за активным профилем. Существующие владельцы не изменятся. Локальные файлы доступны всем профилям устройства.",
                                    "The active profile owns newly added files. Existing owners are retained. All device profiles can access local files.",
                                )
                            },
                        );
                    }
                }
                if count("ambiguous") > 0 || count("skipped") > 0 {
                    note(
                        ui,
                        &format!(
                            "{} {} · {} {}",
                            local("Пропущено", "Skipped"),
                            count("skipped"),
                            local("Неоднозначных совпадений", "Ambiguous matches"),
                            count("ambiguous")
                        ),
                    )
                }
            } else if count("total") > 0 {
                ui.add(
                    egui::ProgressBar::new(count("done") as f32 / count("total") as f32)
                        .fill(white(80))
                        .text(format!("{} / {}", count("done"), count("total"))),
                );
            }
            if s.applying {
                let progress = &self.remote["folder-checked"];
                if progress["id"] == job["id"] {
                    note(
                        ui,
                        &format!(
                            "{} {} / {}",
                            local("Сверяем файлы", "Verifying files"),
                            progress["done"],
                            progress["total"]
                        ),
                    );
                } else {
                    note(ui, local("Сверяем файлы…", "Verifying files…"))
                }
            }
        });
        if repair && review {
            let matches = rows(&job["matches"]);
            if matches.len() > s.verified {
                note(
                    ui,
                    local(
                        "У старых записей без контрольной суммы проверьте пути. Отметьте только совпадающие файлы.",
                        "For old records without a checksum, verify both paths. Select only matching files.",
                    ),
                )
            }
            let p = &mut self.files.folder.page;
            for m in matches.iter().skip(*p * 20).take(20) {
                let label = format!("{} → {}", string(&m["from"]), string(&m["to"]));
                if m["verified"] == true {
                    note(ui, &format!("✓ {label}"));
                    continue;
                }
                let id = key(&m["key"]);
                let mut selected = self.files.folder.checked.contains(&id);
                if ui.checkbox(&mut selected, label).changed() {
                    if selected {
                        self.files.folder.checked.insert(id);
                    } else {
                        self.files.folder.checked.remove(&id);
                    }
                }
            }
            if matches.len() > 20 {
                ui.horizontal_wrapped(|ui| {
                    if button(ui, "ChevronLeft", local("Назад", "Previous"), false, *p > 0) {
                        *p = p.saturating_sub(1)
                    }
                    note(ui, &format!("{} / {}", *p + 1, matches.len().div_ceil(20)));
                    if button(
                        ui,
                        "ChevronRight",
                        local("Далее", "Next"),
                        false,
                        (*p + 1) * 20 < matches.len(),
                    ) {
                        *p += 1
                    }
                });
            }
        }
        let changes = if repair {
            self.files.folder.verified + self.files.folder.checked.len()
        } else {
            n
        };
        ui.horizontal_wrapped(|ui| {
            if review && n > 0 {
                if button(
                    ui,
                    "Check",
                    &format!(
                        "{} · {changes}",
                        if repair {
                            local("Обновить пути", "Update paths")
                        } else {
                            local("Добавить в медиатеку", "Add to library")
                        }
                    ),
                    true,
                    changes > 0 && !self.files.folder.busy() && !self.files.picking,
                ) {
                    self.folder_apply()
                }
            } else if !review
                && button(
                    ui,
                    if paused { "Play" } else { "Pause" },
                    if paused {
                        local("Продолжить", "Resume")
                    } else {
                        local("Пауза", "Pause")
                    },
                    false,
                    self.files.folder.interactive(),
                )
            {
                self.folder_request("libraryPause", json!({"paused":!paused}))
            }
            if button(
                ui,
                "X",
                if review && n == 0 {
                    local("Готово", "Done")
                } else {
                    local("Отменить проверку", "Cancel scan")
                },
                false,
                self.files.folder.interactive(),
            ) {
                self.folder_request("libraryCancel", json!({}))
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, request};
    use super::*;
    use crate::Event;

    #[test]
    fn locate_from_a_player_error_opens_tools_before_requesting_a_folder() {
        let mut app = fixture();
        app.nav.page = "home".into();
        app.nav.stage = true;
        app.nav.drawer = "queue".into();
        app.locate_audio_file();
        assert_eq!(app.nav.page, "tools");
        assert!(!app.nav.stage && app.nav.drawer.is_empty());
        assert!(app.files.page == Page::Folders);
        assert!(app.temp["locateAudioFile"] == true);
        assert!(app.requests().iter().all(|r| r.name != "libraryChoose"));
        app.folder_choose(true);
        let dialog = request(&mut app, "libraryChoose");
        assert_eq!(dialog.args[0]["mode"], "repair");
        assert!(app.temp["locateAudioFile"].is_null());
    }

    #[test]
    fn paused_scan_ignores_old_step_and_apply_only_dispatches_after_flush() {
        let mut app = fixture();
        app.folder_load();
        ok(
            &mut app,
            "libraryStatus",
            json!({"id":"job","stage":"read","paused":false}),
        );
        app.folder_request("libraryStep", json!({}));
        let stale = request(&mut app, "libraryStep");
        app.folder_request("libraryPause", json!({"paused":true}));
        ok(
            &mut app,
            "libraryPause",
            json!({"id":"job","stage":"read","paused":true}),
        );
        app.receive(Event::Result(
            stale.id,
            Ok(json!({"id":"job","stage":"review"})),
        ));
        assert_eq!(app.files.folder.job["paused"], true);
        app.folder_request("libraryPause", json!({"paused":false}));
        ok(
            &mut app,
            "libraryPause",
            json!({"id":"job","stage":"review","mode":"repair","matches":[{"key":"manual","verified":false},{"key":"auto","verified":true}]}),
        );
        app.files.folder.checked.insert("manual".into());
        app.changed("files");
        app.folder_apply();
        app.folder_apply();
        ok(&mut app, "storageWrite", true.into());
        let apply = request(&mut app, "libraryApply");
        assert_eq!(apply.args[0], json!({"id":"job","allow":["manual"]}));
        let revision = app.temp["catalogRevision"].clone();
        let discovery = app.temp["discoveryRevision"].clone();
        let files = app.files_revision();
        app.receive(Event::Result(
            apply.id,
            Ok(json!({"files":[{"id":"local-4","file":"four"}],"changed":1,"mounted":true})),
        ));
        assert_eq!(app.temp["filesIndex"]["local-4"], 0);
        assert_ne!(app.temp["catalogRevision"], revision);
        assert_ne!(app.temp["discoveryRevision"], discovery);
        assert_ne!(app.files_revision(), files);
        assert!(app.files.folder.job.is_null());
        assert!(!app.storage.dirty.contains("files"));
    }
}
