//! Interactive PEQ. The plotted response and per-band compensation come
//! directly from the DSP. Only the displayed curve is sampled.
use super::*;
use luma_engine::Config;

pub(super) fn bands(data: &Value) -> Vec<Value> {
    rows(data)
        .iter()
        .take(6)
        .filter_map(|row| {
            let hz = row["hz"].as_f64()?;
            let db = row["db"].as_f64()?;
            let q = row["q"].as_f64()?;
            if !(20.0..=20000.).contains(&hz) || db.abs() > 12. || !(0.1..=12.).contains(&q) {
                return None;
            }
            let mut band = json!({"hz":row["hz"],"db":row["db"],"q":row["q"]});
            if row["enabled"] == false {
                band["enabled"] = json!(false);
            }
            Some(band)
        })
        .collect()
}

#[derive(Clone)]
struct Drag {
    original: Value,
    delta: Vec2,
    bound: f64,
    index: usize,
}

#[derive(Clone, Copy)]
struct Plot {
    r: Rect,
    bound: f64,
    rate: u32,
    span: f64,
}
impl Plot {
    fn new(r: Rect, rate: u32) -> Self {
        let limit = (f64::from(rate) * 0.5).min(20_000.);
        Self {
            r,
            bound: 12.,
            rate,
            span: (limit / 20.).ln(),
        }
    }
    fn frequency(self, x: f64) -> f64 {
        20. * (x * self.span).exp()
    }
    fn point(self, hz: f64, db: f64) -> Pos2 {
        let x = (hz / 20.).ln() / self.span;
        let y = 0.5 - 0.5 * (db / self.bound).clamp(-1., 1.);
        self.r.min + self.r.size() * vec2(x as f32, y as f32)
    }
    fn update(self, p: Pos2, index: usize, eq: &Config, band: &mut Value) {
        let coord = (p - self.r.min) / self.r.size();
        let hz = self
            .frequency(coord.x.clamp(0., 1.) as f64)
            .round()
            .min((f64::from(self.rate) * 0.5).ceil() - 1.);
        let db =
            (1. - 2. * coord.y as f64) * self.bound - eq.peq_response(self.rate, hz, Some(index));
        band["hz"] = json!(hz);
        band["db"] = json!(((db * 10.).round() / 10.).clamp(-12., 12.));
    }
}

fn keyboard(ui: &mut Ui, id: Id, band: &mut Value, rate: u32) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        )
    });
    ui.input_mut(|input| {
        let step = if input.modifiers.shift { 10. } else { 1. };
        let m = input.modifiers;
        let x = f64::from(input.consume_key(m, Key::ArrowRight))
            - f64::from(input.consume_key(m, Key::ArrowLeft));
        let y = f64::from(input.consume_key(m, Key::ArrowUp))
            - f64::from(input.consume_key(m, Key::ArrowDown));
        if x != 0. {
            let max_hz = (20000_f64).min((rate as f64 / 2.).ceil() - 1.);
            band["hz"] = json!((num(&band["hz"], 1000.) + x * step).clamp(20., max_hz));
        }
        if y != 0. {
            band["db"] =
                json!((((num(&band["db"], 0.) * 10.).round() + y * step) / 10.).clamp(-12., 12.));
        }
        if input.consume_key(m, Key::Home) {
            band["db"] = json!(0);
        }
    });
}

fn draw_curve(p: &Painter, plot: Plot, heights: &[(f64, f64)]) {
    let r = plot.r;
    for k in -2..=2 {
        let y = r.center().y + k as f32 * r.height() / 4.;
        p.hline(
            r.x_range(),
            y,
            Stroke::new(1.0_f32, white(if k == 0 { 60 } else { 20 })),
        );
    }
    for f in [100., 1000., 10000.] {
        if f < plot.frequency(1.) {
            p.vline(
                plot.point(f, 0.).x,
                r.y_range(),
                Stroke::new(1.0_f32, white(23)),
            );
        }
    }
    for hz in [20., 100., 1000., plot.frequency(1.)] {
        let tag = if hz < 1000. {
            number(hz)
        } else {
            format!("{}k", number(hz / 1000.))
        };
        text(
            p,
            pos2(plot.point(hz, 0.).x, r.bottom() + 15.),
            Align2::CENTER_CENTER,
            &tag,
            11.,
            false,
            QUIET,
        );
    }
    for (db, at) in [(plot.bound, r.top()), (-plot.bound, r.bottom())] {
        text(
            p,
            pos2(r.left() - 8., at),
            Align2::RIGHT_CENTER,
            &format!("{db:+.0}"),
            11.,
            false,
            QUIET,
        );
    }
    let points: Vec<_> = heights.iter().map(|(f, db)| plot.point(*f, *db)).collect();
    let mut fill = Mesh::default();
    for (i, &point) in points.iter().enumerate() {
        fill.colored_vertex(pos2(point.x, r.center().y), white(10));
        fill.colored_vertex(point, white(55));
        if i > 0 {
            let v = i as u32 * 2;
            fill.add_triangle(v - 2, v - 1, v);
            fill.add_triangle(v - 1, v, v + 1);
        }
    }
    p.add(fill);
    p.add(Shape::line(points, Stroke::new(1.9_f32, WHITE)));
}

fn editor(
    ui: &mut Ui,
    eq: &Config,
    values: &mut [Value],
    index: &mut usize,
    bypass: bool,
    rate: u32,
) {
    let w = ui.available_width();
    let area_height = if w < 440. { 174. } else { 213. };
    let (outer, plot_label) = ui.allocate_exact_size(vec2(w, area_height), Sense::hover());
    if !ui.is_rect_visible(outer) {
        return;
    }
    let id = ui.make_persistent_id("drag-PEQ");
    let mut drag = ui.data(|d| d.get_temp::<Drag>(id));
    let r = Rect::from_min_max(outer.min + vec2(38., 17.), outer.max - vec2(21., 27.));
    let mut plot = Plot::new(r, rate);
    let mut samples = (0..=240)
        .map(|i| plot.frequency(i as f64 / 240.))
        .collect::<Vec<_>>();
    samples.extend(
        values
            .iter()
            .filter_map(|band| band["hz"].as_f64())
            .filter(|f| *f < rate as f64 / 2.),
    );
    samples.sort_by(f64::total_cmp);
    let heights: Vec<_> = samples
        .iter()
        .map(|&f| (f, eq.peq_response(rate, f, None)))
        .collect();
    plot.bound = drag.as_ref().map_or_else(
        || {
            let peak = heights.iter().map(|v| v.1.abs()).fold(12., f64::max);
            (peak / 6.).ceil() * 6.
        },
        |v| v.bound,
    );
    plot_label.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Image,
            plot_label.enabled(),
            tr("Кривая PEQ до предусиления"),
        )
    });
    gradient(ui.painter(), outer, 15., white(12), black(40));
    border(ui.painter(), outer, 15., white(20));
    draw_curve(ui.painter(), plot, &heights);
    if bypass {
        ui.data_mut(|d| d.remove::<Drag>(id));
        return;
    }
    let mut taken = false;
    for (i, band) in values.iter_mut().enumerate() {
        let frequency = num(&band["hz"], 1000.);
        if band["enabled"] == false || frequency >= rate as f64 / 2. {
            continue;
        }
        let gain = num(&band["db"], 0.);
        let at = plot.point(frequency, eq.peq_response(rate, frequency, None));
        let name = format!("{} · {} · {}", i + 1, hz(frequency), db(gain));
        let handle_id = id.with(i);
        let handle = ui.interact(center(at, 25., 25.), handle_id, Sense::click_and_drag());
        handle.widget_info(|| WidgetInfo::slider(handle.enabled(), gain, &name));
        if handle.clicked() || handle.dragged() || handle.gained_focus() {
            *index = i;
        }
        if handle.double_clicked() {
            band["db"] = json!(0);
        }
        if handle.has_focus() {
            keyboard(ui, handle_id, band, rate);
        }
        if handle.drag_started() {
            let origin = ui.input(|s| s.pointer.press_origin()).unwrap_or(at);
            drag = Some(Drag {
                original: band.clone(),
                index: i,
                delta: origin - at,
                bound: plot.bound,
            });
            handle.request_focus();
        }
        if let Some(state) = drag.as_ref().filter(|v| v.index == i) {
            if ui.input_mut(|s| s.consume_key(Modifiers::NONE, Key::Escape)) {
                *band = state.original.clone();
                ui.ctx().stop_dragging();
            } else if handle.dragged()
                && let Some(point) = handle.interact_pointer_pos()
            {
                plot.update(point - state.delta, i, eq, band);
                taken = true;
            }
        }
        let p = ui.painter();
        let focus = handle.has_focus() && !handle.hovered();
        let t = anim(
            ui.ctx(),
            handle_id.with("active"),
            *index == i || handle.hovered(),
            0.12,
        );
        p.circle_filled(at, 9. + t * 2., white((36. * t) as u8));
        p.circle_filled(at, 5. + t, WHITE);
        p.circle_filled(at, 3. + t, INK.lerp_to_gamma(WHITE, t));
        if focus {
            p.circle_stroke(at, 9., Stroke::new(1.2_f32, WHITE));
        }
        handle.on_hover_cursor(CursorIcon::Grab).on_hover_text(name);
    }
    ui.data_mut(|data| {
        if let Some(start) = drag.filter(|_| taken) {
            data.insert_temp(id, start);
        } else {
            data.remove::<Drag>(id);
        }
    });
}

fn number_row(ui: &mut Ui, key: &str, name: &str, band: &mut Value, min: f64, max: f64, step: f64) {
    let initial = num(&band[key], min);
    let mut changed = initial;
    ui.push_id(key, |ui| {
        ui.horizontal(|ui| {
            let title = ui.label(RichText::new(tr(name)).font(font(13., true)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut n = initial;
                let resp = ui.add_sized(
                    [81., 28.],
                    DragValue::new(&mut n)
                        .range(min..=max)
                        .speed(step)
                        .max_decimals(if step < 1. { 2 } else { 0 })
                        .custom_parser(|s| {
                            s.trim()
                                .replace(',', ".")
                                .parse::<f64>()
                                .ok()
                                .filter(|v| v.is_finite())
                        }),
                );
                if resp.labelled_by(title.id).changed() {
                    changed = n;
                }
            });
        });
        let mut n = initial;
        slider_style(ui);
        ui.spacing_mut().slider_width = ui.available_width().max(40.);
        let resp = ui.add(
            Slider::new(&mut n, min..=max)
                .clamping(SliderClamping::Edits)
                .step_by(step)
                .show_value(false)
                .trailing_fill(true)
                .logarithmic(key == "hz")
                .smart_aim(false),
        );
        resp.widget_info(|| WidgetInfo::slider(resp.enabled(), n, tr(name)));
        if resp.changed() {
            changed = n;
        }
    });
    if initial != changed {
        band[key] = json!((changed.clamp(min, max) * 100.).round() / 100.);
    }
}

impl Luma {
    pub(super) fn parametric_page(&mut self, ui: &mut Ui) {
        let eq = self.sound_eq();
        let plan = Config::from_json(self.settings(), &eq);
        let rate = self.sample_rate();
        let previous = bands(&eq["peq"]);
        let mut values = previous.clone();
        let mut selected = (self.temp["peqSelected"].as_u64().unwrap_or(0) as usize)
            .min(values.len().saturating_sub(1));
        let mut bypass = eq["peqBypass"] == true;
        if !values.is_empty() {
            let label = if bypass {
                "Вернуть PEQ"
            } else {
                "Без PEQ"
            };
            if action(ui, label) {
                bypass = !bypass;
            }
            editor(ui, &plan, &mut values, &mut selected, bypass, rate);
            caption(
                ui,
                say(
                    "Тяните точку или нажимайте стрелки. Двойной щелчок сбрасывает усиление.",
                    "Drag or use arrow keys. Double-click to reset gain.",
                ),
            );
        }
        ui.horizontal_wrapped(|ui| {
            for (i, v) in values.iter().enumerate() {
                let name = format!(
                    "{}{}",
                    if v["enabled"] == false { "○ " } else { "" },
                    hz(num(&v["hz"], 1000.))
                );
                let button = ui.selectable_label(i == selected, name);
                if button.clicked() {
                    selected = i;
                }
                if let Some(focus) = self.temp["peqFocus"].as_u64().filter(|&p| p == i as u64) {
                    selected = focus as usize;
                    button.request_focus();
                    self.temp["peqFocus"] = Value::Null;
                }
            }
            if values.len() < 6 && action(ui, "Добавить полосу") {
                let frequency = [1000, 120, 4000, 60, 350, 10000]
                    .into_iter()
                    .find(|&hz| !values.iter().any(|v| num(&v["hz"], 0.) == hz as f64))
                    .unwrap_or(1000);
                selected = values.len();
                values.push(json!({"hz":frequency,"db":0,"q":1}));
                self.temp["peqFocus"] = json!(selected);
            }
        });

        if let Some(value) = values.get_mut(selected) {
            let mut remove = false;
            ui.push_id(("peq", selected), |ui| {
                number_row(ui, "hz", "Частота", value, 20., 20000., 1.);
                number_row(ui, "db", "Усиление", value, -12., 12., 0.1);
                number_row(ui, "q", "Добротность Q", value, 0.1, 12., 0.1);
                if num(&value["hz"], 1000.) >= rate as f64 / 2. {
                    caption(
                        ui,
                        "Частота выше доступного диапазона. Эта полоса пропущена.",
                    );
                }
                let enabled = value["enabled"] != false;
                if toggle(
                    ui,
                    "enabled",
                    say("Полоса включена", "Band enabled"),
                    enabled,
                ) {
                    if enabled {
                        value["enabled"] = json!(false);
                    } else {
                        state::object(value).remove("enabled");
                    }
                }
                remove = action(ui, &format!("{}{}", tr("Убрать полосу "), selected + 1));
            });
            if remove {
                values.remove(selected);
                selected = selected.saturating_sub(1);
                self.temp["peqFocus"] = json!(selected);
                if values.is_empty() {
                    bypass = false;
                }
            }
            caption(
                ui,
                "Высокая добротность Q сужает полосу. При сравнении предусиление не меняется.",
            );
        } else {
            caption(ui, "Настройте частоту, усиление и ширину полосы.");
        }
        if values != previous || bypass != (eq["peqBypass"] == true) {
            self.sound_patch(json!({"peq":values,"peqBypass":bypass}));
        }
        if self.temp["peqSelected"] != selected {
            self.temp["peqSelected"] = json!(selected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_follows_combined_gain_and_never_targets_nyquist() {
        let mut row = json!({"hz":500,"db":0,"q":1});
        let eq = json!({"peq":[row,{"hz":500,"db":4,"q":1}]});
        let plan = Config::from_json(&Value::Null, &eq);
        let plot = Plot::new(rect(10., 10., 400., 180.), 32000);
        plot.update(plot.point(500., 7.), 0, &plan, &mut row);
        assert_eq!(row["hz"].as_f64(), Some(500.));
        assert_eq!(row["db"].as_f64(), Some(3.));
        plot.update(pos2(800., -101.), 0, &plan, &mut row);
        assert_eq!(row["hz"].as_f64(), Some(15999.));
        assert_eq!(row["db"].as_f64(), Some(12.));
    }
}
