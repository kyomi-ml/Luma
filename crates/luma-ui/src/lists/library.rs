use super::*;

pub(super) enum Folder {
    New(String, bool),
    Remove(String),
}

pub(super) fn folder_picker(ui: &mut Ui, current: &mut String, folders: &[Value], all: bool) {
    let empty = if all {
        local("Все папки", "All folders")
    } else {
        local("Без папки", "No folder")
    };
    ui.horizontal_wrapped(|ui| {
        if button(ui, "Folder", empty, current.is_empty(), true) {
            current.clear()
        }
        for name in folders
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            if button(ui, "", name, current == name, true) {
                *current = name.to_owned()
            }
        }
    });
}

impl Luma {
    pub(super) fn pin_playlist(&mut self, id: &str) {
        let Some(n) = self.find_playlist(id) else {
            return;
        };
        let pin = self.data["lists"][n]["pinned"] != true;
        self.data["lists"][n]["pinned"] = json!(pin);
        self.saved_playlist(if pin {
            local("Плейлист закреплён", "Playlist pinned")
        } else {
            local("Плейлист откреплён", "Playlist unpinned")
        });
    }

    fn folder_add(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 70 {
            return false;
        }
        if self.data["folders"].is_null() {
            self.data["folders"] = json!([]);
        }
        let Some(folders) = self.data["folders"].as_array_mut() else {
            return false;
        };
        if !folders.iter().any(|f| f == name) {
            folders.push(json!(name));
            self.changed("folders");
        }
        self.lists.folder = name.to_owned();
        true
    }

    fn folder_disband(&mut self, name: &str) {
        if name.is_empty() || !self.data["lists"].is_array() {
            return;
        }
        let Some(folders) = self.data["folders"].as_array_mut() else {
            return;
        };
        folders.retain(|f| f != name);
        self.lists.folder.clear();
        // Both keys are flushed in the same profile patch.
        if let Some(lists) = self.data["lists"].as_array_mut() {
            for list in lists.iter_mut().filter(|l| l["folder"] == name) {
                list["folder"] = json!("");
            }
        }
        self.changed("folders");
        self.saved_playlist(local("Папка расформирована", "Folder removed"));
    }

    fn folder_dialog(&mut self, ui: &mut Ui) {
        let Some(mut action) = self.lists.folder_dialog.take() else {
            return;
        };
        let mut close = false;
        card(ui, |ui| {
            match &mut action {
                Folder::New(text, focus) => {
                    heading(ui, local("Новая папка", "New folder"));
                    let line = field(ui, text, local("Название папки", "Folder name"), 70, focus);
                    let enter = line.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if button(
                        ui,
                        "Plus",
                        local("Создать", "Create"),
                        true,
                        !text.trim().is_empty(),
                    ) || enter
                    {
                        close = self.folder_add(text);
                    }
                }
                Folder::Remove(name) => {
                    heading(
                        ui,
                        &format!("{} «{name}»?", local("Расформировать", "Remove")),
                    );
                    note(
                        ui,
                        local(
                            "Все плейлисты останутся в медиатеке.",
                            "Your playlists will stay in the library.",
                        ),
                    );
                    if button(
                        ui,
                        "Folder",
                        local("Расформировать", "Remove folder"),
                        false,
                        true,
                    ) {
                        self.folder_disband(name);
                        close = true;
                    }
                }
            }
            close |= button(ui, "", local("Отмена", "Cancel"), false, true)
                || ui.input(|i| i.key_pressed(egui::Key::Escape));
        });
        if !close {
            self.lists.folder_dialog = Some(action)
        }
    }

    pub(crate) fn library_lists(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(8., 8.);
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                "Plus",
                local("Создать плейлист", "Create playlist"),
                true,
                true,
            ) {
                self.new_playlist();
            }
            if button(ui, "Download", local("Импорт", "Import"), false, true) {
                self.navigate("transfer");
            }
            if button(ui, "Upload", local("Экспорт", "Export"), false, true) {
                self.temp["transferMode"] = json!("export");
                self.navigate("transfer");
            }
            if button(
                ui,
                "ListFilter",
                local("Умные плейлисты", "Smart playlists"),
                false,
                true,
            ) {
                self.navigate("smart");
            }
            if button(ui, "Folder", local("Мои файлы", "My files"), false, true) {
                self.navigate("files");
            }
            if button(
                ui,
                "LibraryBig",
                local("Качество и дубли", "Quality and duplicates"),
                false,
                true,
            ) {
                self.open_quality_tools();
            }
        });
        if self.nav.page != "library" {
            return;
        }
        if !rows(&self.data["rules"]).is_empty() {
            ui.horizontal_wrapped(|ui| {
                for n in 0..rows(&self.data["rules"]).len() {
                    let rule = &self.data["rules"][n];
                    if rule["rule"].is_object()
                        && button(ui, "ListFilter", string(&rule["name"]), false, true)
                    {
                        self.temp["discoverySmart"] = rule.clone();
                        self.navigate("smart");
                        break;
                    }
                }
            });
        }
        ui.add_space(5.);
        heading(ui, local("Мои плейлисты", "My playlists"));
        self.playlist_recover_ui(ui);
        let folders = rows(&self.data["folders"]);
        if !folders.iter().any(|v| v == &self.lists.folder) {
            self.lists.folder.clear();
        }
        if !folders.is_empty() {
            folder_picker(ui, &mut self.lists.folder, folders, true);
        }
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Plus", local("Папка", "Folder"), false, true) {
                self.lists.folder_dialog = Some(Folder::New(String::new(), true));
            }
            if !self.lists.folder.is_empty()
                && button(
                    ui,
                    "",
                    local("Расформировать", "Remove folder"),
                    false,
                    true,
                )
            {
                self.lists.folder_dialog = Some(Folder::Remove(self.lists.folder.clone()));
            }
        });
        self.folder_dialog(ui);
        let mut count = 0;
        for pinned in [true, false] {
            for i in 0..rows(&self.data["lists"]).len() {
                let list = &self.data["lists"][i];
                if (list["pinned"] == true) != pinned
                    || !self.lists.folder.is_empty() && list["folder"] != self.lists.folder
                {
                    continue;
                }
                count += 1;
                self.library_card(ui, "list", i);
            }
        }
        if count == 0 {
            note(
                ui,
                if self.lists.folder.is_empty() {
                    local(
                        "Создайте плейлист из своих файлов и треков из каталога.",
                        "Create a playlist from your files and tracks in the catalog.",
                    )
                } else {
                    local(
                        "В этой папке пока нет плейлистов.",
                        "No playlists in this folder yet.",
                    )
                },
            );
        }
        if !rows(&self.profile["shared"]).is_empty() {
            ui.add_space(4.);
            heading(ui, local("Доступны мне", "Shared with me"));
            for i in 0..rows(&self.profile["shared"]).len() {
                self.library_card(ui, "shared", i);
            }
        }
        if self.remote["account"].is_object() {
            ui.add_space(4.);
            let loading = !self.temp["retrieving"]["playlists"].is_null();
            ui.horizontal_wrapped(|ui| {
                heading(ui, local("Яндекс Музыка", "Yandex Music"));
                if button(
                    ui,
                    "RefreshCw",
                    local("Обновить", "Refresh"),
                    false,
                    !loading,
                ) {
                    self.fetch("playlists", json!([]), "playlists");
                }
            });
            if loading {
                note(ui, local("Загрузка плейлистов…", "Loading playlists…"));
            } else if self.temp["errors"]["playlists"].is_string() {
                note(
                    ui,
                    local(
                        "Не удалось обновить плейлисты. Попробуйте ещё раз.",
                        "Unable to refresh playlists. Try again.",
                    ),
                );
            } else if rows(&self.remote["playlists"]).is_empty() {
                note(
                    ui,
                    local(
                        "У этого аккаунта пока нет плейлистов.",
                        "This account has no playlists yet.",
                    ),
                );
            }
            for i in 0..rows(&self.remote["playlists"]).len() {
                self.library_card(ui, "playlist", i);
            }
        }
    }

    fn library_card(&mut self, ui: &mut Ui, route: &str, i: usize) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.), Sense::hover());
        if !ui.is_rect_visible(r) {
            return;
        }
        let list = match route {
            "list" => &self.data["lists"][i],
            "shared" => &self.profile["shared"][i],
            _ => &self.remote["playlists"][i],
        };
        let name = title_of(list).to_owned();
        let key = if route == "shared" {
            shared_key(list)
        } else {
            id_of(list)
        };
        let pinned = list["pinned"] == true;
        let cover = if string(&list["cover"]).is_empty() {
            string(&list["tracks"][0]["cover"])
        } else {
            string(&list["cover"])
        }
        .to_owned();
        let subtitle = if route == "shared" {
            format!(
                "{} · {}",
                string(&list["by"]),
                local("Только чтение", "Read-only")
            )
        } else {
            let count = list["count"]
                .as_u64()
                .unwrap_or(rows(&list["tracks"]).len() as u64);
            let mut s = format!("{} · {count}", local("Треков", "Tracks"));
            if list["shared"] == true {
                s.push_str(local(" · Общий", " · Shared"));
            }
            if let Some(folder) = list["folder"].as_str().filter(|s| !s.is_empty()) {
                s.push_str(" · ");
                s.push_str(folder);
            }
            s
        };
        let id = ui.make_persistent_id((route, i));
        let pressed = hit(ui, r, id, &name, Sense::click());
        let hover = anim(ui.ctx(), id.with("hover"), pressed.hovered(), 0.14);
        let push = anim(
            ui.ctx(),
            id.with("down"),
            pressed.is_pointer_button_down_on(),
            0.10,
        );
        let bg = r.shrink(push);
        ui.painter()
            .rect_filled(bg, 14., white((8. + 12. * hover + 6. * push) as u8));
        self.cover_path(
            ui.painter(),
            center(r.left_center() + vec2(32., 0.), 48., 48.),
            &cover,
            10.,
        );
        let width = r.width() - if route == "list" { 152. } else { 109. };
        line(
            ui.painter(),
            rect(r.left() + 69., r.top() + 9., width, 23.),
            &name,
            14.,
            true,
            WHITE,
        );
        line(
            ui.painter(),
            rect(r.left() + 69., r.top() + 32., width, 20.),
            &subtitle,
            12.5,
            false,
            MUTED,
        );
        if route == "list" {
            let pname = if pinned {
                local("Открепить", "Unpin")
            } else {
                local("Закрепить", "Pin")
            };
            if tool(
                ui,
                center(r.right_center() - vec2(58., 0.), 32., 32.),
                id.with("pin"),
                "Pin",
                pname,
                pinned,
            )
            .clicked()
            {
                self.pin_playlist(&key);
                return;
            }
            if tool(
                ui,
                center(r.right_center() - vec2(21., 0.), 32., 32.),
                id.with("more"),
                "Ellipsis",
                local("Изменить плейлист", "Edit playlist"),
                false,
            )
            .clicked()
                || pressed.secondary_clicked()
            {
                self.playlist_editor_for(&key);
                return;
            }
        } else {
            icon(
                ui.painter(),
                "ChevronRight",
                r.right_center() - vec2(21., 0.),
                16.,
                QUIET,
            );
        }
        if pressed.clicked() {
            self.go(route, &key);
        }
    }
}
#[cfg(test)]
mod tests {
    use crate::lists::tests::{fixture, req};
    use crate::rows;

    #[test]
    fn no_duplicate_folder_names_disband_keeps_tracks_and_commits_together() {
        let mut app = fixture();
        assert!(!app.folder_add("  "));
        assert!(!app.folder_add(&"x".repeat(71)));
        assert!(app.folder_add(" New "));
        assert!(app.folder_add("New"));
        assert_eq!(rows(&app.data["folders"]).len(), 2);
        app.folder_disband("Winter");
        let patch = req(&mut app, "storageWrite");
        assert_eq!(patch.args[0]["folders"][0], "New");
        assert_eq!(patch.args[0]["lists"][0]["folder"], "");
        assert_eq!(rows(&patch.args[0]["lists"][0]["tracks"]).len(), 3);
    }
}
