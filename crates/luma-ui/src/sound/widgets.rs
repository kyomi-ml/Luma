//! Responsive controls for the same settings in the drawer and full page.
use super::*;

pub(crate) fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(4.);
    ui.label(RichText::new(tr(title)).font(font(16., true)).color(WHITE));
}

pub(crate) fn caption(ui: &mut Ui, s: &str) {
    ui.add(Label::new(RichText::new(tr(s)).font(font(12.5, false)).color(MUTED)).wrap());
}

pub(crate) fn number(value: f64) -> String {
    let v = if value.abs() < 0.0005 { 0. } else { value };
    let text = format!("{v:.3}");
    let formatted = text.trim_end_matches('0').trim_end_matches('.');
    if english() {
        formatted.to_owned()
    } else {
        formatted.replace('.', ",")
    }
}

pub(super) fn db(value: f64) -> String {
    format!(
        "{}{} {}",
        if value > 0. { "+" } else { "" },
        number(value),
        say("дБ", "dB")
    )
}
pub(crate) fn percent(value: f64) -> String {
    format!("{} %", number((value * 100.).round()))
}
pub(super) fn hz(value: f64) -> String {
    format!("{} {}", number(value), say("Гц", "Hz"))
}

pub(crate) fn body(ui: &mut Ui, id: &str, label: &str, show: impl FnOnce(&mut Ui)) {
    let full = ui.available_width();
    let mut state = collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(id),
        false,
    );
    let (r, answer) = ui.allocate_exact_size(vec2(full, 44.), Sense::click());
    if answer.clicked() {
        state.toggle(ui);
    }
    let enabled = state.is_open();
    answer.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::CollapsingHeader,
            answer.enabled(),
            enabled,
            label,
        )
    });
    let hover = anim(ui.ctx(), answer.id.with("over"), answer.hovered(), 0.14);
    let amount = anim(ui.ctx(), answer.id.with("open"), enabled, 0.18);
    let p = ui.painter();
    gradient(
        p,
        r,
        14.,
        white((18. + hover * 8. + amount * 4.) as u8),
        white(8),
    );
    border(
        p,
        r,
        14.,
        if answer.has_focus() && !answer.hovered() {
            WHITE
        } else {
            white(19)
        },
    );
    let title = rect(r.left() + 14., r.top(), r.width() - 47., r.height());
    line(p, title, tr(label), 13., true, WHITE);
    let c = r.right_center() - vec2(21., 0.);
    liquid::arrow(p, c, amount);
    let clipped = width(p, tr(label), 13., true) > title.width();
    let answer = answer.on_hover_cursor(CursorIcon::PointingHand);
    if clipped {
        answer.on_hover_text(label);
    }
    if !motion() {
        state.store(ui.ctx());
        if enabled {
            ui.push_id(id, show);
        }
    } else {
        state.show_body_unindented(ui, |ui| {
            ui.set_width(full);
            show(ui);
        });
    }
}

/// Keep long translations above the control in narrow drawers.
fn field(ui: &mut Ui, title: &str, desired: f32) -> Rect {
    let w = ui.available_width();
    let desired = desired.min((w - 24.).max(40.));
    let stack = width(ui.painter(), title, 13., true) + desired + 44. > w;
    let label_width = if stack { w - 26. } else { w - desired - 38. };
    let galley = ui.painter().layout(
        title.to_owned(),
        font(13., true),
        WHITE,
        label_width.max(24.),
    );
    let h = if stack { galley.size().y + 57. } else { 50. };
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 14., white(10));
    let y = if stack {
        r.top() + 9.
    } else {
        r.center().y - galley.size().y / 2.
    };
    p.galley(pos2(r.left() + 14., y), galley, WHITE);
    if stack {
        rect(r.left() + 12., r.bottom() - 42., r.width() - 24., 34.)
    } else {
        rect(r.right() - desired - 10., r.center().y - 17., desired, 34.)
    }
}

pub(super) fn toggle(ui: &mut Ui, id: &str, title: &str, current: bool) -> bool {
    let w = ui.available_width();
    let galley = ui.painter().layout(
        tr(title).to_owned(),
        font(13., true),
        WHITE,
        (w - 86.).max(16.),
    );
    let h = (galley.size().y + 22.).max(50.);
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let response = ui.interact(r, ui.make_persistent_id(id), Sense::click());
    let next = current ^ response.clicked();
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, response.enabled(), next, tr(title))
    });
    let t = anim(ui.ctx(), response.id.with("on"), next, 0.17);
    let over = anim(ui.ctx(), response.id.with("over"), response.hovered(), 0.14);
    let p = ui.painter();
    p.rect_filled(r, 14., white((10. + over * 4.) as u8));
    p.galley(
        r.left_center() + vec2(14., -galley.size().y / 2.),
        galley,
        WHITE,
    );
    let switch = center(r.right_center() - vec2(34., 0.), 43., 24.);
    p.rect_filled(switch, 12., white((32. + t * 180.) as u8));
    border(
        p,
        switch,
        12.,
        if response.has_focus() && !response.hovered() {
            WHITE
        } else {
            white(38)
        },
    );
    p.circle_filled(
        switch.left_center() + vec2(12. + t * 19., 0.),
        9.3,
        WHITE.lerp_to_gamma(INK, t),
    );
    response.on_hover_cursor(CursorIcon::PointingHand);
    next != current
}

/// Native popup state keeps pointer, Tab and Escape behaviour consistent with
/// the rest of the app. A popup opens above the trigger at the bottom edge.
pub(crate) fn choice(
    ui: &mut Ui,
    id: &str,
    title: &str,
    selected: &Value,
    choices: &[(&str, Value)],
) -> Option<Value> {
    let current = choices.iter().position(|(_, value)| value == selected);
    choice_inner(
        ui,
        id,
        tr(title),
        current,
        choices.len(),
        |i| tr(choices[i].0).into(),
        ChoiceSize::Labels,
    )
    .and_then(|i| choices.get(i))
    .map(|(_, value)| value.clone())
    .filter(|value| value != selected)
}

/// User labels are already localized. Resolve only the selected entry and
/// visible rows so a playlist with thousands of tracks stays cheap to draw.
pub(crate) fn choice_rows<'a>(
    ui: &mut Ui,
    id: &str,
    title: &str,
    current: Option<usize>,
    count: usize,
    label: impl Fn(usize) -> std::borrow::Cow<'a, str>,
) -> Option<usize> {
    choice_inner(ui, id, title, current, count, label, ChoiceSize::Rows)
}

enum ChoiceSize {
    Labels,
    Rows,
    Inline(f32),
}

pub(crate) fn compact_choice<'a>(
    ui: &mut Ui,
    id: &str,
    title: &str,
    current: Option<usize>,
    count: usize,
    field_width: f32,
    label: impl Fn(usize) -> std::borrow::Cow<'a, str>,
) -> Option<usize> {
    choice_inner(
        ui,
        id,
        title,
        current,
        count,
        label,
        ChoiceSize::Inline(field_width),
    )
}

fn choice_inner<'a>(
    ui: &mut Ui,
    id: &str,
    title: &str,
    current: Option<usize>,
    count: usize,
    item: impl Fn(usize) -> std::borrow::Cow<'a, str>,
    size: ChoiceSize,
) -> Option<usize> {
    let fixed = matches!(size, ChoiceSize::Rows);
    let current = current.filter(|&i| i < count);
    let missing = if fixed {
        say("Выбрать", "Choose")
    } else {
        say("Свой", "Custom")
    };
    let label = current.map(&item).unwrap_or_else(|| missing.into());
    let label = label.as_ref();
    let longest = if fixed {
        width(ui.painter(), label, 13., true).clamp(170., 400.)
    } else {
        (0..count)
            .map(|i| width(ui.painter(), &item(i), 13., true))
            .fold(0., f32::max)
    };
    let field_width = (longest + 48.).clamp(135., (ui.available_width() * 0.62).clamp(172., 420.));
    let r = match size {
        ChoiceSize::Inline(w) => ui.allocate_exact_size(vec2(w, 36.), Sense::hover()).0,
        _ => field(ui, title, field_width),
    };
    let control = ui.make_persistent_id(id);
    let button = ui
        .interact(r, control, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    button.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::ComboBox,
            button.enabled(),
            format!("{title} · {label}"),
        )
    });
    let popup = Popup::from_toggle_button_response(&button);
    let popup_id = popup.get_id();
    let is_open = popup.is_open() ^ button.clicked();
    let spread = anim(
        ui.ctx(),
        control.with("liquid"),
        is_open,
        if is_open { 0.26 } else { 0.16 },
    );
    let over = anim(
        ui.ctx(),
        control.with("over"),
        button.hovered() || is_open,
        0.13,
    );
    let p = ui.painter();
    glass(p, r, 11., over, false);
    if button.has_focus() && !button.hovered() {
        border(p, r, 11., WHITE);
    }
    line(
        p,
        rect(r.left() + 11., r.top(), r.width() - 38., r.height()),
        label,
        13.,
        true,
        WHITE,
    );
    liquid::arrow(p, r.right_center() - vec2(16., 0.), spread);
    if !is_open && width(p, label, 13., true) > r.width() - 38. {
        button.clone().on_hover_text(label);
    }
    let popup_width = r
        .width()
        .max((longest + 64.).min(460.))
        .min(ui.ctx().content_rect().width() - 16.);
    let mut picked = None;
    let frame = Frame::NONE.inner_margin(7);
    let preferred = current.unwrap_or(0);
    let open_from_keyboard = button.clicked() && !button.hovered();
    let shown = popup
        .frame(frame)
        .width(popup_width)
        .gap(5.)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let surface = ui.is_visible().then(|| ui.painter().add(Shape::Noop));
            let revealed = liquid::revealed(ui.ctx(), popup_id, r, spread);
            let inner = (popup_width - 14.).max(16.);
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 3.;
            let h = (ui.ctx().content_rect().height() * 0.42).clamp(88., 326.);
            let mut cursor = ui
                .data(|d| d.get_temp::<usize>(control.with("cursor")))
                .unwrap_or(preferred)
                .min(count.saturating_sub(1));
            if count == 0 {
                ui.label(say("Нет вариантов", "No options"));
                return surface;
            }
            if button.clicked() {
                cursor = preferred;
            }
            let motion = ui.input_mut(|input| {
                if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    1i32
                } else if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    -1
                } else {
                    0
                }
            });
            if motion != 0 {
                // egui queues spatial navigation before consume_key runs.
                // This list wraps and scrolls the focused row itself. Cancel
                // the second move that would otherwise run in end_pass.
                ui.memory_mut(|m| m.move_focus(FocusDirection::None));
                cursor = if motion > 0 {
                    (cursor + 1) % count
                } else {
                    cursor.checked_sub(1).unwrap_or(count - 1)
                };
            }
            let mut list = ScrollArea::vertical()
                .id_salt(control)
                .max_height(h)
                .auto_shrink([false, true]);
            const ROW: f32 = 34.;
            let offset = control.with("offset");
            if fixed && (button.clicked() || motion != 0) {
                let top = cursor as f32 * (ROW + ui.spacing().item_spacing.y);
                let previous = ui.data(|d| d.get_temp::<f32>(offset)).unwrap_or(0.);
                let target = if button.clicked() {
                    top - (h - ROW) * 0.5
                } else {
                    previous.clamp(top + ROW - h, top)
                };
                list = list.vertical_scroll_offset(target.max(0.));
            }
            let mut draw_rows = |ui: &mut Ui, range: std::ops::Range<usize>| {
                for i in range {
                    let name = item(i);
                    let name = name.as_ref();
                    let marked = Some(i) == current;
                    let galley = (!fixed).then(|| {
                        ui.painter().layout(
                            name.into(),
                            font(13., marked),
                            WHITE,
                            (inner - 44.).max(12.),
                        )
                    });
                    let height = galley.as_ref().map_or(ROW, |g| (g.size().y + 15.).max(ROW));
                    let (r, row) = ui.allocate_exact_size(vec2(inner, height), Sense::click());
                    if cursor == i && (motion != 0 || open_from_keyboard) {
                        row.request_focus();
                        if !fixed {
                            row.scroll_to_me(None);
                        }
                    }
                    if row.has_focus() && motion == 0 {
                        cursor = i;
                    }
                    row.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::SelectableLabel,
                            row.enabled(),
                            marked,
                            name,
                        )
                    });
                    let p = ui.painter();
                    let hover = anim(
                        ui.ctx(),
                        row.id.with("hover"),
                        row.hovered() || row.has_focus(),
                        0.1,
                    );
                    p.rect_filled(
                        r,
                        10.,
                        white((if marked { 22. } else { 0. } + hover * 18.) as u8),
                    );
                    if let Some(galley) = galley {
                        p.galley(
                            r.left_center() + vec2(11., -galley.size().y / 2.),
                            galley,
                            WHITE,
                        );
                    } else {
                        let text = rect(r.left() + 11., r.top(), r.width() - 44., r.height());
                        line(p, text, name, 13., marked, WHITE);
                        if row.hovered() && width(p, name, 13., marked) > text.width() {
                            row.clone().on_hover_text(name);
                        }
                    }
                    if marked {
                        icon(p, "Check", r.right_center() - vec2(17., 0.), 15., WHITE);
                    }
                    if row.clicked()
                        && row
                            .interact_pointer_pos()
                            .is_none_or(|pos| revealed.contains(pos))
                    {
                        picked = Some(i);
                        Popup::close_id(ui.ctx(), popup_id);
                        button.request_focus();
                    }
                    row.on_hover_cursor(CursorIcon::PointingHand);
                }
            };
            if fixed {
                let output = list.show_rows(ui, ROW, count, draw_rows);
                ui.data_mut(|d| d.insert_temp(offset, output.state.offset.y));
            } else {
                list.show(ui, |ui| draw_rows(ui, 0..count));
            }
            ui.data_mut(|d| d.insert_temp(control.with("cursor"), cursor));
            surface
        });
    liquid::paint(ui.ctx(), popup_id, r, spread, shown);
    picked.filter(|i| Some(*i) != current)
}

#[derive(Clone, Copy)]
pub(crate) struct Scale {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub reset: f64,
    pub format: fn(f64) -> String,
}

impl Scale {
    pub const fn new(min: f64, max: f64, step: f64, reset: f64, format: fn(f64) -> String) -> Self {
        Self {
            min,
            max,
            step,
            reset,
            format,
        }
    }
    pub const GAIN: Self = Self::new(-12., 12., 1., 0., db);
    pub const PITCH: Self = Self::new(-12., 12., 1., 0., |v| {
        format!("{} {}", number(v), say("пт", "st"))
    });
    pub const FADE: Self = Self::new(0., 8., 1., 0., |v| {
        format!("{} {}", number(v), say("с", "s"))
    });
    pub const SLEEP: Self = Self::new(0., 12., 1., 5., |v| {
        if v == 0. {
            say("Выкл.", "Off").into()
        } else {
            (Self::FADE.format)(v)
        }
    });
    pub const SPEED: Self = Self::new(0.5, 2., 0.05, 1., |v| format!("{}×", number(v)));
    pub const TARGET: Self = Self::new(-23., -10., 1., -16., |v| format!("{} LUFS", number(v)));
    pub fn edit(&self, ui: &mut Ui, id: &str, title: &str, value: &Value) -> Option<f64> {
        let mut v = num(value, self.reset).clamp(self.min, self.max);
        let old = v;
        let r = field(
            ui,
            &format!("{} · {}", tr(title), (self.format)(v)),
            (ui.available_width() * 0.41).clamp(136., 275.),
        );
        // The row already owns its layout slot. A scope would move the parent
        // cursor back to the bottom of the smaller slider, erasing the gap.
        let mut slider = ui.new_child(
            UiBuilder::new()
                .id_salt(id)
                .max_rect(r)
                .layout(Layout::left_to_right(Align::Center)),
        );
        slider_style(&mut slider);
        slider.spacing_mut().slider_width = r.width().max(10.);
        let answer = slider.add(
            Slider::new(&mut v, self.min..=self.max)
                .clamping(SliderClamping::Edits)
                .step_by(self.step)
                .show_value(false)
                .trailing_fill(true)
                .smart_aim(false),
        );
        if answer.double_clicked() {
            v = self.reset;
        }
        answer.widget_info(|| WidgetInfo::slider(answer.enabled(), v, tr(title)));
        answer.on_hover_text(say("Двойной щелчок для сброса", "Double-click to reset"));
        (v != old).then_some((v * 10_000.).round() / 10_000.)
    }
}

pub(super) fn slider_style(ui: &mut Ui) {
    let v = ui.visuals_mut();
    v.selection.bg_fill = Color32::from_gray(172);
    for (state, intensity) in [
        (&mut v.widgets.inactive, 208),
        (&mut v.widgets.hovered, 244),
        (&mut v.widgets.active, 255),
    ] {
        state.bg_fill = Color32::from_gray(intensity);
        state.bg_stroke = Stroke::new(1.0_f32, black(26));
    }
}

impl Luma {
    pub(crate) fn preference(&mut self, ui: &mut Ui, key: &str, label: &str, fallback: bool) {
        let enabled = self.settings()[key].as_bool().unwrap_or(fallback);
        if toggle(ui, key, label, enabled) {
            self.set(key, json!(!enabled));
        }
    }
    pub(super) fn eq_switch(&mut self, ui: &mut Ui, key: &str, label: &str, fallback: bool) {
        let enabled = self.sound_eq()[key].as_bool().unwrap_or(fallback);
        if toggle(ui, key, label, enabled) {
            self.sound_patch(json!({key:!enabled}));
        }
    }
    pub(crate) fn setting_level(&mut self, ui: &mut Ui, key: &str, label: &str, scale: Scale) {
        if let Some(value) = scale.edit(ui, key, label, &self.settings()[key]) {
            self.set(key, json!(value));
        }
    }
    pub(super) fn eq_level(&mut self, ui: &mut Ui, key: &str, label: &str, scale: Scale) {
        if let Some(value) = scale.edit(ui, key, label, &self.sound_eq()[key]) {
            self.sound_patch(json!({key:value}));
        }
    }
    pub(crate) fn sound_choice(
        &mut self,
        ui: &mut Ui,
        key: &str,
        title: &str,
        items: &[(&str, Value)],
    ) {
        let current = &self.settings()[key];
        let selected = if current.is_null() {
            &items[0].1
        } else {
            current
        };
        if let Some(value) = choice(ui, key, title, selected, items) {
            self.set(key, value);
        }
    }
}
