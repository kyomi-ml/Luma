//! Native playlists use the profile's SQLite-backed JSON rows. Navigation
//! stores only (owner,id) for a shared list, never a playable copy of its data.
use crate::{
    Luma, id_of,
    kit::*,
    rows, string,
    transfer::{local, widgets::*},
};
use eframe::egui::{self, ScrollArea, Sense, Ui, vec2};
use serde_json::{Value, json};
use std::collections::BTreeSet;

mod bulk;
mod edit;
mod library;
mod model;
mod table;
#[cfg(test)]
mod tests;

use model::{Entry, Table};
pub(crate) fn shared_key(list: &Value) -> String {
    model::shared_key(list)
}

#[derive(Default)]
pub(super) struct Lists {
    folder: String,
    folder_dialog: Option<library::Folder>,
    undo: Option<(usize, Value)>,
    edit: Option<edit::Editor>,
    serial: u64,
    active: Option<usize>,
    shared_origin: Option<(i64, String)>,
    shared: Access,
    table: Table,
    bulk: bulk::Selection,
    context: Option<ContextEntry>,
}
#[derive(Default, PartialEq, Eq)]
enum Access {
    #[default]
    Closed,
    Loading,
    Open,
    Error,
}

struct ContextEntry {
    revision: u64,
    list: String,
    slot: usize,
    track: String,
}

impl Luma {
    pub(crate) fn lists_enter(&mut self) {
        self.lists.serial = self.lists.serial.wrapping_add(1);
        self.lists.table = Table::default();
        self.lists.bulk = bulk::Selection::default();
        self.lists.context = None;
        self.lists.edit = None;
        self.lists.active = if self.nav.page == "list" {
            self.find_playlist(&self.nav.target)
        } else {
            None
        };
        self.lists.shared_origin = None;
        self.lists.folder_dialog = None;
        self.lists.shared = Access::Closed;
        self.temp["copyTracks"] = Value::Null;
        self.temp["attachTrack"] = Value::Null;
        self.temp["filterKey"] = Value::Null;
        if self.nav.page == "shared" {
            self.lists.shared = Access::Loading;
            let turn = self.lists.serial;
            let target = self.nav.target.clone();
            self.call("profileInfo", json!([]), move |app, reply| {
                if app.nav.page != "shared" || app.nav.target != target || turn != app.lists.serial
                {
                    return;
                }
                let Ok(mut info) = reply else {
                    app.lists.shared = Access::Error;
                    return;
                };
                if info["owner"] != app.profile["owner"]
                    || !info["shared"].is_array()
                    || info["epoch"]
                        .as_u64()
                        .is_some_and(|epoch| epoch != app.epoch)
                {
                    app.lists.shared = Access::Error;
                    return;
                }
                app.profile["shared"] = info["shared"].take();
                app.lists.shared_origin = serde_json::from_str::<(i64, String)>(&target).ok();
                app.lists.active = app.lists.shared_origin.as_ref().and_then(|(owner, id)| {
                    rows(&app.profile["shared"])
                        .iter()
                        .position(|v| v["owner"] == *owner && v["id"] == *id)
                });
                app.lists.shared = if app.lists.active.is_some() {
                    Access::Open
                } else {
                    Access::Closed
                };
            });
        }
    }

    fn lists_version(&self) -> u64 {
        self.temp["listsRevision"].as_u64().unwrap_or_default()
    }
    fn find_playlist(&self, id: &str) -> Option<usize> {
        rows(&self.data["lists"]).iter().position(|v| v["id"] == id)
    }
    fn saved_playlist(&mut self, message: &'static str) {
        self.changed("lists");
        self.temp["filterKey"] = Value::Null;
        self.lists.table = Table::default();
        self.lists.bulk = bulk::Selection::default();
        self.lists.context = None;
        self.after_save(move |app| app.notice(message));
    }
    pub(crate) fn build_playlist(&self, title: &str, tracks: Vec<Value>) -> Value {
        let folder = if rows(&self.data["folders"])
            .iter()
            .any(|f| f == &self.lists.folder)
        {
            self.lists.folder.as_str()
        } else {
            ""
        };
        model::new_list(title, folder, tracks)
    }

    pub(crate) fn create_playlist(&mut self, title: &str, tracks: Vec<Value>) -> bool {
        if title.trim().is_empty() {
            return false;
        }
        let list = self.build_playlist(title, tracks);
        let id = id_of(&list);
        let Some(lists) = self.data["lists"].as_array_mut() else {
            return false;
        };
        lists.insert(0, list);
        self.changed("lists");
        self.lists.bulk = bulk::Selection::default();
        self.temp["filterKey"] = Value::Null;
        let turn = self.lists.serial;
        self.after_save(move |app| {
            app.notice(local("Плейлист создан", "Playlist created"));
            if turn == app.lists.serial
                && app.nav.modal.is_empty()
                && app.find_playlist(&id).is_some()
            {
                app.go("list", &id)
            }
        });
        true
    }
    fn append_playlist(&mut self, id: &str, mut tracks: Vec<Value>) -> bool {
        if tracks.is_empty() {
            return false;
        }
        let Some(i) = self.find_playlist(id) else {
            return false;
        };
        let list = &mut self.data["lists"][i];
        let need_cover = string(&list["cover"]).is_empty();
        let Some(dest) = list["tracks"].as_array_mut() else {
            return false;
        };
        dest.append(&mut tracks);
        if need_cover {
            list["cover"] = model::inherited_cover(rows(&list["tracks"]));
        }
        // Keep custom covers, share settings and resumable import markers.
        if i > 0
            && let Some(lists) = self.data["lists"].as_array_mut()
        {
            let list = lists.remove(i);
            lists.insert(0, list);
        }
        self.saved_playlist(local("Добавлено в плейлист", "Added to playlist"));
        true
    }
    fn remove_playlist_slots(
        &mut self,
        id: &str,
        positions: &BTreeSet<usize>,
        revision: u64,
    ) -> bool {
        if revision != self.lists_version() {
            return false;
        }
        let Some(i) = self.find_playlist(id) else {
            return false;
        };
        if !model::remove_slots(&mut self.data["lists"][i], positions) {
            return false;
        }
        self.saved_playlist(local("Убрано из плейлиста", "Removed from playlist"));
        true
    }

    pub(crate) fn playlist_create_ui(&mut self, ui: &mut Ui) {
        let mut title = string(&self.temp["listName"]).to_owned();
        let mut focus = self.temp["listFocus"] != true;
        self.temp["listFocus"] = json!(true);
        let field = field(ui, &mut title, local("Название", "Name"), 90, &mut focus);
        self.temp["listName"] = json!(title);
        let total = rows(&self.temp["copyTracks"]).len()
            + usize::from(self.temp["attachTrack"].is_object());
        if total > 0 {
            note(ui, &format!("{} · {total}", local("Треков", "Tracks")));
        }
        if !self.lists.folder.is_empty() {
            note(
                ui,
                &format!("{} · {}", local("Папка", "Folder"), self.lists.folder),
            );
        }
        let valid = !title.trim().is_empty() && self.data["lists"].is_array();
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Plus", local("Создать", "Create"), true, valid) || enter && valid
            {
                let tracks = match self.temp["copyTracks"].take() {
                    Value::Array(v) => v,
                    _ if self.temp["attachTrack"].is_object() => {
                        vec![self.temp["attachTrack"].take()]
                    }
                    _ => Vec::new(),
                };
                if self.create_playlist(&title, tracks) {
                    self.temp["attachTrack"] = Value::Null;
                    self.temp["listFocus"] = Value::Null;
                    ui.close();
                }
            }
            if button(ui, "", local("Отмена", "Cancel"), false, true) {
                self.temp["listFocus"] = Value::Null;
                ui.close();
            }
        });
    }

    fn playlist_destination(&self, ui: &mut Ui) -> Option<String> {
        let mut selected = None;
        let lists = rows(&self.data["lists"]);
        if lists.is_empty() {
            return None;
        }
        ScrollArea::vertical()
            .id_salt("destinations")
            .max_height(190.)
            .show_rows(ui, 38., lists.len(), |ui, range| {
                for n in range {
                    let list = &lists[n];
                    let (r, _) = ui
                        .allocate_exact_size(vec2(ui.available_width() - 5., 38.), Sense::hover());
                    let title = title_of(list);
                    if row_hover(ui, r, ui.make_persistent_id(("dest", n)), title) {
                        selected = Some(id_of(list));
                    }
                    icon(
                        ui.painter(),
                        if list["shared"] == true {
                            "Users"
                        } else {
                            "ListMusic"
                        },
                        r.left_center() + vec2(19., 0.),
                        16.,
                        MUTED,
                    );
                    line(
                        ui.painter(),
                        rect(r.left() + 37., r.top(), r.width() - 55., r.height()),
                        title,
                        13.,
                        true,
                        WHITE,
                    );
                }
            });
        selected
    }
    pub(crate) fn playlist_add_ui(&mut self, ui: &mut Ui, t: &Value) {
        let slot = self
            .lists
            .context
            .as_ref()
            .filter(|c| {
                self.nav.page == "list"
                    && c.list == self.nav.target
                    && c.revision == self.lists_version()
                    && c.track == id_of(t)
            })
            .map(|c| c.slot);
        let get = |app: &Self| {
            slot.and_then(|s| app.list_index().map(|n| &app.data["lists"][n]["tracks"][s]))
                .filter(|t| t.is_object())
                .unwrap_or(t)
                .clone()
        };
        if let Some(slot) = slot
            && button(
                ui,
                "Trash2",
                local("Убрать из плейлиста", "Remove from playlist"),
                false,
                true,
            )
        {
            let id = self.nav.target.clone();
            if self.remove_playlist_slots(&id, &BTreeSet::from([slot]), self.lists_version()) {
                ui.close();
            }
            return;
        }
        ui.separator();
        if button(
            ui,
            "Plus",
            local("Новый плейлист", "New playlist"),
            false,
            true,
        ) {
            let source = get(self);
            self.new_playlist();
            self.temp["attachTrack"] = source;
            return;
        }
        if let Some(id) = self.playlist_destination(ui)
            && self.append_playlist(&id, vec![get(self)])
        {
            ui.close();
        }
    }
}
