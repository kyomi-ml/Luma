//! Profile-only album replacement. New audio and artwork are referenced by
//! mounted keys. Reset removes the overlay without deleting source files.
use super::*;

#[derive(Default)]
pub(super) struct Album {
    id: String,
    draft: Value,
    snapshot: Value,
    title: String,
    artist: String,
    busy: bool,
    failed: bool,
}

impl Luma {
    pub(crate) fn apply_edited_album(&self, album: &mut Value) {
        let key = id_of(album);
        if key.is_empty() {
            return;
        }
        let stored = &self.data["albumEdits"][&key];
        if id_of(stored) == key && stored["tracks"].is_array() {
            *album = stored.clone()
        }
    }

    pub(crate) fn file_album_edit(&mut self, album: &Value) {
        let id = id_of(album);
        if id.is_empty() || !album["tracks"].is_array() {
            return;
        }
        let mut draft = album.clone();
        self.apply_edited_album(&mut draft);
        self.files.album = Album {
            snapshot: self.data["albumEdits"][&id].clone(),
            id,
            title: string(&draft["title"]).to_owned(),
            artist: string(&draft["artist"]).to_owned(),
            draft,
            ..Album::default()
        };
        self.file_page(Page::Album);
    }

    fn album_pick(&mut self, cover: bool) {
        if self.files.album.busy {
            return;
        }
        self.files.album.busy = true;
        self.files.album.failed = false;
        let token = self.channel.next + 1;
        self.temp["pickRevision"] = token.into();
        self.call(
            "pick",
            json!([if cover { "cover" } else { "files" }]),
            move |app, reply| {
                if app.temp["pickRevision"] != token || app.files.page != Page::Album {
                    return;
                }
                let edit = &mut app.files.album;
                edit.busy = false;
                let Ok(Value::Array(entries)) = reply else {
                    edit.failed = true;
                    return;
                };
                if cover {
                    if let Some(value) = entries.first().filter(|v| v.is_string()) {
                        edit.draft["cover"] = value.clone();
                    }
                } else if let Some(tracks) = edit.draft["tracks"].as_array_mut() {
                    tracks.extend(
                        entries
                            .into_iter()
                            .filter(|t| t["file"].is_string() && !id_of(t).is_empty()),
                    );
                }
            },
        )
    }

    pub(super) fn album_save(&mut self, reset: bool) {
        let edit = &mut self.files.album;
        if edit.id.is_empty() || edit.busy {
            return;
        }
        let id = edit.id.clone();
        if self.data["albumEdits"][&id] != edit.snapshot {
            edit.failed = true;
            return;
        }
        if reset {
            if let Some(map) = self.data["albumEdits"].as_object_mut() {
                map.remove(&id);
            }
        } else {
            if edit.title.trim().is_empty() {
                return;
            }
            edit.draft["title"] = edit.title.trim().into();
            edit.draft["artist"] = edit.artist.trim().into();
            self.data["albumEdits"][&id] = edit.draft.clone();
        }
        edit.busy = true;
        self.changed("albumEdits");
        self.after_save(move |app| {
            if app.files.page == Page::Album && app.files.album.id == id {
                app.go("album", &id)
            }
        })
    }

    pub(super) fn album_panel(&mut self, ui: &mut Ui) {
        let edit = &mut self.files.album;
        let busy = edit.busy;
        let custom = edit.snapshot.is_object();
        note(
            ui,
            local(
                "Изменения видны только в этом профиле. Оригинальный альбом в Яндексе сохранится.",
                "Edits are private to this profile. The original album on Yandex is unchanged.",
            ),
        );
        if edit.failed {
            note(
                ui,
                local(
                    "Не удалось применить действие. Проверьте доступ и заново откройте альбом.",
                    "Could not complete the action. Check permissions and reopen the album.",
                ),
            )
        }
        field(
            ui,
            &mut edit.title,
            local("Название альбома", "Album title"),
            256,
            &mut false,
        );
        field(
            ui,
            &mut edit.artist,
            local("Исполнитель", "Artist"),
            256,
            &mut false,
        );
        let valid = !edit.title.trim().is_empty();
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            if button(ui, "ImagePlus", local("Обложка", "Artwork"), false, !busy) {
                pick = Some(true)
            }
            if button(
                ui,
                "FileInput",
                local("Добавить треки", "Add tracks"),
                false,
                !busy,
            ) {
                pick = Some(false)
            }
        });
        let Some(tracks) = edit.draft["tracks"].as_array_mut() else {
            return;
        };
        let total = tracks.len();
        let mut change = None;
        egui::ScrollArea::vertical()
            .id_salt("album-recordings")
            .max_height(350.)
            .show_rows(ui, 46., total, |ui, range| {
                for i in range {
                    let track = &tracks[i];
                    let (r, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 46.),
                        egui::Sense::hover(),
                    );
                    let id = ui.make_persistent_id(("album-track", i));
                    track_text(
                        ui,
                        rect(r.left() + 4., r.top(), r.width() - 110., r.height()),
                        track,
                        false,
                    );
                    let choices = [
                        ("ArrowUp", local("Выше", "Move up"), i > 0, -1),
                        ("ArrowDown", local("Ниже", "Move down"), i + 1 < total, 1),
                        ("Trash2", local("Убрать", "Remove"), true, 0),
                    ];
                    for (j, (symbol, name, ok, step)) in choices.into_iter().enumerate() {
                        if !ok || busy {
                            continue;
                        }
                        let area = center(
                            egui::pos2(r.right() - 87. + j as f32 * 34., r.center().y),
                            32.,
                            34.,
                        );
                        if tool(ui, area, id.with(j), symbol, name, false).clicked() {
                            change = Some((i, step))
                        }
                    }
                }
            });
        if let Some((i, step)) = change {
            if step == 0 {
                tracks.remove(i);
            } else {
                tracks.swap(i, i.saturating_add_signed(step));
            }
        }
        if let Some(cover) = pick {
            self.album_pick(cover)
        }
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Save", local("Сохранить", "Save"), true, valid && !busy) {
                self.album_save(false)
            }
            if custom
                && button(
                    ui,
                    "RotateCcw",
                    local("Сбросить подмену", "Reset replacement"),
                    false,
                    !busy,
                )
            {
                self.album_save(true)
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, request};
    use super::*;
    #[test]
    fn private_album_edit_preserves_source_tracks_and_can_reset() {
        let mut app = fixture();
        let source = json!({"id":"345","title":"Name","tracks":[{"id":"1","title":"First"}]});
        app.file_album_edit(&source);
        app.album_pick(false);
        ok(
            &mut app,
            "pick",
            json!([{"id":"local-one","file":"one","title":"Second"}]),
        );
        app.files.album.title = "Custom".into();
        app.album_save(false);
        let write = request(&mut app, "storageWrite");
        assert_eq!(write.args[0]["albumEdits"]["345"]["title"], "Custom");
        let mut display = source.clone();
        app.apply_edited_album(&mut display);
        assert_eq!(rows(&display["tracks"]).len(), 2);
        assert_eq!(rows(&source["tracks"]).len(), 1);
        app.receive(crate::Event::Result(write.id, Ok(true.into())));
        app.file_album_edit(&source);
        app.album_save(true);
        let mut restored = source.clone();
        app.apply_edited_album(&mut restored);
        assert_eq!(restored, source);
    }
}
