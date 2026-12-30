//! Graphic EQ uses the same grids as the DSP. Six and twelve bands share
//! their original values. Each extended grid is projected only on first use.
use super::*;
use luma_engine::frequencies;

pub(super) const PRESETS: [(&str, [i8; 12]); 5] = [
    ("Ровный", [0; 12]),
    ("Бас", [6, 5, 4, 3, 1, 0, -1, -1, 0, 1, 1, 0]),
    ("Рок", [4, 3, 2, 0, -2, -1, 1, 3, 4, 4, 3, 2]),
    ("Вокал", [-4, -3, -1, 0, 1, 3, 4, 4, 3, 1, 0, -1]),
    ("Электроника", [5, 4, 3, 1, 0, -2, -1, 2, 2, 4, 4, 3]),
];

pub(super) fn size(eq: &Value) -> usize {
    let n = eq["activeGrid"].as_u64().unwrap_or_default() as usize;
    if matches!(n, 10 | 15 | 31) && state::valid(&eq["grids"][n.to_string()], n) {
        n
    } else if eq["bands"] == 6 {
        6
    } else {
        12
    }
}
pub(super) fn gains(eq: &Value, size: usize) -> Vec<f64> {
    let value = if matches!(size, 6 | 12) {
        &eq["gains"]
    } else {
        &eq["grids"][size.to_string()]
    };
    (0..size)
        .map(|i| num(&value[if size == 6 { i * 2 } else { i }], 0.).clamp(-12., 12.))
        .collect()
}

fn project(gains: &[f64], size: usize) -> Vec<f64> {
    let src = frequencies(gains.len());
    let last = *gains.last().unwrap_or(&0.);
    frequencies(size)
        .iter()
        .map(|f| {
            let right = src.partition_point(|v| v < f);
            if right >= gains.len() {
                return last;
            }
            if right == 0 {
                return gains[0];
            }
            let fraction = (f / src[right - 1]).ln() / (src[right] / src[right - 1]).ln();
            // JavaScript Math.round resolves exact halves toward +infinity.
            (0.5 + gains[right - 1] + fraction * (gains[right] - gains[right - 1])).floor()
        })
        .collect()
}

fn choose(eq: &mut Value, n: usize) {
    match n {
        6 | 12 => {
            state::object(eq).remove("activeGrid");
            eq["bands"] = json!(n);
        }
        10 | 15 | 31 => {
            let key = n.to_string();
            if !state::valid(&eq["grids"][&key], n) {
                let projected = project(&gains(eq, size(eq)), n);
                state::object(&mut eq["grids"]).insert(key, json!(projected));
            }
            eq["activeGrid"] = json!(n);
        }
        _ => {}
    }
}

fn preset(bands: usize, i: usize) -> Vec<f64> {
    let raw = PRESETS[i].1.map(f64::from);
    if matches!(bands, 6 | 12) {
        raw.to_vec()
    } else {
        project(&raw, bands)
    }
}
pub(super) fn apply_preset(eq: &mut Value, n: usize, index: usize) {
    let values = preset(n, index);
    if matches!(n, 6 | 12) {
        eq["gains"] = json!(values);
    } else {
        state::object(&mut eq["grids"]).insert(n.to_string(), json!(values));
    }
}
fn write_band(eq: &mut Value, n: usize, index: usize, db: f64) {
    if matches!(n, 6 | 12) {
        eq["gains"][if n == 6 { 2 * index } else { index }] = json!(db);
    } else {
        eq["grids"][n.to_string()][index] = json!(db);
    }
}

fn spectrum(ui: &mut Ui, levels: &[f32; 64], height: f32) -> bool {
    let w = ui.available_width();
    let (r, screen) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    if !ui.is_rect_visible(r) {
        return false;
    }
    let p = ui.painter();
    gradient(p, r, 15., white(12), black(15));
    border(p, r, 15., white(16));
    let inside = r.shrink2(vec2(12., 10.));
    let spacing = inside.width() / 64.;
    let thickness = (spacing * 0.68).max(1.3);
    for (i, level) in levels.iter().enumerate() {
        let x = inside.left() + (i as f32 + 0.5) * spacing;
        let h = (level.clamp(0., 1.) * inside.height()).max(2.);
        let bar = rect(x - thickness * 0.5, inside.bottom() - h, thickness, h);
        let shade = (65. + 145. * level.clamp(0., 1.)) as u8;
        p.rect_filled(bar, thickness.min(5.) / 2., white(shade));
    }
    screen.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Image,
            screen.enabled(),
            say("Спектр звука", "Spectrum"),
        )
    });
    true
}

fn slider(
    ui: &mut Ui,
    r: Rect,
    index: usize,
    frequency: f64,
    old: f64,
    enabled: bool,
) -> Option<f64> {
    let mut next = old;
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let id = ui.make_persistent_id(("graphicDb", index));
    let answer = ui.interact(r, id, sense);
    let channel = r.shrink2(vec2(0., 30.));
    let top = channel.top();
    let height = channel.height().max(1.);
    let middle = r.center().y;
    if enabled {
        if answer.double_clicked() {
            next = 0.;
        } else if (answer.is_pointer_button_down_on() || answer.dragged() || answer.clicked())
            && let Some(at) = answer.interact_pointer_pos()
        {
            next = (12. - 24. * ((at.y - top) / height) as f64).round();
        }
        if answer.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            ui.input_mut(|input| {
                let step = if input.modifiers.shift { 3. } else { 1. };
                if input.consume_key(input.modifiers, Key::ArrowUp) {
                    next += step;
                }
                if input.consume_key(input.modifiers, Key::ArrowDown) {
                    next -= step;
                }
                if input.consume_key(input.modifiers, Key::Home) {
                    next = 0.;
                }
            });
        }
        next = next.clamp(-12., 12.);
        answer.widget_info(|| WidgetInfo::slider(answer.enabled(), next, hz(frequency)));
    }
    let hover = anim(
        ui.ctx(),
        id.with("hover"),
        enabled && (answer.hovered() || answer.dragged()),
        0.13,
    );
    let p = ui.painter();
    let x = channel.center().x;
    let y = middle - next as f32 / 24. * height;
    if hover > 0. {
        p.rect_filled(r.shrink(1.), 11., white((hover * 11.) as u8));
    }
    let label = if enabled { WHITE } else { QUIET };
    let label_size = if r.width() > 42. { 12.5 } else { 11. };
    let value = if next > 0. {
        format!("+{}", number(next))
    } else {
        number(next)
    };
    text(
        p,
        pos2(x, r.top() + 10.),
        Align2::CENTER_CENTER,
        &value,
        label_size,
        true,
        label,
    );
    p.rect_filled(rect(x - 1.6, top, 3.2, height), 1.6, white(29));
    p.rect_filled(
        rect(x - 1.6, middle.min(y), 3.2, (middle - y).abs()),
        1.6,
        white(145),
    );
    p.rect_filled(rect(x - 4., middle - 0.65, 8., 1.3), 0.65, white(66));
    let knob = pos2(x, y);
    let radius = if answer.dragged() { 8. } else { 6.5 + hover };
    if answer.has_focus() && !answer.hovered() {
        p.circle_stroke(knob, radius + 2.5, Stroke::new(1.1_f32, WHITE));
    }
    p.circle_filled(knob + vec2(0., 1.), radius + 1., black(70));
    p.circle_filled(
        knob,
        radius,
        if enabled {
            WHITE
        } else {
            Color32::from_gray(110)
        },
    );
    let f = if frequency >= 1000. {
        format!("{}k", number(frequency / 1000.))
    } else {
        number(frequency)
    };
    text(
        p,
        pos2(x, r.bottom() - 11.),
        Align2::CENTER_CENTER,
        &f,
        label_size,
        false,
        if enabled { MUTED } else { QUIET },
    );
    let help = if enabled {
        format!("{} · {}", hz(frequency), db(next))
    } else {
        tr("Частота выше доступного диапазона. Эта полоса пропущена.").into()
    };
    answer
        .on_hover_cursor(if enabled {
            CursorIcon::ResizeVertical
        } else {
            CursorIcon::NotAllowed
        })
        .on_hover_text(help);
    (next != old).then_some(next)
}

impl Luma {
    pub(super) fn graphic_page(&mut self, ui: &mut Ui, mini: bool) {
        let mut eq = self.sound_eq();
        let mut changed = false;
        let mut n = size(&eq);
        let grids = [
            (say("6 полос", "6 bands"), json!(6)),
            (say("12 полос", "12 bands"), json!(12)),
            (say("10 полос", "10 bands"), json!(10)),
            (say("15 полос", "15 bands"), json!(15)),
            (say("31 полоса", "31 bands"), json!(31)),
        ];
        if let Some(selected) = choice(ui, "equalizerGrid", "Полосы", &json!(n), &grids) {
            n = selected.as_u64().unwrap_or(12) as usize;
            choose(&mut eq, n);
            changed = true;
        }
        let current = gains(&eq, if n == 6 { 12 } else { n });
        let selected = (0..PRESETS.len()).find(|&i| current == preset(n, i));
        let options: Vec<_> = PRESETS
            .iter()
            .enumerate()
            .map(|(i, (key, _))| (*key, json!(i)))
            .collect();
        if let Some(i) =
            choice(ui, "preset", "Пресет", &json!(selected), &options).and_then(|v| v.as_u64())
        {
            apply_preset(&mut eq, n, i as usize);
            changed = true;
        }
        self.spectrum_visible |= spectrum(ui, &self.player.spectrum, if mini { 54. } else { 80. });
        let max_hz = self.sample_rate() as f64 / 2.;
        let freqs = frequencies(n);
        let values = gains(&eq, n);
        let width = (ui.available_width() - 12.).max(60.);
        let max_cols = (width / 32.).floor().max(1.) as usize;
        let groups = n.div_ceil(max_cols);
        let cols = n.div_ceil(groups);
        for start in (0..n).step_by(cols) {
            let height = if groups > 1 || mini { 149. } else { 190. };
            let (r, _) = ui.allocate_exact_size(vec2(width + 12., height), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            let p = ui.painter();
            p.rect_filled(r, 15., white(9));
            let slot = width / cols as f32;
            let left = r.left() + 6.;
            for i in start..(start + cols).min(n) {
                let area = rect(
                    left + (i - start) as f32 * slot,
                    r.top() + 5.,
                    slot,
                    height - 10.,
                );
                if let Some(db) = slider(ui, area, i, freqs[i], values[i], freqs[i] < max_hz) {
                    write_band(&mut eq, n, i, db);
                    changed = true;
                }
            }
        }
        if changed {
            self.sound_commit(eq);
        }
        ui.horizontal_wrapped(|ui| {
            if action(ui, say("Сбросить EQ", "Reset EQ")) {
                self.replace_sound(state::neutral());
                self.notice(say("Эквалайзер сброшен", "Equalizer reset"));
            }
            self.sound_undo_button(ui);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extended_grids_project_once_and_restore_edited_curve() {
        let mut eq = state::neutral();
        apply_preset(&mut eq, 12, 1);
        let base = eq["gains"].clone();
        choose(&mut eq, 6);
        assert_eq!(gains(&eq, 6), vec![6., 4., 1., -1., 0., 1.]);
        write_band(&mut eq, 6, 2, 7.);
        assert_eq!(eq["gains"][4], json!(7.));
        assert_eq!(eq["gains"][5], base[5]);
        choose(&mut eq, 31);
        write_band(&mut eq, 31, 11, -3.);
        choose(&mut eq, 15);
        apply_preset(&mut eq, 15, 0);
        choose(&mut eq, 31);
        assert_eq!(gains(&eq, 31)[11], -3.);
        choose(&mut eq, 12);
        assert_eq!(eq["gains"][4], json!(7.));
        assert_eq!(size(&eq), 12);
    }

    #[test]
    fn corrupted_advanced_grid_cannot_hide_default_bands() {
        let mut eq = state::neutral();
        eq["activeGrid"] = json!(15);
        eq["grids"] = json!({"15":[-13]});
        assert_eq!(size(&eq), 12);
        choose(&mut eq, 15);
        assert_eq!(gains(&eq, 15), vec![0.; 15]);
    }
}
