use crate::{Luma, chrome::SECTIONS, kit::*, rows, string};
use eframe::egui::*;
use serde_json::{Value, json};

impl Luma {
    pub(super) fn apply_settings(&mut self, field: &str) {
        if field == "privateMode" {
            if self.settings()["privateMode"] == true {
                self.fire("cancelExport", json!([]));
                self.forget_search_routes();
                self.end_listening();
                self.player.private = true;
                self.nav.query.clear();
                self.temp["queryId"] = Value::Null;
                self.temp["searchResults"] = Value::Null;
                self.remote["search"] = Value::Null;
                self.nav.requested = None;
                self.clear_links();
            }
            self.player.old_status.clear();
        }
        if field == "startup" {
            self.hotkeys_init();
        }
        if field == "startup" || field == "tray" {
            self.fire("tray", json!([self.settings()["tray"] == true]));
        }
        if field == "startup" {
            self.fetch("startupStatus", json!([]), "startupStatus");
        }
        if field.starts_with("discord")
            || field.starts_with("widget")
            || matches!(field, "smoothLyrics" | "clientId")
        {
            self.player.old_status.clear();
        }
        self.configure();
    }
    pub(super) fn settings_entry(&mut self) {
        match self.nav.prefs.as_str() {
            "audio" | "eq" => {
                self.fetch("devices", json!([]), "devices");
                self.action("refreshDevices", json!([]));
            }
            "connect" => {
                self.fetch("remoteStatus", json!([]), "remoteStatus");
                self.fetch("startupStatus", json!([]), "startupStatus");
            }
            "account" => self.call("profileInfo", json!([]), |app, result| {
                if let Ok(mut info) = result {
                    info["account"] = app.remote["account"].clone();
                    app.profile = info;
                }
            }),
            _ => {}
        }
    }
    pub(super) fn settings_page(&mut self, ui: &mut Ui, r: Rect) {
        let section = self.nav.prefs.clone();
        let name = SECTIONS
            .iter()
            .find(|(k, _, _, _)| *k == section)
            .map(|row| row.1)
            .unwrap_or("Настройки");
        let p = ui.painter();
        let panel_width = (r.width() - 12.).clamp(280., 960.);
        let window = center(r.center(), panel_width, r.height());
        panel(p, window, 21.);
        let content = window.shrink2(vec2(if panel_width > 520. { 24. } else { 14. }, 10.));
        ui.scope_builder(
            UiBuilder::new()
                .id_salt(("settings", &section))
                .max_rect(content),
            |ui| {
                ui.set_clip_rect(content);
                ScrollArea::vertical()
                    .id_salt(&section)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(content.width() - 3.);
                        ui.add_space(11.);
                        ui.label(RichText::new(tr(name)).font(font(24., true)));
                        ui.add_space(6.);
                        match section.as_str() {
                            "account" => self.account_view(ui),
                            "look" => {
                                self.appearance_view(ui);
                                self.widget_manager(ui);
                            }
                            "connect" => self.integration_view(ui),
                            "eco" => self.performance_view(ui),
                            "data" => self.local_settings(ui),
                            _ => self.sound_view(ui, &section),
                        }
                        ui.add_space(16.);
                    });
            },
        );
    }
    pub fn option(&mut self, ui: &mut Ui, key: &str, name: &str, default: bool) {
        let mut selected = self.settings()[key].as_bool().unwrap_or(default);
        if check(ui, name, &mut selected) {
            self.set(key, json!(selected));
        }
    }
    fn account_view(&mut self, ui: &mut Ui) {
        let logged =
            self.remote["account"]["uid"].is_string() || self.remote["account"]["uid"].is_number();
        let account = string(&self.remote["account"]["name"]).to_string();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(56.), Sense::hover());
            self.avatar(ui.painter(), r);
            ui.vertical(|ui| {
                ui.strong(if logged {
                    &account
                } else {
                    string(&self.profile["name"])
                });
                message(
                    ui,
                    if logged {
                        "Яндекс Музыка"
                    } else {
                        "Локальный профиль"
                    },
                );
            });
        });
        if logged {
            if self.remote["account"]["offline"] == true {
                message(
                    ui,
                    "Сейчас вы офлайн. Скачанная музыка и ваши файлы доступны.",
                );
                if action(ui, "Войти по коду") {
                    self.begin_login();
                }
            }
            if action(ui, "Выйти из Яндекса") {
                self.switch_profile("logout", json!([]));
            }
        } else {
            message(
                ui,
                "Локальные файлы доступны без входа. Для каталога войдите в Яндекс Музыку.",
            );
            if action(ui, "Войти через Яндекс") {
                self.begin_login();
            }
        }
        ui.add_space(8.);
        self.option(ui, "privateMode", "Приватный режим", false);
        message(
            ui,
            "Плейлисты, история и настройки профиля хранятся на этом компьютере.",
        );
        if !logged {
            ui.heading(tr("Локальные профили"));
            for person in rows(&self.profile["people"]).to_vec() {
                let name = string(&person["name"]);
                let active = person["id"] == self.profile["owner"];
                let pick = Button::selectable(active, name).truncate();
                if ui
                    .add_enabled(!active && self.interactive(), pick)
                    .on_hover_text(name)
                    .clicked()
                {
                    self.choose_person(person["id"].clone());
                }
            }
            let mut s = string(&self.temp["newProfile"]).to_owned();
            let mut duplicate = false;
            let ready = self.interactive();
            ui.horizontal_wrapped(|ui| {
                let field = TextEdit::singleline(&mut s)
                    .id(Id::new("local-profile-name"))
                    .desired_width((ui.available_width() - 12.).clamp(72., 280.))
                    .char_limit(36)
                    .hint_text(tr("Название профиля"));
                let entry = ui.add_enabled(ready, field);
                let name = s.trim();
                let key = name.to_lowercase();
                duplicate = !key.is_empty()
                    && rows(&self.profile["people"])
                        .iter()
                        .any(|person| string(&person["name"]).trim().to_lowercase() == key);
                let valid = ready && !duplicate && !name.is_empty() && name.chars().count() <= 36;
                let enter = entry.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let create = ui
                    .add_enabled_ui(valid, |ui| action(ui, "Создать профиль"))
                    .inner;
                if valid && (enter || create) {
                    self.choose_person(json!(name));
                } else if ready && enter {
                    entry.request_focus();
                }
            });
            self.temp["newProfile"] = json!(s);
            if duplicate {
                message(ui, "Это имя уже занято");
            }
            message(
                ui,
                "Локальные профили доступны всем пользователям этого сеанса Windows. У каждого своя главная, история и очередь. Файлы и настройки устройства общие.",
            );
        }
    }
    fn choose_person(&mut self, owner: Value) {
        self.switch_profile("chooseLocal", json!([owner]));
    }
    fn local_settings(&mut self, ui: &mut Ui) {
        self.update_view(ui);
        self.preferences_ui(ui);
        self.files_settings(ui);
    }
}
