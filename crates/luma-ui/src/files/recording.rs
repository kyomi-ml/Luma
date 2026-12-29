use super::checks::digest;
use super::*;

#[derive(Default)]
pub(super) struct Recording {
    id: String,
    draft: Value,
    title: String,
    artist: String,
    pending: bool,
    remove: bool,
    exporting: bool,
    pub page: usize,
    error: String,
}

fn exportable(t: &Value) -> bool {
    let format = string(&t["format"]).to_uppercase();
    let first = format
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or_default();
    matches!(first, "MP3" | "FLAC" | "WAV")
        || format.starts_with("MPEG")
            && (format.contains("LAYER III") || format.contains("LAYER 3"))
}

fn private_copy(t: &Value) -> Option<Value> {
    let id = t["id"].as_str().or_else(|| t.as_str())?;
    if !digest(id) {
        return None;
    }
    let title = if string(&t["title"]).is_empty() {
        format!("{} {}", local("Офлайн-копия", "Offline copy"), &id[..8])
    } else {
        string(&t["title"]).to_owned()
    };
    Some(json!({
        "id":format!("personal-{id}"),"file":format!("cloud-{id}"),"digest":id,"title":title,
        "artist":t["artist"].as_str().unwrap_or(local("На этом ПК","On this computer")),
        "seconds":t["seconds"].as_f64().unwrap_or_default()
    }))
}

impl Luma {
    pub(crate) fn file_private_copy(&self, row: &Value) -> Option<Value> {
        private_copy(row)
    }

    pub(super) fn file_index(&self, track: &Value) -> Option<usize> {
        let id = id_of(track);
        let i = self.temp["filesIndex"][&id].as_u64()? as usize;
        let t = rows(&self.data["files"]).get(i)?;
        (t["id"] == track["id"]
            && t["file"] == track["file"]
            && !string(&t["file"]).starts_with("cloud-"))
        .then_some(i)
    }

    pub(super) fn file_details(&mut self, track: &Value) {
        let t = self
            .file_index(track)
            .map(|i| &self.data["files"][i])
            .unwrap_or(track);
        let id = id_of(t);
        if id.is_empty() {
            return;
        }
        self.files.track = t.clone();
        let visible = self.resolve_source(t);
        let mut draft = self.data["edits"][&id].clone();
        if !draft.is_object() || draft["uploadedSource"] == true {
            draft = json!({})
        }
        self.files.record = Recording {
            id,
            draft,
            title: string(&visible["title"]).to_owned(),
            artist: string(&visible["artist"]).to_owned(),
            ..Recording::default()
        };
        self.file_page(Page::Versions);
    }

    fn recording_pick(&mut self, cover: bool) {
        if self.files.record.pending || self.files.page != Page::Versions {
            return;
        }
        self.files.record.pending = true;
        self.files.record.error.clear();
        let ticket = self.channel.next + 1;
        self.temp["pickRevision"] = ticket.into();
        self.call(
            "pick",
            json!([if cover { "cover" } else { "audio" }]),
            move |app, result| {
                if app.temp["pickRevision"] != ticket || app.files.page != Page::Versions {
                    return;
                }
                let edit = &mut app.files.record;
                edit.pending = false;
                let Ok(Value::Array(rows)) = result else {
                    edit.error =
                        local("Не удалось открыть файл.", "Could not open the file.").into();
                    return;
                };
                let Some(first) = rows.first() else { return };
                if cover {
                    if first.is_string() {
                        edit.draft["cover"] = first.clone()
                    }
                } else if first["file"].is_string() {
                    edit.draft["filename"] = first["title"].clone();
                    for k in [
                        "file",
                        "seconds",
                        "format",
                        "replayGain",
                        "lyrics",
                        "sampleRate",
                        "bitDepth",
                    ] {
                        edit.draft[k] = first[k].clone();
                    }
                }
            },
        );
    }

    fn recording_save(&mut self, reset: bool) {
        let edit = &self.files.record;
        let id = &edit.id;
        if id.is_empty() || edit.pending {
            return;
        }
        if reset {
            if let Some(map) = self.data["edits"].as_object_mut() {
                map.remove(id);
            }
            if self.data["choices"][id] == "custom" {
                self.data["choices"][id] = "auto".into()
            }
        } else {
            if edit.title.trim().is_empty() {
                return;
            }
            let mut patch = edit.draft.clone();
            patch["title"] = edit.title.trim().into();
            patch["artist"] = edit.artist.trim().into();
            self.data["edits"][id] = patch;
            self.data["choices"][id] = "custom".into();
        }
        let source = self.files.track.clone();
        self.changed("edits");
        self.changed("choices");
        self.after_save(|app| app.notice(local("Версия сохранена", "Version saved")));
        self.file_details(&source);
    }

    pub(super) fn export_recording(&mut self) {
        if self.files.record.pending || !exportable(&self.files.track) {
            return;
        }
        let Some(i) = self.file_index(&self.files.track) else {
            return;
        };
        let key = self.data["files"][i]["file"].clone();
        self.files.record.pending = true;
        let ticket = self.channel.next + 1;
        self.temp["pickRevision"] = ticket.into();
        self.after_save(move |app| {
            if app.temp["pickRevision"] != ticket || app.files.page != Page::Versions {
                return;
            }
            app.call("exportTagged", json!([{"file":key}]), move |app, result| {
                if app.temp["pickRevision"] != ticket {
                    return;
                }
                app.files.record.pending = false;
                match result {
                    Ok(out) if out["copied"] == true => {
                        app.files.record.exporting = false;
                        app.notice(local("Копия с тегами сохранена", "Tagged copy saved"));
                    }
                    Ok(Value::Null) => {}
                    _ => app.files.record.error = local(
                        "Не удалось экспортировать запись. Проверьте формат и доступ к файлу.",
                        "Could not export this recording. Check its format and file permissions.",
                    )
                    .into(),
                }
            })
        })
    }

    fn remove_recording(&mut self) {
        if self.files.folder.busy() || !self.files.record.remove {
            return;
        }
        let Some(i) = self.file_index(&self.files.track) else {
            return;
        };
        let Some(files) = self.data["files"].as_array_mut() else {
            return;
        };
        let removed = files.remove(i);
        self.shift_file_slots(0, Some((id_of(&removed), i)));
        self.navigate("files");
        self.after_save(|app| {
            app.notice(local(
                "Запись убрана из медиатеки",
                "Recording removed from library",
            ))
        });
    }

    pub(super) fn recording_panel(&mut self, ui: &mut Ui) {
        let original = self.files.track.clone();
        let id = id_of(&original);
        let local_index = self.file_index(&original);
        let current = self.resolve(&original);
        let pending = self.files.record.pending;
        if !self.files.record.error.is_empty() {
            note(ui, &self.files.record.error)
        }
        let (r, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.), egui::Sense::hover());
        track_text(ui, r, &current, false);
        if self.files.record.remove {
            note(
                ui,
                local(
                    "Убрать запись из общей медиатеки этого ПК? Сам файл и ссылки на него в плейлистах сохранятся.",
                    "Remove this track from the shared device library? The file and its playlist entries will be kept.",
                ),
            );
            ui.horizontal_wrapped(|ui| {
                if button(ui, "X", local("Отмена", "Cancel"), false, true) {
                    self.files.record.remove = false
                }
                if button(
                    ui,
                    "Trash2",
                    local("Убрать из медиатеки", "Remove from library"),
                    true,
                    !self.files.folder.busy(),
                ) {
                    self.remove_recording()
                }
            });
            return;
        }
        if self.files.record.exporting {
            note(
                ui,
                local(
                    "В копию войдут основные теги, личные правки и доступная обложка. Исходный файл останется без изменений.",
                    "The copy includes primary tags, personal edits and available cover art. The original is unchanged.",
                ),
            );
            note(
                ui,
                local(
                    "MP3, FLAC и стерео WAV PCM. Дополнительные поля MP3 и WAV, включая текст и комментарии, могут не сохраниться.",
                    "MP3, FLAC and stereo PCM WAV. Additional MP3 and WAV fields, including lyrics and comments, may be omitted.",
                ),
            );
            ui.horizontal_wrapped(|ui| {
                if button(ui, "X", local("Отмена", "Cancel"), false, !pending) {
                    self.files.record.exporting = false
                }
                if button(
                    ui,
                    "FileOutput",
                    local("Сохранить как…", "Save as…"),
                    true,
                    !pending,
                ) {
                    self.export_recording()
                }
            });
            return;
        }
        let custom = self.data["edits"][&id].is_object();
        let linked = self.data["edits"][&id]["uploadedSource"] == true;
        if track_row(ui, "Pencil", local("Название и обложка", "Title and cover")) {
            self.begin_track_edit(&current);
        }
        let catalog =
            !original["file"].is_string() && self.remote["versions"]["tracks"][&id].is_object();
        let selected = string(&self.data["choices"][&id]).to_owned();
        card(ui, |ui| {
            heading(ui, local("Источник воспроизведения", "Playback source"));
            ui.horizontal_wrapped(|ui| {
                for (choice, label, available) in [
                    ("auto", local("Автоматически", "Automatic"), true),
                    (
                        "catalog",
                        if local_index.is_some() {
                            local("Исходный файл", "Source file")
                        } else {
                            local("Каталог", "Catalog")
                        },
                        true,
                    ),
                    ("original", local("Оригинал", "Original"), catalog),
                    (
                        "custom",
                        if linked {
                            local("На устройстве", "On this device")
                        } else {
                            local("Моя версия", "My version")
                        },
                        custom,
                    ),
                ] {
                    if available
                        && button(
                            ui,
                            "",
                            label,
                            selected == choice || selected.is_empty() && choice == "auto",
                            !pending,
                        )
                    {
                        self.data["choices"][&id] = choice.into();
                        self.changed("choices");
                        self.notice(local("Версия выбрана", "Version selected"));
                    }
                }
            });
            if linked {
                note(
                    ui,
                    local(
                        "После загрузки в Яндекс Luma использует ваш локальный файл. Выберите «Каталог», чтобы слушать версию Яндекса.",
                        "Luma uses your original file after upload. Choose Catalog to play the Yandex version.",
                    ),
                );
            }
            note(
                ui,
                local(
                    "При смене источника текущая запись начнётся заново. Пауза сохранится.",
                    "Changing the source restarts the current recording. Paused playback stays paused.",
                ),
            );
            if button(
                ui,
                "AudioLines",
                local("Сравнить версии", "Compare versions"),
                false,
                !pending,
            ) {
                self.compare_recording(&original)
            }
        });
        card(ui, |ui| {
            heading(ui, local("Моя версия", "My version"));
            field(
                ui,
                &mut self.files.record.title,
                local("Название", "Title"),
                256,
                &mut false,
            );
            field(
                ui,
                &mut self.files.record.artist,
                local("Исполнитель", "Artist"),
                256,
                &mut false,
            );
            if let Some(name) = self.files.record.draft["filename"].as_str() {
                note(ui, name)
            }
            if self.files.record.draft["cover"].is_string() {
                note(ui, local("Выбрана своя обложка", "Custom cover selected"))
            }
            ui.horizontal_wrapped(|ui| {
                if button(
                    ui,
                    "ImagePlus",
                    local("Выбрать обложку", "Choose artwork"),
                    false,
                    !pending,
                ) {
                    self.recording_pick(true)
                }
                if button(
                    ui,
                    "FileMusic",
                    local("Выбрать аудио", "Choose audio"),
                    false,
                    !pending,
                ) {
                    self.recording_pick(false)
                }
                if button(
                    ui,
                    "Save",
                    local("Сохранить", "Save"),
                    true,
                    !pending && !self.files.record.title.trim().is_empty(),
                ) {
                    self.recording_save(false)
                }
                if custom && button(ui, "RotateCcw", local("Сбросить", "Reset"), false, !pending)
                {
                    self.recording_save(true)
                }
            });
        });
        if let Some(index) = local_index {
            if track_row(
                ui,
                "CloudUpload",
                local("Загрузить в Яндекс Музыку", "Upload to Yandex Music"),
            ) && !pending
            {
                self.file_upload_open(Some(&original));
                return;
            }
            ui.horizontal_wrapped(|ui| {
                if button(
                    ui,
                    "Pencil",
                    local("Теги файла", "File tags"),
                    false,
                    !pending,
                ) {
                    self.edit_file_tags(index)
                }
                if exportable(&original)
                    && button(
                        ui,
                        "FileOutput",
                        local("Копия с тегами", "Tagged copy"),
                        false,
                        !pending,
                    )
                {
                    self.files.record.exporting = true
                }
                if let Some(copy) = rows(&self.remote["copies"])
                    .iter()
                    .find(|t| t["id"] == original["digest"] || *t == &original["digest"])
                    .and_then(private_copy)
                    && button(
                        ui,
                        "Play",
                        local("Слушать офлайн-копию", "Play offline copy"),
                        false,
                        !pending,
                    )
                {
                    self.play_rows(Value::Array(vec![copy]), 0, false)
                }
                if button(
                    ui,
                    "Trash2",
                    local("Убрать из медиатеки", "Remove from library"),
                    false,
                    !pending && !self.files.folder.busy(),
                ) {
                    self.files.record.remove = true
                }
            });
        }
    }

    pub(super) fn copies_view(&mut self, ui: &mut Ui) {
        note(
            ui,
            local(
                "Личные копии из прежних версий доступны только владельцу и не входят в автоматическую отправку файлов.",
                "Legacy copies are private to the owner and are excluded from automatic uploads.",
            ),
        );
        let n = rows(&self.remote["copies"]).len();
        if n == 0 {
            note(ui, local("Нет личных копий", "No personal copies"));
            return;
        }
        paginate(ui, &mut self.files.record.page, n, 32);
        let mut play = None;
        for (i, t) in rows(&self.remote["copies"])
            .iter()
            .enumerate()
            .skip(self.files.record.page * 32)
            .take(32)
        {
            let Some(item) = self.file_private_copy(t) else {
                continue;
            };
            let (r, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.), egui::Sense::hover());
            if row_hover(
                ui,
                r,
                ui.make_persistent_id(("private-copy", i)),
                title_of(&item),
            ) {
                play = Some(item.clone())
            }
            track_text(ui, r.shrink2(egui::vec2(12., 5.)), &item, false);
        }
        if let Some(t) = play {
            self.play_rows(Value::Array(vec![t]), 0, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    #[test]
    fn changing_an_automatic_link_into_a_manual_version_removes_its_fallback() {
        let mut a = fixture();
        let receipt = json!({"id":"b".repeat(64),"track":"456","accepted":1});
        assert!(a.bind_upload("18", "two", &receipt));
        let track = json!({"id":"456","title":"Cloud"});
        a.file_details(&track);
        assert!(a.files.record.draft.get("uploadedSource").is_none());
        a.files.record.draft["file"] = "mine".into();
        a.recording_save(false);
        assert_eq!(a.resolve(&track)["file"], "mine");
        assert!(a.data["edits"]["456"].get("uploadedSource").is_none());
        assert!(a.data["edits"]["456"].get("uploader").is_none());
        assert!(!a.bind_upload("18", "two", &receipt));
    }
}
