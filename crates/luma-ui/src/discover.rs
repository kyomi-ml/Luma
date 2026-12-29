//! Discovery views own only transient state. Local analysis never enters provider requests.
use crate::{Luma, id_of, kit::*, millis, num, rows, string};
use eframe::egui::*;
use luma_discovery as planning;
use serde_json::{Value, json};
use std::time::Duration;

mod deck;
mod mix;
mod sense;
mod smart;
#[cfg(test)]
mod tests;
mod wave;

pub(crate) fn say<'a>(ru: &'a str, en: &'a str) -> &'a str {
    if english() { en } else { ru }
}

fn seed() -> u32 {
    uuid::Uuid::new_v4().as_u128() as u32
}
fn args(op: &str, parameters: Vec<Value>) -> Value {
    Value::Array(vec![Value::from(op), Value::Array(parameters)])
}
fn title(ui: &mut Ui, name: &str) {
    ui.label(
        RichText::new(tr(name))
            .font(font(
                if ui.available_width() < 460. {
                    21.
                } else {
                    27.
                },
                true,
            ))
            .color(WHITE),
    );
    ui.add_space(3.);
}
fn subtitle(ui: &mut Ui, name: &str) {
    ui.label(RichText::new(tr(name)).font(font(14., true)).color(WHITE));
}
fn group(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let full = ui.available_width();
    let inset = if full > 440. { 18 } else { 12 };
    Frame::NONE
        .fill(white(11))
        .corner_radius(18)
        .inner_margin(inset)
        .show(ui, |ui| {
            ui.set_width((full - 2. * inset as f32).max(64.));
            ui.spacing_mut().item_spacing = vec2(7., 9.);
            body(ui);
        });
}
pub(crate) fn pill(ui: &mut Ui, symbol: &str, name: &str, primary: bool) -> bool {
    let w = (width(ui.painter(), tr(name), 13., true) + if symbol.is_empty() { 25. } else { 47. })
        .min(ui.max_rect().width())
        .max(32.);
    let (r, out) = ui.allocate_exact_size(vec2(w, 34.), Sense::hover());
    btn(
        ui,
        r,
        out.id.with(("pill", symbol, name)),
        symbol,
        name,
        primary,
    )
    .clicked()
}
pub(crate) fn glyph(ui: &mut Ui, symbol: &str, name: &str, active: bool) -> bool {
    let (r, out) = ui.allocate_exact_size(vec2(34., 34.), Sense::hover());
    tool(ui, r, out.id.with(("tool", symbol)), symbol, name, active).clicked()
}
fn edit(ui: &mut Ui, field: &mut Value, hint: &str, limit: usize, desired: f32) -> Response {
    let mut value = string(field).to_string();
    let out = ui.add(
        TextEdit::singleline(&mut value)
            .desired_width(desired)
            .char_limit(limit)
            .hint_text(tr(hint))
            .font(font(14., false))
            .margin(Margin::symmetric(10, 8)),
    );
    if out.changed() {
        *field = json!(value)
    }
    out.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, ui.is_enabled(), tr(hint)));
    out
}
fn number(ui: &mut Ui, value: &mut Value, min: i64, max: i64, suffix: &str) {
    let mut n = value.as_i64().unwrap_or(min);
    if ui
        .add(
            DragValue::new(&mut n)
                .speed(1.)
                .range(min..=max)
                .suffix(suffix),
        )
        .changed()
    {
        *value = json!(n);
    }
}
fn choices(ui: &mut Ui, field: &mut Value, items: &[(&str, &str)]) {
    ui.horizontal_wrapped(|ui| {
        for &(key, name) in items {
            if pill(ui, "", name, *field == key) {
                *field = json!(key)
            }
        }
    });
}
fn duration_choices(ui: &mut Ui, field: &mut Value, options: &[i64]) {
    ui.horizontal_wrapped(|ui| {
        for &n in options {
            let label = if n == 0 {
                say("Любая длина", "Any length").to_owned()
            } else {
                format!("{}{n} {}", say("До ", "Up to "), say("мин", "min"))
            };
            if pill(ui, "", &label, *field == n || n == 0 && field.is_null()) {
                *field = json!(n)
            }
        }
    });
}
fn field_switch(ui: &mut Ui, field: &mut Value, label: &str) {
    let mut checked = *field == true;
    if check(ui, label, &mut checked) {
        *field = json!(checked)
    }
}
fn is_enter(ui: &Ui, r: &Response) -> bool {
    r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}
fn failure(ui: &mut Ui, err: &Value) {
    if let Some(message) = err.as_str() {
        ui.label(
            RichText::new(tr(message))
                .font(font(13., true))
                .color(WHITE),
        );
    }
}
impl Luma {
    pub(crate) fn discovery_view(&mut self, ui: &mut Ui, page: &str) {
        ui.push_id(("discovery", page, self.epoch), |ui| {
            ui.spacing_mut().item_spacing = vec2(8., 11.);
            match page {
                "sense" => self.sense_view(ui),
                "discover" => self.deck_view(ui),
                "smart" => self.smart_view(ui),
                "mix" => self.mix_view(ui),
                "wave" => self.wave_view(ui),
                _ => {}
            }
            ui.add_space(10.);
        });
    }
    pub(crate) fn discovery_tick(&mut self) {
        self.sense_tick();
        self.deck_tick();
        self.mix_tick();
    }
    fn discovery_private(&self) -> bool {
        self.settings()["privateMode"] == true || self.player.private
    }
    fn copy_selection(&mut self, name: &str, items: &Value) {
        if rows(items).is_empty() {
            return;
        }
        self.temp["listName"] = json!(name);
        self.temp["attachTrack"] = Value::Null;
        self.temp["copyTracks"] = items.clone();
        self.modal("create");
    }
    fn play_selection(&mut self, items: &Value, index: usize, finite: bool) {
        if index >= rows(items).len() {
            return;
        }
        self.play_rows(items.clone(), index, false);
        if finite {
            self.temp["finiteMix"] = json!(true);
        }
    }
    /// Recycle rows in long lists. The UIs in the drawer keep the whole title
    /// column, while the full page reuses the normal track context controls.
    fn planned_rows(
        &mut self,
        ui: &mut Ui,
        items: &Value,
        points: &Value,
        key: &str,
    ) -> Option<usize> {
        let mut clicked = None;
        let items = rows(items);
        let compact = ui.available_width() < 490.;
        let annotated = !rows(points).is_empty();
        let height = if annotated { 72. } else { 52. };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ScrollArea::vertical()
                .id_salt(("planned", key))
                .auto_shrink([false, true])
                .max_height(if compact { 305. } else { 470. })
                .show_rows(ui, height, items.len(), |ui, range| {
                    for i in range {
                        let t = &items[i];
                        let (all, res) = ui.allocate_exact_size(
                            vec2(ui.available_width(), height),
                            Sense::hover(),
                        );
                        let r = rect(all.left(), all.top(), all.width(), 52.);
                        if compact {
                            let out = hit(
                                ui,
                                r,
                                res.id.with(("planned", i)),
                                string(&t["title"]),
                                Sense::click(),
                            );
                            let p = ui.painter();
                            let hover = anim(ui.ctx(), out.id, out.hovered(), 0.14);
                            if hover > 0. {
                                p.rect_filled(r, 10., white((hover * 18.) as u8));
                            }
                            self.cover(p, rect(r.left() + 4., r.top() + 7., 38., 38.), t, 8.);
                            let w = (r.width() - 110.).max(40.);
                            line(
                                p,
                                rect(r.left() + 51., r.top() + 5., w, 21.),
                                string(&t["title"]),
                                13.,
                                true,
                                WHITE,
                            );
                            line(
                                p,
                                rect(r.left() + 51., r.top() + 26., w, 20.),
                                string(&t["artist"]),
                                12.,
                                false,
                                MUTED,
                            );
                            text(
                                p,
                                pos2(r.right() - 6., r.center().y),
                                Align2::RIGHT_CENTER,
                                &clock(num(&t["seconds"], 0.)),
                                12.,
                                false,
                                MUTED,
                            );
                            if out.clicked() {
                                clicked = Some(i)
                            }
                        } else if self.song_row(ui, r, (key, self.epoch, i), t, Some(i + 1)) {
                            clicked = Some(i)
                        }
                        if annotated {
                            let pt = &points[i];
                            let caption = format!(
                                "{}   {}",
                                clock(num(&pt["at"], 0.)),
                                sense::explain(string(&pt["reason"]))
                            );
                            line(
                                ui.painter(),
                                rect(all.left() + 6., r.bottom(), all.width() - 12., 19.),
                                &caption,
                                12.,
                                false,
                                MUTED,
                            );
                        }
                    }
                });
        });
        clicked
    }

    fn discovery_favorites(&self) -> impl Iterator<Item = &Value> {
        rows(&self.remote["favorites"])
            .iter()
            .chain(rows(&self.data["likes"]))
    }
    fn discovery_mark(&mut self, key: &str) -> u64 {
        let generation = self.temp[key]["generation"]
            .as_u64()
            .unwrap_or(0)
            .wrapping_add(1);
        self.temp[key]["generation"] = json!(generation);
        generation
    }
}
