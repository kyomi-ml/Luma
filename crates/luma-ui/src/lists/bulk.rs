use super::*;

#[derive(Default)]
pub(super) struct Selection {
    version: String,
    slots: BTreeSet<usize>,
    anchor: Option<usize>,
    target: bool,
    confirm: bool,
}
impl Selection {
    fn toggle(&mut self, slot: usize, range: bool, available: impl Fn(usize) -> bool) {
        if !available(slot) {
            return;
        }
        if range && let Some(anchor) = self.anchor {
            self.slots
                .extend((anchor.min(slot)..=anchor.max(slot)).filter(|&n| available(n)));
        } else if !self.slots.remove(&slot) {
            self.slots.insert(slot);
        }
        self.anchor = Some(slot);
        self.confirm = false;
    }
}

impl Luma {
    fn bulk_version(&self) -> String {
        if matches!(self.nav.page.as_str(), "list" | "shared") {
            return self.lists.table.version.clone();
        }
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.lists.serial,
            self.temp["libraryTab"],
            self.temp["queryId"],
            self.temp["filterKey"],
            self.temp["catalogRevision"],
            self.temp["historyRevision"],
            self.temp["discoveryRevision"],
            rows(self.collection()).len()
        )
    }
    fn bulk_len(&self) -> usize {
        if matches!(self.nav.page.as_str(), "list" | "shared") {
            self.lists.table.shown.len()
        } else if self.temp["filtered"].is_array() {
            rows(&self.temp["filtered"]).len()
        } else {
            rows(self.collection()).len()
        }
    }
    pub(super) fn bulk_track(&self, slot: usize) -> Option<&Value> {
        if matches!(self.nav.page.as_str(), "list" | "shared") {
            return self.playlist_entry(slot);
        }
        let i = if self.temp["filtered"].is_array() {
            self.temp["filtered"].get(slot)?.as_u64()? as usize
        } else {
            slot
        };
        if i >= rows(self.collection()).len() {
            return None;
        }
        let track = self.track_at(i);
        (track.is_object() && !track["id"].is_null()).then_some(track)
    }
    fn bulk_rows(&self) -> Vec<Value> {
        if self.lists.bulk.version != self.bulk_version() {
            return Vec::new();
        }
        self.lists
            .bulk
            .slots
            .iter()
            .filter_map(|&slot| self.bulk_track(slot))
            .cloned()
            .collect()
    }
    fn bulk_remove(&mut self) -> bool {
        if self.nav.page != "list" || self.lists.bulk.version != self.bulk_version() {
            return false;
        }
        let slots: BTreeSet<_> = self
            .lists
            .bulk
            .slots
            .iter()
            .filter_map(|&slot| match self.lists.table.shown.get(slot) {
                Some(Entry::Track(i)) => Some(*i),
                _ => None,
            })
            .collect();
        if slots.len() != self.lists.bulk.slots.len() {
            return false;
        }
        let id = self.nav.target.clone();
        self.remove_playlist_slots(&id, &slots, self.lists_version())
    }
    fn select_all_playable(&mut self) {
        self.lists.bulk.slots = (0..self.bulk_len())
            .filter(|&n| self.bulk_track(n).is_some())
            .collect();
        self.lists.bulk.confirm = false;
    }
    fn bulk_actions(&mut self, ui: &mut Ui) {
        let n = self.lists.bulk.slots.len();
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Check", local("Все", "Select all"), false, true) {
                self.select_all_playable();
            }
            if button(ui, "", local("Снять выбор", "Clear"), false, n != 0) {
                self.lists.bulk.slots.clear();
                self.lists.bulk.anchor = None;
                self.lists.bulk.confirm = false;
            }
            if button(ui, "PlayFill", local("Слушать", "Play"), false, n != 0) {
                let tracks = self.bulk_rows();
                if !tracks.is_empty() {
                    self.play_rows(Value::Array(tracks), 0, false);
                }
                self.lists.bulk = Selection::default();
                return;
            }
            for (name, next) in [
                (local("Следующими", "Play next"), true),
                (local("В очередь", "Add to queue"), false),
            ] {
                if button(ui, "", name, false, n != 0) {
                    let tracks = self.bulk_rows();
                    if !tracks.is_empty() {
                        self.enqueue(tracks, next);
                    }
                    self.lists.bulk = Selection::default();
                    return;
                }
            }
            if button(
                ui,
                "Plus",
                local("В плейлист", "Add to playlist"),
                false,
                n != 0,
            ) {
                self.lists.bulk.target = !self.lists.bulk.target;
                self.lists.bulk.confirm = false;
            }
            if self.nav.page == "list"
                && button(ui, "Trash2", local("Убрать", "Remove"), false, n != 0)
            {
                self.lists.bulk.confirm = true;
                self.lists.bulk.target = false;
            }
        });
        if self.lists.bulk.confirm {
            card(ui, |ui| {
                note(
                    ui,
                    &format!(
                        "{} · {n}",
                        local(
                            "Убрать из плейлиста выбранные треки?",
                            "Remove selected tracks from this playlist?"
                        )
                    ),
                );
                ui.horizontal_wrapped(|ui| {
                    if button(
                        ui,
                        "Trash2",
                        local("Убрать из списка", "Remove from list"),
                        false,
                        true,
                    ) {
                        self.bulk_remove();
                    }
                    if button(ui, "", local("Отмена", "Cancel"), false, true) {
                        self.lists.bulk.confirm = false;
                    }
                });
            });
        }
        if self.lists.bulk.target {
            card(ui, |ui| {
                if button(
                    ui,
                    "Plus",
                    local("Новый плейлист", "New playlist"),
                    false,
                    true,
                ) {
                    let tracks = self.bulk_rows();
                    if !tracks.is_empty() {
                        self.new_playlist();
                        self.temp["copyTracks"] = Value::Array(tracks);
                    }
                }
                if let Some(id) = self.playlist_destination(ui) {
                    self.append_playlist(&id, self.bulk_rows());
                }
            });
        }
    }

    pub(crate) fn bulk_active(&self) -> bool {
        !self.lists.bulk.version.is_empty()
    }

    pub(crate) fn playlist_bulk_ui(&mut self, ui: &mut Ui) -> bool {
        if self.nav.page == "queue" {
            return false;
        }
        let n = self.bulk_len();
        let grouped = matches!(self.nav.page.as_str(), "list" | "shared");
        let version = self.bulk_version();
        if self.lists.bulk.version != version {
            self.lists.bulk = Selection::default();
        }
        if n == 0 || grouped && self.lists.table.playable == 0 {
            return false;
        }
        let all = !ui.ctx().wants_keyboard_input()
            && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::A));
        let active = self.bulk_active();
        let toggle = ui
            .horizontal_wrapped(|ui| {
                let clicked = button(
                    ui,
                    if active { "X" } else { "Check" },
                    if active {
                        local("Готово", "Done")
                    } else {
                        local("Выбрать", "Select")
                    },
                    false,
                    true,
                );
                if active {
                    note(
                        ui,
                        &format!(
                            "{} · {}",
                            local("Выбрано", "Selected"),
                            self.lists.bulk.slots.len()
                        ),
                    );
                } else if grouped && !self.nav.filter.is_empty() {
                    note(ui, &format!("{} · {n}", local("Найдено", "Found")));
                }
                clicked
            })
            .inner;
        let escape = active
            && self.nav.drawer.is_empty()
            && !self.shortcuts_blocked(ui.ctx())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if active && toggle || escape {
            self.lists.bulk = Selection::default();
            return false;
        }
        if !active && !toggle && !all {
            return false;
        }
        self.lists.bulk.version = version;
        if all {
            self.select_all_playable();
        }
        self.bulk_actions(ui);
        if self.lists.bulk.version.is_empty() || self.lists.bulk.target {
            return true;
        }
        let mut pick = None;
        let h = match string(&self.settings()["density"]) {
            "compact" => 43.,
            "relaxed" => 65.,
            _ => 54.,
        };
        ui.spacing_mut().item_spacing.y = 2.;
        ScrollArea::vertical()
            .id_salt(("bulk", self.lists.serial))
            .auto_shrink([false, false])
            .show_rows(ui, h, n, |ui, range| {
                for slot in range {
                    let Some(t) = self.bulk_track(slot) else {
                        continue;
                    };
                    let selected = self.lists.bulk.slots.contains(&slot);
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width() - 10., h), Sense::hover());
                    let id = ui.make_persistent_id(("bulk-slot", slot));
                    let response = ui
                        .interact(r, id, Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Checkbox,
                            true,
                            selected,
                            title_of(t),
                        )
                    });
                    let hover = anim(ui.ctx(), id.with("hover"), response.hovered(), 0.13);
                    let checked = anim(ui.ctx(), id.with("checked"), selected, 0.12);
                    ui.painter().rect_filled(
                        r,
                        12.,
                        white((6. + hover * 13. + checked * 19.) as u8),
                    );
                    if response.has_focus() && !response.hovered() {
                        border(ui.painter(), r, 12., WHITE);
                    }
                    let p = r.left_center() + vec2(20., 0.);
                    ui.painter().circle_stroke(
                        p,
                        9.,
                        egui::Stroke::new(1.3_f32, if selected { WHITE } else { QUIET }),
                    );
                    if selected {
                        icon(ui.painter(), "Check", p, 13., WHITE);
                    }
                    track_text(
                        ui,
                        rect(r.left() + 45., r.top() + 3., r.width() - 55., h - 6.),
                        t,
                        false,
                    );
                    if response.clicked() {
                        pick = Some((slot, ui.input(|i| i.modifiers.shift)));
                    }
                }
            });
        if let Some((slot, range)) = pick {
            let mut selected = std::mem::take(&mut self.lists.bulk);
            selected.toggle(slot, range, |i| self.bulk_track(i).is_some());
            self.lists.bulk = selected;
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::tests::fixture;

    #[test]
    fn escape_closes_the_queue_before_clearing_selection() {
        use crate::chrome::tests::press;
        let mut app = fixture();
        app.go("list", "local");
        app.playlist_table();
        app.lists.bulk.version = app.bulk_version();
        app.select_all_playable();
        app.nav.fullscreen = true;
        app.drawer("queue");
        press(&mut app, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(app.nav.drawer.is_empty());
        assert_eq!(app.bulk_rows().len(), 3);
        press(&mut app, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(app.lists.bulk.version.is_empty());
        assert!(!app.requests().iter().any(|r| r.name == "window"));
        press(&mut app, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(
            app.requests()
                .iter()
                .any(|r| r.name == "window" && r.args[0] == "exitFullscreen")
        );
    }

    #[test]
    fn shift_and_filtered_selection_preserve_source_order_and_repeated_ids() {
        let mut app = fixture();
        app.go("list", "local");
        app.nav.filter = "rain".into();
        app.playlist_table();
        app.lists.bulk.version = app.bulk_version();
        app.lists.bulk.toggle(1, false, |_| true);
        app.lists.bulk.toggle(0, true, |_| true);
        let all = app.bulk_rows();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0]["title"], "Rain");
        assert_eq!(all[1]["title"], "Rain 2");
        assert!(app.bulk_remove());
        assert_eq!(app.playlist_rows(), &[json!({"id":"5","title":"Dawn"})]);
        assert_eq!(rows(&app.data["queue"]).len(), 3);
    }

    #[test]
    fn stale_selection_never_removes_tracks_after_reorder_or_filter_change() {
        let mut app = fixture();
        app.go("list", "local");
        app.playlist_table();
        app.lists.bulk.version = app.bulk_version();
        app.select_all_playable();
        assert_eq!(app.bulk_rows().len(), 3);
        app.data["lists"][0]["tracks"]
            .as_array_mut()
            .unwrap()
            .swap(0, 2);
        app.changed("lists");
        app.playlist_table();
        assert!(!app.bulk_remove());
        assert!(app.bulk_rows().is_empty());
        app.lists.bulk.version = app.bulk_version();
        app.nav.filter = "rain".into();
        app.playlist_table();
        assert!(!app.bulk_remove());
        assert_eq!(app.playlist_rows().len(), 3);
    }

    #[test]
    fn unavailable_rows_never_enter_a_range_or_private_copy() {
        let mut selection = Selection::default();
        selection.toggle(0, false, |_| true);
        selection.toggle(3, true, |n| n != 2);
        selection.toggle(2, false, |_| false);
        assert_eq!(selection.slots, BTreeSet::from([0, 1, 3]));
    }
}
