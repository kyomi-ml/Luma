use super::*;
use crate::{sound::widgets::choice, transfer::widgets::note};

const PAGES: [(&str, &str); 6] = [
    ("home", "Главная"),
    ("library", "Медиатека"),
    ("likes", "Мне нравится"),
    ("files", "Мои файлы"),
    ("history", "История"),
    ("browse", "Поиск"),
];

/// Saved settings may predate a block. An imported file must instead match
/// the complete schema, with no private profile fields or unknown routes.
pub(super) fn clean(raw: &Value) -> Value {
    let valid = |id: &str| BLOCKS.iter().any(|(key, _)| *key == id);
    let list = |values: &Value| -> Vec<String> {
        let mut seen = HashSet::new();
        rows(values)
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| valid(s) && seen.insert(*s))
            .map(str::to_string)
            .collect()
    };
    let mut order = list(&raw["order"]);
    for (key, _) in BLOCKS {
        if !order.iter().any(|s| s == key) {
            order.push(key.to_owned());
        }
    }
    let start = match string(&raw["start"]) {
        "lists" => "library",
        s if PAGES.iter().any(|(k, _)| *k == s) => s,
        _ => "home",
    };
    json!({"order":order,"hidden":list(&raw["hidden"]),"start":start})
}

pub(super) fn export(value: &Value) -> Value {
    let mut raw = clean(value);
    raw["type"] = json!("noctlume.home");
    raw["version"] = json!(1);
    raw
}

pub(super) fn parse(raw: &Value) -> Result<Value, &'static str> {
    if raw["type"] != "noctlume.home" {
        return Err(local(
            "Выберите JSON с раскладкой главной Luma.",
            "Choose a Luma Home layout JSON file.",
        ));
    }
    if raw["version"].as_f64() != Some(1.) {
        return Err(local(
            "Эта версия файла раскладки пока не поддерживается.",
            "This layout version is not supported.",
        ));
    }
    let invalid = local(
        "Некорректная раскладка. Проверьте разделы и порядок блоков.",
        "Invalid layout. Check the sections and the order of the blocks.",
    );
    if raw.as_object().is_none_or(|o| o.len() != 5)
        || rows(&raw["order"]).len() != BLOCKS.len()
        || rows(&raw["hidden"]).len() > BLOCKS.len()
    {
        return Err(invalid);
    }
    let valid = clean(raw);
    if raw["order"] != valid["order"]
        || raw["hidden"] != valid["hidden"]
        || raw["start"] != "lists" && raw["start"] != valid["start"]
    {
        return Err(invalid);
    }
    Ok(valid)
}

fn move_block(plan: &mut Value, source: &Value, to: usize) {
    let Some(order) = plan["order"].as_array_mut() else {
        return;
    };
    let Some(from) = order.iter().position(|v| v == source) else {
        return;
    };
    if from == to || to >= order.len() {
        return;
    }
    let block = order.remove(from);
    order.insert(to, block);
}

impl Luma {
    pub(super) fn begin_layout(&mut self) {
        self.temp["draft"] = layout(&self.data["homeLayout"]);
        self.temp["homeTransfer"] = Value::Null;
        self.temp["homeNotice"] = Value::Null;
        self.temp["homeGrip"] = Value::Null;
        self.drawer("home");
    }
    fn close_layout(&mut self) {
        self.temp["draft"] = Value::Null;
        self.temp["homeTransfer"] = Value::Null;
        self.temp["homeGrip"] = Value::Null;
        self.nav.drawer.clear();
        self.context
            .memory_mut(|m| m.request_focus(Id::new("customize-home")));
        self.context.request_repaint();
    }
    pub(crate) fn finish_layout(&mut self) {
        if !self.temp["homeTransfer"].is_null() || self.nav.drawer != "home" {
            return;
        }
        if self.temp["draft"].is_object() {
            let plan = layout(&self.temp["draft"]);
            if self.data["homeLayout"] != plan {
                self.put("homeLayout", plan);
                // Done commits immediately through the profile's usual
                // serial writer and error/retry flow. Preview never writes.
                self.after_save(|app| {
                    if app.nav.page == "home" && app.nav.drawer.is_empty() {
                        app.notice(local("Раскладка сохранена", "Layout saved"));
                    }
                });
            }
        }
        self.close_layout();
    }
    pub(super) fn layout_transfer(&mut self, write: bool, plan: &Value) {
        if !self.temp["homeTransfer"].is_null() || self.nav.drawer != "home" {
            return;
        }
        let ticket = self.channel.next + 1;
        self.temp["homeTransfer"] = json!(ticket);
        self.temp["homeNotice"] = Value::Null;
        let (command, args) = if write {
            ("exportJson", json!(["home", export(plan)]))
        } else {
            ("importJson", json!(["home"]))
        };
        self.call(command, args, move |app, reply| {
            if app.temp["homeTransfer"] != ticket
                || app.nav.drawer != "home"
                || app.nav.page != "home"
            {
                return;
            }
            app.temp["homeTransfer"] = Value::Null;
            app.context
                .memory_mut(|m| m.request_focus(Id::new(("home-file", write))));
            let status = match reply {
                Ok(Value::Null) => return,
                Ok(Value::Bool(false)) if write => return,
                Ok(_) if write => local("Раскладка сохранена в файл.", "Layout saved to a file."),
                Ok(v) => match parse(&v) {
                    Ok(draft) => {
                        app.temp["draft"] = draft;
                        local(
                            "Открыт предпросмотр. Нажмите «Готово», чтобы сохранить.",
                            "Preview is open. Select Done to save.",
                        )
                    }
                    Err(message) => message,
                },
                Err(_) if write => local(
                    "Не удалось сохранить файл. Выберите другую папку.",
                    "Could not save the file. Choose a different folder.",
                ),
                Err(_) => local(
                    "Не удалось открыть файл. Выберите небольшой JSON с раскладкой.",
                    "Unable to open the file. Choose a small JSON layout.",
                ),
            };
            app.temp["homeNotice"] = json!(status);
        });
    }

    fn home_order(&mut self, ui: &mut Ui, plan: &mut Value) {
        let items = rows(&plan["order"]).to_vec();
        let mut hidden = rows(&plan["hidden"]).to_vec();
        let mut release = None;
        let mut active = std::mem::take(&mut self.temp["homeGrip"]);
        let mut targets = Vec::with_capacity(items.len());
        let pad = ui.spacing().item_spacing.y;
        for (i, key) in items.iter().enumerate() {
            let Some((id, name)) = BLOCKS.iter().find(|(k, _)| *k == key).copied() else {
                continue;
            };
            let name = tr(name);
            let area = section(ui, 34.);
            targets.push(area);
            let hidden_index = hidden.iter().position(|v| v == key);
            let r = rect(
                area.left(),
                area.top(),
                (area.width() - 91.).max(12.),
                area.height(),
            );
            let drag = ui
                .interact(r, Id::new(("home-drag", id)), Sense::drag())
                .on_hover_cursor(CursorIcon::Grab);
            drag.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, name));
            if drag.drag_started() {
                active = key.clone();
            }
            if drag.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
            if drag.drag_stopped() {
                release = drag.interact_pointer_pos();
            }
            let selected = active == *key;
            let over = anim(
                ui.ctx(),
                drag.id.with("hover"),
                drag.hovered() || selected,
                0.12,
            );
            if over > 0. {
                ui.painter()
                    .rect_filled(area, 10., white((over * 18.) as u8));
            }
            let tone = if hidden_index.is_some() { QUIET } else { WHITE };
            let base = r.left_center() + vec2(8., 0.);
            for j in -1..=1 {
                for k in [-2., 2.] {
                    ui.painter()
                        .circle_filled(base + vec2(k, j as f32 * 4.), 1., MUTED);
                }
            }
            line(
                ui.painter(),
                rect(r.left() + 21., r.top(), r.width() - 21., r.height()),
                name,
                13.,
                false,
                tone,
            );
            for n in 0..3 {
                let target = center(
                    pos2(area.right() - 74. + n as f32 * 30., area.center().y),
                    28.,
                    31.,
                );
                let (symbol, tooltip) = match n {
                    0 => ("ArrowUp", "Выше"),
                    1 => ("ArrowDown", "Ниже"),
                    _ if hidden_index.is_some() => ("EyeOff", "Показать"),
                    _ => ("Eye", "Скрыть"),
                };
                let title = format!("{} · {name}", tr(tooltip));
                if (n == 0 && i == 0) || (n == 1 && i + 1 == items.len()) {
                    icon(ui.painter(), symbol, target.center(), 16., white(54));
                } else if tool(
                    ui,
                    target,
                    Id::new(("home-item", id, n)),
                    symbol,
                    &title,
                    false,
                )
                .clicked()
                {
                    match n {
                        0 => move_block(plan, key, i - 1),
                        1 => move_block(plan, key, i + 1),
                        _ => {
                            if let Some(idx) = hidden_index {
                                hidden.remove(idx);
                            } else {
                                hidden.push(key.clone());
                            }
                        }
                    }
                }
            }
        }
        if active.is_string() {
            let pointer = release.or_else(|| ui.input(|i| i.pointer.interact_pos()));
            if let Some(pos) = pointer {
                if let Some(n) = targets
                    .iter()
                    .position(|r| r.expand2(vec2(0., pad * 0.5)).contains(pos))
                {
                    let target = targets[n];
                    border(ui.painter(), target, 11., white(118));
                    if release.is_some() {
                        move_block(plan, &active, n);
                    }
                }
                if release.is_none() {
                    let clip = ui.clip_rect();
                    if pos.y < clip.top() + 28. {
                        ui.scroll_with_delta(vec2(0., 9.));
                        ui.ctx().request_repaint();
                    } else if pos.y > clip.bottom() - 28. {
                        ui.scroll_with_delta(vec2(0., -9.));
                        ui.ctx().request_repaint();
                    }
                }
            }
            if release.is_some() || !ui.input(|i| i.pointer.any_down()) {
                active = Value::Null;
            }
        }
        self.temp["homeGrip"] = active;
        plan["hidden"] = Value::Array(hidden);
    }

    pub(crate) fn customize(&mut self, ui: &mut Ui) {
        let mut plan = layout(&self.temp["draft"]);
        let busy = !self.temp["homeTransfer"].is_null();
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled_ui(!busy, |ui| action(ui, "Готово")).inner {
                self.finish_layout();
            }
            if action(ui, "Отмена") {
                self.close_layout();
            }
        });
        if self.nav.drawer != "home" {
            return;
        }
        ui.add_enabled_ui(!busy, |ui| {
            let choices = PAGES.map(|(key, name)| (name, Value::from(key)));
            if let Some(value) = choice(ui, "start", "Стартовый раздел", &plan["start"], &choices) {
                plan["start"] = value;
            }
            ui.horizontal_wrapped(|ui| {
                for (write, symbol, label, title) in [
                    (true, "Download", "Экспорт", "Экспорт раскладки"),
                    (false, "Upload", "Импорт", "Импорт раскладки"),
                ] {
                    let size = vec2(width(ui.painter(), tr(label), 13., true) + 52., 34.);
                    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                    let control = btn(ui, r, Id::new(("home-file", write)), symbol, label, false);
                    control.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !busy, tr(title)));
                    if control.clicked() {
                        self.layout_transfer(write, &plan);
                    }
                }
            });
            if busy {
                note(ui, local("Выберите файл…", "Choose a file…"));
            } else if let Some(text) = self.temp["homeNotice"].as_str() {
                note(ui, text);
            } else {
                note(ui, local(
                    "В JSON попадут только порядок и видимость блоков, а также стартовый раздел.",
                    "JSON includes the block order, visibility and start page only.",
                ));
            }
            note(ui, local("Перетащите блок или используйте стрелки.", "Drag a block or use the arrows."));
            self.home_order(ui, &mut plan);
            if action(ui, "Сбросить раскладку") {
                plan = layout(&Value::Null);
                self.temp["homeNotice"] = Value::Null;
            }
        });
        self.temp["draft"] = plan;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_preserves_all_intervening_positions_and_edges() {
        let mut v = clean(&Value::Null);
        move_block(&mut v, &json!("wave"), 4);
        assert_eq!(
            &rows(&v["order"])[..5],
            rows(&json!(["resume", "sense", "replay", "recent", "wave"]))
        );
        move_block(&mut v, &json!("wave"), 0);
        let copy = v.clone();
        move_block(&mut v, &json!("unknown"), 1);
        move_block(&mut v, &json!("wave"), BLOCKS.len());
        assert_eq!(v, copy);
    }
}
