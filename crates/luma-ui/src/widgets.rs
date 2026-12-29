//! Profile-local home cards. Widget input is never executable. Rendering,
//! settings changes and every navigation action belong to the desktop host.
use crate::{
    Luma,
    kit::*,
    transfer::{
        local,
        widgets::{button, card, heading, note},
    },
};
use eframe::egui::{self, RichText, ScrollArea, Ui, vec2};
use serde_json::{Value, json};
mod schema;
#[cfg(test)]
mod tests;
use schema::{Action, LIMIT, Problem, Record, Widget};

fn content(ui: &mut Ui, w: &Widget) {
    ui.spacing_mut().item_spacing = vec2(8., 6.);
    note(ui, &format!("{} · {}", local("Виджет", "Widget"), w.id));
    ui.add(egui::Label::new(RichText::new(&w.title).color(WHITE).font(font(18., true))).wrap());
    ui.add(egui::Label::new(RichText::new(&w.text).color(MUTED).font(font(14., false))).wrap());
}

fn home_card(ui: &mut Ui, w: &Widget) -> Option<Action> {
    let mut selected = None;
    ui.push_id(("widget", &w.id), |ui| {
        card(ui, |ui| {
            content(ui, w);
            if !w.actions.is_empty() {
                ui.add_space(4.);
                ui.horizontal_wrapped(|ui| {
                    for &key in &w.actions {
                        if button(ui, "", key.title(), false, true) {
                            selected = Some(key);
                        }
                    }
                });
            }
        });
    });
    selected
}

impl Luma {
    fn open_widget_section(&mut self, section: Action) {
        // Keep the API v1 destination even after the dedicated Playlists
        // tab was retired. A widget cannot pass a path, URL or route argument.
        if section == Action::Lists {
            self.temp["libraryTab"] = json!("lists");
            self.navigate("library");
        } else {
            self.navigate(section.key());
        }
    }

    pub(crate) fn home_widgets(&mut self, ui: &mut Ui) -> bool {
        let mut records = schema::read(&self.settings()["homeWidgets"]);
        records.retain(|r| r.enabled);
        if records.is_empty() {
            return false;
        }
        let mut action = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(12., 12.);
            let columns =
                (((ui.available_width() + 12.) / 317.).floor() as usize).clamp(1, records.len());
            for group in records.chunks(columns) {
                ui.columns(columns, |cells| {
                    for (entry, cell) in group.iter().zip(cells) {
                        if let Some(key) = home_card(cell, &entry.widget) {
                            action = Some(key);
                        }
                    }
                });
            }
            ui.add_space(8.);
        });
        if let Some(section) = action {
            self.open_widget_section(section)
        }
        true
    }

    fn widget_problem(&mut self, why: Problem) {
        self.temp["homeWidgetStatus"] = json!(why.message());
    }

    fn save_widgets(&mut self, records: &[Record], message: &'static str) {
        self.temp["homeWidgetStatus"] = Value::Null;
        self.data["settings"]["homeWidgets"] = schema::save(records);
        self.changed("settings");
        self.after_save(move |app| {
            app.temp["homeWidgetStatus"] = json!(message);
            if app.nav.page == "settings" && app.nav.prefs == "look" {
                app.notice(message);
            }
        });
    }

    fn pick_widget(&mut self) {
        if !self.temp["homeWidgetRequest"].is_null() {
            return;
        }
        if schema::read(&self.settings()["homeWidgets"]).len() >= LIMIT {
            self.widget_problem(Problem::Capacity);
            return;
        }
        let request = self.channel.next + 1;
        self.temp["homeWidgetRequest"] = json!(request);
        self.temp["homeWidgetStatus"] = Value::Null;
        self.temp["homeWidgetCandidate"] = Value::Null;
        self.call("openWidget", json!([]), move |app, response| {
            if app.temp["homeWidgetRequest"] != request {
                return;
            }
            app.temp["homeWidgetRequest"] = Value::Null;
            if app.nav.page != "settings" || app.nav.prefs != "look" || !app.nav.modal.is_empty() {
                return;
            }
            match response {
                Ok(Value::Null) => {}
                Err(_) => app.widget_problem(Problem::Read),
                Ok(raw) => {
                    let current = schema::read(&app.settings()["homeWidgets"]);
                    match Widget::candidate(&raw, &current) {
                        Err(e) => app.widget_problem(e),
                        Ok(widget) => {
                            app.temp["homeWidgetCandidate"] = widget.as_json();
                            app.modal("widget-approve");
                        }
                    }
                }
            }
        });
    }

    fn toggle_widget(&mut self, target: &Widget, enabled: bool) {
        let mut current = schema::read(&self.settings()["homeWidgets"]);
        let Some(record) = current.iter_mut().find(|r| r.widget == *target) else {
            self.widget_problem(Problem::Changed);
            return;
        };
        record.enabled = enabled;
        self.save_widgets(
            &current,
            if enabled {
                local("Виджет включён.", "Widget enabled.")
            } else {
                local("Виджет скрыт.", "Widget hidden.")
            },
        );
    }

    fn confirm_widget(&mut self, remove: bool) {
        let raw = self.temp["homeWidgetCandidate"].take();
        let mut current = schema::read(&self.settings()["homeWidgets"]);
        if remove {
            let Ok(candidate) = Widget::parse(&raw) else {
                self.widget_problem(Problem::Changed);
                return;
            };
            let Some(i) = current.iter().position(|r| r.widget == candidate) else {
                self.widget_problem(Problem::Changed);
                return;
            };
            current.remove(i);
            self.save_widgets(&current, local("Виджет удалён.", "Widget removed."));
        } else {
            match Widget::candidate(&raw, &current) {
                Ok(widget) => {
                    current.push(Record {
                        widget,
                        enabled: true,
                    });
                    self.save_widgets(
                        &current,
                        local("Виджет добавлен на главную.", "Widget added to Home."),
                    );
                }
                Err(e) => self.widget_problem(e),
            }
        }
    }

    pub(crate) fn widget_manager(&mut self, ui: &mut Ui) {
        ui.add_space(12.);
        heading(ui, local("Локальные виджеты", "Local widgets"));
        let current = schema::read(&self.settings()["homeWidgets"]);
        let count = current.len();
        note(
            ui,
            &if english() {
                format!("Text cards and buttons on Home. This profile uses {count} of {LIMIT}.")
            } else {
                format!(
                    "Карточки с текстом и кнопками на главной. В этом профиле установлено {count} из {LIMIT}."
                )
            },
        );
        let busy = !self.temp["homeWidgetRequest"].is_null();
        if button(
            ui,
            "Plus",
            if busy {
                local("Читаю файл…", "Reading file…")
            } else {
                local("Выбрать JSON", "Choose JSON")
            },
            false,
            !busy && count < LIMIT,
        ) {
            self.pick_widget();
        }
        if let Some(status) = self.temp["homeWidgetStatus"]
            .as_str()
            .filter(|s| !s.is_empty())
        {
            note(ui, status);
        }
        for row in current {
            ui.push_id(("manage-widget", &row.widget.id), |ui| {
                card(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&row.widget.title)
                                .font(font(14., true))
                                .color(WHITE),
                        )
                        .wrap(),
                    );
                    note(ui, &row.widget.id);
                    let mut enabled = row.enabled;
                    if check(ui, local("На главной", "Show on Home"), &mut enabled) {
                        self.toggle_widget(&row.widget, enabled);
                    }
                    if button(ui, "Trash2", local("Удалить", "Remove"), false, !busy) {
                        self.temp["homeWidgetCandidate"] = row.widget.as_json();
                        self.modal("widget-remove");
                    }
                });
            });
        }
    }

    pub(crate) fn widget_dialog(&mut self, ui: &mut Ui) {
        let remove = self.nav.modal == "widget-remove";
        let Ok(widget) = Widget::parse(&self.temp["homeWidgetCandidate"]) else {
            ui.close();
            return;
        };
        let max = (ui.ctx().content_rect().height() - 190.).max(96.);
        ScrollArea::vertical().id_salt("widget-access").max_height(max).show(ui,|ui|{
            ui.set_width(ui.available_width());
            if remove{
                heading(ui,&widget.title);
                note(ui,local("Карточка исчезнет из этого профиля. Файл JSON останется на компьютере.","This card will disappear from this profile. Its JSON file stays on this computer."));
            }else{
                card(ui,|ui|content(ui,&widget));
                note(ui,local("Разрешить показ этой карточки на главной в текущем профиле?","Show this card on Home for the current profile?"));
                if widget.actions.is_empty(){note(ui,local("У этой карточки нет кнопок.","This card has no buttons."));}
                else{
                    let names=widget.actions.iter().map(|a|a.title()).collect::<Vec<_>>().join(", ");
                    note(ui,&format!("{} — {names}.",local("Кнопки откроют разделы только по нажатию","Buttons open sections only when clicked")));
                }
                note(ui,local("Виджет не получает доступ к файлам, сети, аккаунту и истории прослушивания.","The widget has no access to files, the network, your account or listening history."));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if button(ui, "", local("Отмена", "Cancel"), false, true) {
                self.temp["homeWidgetCandidate"] = Value::Null;
                ui.close();
                return;
            }
            let name = if remove {
                local("Удалить виджет", "Remove widget")
            } else {
                local("Разрешить и добавить", "Allow and add")
            };
            if button(
                ui,
                if remove { "Trash2" } else { "Plus" },
                name,
                !remove,
                true,
            ) {
                self.confirm_widget(remove);
                ui.close();
            }
        });
    }
}
