use super::*;
use edit::Mode;

impl Luma {
    fn active_list(&self) -> Option<&Value> {
        if self.nav.page == "shared" {
            if self.lists.shared != Access::Open {
                return None;
            }
            let list = self.profile["shared"].get(self.lists.active?)?;
            let (owner, id) = self.lists.shared_origin.as_ref()?;
            return (list["owner"] == *owner && list["id"] == *id).then_some(list);
        }
        if let Some(i) = self.lists.active
            && let Some(list) = self.data["lists"].get(i)
            && list["id"] == self.nav.target
        {
            return Some(list);
        }
        self.data["lists"].get(self.find_playlist(&self.nav.target)?)
    }

    pub(super) fn playlist_rows(&self) -> &[Value] {
        self.active_list()
            .map(|list| rows(&list["tracks"]))
            .unwrap_or_default()
    }

    pub(super) fn playlist_entry(&self, n: usize) -> Option<&Value> {
        let row = self.lists.table.shown.get(n)?;
        row.playable()
            .then(|| row.get(self.playlist_rows(), rows(&self.data["files"])))?
    }

    pub(super) fn playlist_table(&mut self) {
        if self.nav.page == "list"
            && self
                .lists
                .active
                .is_none_or(|i| self.data["lists"][i]["id"] != self.nav.target)
        {
            self.lists.active = self.find_playlist(&self.nav.target);
        }
        let source = format!(
            "{}|{}|{}|{}|{}",
            self.lists.serial,
            // Metadata refreshes do not move playlist slots. Invalidate this
            // index only when the underlying recordings or list change.
            self.files_revision(),
            self.lists_version(),
            self.playlist_rows().len(),
            rows(&self.remote["copies"]).len()
        );
        let key = if self.nav.filter.trim().is_empty() {
            source.clone()
        } else {
            format!(
                "{source}|{}|{}",
                self.temp["catalogRevision"], self.nav.filter
            )
        };
        if source != self.lists.table.source {
            self.lists.table = Table::build(
                self.playlist_rows(),
                rows(&self.data["files"]),
                rows(&self.remote["copies"]),
                self.nav.page == "shared",
            );
            self.lists.table.source = source;
        }
        if key != self.lists.table.version {
            self.lists.bulk = Default::default();
            self.lists.table.filter(&self.nav.filter);
            self.lists.table.version = key;
        }
        if self.lists.table.pending() {
            let mut table = std::mem::take(&mut self.lists.table);
            table.advance(
                self,
                self.playlist_rows(),
                rows(&self.data["files"]),
                std::time::Instant::now() + std::time::Duration::from_millis(2),
            );
            self.lists.table = table;
            if self.lists.table.pending() {
                self.context.request_repaint();
                return;
            }
        }
        let current = format!(
            "{}:{}:{}:{}",
            self.temp["queueRevision"],
            self.player.index,
            rows(&self.data["queue"]).len(),
            id_of(&self.player.active)
        );
        if self.lists.table.active_key != current {
            self.lists.table.active = self.lists.table.playing(
                self.playlist_rows(),
                rows(&self.data["files"]),
                rows(&self.data["queue"]),
                self.player.index,
            );
            self.lists.table.active_key = current;
        }
    }

    fn listen_playlist(&mut self, slot: Option<usize>) {
        let (tracks, index) =
            self.lists
                .table
                .playable_rows(self.playlist_rows(), rows(&self.data["files"]), slot);
        if !tracks.is_empty() {
            self.play_rows(Value::Array(tracks), index, false);
        }
    }

    fn copy_available(&mut self) {
        let Some(list) = self.active_list() else {
            return;
        };
        let title = title_of(list).to_owned();
        let data = rows(&list["tracks"]);
        let files = rows(&self.data["files"]);
        let table = Table::build(data, files, rows(&self.remote["copies"]), true);
        let (tracks, _) = table.playable_rows(data, files, None);
        if !tracks.is_empty() {
            self.new_playlist();
            self.temp["listName"] = json!(title);
            self.temp["copyTracks"] = Value::Array(tracks);
        }
    }

    fn playlist_unavailable(&mut self, ui: &mut Ui) {
        let shared = self.nav.page == "shared";
        if shared && self.lists.shared == Access::Loading {
            note(ui, local("Проверяем доступ…", "Checking access…"));
            return;
        }
        if shared && self.lists.shared == Access::Error {
            note(
                ui,
                local(
                    "Не удалось проверить доступ к плейлисту.",
                    "Unable to check access to the playlist.",
                ),
            );
            if button(ui, "RefreshCw", local("Повторить", "Retry"), true, true) {
                self.lists_enter();
            }
        } else {
            heading(
                ui,
                if shared {
                    local("Доступ закрыт", "Access revoked")
                } else {
                    local("Плейлист удалён", "Playlist deleted")
                },
            );
        }
        if button(
            ui,
            "LibraryBig",
            local("К медиатеке", "Library"),
            false,
            true,
        ) {
            self.temp["libraryTab"] = json!("lists");
            self.navigate("library");
        }
    }

    fn playlist_toolbar(&mut self, ui: &mut Ui) {
        let Some(list) = self.active_list() else {
            return;
        };
        let title = title_of(list).to_owned();
        let owner = string(&list["by"]).to_owned();
        let folder = string(&list["folder"]).to_owned();
        let shared = self.nav.page == "shared";
        let pinned = list["pinned"] == true;
        let public = list["shared"] == true;
        let key = self.nav.target.clone();
        let cover = if string(&list["cover"]).is_empty() {
            string(&list["tracks"][0]["cover"])
        } else {
            string(&list["cover"])
        }
        .to_owned();
        let size = if ui.available_width() > 550. {
            74.
        } else {
            58.
        };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), size), Sense::hover());
        self.cover_path(
            ui.painter(),
            egui::Rect::from_min_size(r.min, vec2(size, size)),
            &cover,
            12.,
        );
        let subtitle = if shared {
            format!(
                "{} · {}",
                owner,
                local("Только прослушивание и копирование", "Listen and copy only")
            )
        } else {
            let mut s = format!("{} · {}", local("Треков", "Tracks"), self.lists.table.total);
            if !folder.is_empty() {
                s.push_str(" · ");
                s.push_str(&folder);
            }
            if public {
                s.push_str(local(" · Общий", " · Shared"));
            }
            s
        };
        let x = r.left() + size + 16.;
        line(
            ui.painter(),
            rect(x, r.center().y - 30., r.right() - x, 34.),
            &title,
            if size > 60. { 25. } else { 19. },
            true,
            WHITE,
        );
        line(
            ui.painter(),
            rect(x, r.center().y + 4., r.right() - x, 22.),
            &subtitle,
            13.,
            false,
            MUTED,
        );
        if shared && self.lists.table.unavailable > 0 {
            note(
                ui,
                &format!(
                    "{} · {}",
                    local(
                        "При прослушивании и копировании пропускаем недоступные записи",
                        "Unavailable tracks are skipped during playback and copying"
                    ),
                    self.lists.table.unavailable
                ),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                "PlayFill",
                local("Слушать", "Play"),
                true,
                self.lists.table.playable > 0 && !self.lists.table.pending(),
            ) {
                self.listen_playlist(None);
            }
            if shared {
                let name = if self.lists.table.unavailable > 0 {
                    local("Скопировать доступные", "Copy available")
                } else {
                    local("Сохранить копию", "Save copy")
                };
                if button(
                    ui,
                    "Copy",
                    name,
                    false,
                    self.lists.table.unavailable < self.lists.table.total,
                ) {
                    self.copy_available();
                }
            } else {
                if button(ui, "Pencil", local("Изменить", "Edit"), false, true) {
                    self.playlist_editor_for(&key);
                }
                if button(ui, "Users", local("Доступ", "Sharing"), false, true) {
                    self.playlist_edit_mode(&key, Mode::Share);
                }
                if button(
                    ui,
                    "Pin",
                    if pinned {
                        local("Открепить", "Unpin")
                    } else {
                        local("Закрепить", "Pin")
                    },
                    false,
                    true,
                ) {
                    self.pin_playlist(&key);
                }
                if button(ui, "Upload", local("Экспорт", "Export"), false, true) {
                    self.temp["transferListId"] = json!(key);
                    self.navigate("transfer");
                    return;
                }
                self.file_list_actions(ui);
            }
        });
    }

    pub(crate) fn playlist_view(&mut self, ui: &mut Ui) {
        if self.active_list().is_none() {
            self.playlist_unavailable(ui);
            return;
        }
        if self.nav.modal != "track" {
            self.lists.context = None;
        }
        ui.spacing_mut().item_spacing = vec2(8., 8.);
        self.playlist_table();
        self.playlist_toolbar(ui);
        if !matches!(self.nav.page.as_str(), "list" | "shared") {
            return;
        }
        if self.lists.table.version.is_empty() {
            self.playlist_table();
        }
        if self.lists.table.total == 0 {
            note(
                ui,
                local(
                    "Добавьте музыку с компьютера или выберите трек в поиске.",
                    "Add local files or choose a song in search.",
                ),
            );
            return;
        }
        let filter = field(
            ui,
            &mut self.nav.filter,
            local("Фильтр по плейлисту", "Filter playlist"),
            200,
            &mut false,
        );
        if filter.changed() {
            self.playlist_table();
        }
        if self.lists.table.pending() {
            note(
                ui,
                &format!(
                    "{} · {} / {}",
                    local("Фильтруем", "Filtering"),
                    self.lists.table.cursor,
                    self.lists.table.total
                ),
            );
            if button(
                ui,
                "X",
                local("Сбросить фильтр", "Clear filter"),
                false,
                true,
            ) {
                self.nav.filter.clear();
                ui.ctx().request_repaint();
            }
            return;
        }
        if self.playlist_bulk_ui(ui) {
            return;
        }
        let count = self.lists.table.shown.len();
        if count == 0 {
            note(ui, local("Ничего не найдено", "No matches"));
            return;
        }
        let height = match string(&self.settings()["density"]) {
            "compact" => 43.,
            "relaxed" => 65.,
            _ => 54.,
        };
        ui.spacing_mut().item_spacing.y = 2.;
        let key = (
            "playlist",
            self.nav.page.clone(),
            self.nav.target.clone(),
            self.epoch,
        );
        let mut start = None;
        ScrollArea::vertical()
            .id_salt(&key)
            .auto_shrink([false, false])
            .show_rows(ui, height, count, |ui, range| {
                for n in range {
                    let Some(&entry) = self.lists.table.shown.get(n) else {
                        continue;
                    };
                    let Some(raw) = entry.get(self.playlist_rows(), rows(&self.data["files"]))
                    else {
                        continue;
                    };
                    let (r, _) = ui.allocate_exact_size(
                        vec2(ui.available_width() - 9., height),
                        Sense::hover(),
                    );
                    if !entry.playable() {
                        icon(
                            ui.painter(),
                            "Lock",
                            r.left_center() + vec2(21., 0.),
                            16.,
                            QUIET,
                        );
                        let details = rect(r.left() + 45., r.top(), r.width() - 55., height);
                        track_text(ui, details, raw, true);
                        ui.interact(r, ui.make_persistent_id(("missing", n)), Sense::hover())
                            .on_hover_text(local("Нет доступной копии", "No accessible copy"));
                        continue;
                    }
                    let t = self.resolve(raw);
                    let current = self.lists.table.active == Some(n);
                    let modal = self.nav.modal.is_empty();
                    if self.song_row_at(ui, r, (&key, n), &t, Some(n + 1), current) {
                        if current {
                            self.control("toggle");
                        } else {
                            start = Some(n);
                        }
                    }
                    if modal
                        && self.nav.modal == "track"
                        && self.nav.page == "list"
                        && let Entry::Track(slot) = entry
                    {
                        self.lists.context = Some(ContextEntry {
                            list: self.nav.target.clone(),
                            revision: self.lists_version(),
                            slot,
                            track: id_of(&t),
                        });
                    }
                }
            });
        if let Some(slot) = start {
            self.listen_playlist(Some(slot));
        }
    }
}
