use super::*;
use egui::{Align2, Frame, Id, RichText, Sense, Stroke, TextEdit, Ui, pos2, vec2};

pub(crate) fn heading(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(font(16., true)).color(WHITE));
}

pub(crate) fn note(ui: &mut Ui, line: &str) {
    ui.label(RichText::new(line).font(font(13., false)).color(MUTED));
}

pub(crate) fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let pad = if ui.available_width() > 430. { 17 } else { 12 };
    Frame::NONE
        .fill(white(10))
        .stroke(Stroke::new(1_f32, white(22)))
        .corner_radius(17)
        .inner_margin(pad)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
}

pub(crate) fn button(
    ui: &mut Ui,
    symbol: &str,
    caption: &str,
    primary: bool,
    enabled: bool,
) -> bool {
    let size = (width(ui.painter(), caption, 13., true)
        + if symbol.is_empty() { 28. } else { 50. })
    .min(ui.max_rect().width());
    let (id, r) = ui.allocate_space(vec2(size, 36.));
    if enabled {
        btn(ui, r, id, symbol, caption, primary).clicked()
    } else {
        let p = ui
            .painter()
            .clone()
            .with_clip_rect(r.intersect(ui.clip_rect()));
        p.rect_filled(r, action_radius(r), white(9));
        let offset = if symbol.is_empty() { 0. } else { 21. };
        icon(
            &p,
            symbol,
            pos2(r.left() + 19., r.center().y),
            16.,
            white(100),
        );
        line(
            &p,
            rect(
                r.left() + 13. + offset,
                r.top(),
                r.width() - 21. - offset,
                r.height(),
            ),
            caption,
            13.,
            true,
            white(106),
        );
        false
    }
}

pub(crate) fn field(
    ui: &mut Ui,
    s: &mut String,
    caption: &str,
    limit: usize,
    focus: &mut bool,
) -> egui::Response {
    let r = ui.add(
        TextEdit::singleline(s)
            .font(font(14., false))
            .hint_text(caption)
            .char_limit(limit)
            .margin(egui::Margin::symmetric(12, 9))
            .desired_width(ui.available_width()),
    );
    if std::mem::take(focus) {
        r.request_focus()
    }
    r
}

pub(crate) fn segmented(
    ui: &mut Ui,
    key: &str,
    options: &[(&str, &str)],
    selected: usize,
) -> Option<usize> {
    let id = ui.make_persistent_id(key);
    let w = ui.available_width();
    let cols = if options.len() > 2 && w < 460. {
        2
    } else {
        options.len()
    };
    let (r, _) = ui.allocate_exact_size(
        vec2(w, options.len().div_ceil(cols) as f32 * 37. + 6.),
        Sense::hover(),
    );
    let inner = r.shrink(3.);
    let item = |n: usize| {
        let dx = inner.width() / cols as f32;
        rect(
            inner.left() + (n % cols) as f32 * dx,
            inner.top() + (n / cols) as f32 * 37.,
            dx,
            37.,
        )
        .shrink(1.)
    };
    let p = ui.painter().clone();
    p.rect_filled(r, 15., black(46));
    border(&p, r, 15., white(21));
    let target = item(selected);
    let duration = if motion() { 0.19 } else { 0. };
    let x = ui
        .ctx()
        .animate_value_with_time(id.with("x"), target.left() - r.left(), duration);
    let y = ui
        .ctx()
        .animate_value_with_time(id.with("y"), target.top() - r.top(), duration);
    let active = rect(r.left() + x, r.top() + y, target.width(), target.height());
    let stretch = (target.left() - active.left()).abs().min(55.) * 0.075;
    lens(&p, active.expand2(vec2(stretch, 0.)).intersect(inner));
    let mut choice = None;
    for (i, (symbol, name)) in options.iter().copied().enumerate() {
        let cell = item(i);
        let response = hit(ui, cell, id.with(i), name, Sense::click());
        if response.clicked() {
            choice = Some(i)
        }
        let hover = anim(ui.ctx(), id.with(("hover", i)), response.hovered(), 0.15);
        if i != selected && hover > 0. {
            p.rect_filled(cell, 11., white((hover * 14.) as u8));
        }
        let color = if i == selected {
            WHITE
        } else {
            MUTED.lerp_to_gamma(WHITE, hover)
        };
        let title = width(&p, name, 13., true);
        let with_icon = title + 41. <= cell.width();
        let offset = if with_icon { 22. } else { 0. };
        let left = cell.center().x - (title + offset).min(cell.width() - 8.) * 0.5;
        if with_icon {
            icon(&p, symbol, pos2(left + 8., cell.center().y), 16., color)
        }
        line(
            &p,
            rect(
                left + offset,
                cell.top(),
                cell.right() - left - offset - 3.,
                cell.height(),
            ),
            name,
            13.,
            true,
            color,
        );
    }
    choice.filter(|n| *n != selected)
}

pub(crate) fn subtitle(t: &Value) -> String {
    let mut parts: Vec<String> = ["artist", "album", "version"]
        .iter()
        .filter_map(|field| {
            t[*field]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .collect();
    if let Some(duration) = t["seconds"]
        .as_f64()
        .or_else(|| t["duration"].as_f64())
        .filter(|n| *n > 0.)
    {
        parts.push(clock(duration));
    }
    if t["live"] == true {
        parts.push("Live".into())
    }
    if t["explicit"] == true {
        parts.push("Explicit".into())
    }
    if t["editionConflict"] == true {
        parts.push(local("Разные издания", "Edition conflict").into())
    }
    parts.join(" · ")
}

pub(crate) fn title_of(t: &Value) -> &str {
    t["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(local("Без названия", "Unavailable"))
}

pub(crate) fn track_text(ui: &Ui, r: egui::Rect, t: &Value, quiet: bool) {
    let bottom = subtitle(t);
    let h = if bottom.is_empty() {
        r.height()
    } else {
        r.height() * 0.55
    };
    line(
        ui.painter(),
        rect(r.left(), r.top(), r.width(), h),
        title_of(t),
        13.,
        true,
        if quiet { QUIET } else { WHITE },
    );
    line(
        ui.painter(),
        rect(r.left(), r.top() + h - 2., r.width(), r.height() - h),
        &bottom,
        12.,
        false,
        QUIET,
    );
}

pub(crate) fn row_hover(ui: &mut Ui, r: egui::Rect, id: Id, caption: &str) -> bool {
    let response = hit(ui, r, id, caption, Sense::click());
    let over = anim(ui.ctx(), id.with("hover"), response.hovered(), 0.13);
    let press = anim(
        ui.ctx(),
        id.with("press"),
        response.is_pointer_button_down_on(),
        0.09,
    );
    ui.painter().rect_filled(
        r.shrink(press),
        12.,
        white((8. + over * 15. + press * 9.) as u8),
    );
    response.clicked()
}

pub(crate) fn index_label(ui: &Ui, r: egui::Rect, i: usize) {
    text(
        ui.painter(),
        pos2(r.left() + 9., r.center().y),
        Align2::LEFT_CENTER,
        &(i + 1).to_string(),
        12.,
        false,
        QUIET,
    );
}

pub(crate) fn back(ui: &mut Ui) -> bool {
    button(ui, "ArrowLeft", local("Назад", "Back"), false, true)
}
