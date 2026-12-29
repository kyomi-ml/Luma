use super::*;
use library::folder_picker;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Edit,
    Share,
    Delete,
}

/// Draft rows are positions in the persisted list followed by extra files.
/// Opening an editor or moving a row does not clone 100k tags and pictures.
pub(super) struct Editor {
    id: String,
    revision: u64,
    count: usize,
    title: String,
    folder: String,
    cover: Value,
    order: Vec<usize>,
    extra: Vec<Value>,
    waiting: Option<u64>,
    mode: Mode,
    consent: Option<(bool, usize)>,
}

impl Editor {
    fn open(list: &Value, revision: u64, mode: Mode) -> Self {
        let count = rows(&list["tracks"]).len();
        Self {
            id: id_of(list),
            revision,
            count,
            title: string(&list["title"]).to_owned(),
            folder: string(&list["folder"]).to_owned(),
            cover: list["cover"].clone(),
            order: (0..count).collect(),
            extra: Vec::new(),
            waiting: None,
            mode,
            consent: None,
        }
    }
    fn add(&mut self, tracks: Vec<Value>) {
        for t in tracks
            .into_iter()
            .filter(|v| v["file"].is_string() && !id_of(v).is_empty())
        {
            self.order.push(self.count + self.extra.len());
            self.extra.push(t);
        }
    }
    fn row<'a>(&'a self, tracks: &'a [Value], slot: usize) -> Option<&'a Value> {
        let &i = self.order.get(slot)?;
        if i < self.count {
            tracks.get(i)
        } else {
            self.extra.get(i - self.count)
        }
    }
    fn changed(&self, list: &Value) -> bool {
        self.title.trim() != string(&list["title"])
            || self.folder != string(&list["folder"])
            || self.cover != list["cover"]
            || self.order.len() != self.count
            || self.order.iter().copied().ne(0..self.count)
    }

    fn share_summary(&mut self, list: &Value, files: &[Value]) -> (bool, usize) {
        if self.mode != Mode::Share {
            self.consent = None;
            return (false, 0);
        }
        if let Some(summary) = self.consent {
            return summary;
        }
        let changed = self.changed(list);
        let missing = if list["shared"] == true {
            0
        } else {
            let tracks = rows(&list["tracks"]);
            model::missing_for_share(
                (0..self.order.len()).filter_map(|i| self.row(tracks, i)),
                files,
            )
        };
        self.consent = Some((changed, missing));
        (changed, missing)
    }
    fn save(self, list: &mut Value, revision: u64) -> bool {
        if self.revision != revision
            || list["id"] != self.id
            || self.waiting.is_some()
            || self.title.trim().is_empty()
        {
            return false;
        }
        let Some(tracks) = list["tracks"].as_array_mut() else {
            return false;
        };
        if tracks.len() != self.count {
            return false;
        }
        let mut seen = vec![false; self.count + self.extra.len()];
        for &i in &self.order {
            if i >= seen.len() || seen[i] {
                return false;
            }
            seen[i] = true;
        }
        let mut original = std::mem::take(tracks);
        let mut extra = self.extra;
        *tracks = self
            .order
            .into_iter()
            .map(|n| {
                if n < self.count {
                    original[n].take()
                } else {
                    extra[n - self.count].take()
                }
            })
            .collect();
        let cover = if string(&self.cover).is_empty() {
            model::inherited_cover(tracks)
        } else {
            self.cover
        };
        list["title"] = json!(self.title.trim());
        list["folder"] = json!(self.folder);
        list["cover"] = cover;
        true
    }
}

impl Luma {
    pub(crate) fn playlist_editor_for(&mut self, id: &str) {
        self.playlist_edit_mode(id, Mode::Edit);
    }
    pub(super) fn playlist_edit_mode(&mut self, id: &str, mode: Mode) {
        let Some(i) = self.find_playlist(id) else {
            return;
        };
        let list = &self.data["lists"][i];
        let draft = Editor::open(list, self.lists_version(), mode);
        self.lists.edit = Some(draft);
        self.modal("playlist-edit");
    }
    fn list_pick(&mut self, cover: bool) {
        let nonce = self.channel.next + 1;
        let Some(edit) = self.lists.edit.as_mut().filter(|e| e.waiting.is_none()) else {
            return;
        };
        edit.waiting = Some(nonce);
        let what = if cover { "cover" } else { "files" };
        self.call("pick", json!([what]), move |app, result| {
            if app.nav.modal != "playlist-edit" {
                return;
            }
            let Some(draft) = app.lists.edit.as_mut().filter(|e| e.waiting == Some(nonce)) else {
                return;
            };
            draft.waiting = None;
            match result {
                Ok(Value::Array(items)) if cover => {
                    if let Some(path) = items
                        .first()
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        draft.cover = json!(path);
                    }
                }
                Ok(Value::Array(items)) => draft.add(items),
                _ => app.notice(local(
                    "Не удалось открыть выбранный файл.",
                    "Unable to open the selected file.",
                )),
            }
        });
    }

    fn remove_playlist(&mut self, id: &str, revision: u64) -> bool {
        if self.lists_version() != revision {
            return false;
        }
        let Some(i) = self.find_playlist(id) else {
            return false;
        };
        let Some(lists) = self.data["lists"].as_array_mut() else {
            return false;
        };
        let mut list = lists.remove(i);
        list["shared"] = json!(false);
        self.lists.undo = Some((i, list));
        self.saved_playlist(local("Плейлист удалён", "Playlist deleted"));
        self.temp["libraryTab"] = json!("lists");
        self.navigate("library");
        true
    }
    fn playlist_recover(&mut self) {
        let Some((i, mut list)) = self.lists.undo.take() else {
            return;
        };
        if self.find_playlist(&id_of(&list)).is_some() {
            list["id"] = json!(uuid::Uuid::new_v4().to_string());
        }
        if !rows(&self.data["folders"]).contains(&list["folder"]) {
            list["folder"] = json!("");
        }
        if let Some(lists) = self.data["lists"].as_array_mut() {
            lists.insert(i.min(lists.len()), list);
            self.saved_playlist(local("Личная копия восстановлена", "Private copy restored"));
        } else {
            self.lists.undo = Some((i, list));
        }
    }
    pub(super) fn playlist_recover_ui(&mut self, ui: &mut Ui) {
        if self.lists.undo.is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            note(ui, local("Плейлист удалён.", "Playlist deleted."));
            if button(
                ui,
                "RotateCcw",
                local("Восстановить как личный", "Restore as private"),
                false,
                true,
            ) {
                self.playlist_recover();
            }
            if button(ui, "", local("Скрыть", "Dismiss"), false, true) {
                self.lists.undo = None;
            }
        });
    }

    fn list_editor_rows(&self, ui: &mut Ui, draft: &mut Editor, tracks: &[Value]) {
        let mut picked = None;
        let n = draft.order.len();
        if n == 0 {
            note(ui, local("Плейлист пока пуст.", "This playlist is empty."));
            return;
        }
        note(ui, &format!("{} · {n}", local("Треков", "Tracks")));
        let height = (ui.ctx().content_rect().height() * 0.32).clamp(92., 255.);
        ScrollArea::vertical()
            .id_salt(("list-editor-rows", &draft.id))
            .max_height(height)
            .show_rows(ui, 46., n, |ui, range| {
                for slot in range {
                    let Some(t) = draft.row(tracks, slot) else {
                        continue;
                    };
                    let (r, _) = ui
                        .allocate_exact_size(vec2(ui.available_width() - 6., 46.), Sense::hover());
                    let id = ui.make_persistent_id(("move", slot));
                    track_text(
                        ui,
                        rect(r.left() + 4., r.top(), r.width() - 110., r.height()),
                        t,
                        false,
                    );
                    for (offset, symbol, label, enabled, by) in [
                        (85., "ArrowUp", local("Выше", "Move up"), slot > 0, -1),
                        (
                            52.,
                            "ArrowDown",
                            local("Ниже", "Move down"),
                            slot + 1 < n,
                            1,
                        ),
                        (19., "Trash2", local("Убрать", "Remove"), true, 0),
                    ] {
                        let p = r.right_center() - vec2(offset, 0.);
                        if !enabled {
                            icon(ui.painter(), symbol, p, 15., white(62));
                        } else if tool(
                            ui,
                            center(p, 31., 31.),
                            id.with(symbol),
                            symbol,
                            label,
                            false,
                        )
                        .clicked()
                        {
                            picked = Some((slot, by));
                        }
                    }
                }
            });
        if let Some((slot, by)) = picked {
            if by == 0 {
                draft.order.remove(slot);
            } else {
                draft.order.swap(slot, slot.saturating_add_signed(by));
            }
        }
    }

    pub(crate) fn playlist_edit_ui(&mut self, ui: &mut Ui) {
        let Some(mut draft) = self.lists.edit.take() else {
            ui.close();
            return;
        };
        let Some(i) = self.find_playlist(&draft.id) else {
            ui.close();
            return;
        };
        let version = self.lists_version();
        let list = &self.data["lists"][i];
        if version != draft.revision || rows(&list["tracks"]).len() != draft.count {
            note(
                ui,
                local(
                    "Плейлист изменился. Откройте его заново.",
                    "This playlist changed. Reopen it.",
                ),
            );
            if button(ui, "", local("Закрыть", "Close"), false, true) {
                ui.close();
            }
            self.lists.edit = Some(draft);
            return;
        }
        let mut save = false;
        let mut remove = false;
        let mut publish = false;
        let mut pick = None;
        let mut cancel = false;
        let shared = list["shared"] == true;
        let title = title_of(list).to_owned();
        let (publish_draft, missing) = draft.share_summary(list, rows(&self.data["files"]));
        let wait = draft.waiting.is_some();
        let max = (ui.ctx().content_rect().height() - 154.).max(145.);
        ScrollArea::vertical().id_salt("edit-playlist").max_height(max).show(ui,|ui|{
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing=vec2(7.,8.);
            match draft.mode{
                Mode::Delete=>{
                    heading(ui,&format!("{} «{}»?",local("Удалить","Delete"),title));
                    note(ui,local("Файлы и другие плейлисты останутся на месте. Общий доступ к этому списку закроется.","Your files and other playlists will stay intact. Sharing for this playlist will end."));
                    remove=button(ui,"Trash2",local("Удалить плейлист","Delete playlist"),false,true);
                    if back(ui){draft.mode=Mode::Edit;}
                }
                Mode::Share=>{
                    heading(ui,&title);
                    note(ui,local("Другие профили на этом ПК могут слушать плейлист и сохранять свои копии. Изменять оригинал можете только вы.","Other profiles on this computer can listen and save their own copies. Only you can change the original."));
                    note(ui,local("После закрытия доступа ранее сохранённые копии останутся у других профилей.","Existing copies remain available when you stop sharing."));
                    if !shared && missing>0{
                        note(ui,&format!("{} · {missing}",local("Личные записи без общего файла будут пропущены","Private tracks without shared files will be skipped")));
                    }
                    if publish_draft {note(ui,local("Изменения списка также сохранятся.","This will also save your playlist edits."));}
                    publish=button(ui,if shared{"X"}else{"Users"},if shared{local("Закрыть доступ","Stop sharing")}else{local("Открыть доступ","Share playlist")},true,!draft.title.trim().is_empty());
                    if back(ui){draft.mode=Mode::Edit;}
                }
                Mode::Edit=>{
                    field(ui,&mut draft.title,local("Название","Name"),90,&mut false);
                    ui.horizontal_wrapped(|ui|{
                        let (r,_)=ui.allocate_exact_size(vec2(48.,48.),Sense::hover());
                        let cover=string(&draft.cover);
                        self.cover_path(ui.painter(),r,cover,9.);
                        if button(ui,"Image",local("Обложка","Cover"),false,!wait){pick=Some(true);}
                        if button(ui,"Plus",local("Файлы","Files"),false,!wait){pick=Some(false);}
                        if !cover.is_empty() && button(ui,"",local("Авто","Auto"),false,!wait){draft.cover=Value::Null;}
                    });
                    if wait {note(ui,local("Загрузка…","Loading…"));}
                    let folders=rows(&self.data["folders"]);
                    if !folders.is_empty() || !draft.folder.is_empty(){folder_picker(ui,&mut draft.folder,folders,false);}
                    self.list_editor_rows(ui,&mut draft,rows(&self.data["lists"][i]["tracks"]));
                    ui.horizontal_wrapped(|ui|{
                        if button(ui,"Users",if shared{local("Общий доступ","Shared")}else{local("Доступ","Sharing")},false,!wait){draft.mode=Mode::Share;}
                        if button(ui,"Trash2",local("Удалить","Delete"),false,!wait){draft.mode=Mode::Delete;}
                    });
                }
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if draft.mode == Mode::Edit {
                save = button(
                    ui,
                    "Save",
                    local("Сохранить", "Save"),
                    true,
                    !wait && !draft.title.trim().is_empty(),
                );
            }
            cancel = button(ui, "", local("Отмена", "Cancel"), false, true);
        });
        if cancel {
            ui.close();
            return;
        }
        if remove {
            self.remove_playlist(&draft.id, version);
            ui.close();
            return;
        }
        if publish {
            if publish_draft && !draft.save(&mut self.data["lists"][i], version) {
                self.notice(local(
                    "Не удалось применить изменения.",
                    "Unable to apply changes.",
                ));
                ui.close();
                return;
            }
            self.data["lists"][i]["shared"] = Value::Bool(!shared);
            self.saved_playlist(if shared {
                local("Доступ закрыт", "Sharing disabled")
            } else {
                local(
                    "Плейлист доступен на этом компьютере",
                    "Shared on this computer",
                )
            });
            ui.close();
            return;
        }
        if save {
            if draft.save(&mut self.data["lists"][i], version) {
                self.saved_playlist(local("Плейлист сохранён", "Playlist saved"));
            } else {
                self.notice(local(
                    "Не удалось применить изменения.",
                    "Unable to apply changes.",
                ));
            }
            ui.close();
            return;
        }
        self.lists.edit = Some(draft);
        if let Some(cover) = pick {
            self.list_pick(cover);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Event as HostEvent,
        lists::tests::{fixture, req},
    };

    #[test]
    fn reorder_rejects_stale_or_invalid_drafts_and_never_partially_mutates() {
        let mut app = fixture();
        let list = &mut app.data["lists"][0];
        let saved = list.clone();
        let mut editor = Editor::open(list, 11, Mode::Edit);
        editor.order.swap(0, 2);
        assert!(!editor.save(list, 12));
        assert_eq!(list, &saved);
        let mut editor = Editor::open(list, 11, Mode::Edit);
        editor.order.push(0);
        assert!(!editor.save(list, 11));
        assert_eq!(list, &saved);
        let mut editor = Editor::open(list, 11, Mode::Edit);
        editor.add(vec![json!({"id":"local-4","file":"4","title":"Shore"})]);
        editor.order = vec![2, 3, 0];
        editor.title = "  Lights  ".into();
        assert!(editor.save(list, 11));
        assert_eq!(list["title"], "Lights");
        assert_eq!(list["importProgress"]["v"], 1);
        assert_eq!(list["cover"], "custom");
        assert_eq!(list["tracks"][0]["title"], "Rain 2");
        assert_eq!(list["tracks"][1]["id"], "local-4");
        assert_eq!(list["tracks"][2]["title"], "Rain");
    }

    #[test]
    fn pending_picker_results_cannot_mutate_reopened_or_cancelled_editors() {
        let mut app = fixture();
        app.playlist_editor_for("local");
        app.list_pick(true);
        let cover = req(&mut app, "pick");
        assert_eq!(cover.args[0], "cover");
        app.modal("");
        app.playlist_editor_for("local");
        app.receive(HostEvent::Result(cover.id, Ok(json!(["late-cover"]))));
        assert_eq!(app.lists.edit.as_ref().unwrap().cover, "custom");
        app.list_pick(false);
        let files = req(&mut app, "pick");
        assert_eq!(files.args[0], "files");
        app.receive(HostEvent::Result(
            files.id,
            Ok(json!([{"id":"local-x","file":"extra"}])),
        ));
        assert_eq!(app.lists.edit.as_ref().unwrap().order.len(), 4);
        assert_eq!(rows(&app.data["lists"][0]["tracks"]).len(), 3);
    }

    #[test]
    fn deletion_has_an_explicit_private_recovery_and_revokes_original_access() {
        let mut app = fixture();
        app.data["lists"][0]["shared"] = true.into();
        assert!(app.remove_playlist("local", 0));
        let request = req(&mut app, "storageWrite");
        assert_eq!(request.args[0]["lists"], json!([]));
        app.receive(HostEvent::Result(request.id, Ok(true.into())));
        app.playlist_recover();
        let patch = req(&mut app, "storageWrite");
        assert_eq!(patch.args[0]["lists"][0]["shared"], false);
        assert_eq!(rows(&patch.args[0]["lists"][0]["tracks"]).len(), 3);
        assert!(app.lists.undo.is_none());
    }
}
