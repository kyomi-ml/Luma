use super::*;

/// Format 1 remains compatible with Luma 3 and the earlier Noctlume export.
/// Always construct on a whitelist. In particular, never serialize a source
/// path, a wallpaper marker, the name of a listener or a playback setting.
pub(super) fn clean_look(raw: &Value) -> Value {
    let level = |field: &str, fallback| {
        raw[field]
            .as_f64()
            .filter(|n| n.fract() == 0. && (0.0..=100.0).contains(n))
            .map_or(fallback, |n| n as u8)
    };
    let scale = raw["uiScale"]
        .as_u64()
        .filter(|n| matches!(n, 100 | 115 | 130 | 150))
        .unwrap_or(100);
    json!({
        "silver":match string(&raw["silver"]){v @ ("black"|"silver")=>v,_=>"graphite"},
        "glass":level("glass",100),"shimmer":level("shimmer",50),
        "grain":level("grain",0),"frost":level("frost",50),
        "density":match string(&raw["density"]){v @ ("compact"|"relaxed")=>v,_=>"regular"},
        "uiScale":scale
    })
}
pub(super) fn export(settings: &Value, home: &Value) -> Value {
    json!({"type":"noctlume.theme","version":1,"look":clean_look(settings),"home":layout(home)})
}
pub(super) fn import(raw: &Value) -> Option<Value> {
    if raw.as_object()?.len() != 4
        || raw["version"] != 1
        || raw["type"] != "noctlume.theme"
        || raw["look"].as_object()?.len() != 7
        || raw["home"].as_object()?.len() != 3
    {
        return None;
    }
    let normalized = export(&raw["look"], &raw["home"]);
    let home = &raw["home"];
    (normalized["look"] == raw["look"]
        && home["order"] == normalized["home"]["order"]
        && home["hidden"] == normalized["home"]["hidden"]
        && (home["start"] == normalized["home"]["start"] || home["start"] == "lists"))
        .then_some(normalized)
}
pub(super) fn collection(raw: &Value) -> Vec<Value> {
    let mut list = Vec::<Value>::new();
    for row in rows(raw).iter().take(12) {
        let name = string(&row["name"]);
        if name.trim().is_empty()
            || name.encode_utf16().count() > 40
            || list.iter().any(|v| v["name"] == name)
        {
            continue;
        }
        if let Some(theme) = import(&row["theme"]) {
            list.push(json!({"name":name,"theme":theme}));
        }
    }
    list
}
pub(super) fn preset(raw: &Value, mode: &str) -> Value {
    let mut home = layout(raw);
    let lead = match mode {
        "discover" => ["wave", "chart", "albums", "recent"],
        "library" => ["resume", "files", "lists", "recent"],
        _ => return home,
    };
    let mut order = lead.map(|value| json!(value)).to_vec();
    order.extend(rows(&home["order"]).iter().cloned());
    home["order"] = Value::Array(order);
    if let Some(hidden) = home["hidden"].as_array_mut() {
        hidden.retain(|v| !lead.contains(&string(v)));
    }
    layout(&home)
}

#[derive(Default)]
pub(super) struct Themes {
    pub preview: Option<wizard::Preview>,
    pub prior: Option<Value>,
    pub offer: bool,
    name: String,
    deleted: Option<Value>,
    busy: bool,
    status: String,
}

impl Luma {
    pub(super) fn theme_snapshot(&self) -> Value {
        export(self.settings(), &self.data["homeLayout"])
    }

    pub(super) fn apply_theme(&mut self, theme: &Value, undo: bool) {
        let Some(mut clean) = import(theme) else {
            return;
        };
        self.appearance.theme.prior = (!undo).then(|| self.theme_snapshot());
        merge(&mut self.data["settings"], clean["look"].take());
        self.changed("settings");
        self.put("homeLayout", clean["home"].take());
        self.appearance.theme.offer = false;
        self.appearance.theme.preview = None;
        self.context.request_repaint();
    }

    pub(super) fn theme_controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if action(ui, say("Настроить за два шага", "Set up in two steps")) {
                self.preview_theme(None);
            }
            if self.appearance.theme.prior.is_some()
                && action(ui, say("Вернуть прежний вид", "Undo theme"))
                && let Some(prior) = self.appearance.theme.prior.take()
            {
                self.apply_theme(&prior, true);
            }
        });
        body(ui, "themes", say("Мои темы", "My themes"), |ui| {
            self.named_themes(ui)
        });
    }

    fn named_themes(&mut self, ui: &mut Ui) {
        let mut saved = collection(&self.settings()["savedLooks"]);
        let full = ui.available_width();
        let name = &mut self.appearance.theme.name;
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            let label = say("Название темы", "Theme name");
            let input = ui
                .add(
                    TextEdit::singleline(name)
                        .hint_text(label)
                        .char_limit(40)
                        .desired_width((full - 130.).clamp(105., 334.)),
                )
                .on_hover_text(label);
            let valid = !name.trim().is_empty() && name.trim().encode_utf16().count() <= 40;
            save = ui
                .add_enabled(valid, Button::new(say("Сохранить", "Save")))
                .clicked()
                || valid && input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        });
        if save {
            let name = name.trim().to_owned();
            let status = if saved.len() >= 12 {
                say(
                    "Можно сохранить до 12 тем. Удалите одну, чтобы добавить новую.",
                    "Remove one of the 12 saved themes to add another.",
                )
            } else if saved
                .iter()
                .any(|v| string(&v["name"]).to_lowercase() == name.to_lowercase())
            {
                say(
                    "Это название уже занято.",
                    "A theme with this name already exists.",
                )
            } else {
                saved.insert(0, json!({"name":name,"theme":self.theme_snapshot()}));
                self.set("savedLooks", json!(saved));
                self.appearance.theme.name.clear();
                self.appearance.theme.deleted = None;
                say("Тема сохранена.", "Theme saved.")
            };
            self.appearance.theme.status = status.into();
        }
        let mut remove = None;
        for (index, item) in saved.iter().enumerate() {
            let name = string(&item["name"]);
            let (r, _) = ui.allocate_exact_size(vec2(full, 39.), Sense::hover());
            let control = ui.make_persistent_id(("look", index));
            let select = Rect::from_min_max(r.min, pos2(r.right() - 45., r.bottom()));
            let response = raw_hit(ui, select, control, name, Sense::click());
            let p = ui.painter();
            glass(
                p,
                select,
                14.,
                anim(ui.ctx(), control.with("hover"), response.hovered(), 0.14),
                false,
            );
            line(p, select.shrink2(vec2(13., 0.)), name, 13., true, WHITE);
            if response.on_hover_text(name).clicked() {
                self.preview_theme(Some(item["theme"].clone()));
            }
            if tool(
                ui,
                center(r.right_center() - vec2(19., 0.), 34., 34.),
                control.with("delete"),
                "Trash2",
                &format!("{} · {name}", say("Удалить", "Delete")),
                false,
            )
            .clicked()
            {
                remove = Some(index);
            }
        }
        if let Some(index) = remove {
            self.appearance.theme.deleted = Some(saved.remove(index));
            self.appearance.theme.status.clear();
            self.set("savedLooks", json!(saved));
        }
        if let Some(item) = &self.appearance.theme.deleted
            && action(
                ui,
                &format!(
                    "{} · {}",
                    say("Отменить удаление", "Undo delete"),
                    string(&item["name"])
                ),
            )
            && let Some(item) = self.appearance.theme.deleted.take()
        {
            saved.insert(0, item);
            self.set("savedLooks", Value::Array(saved));
        }
        caption(
            ui,
            say(
                "В JSON входят только оформление и раскладка главной. Обои, музыка и данные профиля остаются на устройстве.",
                "Only the appearance and home layout are exported. Background media, music and profile data stay on this device.",
            ),
        );
        ui.add_enabled_ui(!self.appearance.theme.busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                if action(ui, say("Экспорт темы", "Export theme")) {
                    self.theme_io(false);
                }
                if action(ui, say("Импорт темы", "Import theme")) {
                    self.theme_io(true);
                }
            });
        });
        let status = &self.appearance.theme.status;
        if !status.is_empty() {
            caption(ui, status);
        }
    }

    fn theme_io(&mut self, reading: bool) {
        if self.appearance.theme.busy {
            return;
        }
        self.appearance.theme.busy = true;
        self.appearance.theme.status.clear();
        let (op, args) = if reading {
            ("appearance.import", json!([]))
        } else {
            ("exportJson", json!(["theme", self.theme_snapshot()]))
        };
        self.call(op, args, move |app, r| {
            app.appearance.theme.busy = false;
            app.appearance.theme.status = match r {
                Ok(Value::Null | Value::Bool(false)) => String::new(),
                Ok(data) if reading => {
                    if let Some(theme) = import(&data) {
                        app.preview_theme(Some(theme));
                        String::new()
                    } else {
                        say(
                            "Проверьте файл темы Luma. Нужен JSON версии 1.",
                            "Choose a valid version 1 Luma theme JSON file.",
                        )
                        .into()
                    }
                }
                Ok(_) => say("Тема экспортирована.", "Theme exported.").into(),
                Err(e) => {
                    if english() {
                        if reading {
                            "Could not import theme. Choose a Luma JSON up to 64 KiB.".into()
                        } else {
                            "Could not save your theme.".into()
                        }
                    } else {
                        e
                    }
                }
            };
        });
    }
}
