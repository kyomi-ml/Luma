//! Listening room, drawn in the existing desktop surface above the dock.
use super::vinyl::{self, FINISHES};
use super::*;
use crate::motion::Spring;

const MODES: [(&str, &str); 3] = [
    ("Обложка", "Обложка"),
    ("Винил", "Винил"),
    ("Текст", "Текст"),
];

fn selected(settings: &Value, key: &str, items: &[(&str, &str); 3]) -> usize {
    items
        .iter()
        .position(|(id, _)| settings[key] == *id)
        .unwrap_or(0)
}

#[derive(Default, Clone)]
struct Ribbon {
    center: Spring,
    stretch: Spring,
}

fn chip(p: &Painter, r: Rect, index: usize) {
    let c = r.left_center() + vec2(15., 0.);
    let base = [19, 70, 173][index];
    gradient(
        p,
        center(c, 13., 13.),
        6.5,
        Color32::from_gray(base + 32),
        Color32::from_gray(base - 12),
    );
    p.circle_stroke(c, 6.6, Stroke::new(0.9_f32, white(98)));
}

/// Shared drag behaviour for the mode and material selectors. Keep spring
/// velocity across rapid reversals, with no animation under reduced motion.
fn tabs(
    ui: &mut Ui,
    r: Rect,
    key: &str,
    items: &[(&str, &str); 3],
    current: usize,
    dt: f32,
) -> Option<usize> {
    let id = ui.make_persistent_id(("room", key));
    let swatch = key == "vinylFinish" && r.width() > 303.;
    let inner = r.shrink(4.);
    let width = inner.width() / 3.;
    let item = |i: usize| {
        rect(
            inner.left() + i as f32 * width,
            inner.top(),
            width,
            inner.height(),
        )
    };
    let mut click = None;
    let mut pointer = None;
    let mut focused = None;
    for (i, (_, name)) in items.iter().enumerate() {
        let response = ui
            .interact(item(i), id.with(i), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| {
            WidgetInfo::selected(
                WidgetType::RadioButton,
                response.enabled(),
                i == current,
                tr(name),
            )
        });
        if response.clicked() {
            click = Some(i);
        }
        if response.has_focus() {
            if !response.hovered() {
                focused = Some(i);
            }
            let arrow = ui.input_mut(|input| {
                if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                    Some((i + 1) % 3)
                } else if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                    Some((i + 2) % 3)
                } else {
                    None
                }
            });
            if let Some(next) = arrow {
                ui.memory_mut(|m| m.request_focus(id.with(next)));
                click = Some(next);
            }
        }
        if (response.dragged() || response.drag_stopped())
            && let Some(point) = response.interact_pointer_pos()
        {
            pointer = Some(point.x.clamp(item(0).center().x, item(2).center().x));
            if response.drag_stopped() && r.expand(10.).contains(point) {
                click = Some(((point.x - inner.left()) / width).floor().clamp(0., 2.) as usize);
            }
        }
    }
    let target = item(click.unwrap_or(current)).center().x;
    let (at, stretch, active) = ui.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Ribbon>(id);
        let at = if let Some(x) = pointer {
            state.center.reset(x);
            x
        } else {
            state.center.update(target, dt, 27., motion())
        };
        let delta = if pointer.is_some() {
            0.9
        } else {
            ((target - at).abs() / width).min(1.)
        };
        let stretch = state.stretch.update(delta, dt, 36., motion());
        (at, stretch, state.center.active() || state.stretch.active())
    });
    if active {
        ui.ctx().request_repaint();
    }
    let p = ui.painter();
    p.rect_filled(r, r.height() / 2., black(41));
    border(p, r, r.height() / 2., white(31));
    let glass = center(
        pos2(at, r.center().y),
        width + stretch * 13.,
        inner.height() - stretch * 3.,
    );
    lens(&p.with_clip_rect(p.clip_rect().intersect(r)), glass);
    for (i, (_, name)) in items.iter().enumerate() {
        let mut cell = item(i);
        if focused == Some(i) {
            border(p, cell, cell.height() / 2., white(196));
        }
        if swatch {
            chip(p, cell, i);
            cell.min.x += 17.;
        }
        let size = if width < 78. { 11.5 } else { 13. };
        let color = if i == current { WHITE } else { MUTED };
        text(
            p,
            cell.center(),
            Align2::CENTER_CENTER,
            tr(name),
            size,
            true,
            color,
        );
    }
    click.filter(|v| *v != current)
}

fn centered_line(p: &Painter, r: Rect, s: &str, size: f32, bold: bool, color: Color32) {
    let available = width(p, s, size, bold).min(r.width());
    let dest = center(r.center(), available + 1., r.height());
    line(p, dest, s, size, bold, color);
}

fn info(p: &Painter, r: Rect, title: &str, artist: &str, format: &str) {
    let compact = r.height() < 88.;
    let title_size = if compact {
        20.
    } else if r.width() < 390. {
        23.
    } else {
        27.
    };
    let artist_size = if compact { 14. } else { 16. };
    let title_rect = rect(r.left(), r.top(), r.width(), r.height() * 0.4);
    let artist_rect = rect(r.left(), title_rect.bottom(), r.width(), r.height() * 0.33);
    let format_rect = rect(r.left(), artist_rect.bottom(), r.width(), r.height() * 0.27);
    centered_line(p, title_rect, title, title_size, true, WHITE);
    centered_line(p, artist_rect, artist, artist_size, false, MUTED);
    centered_line(p, format_rect, format, 12.5, false, QUIET);
}

impl Luma {
    fn vinyl_settings(&mut self, ui: &mut Ui, r: Rect, material: usize) {
        let enabled = self.settings()["vinylArtwork"] != false;
        let width = (r.width() - 50.).min(344.);
        let selector = center(r.center() - vec2(23., 0.), width, 39.);
        if let Some(i) = tabs(
            ui,
            selector,
            "vinylFinish",
            &FINISHES,
            material,
            self.motion.dt,
        ) {
            self.set("vinylFinish", json!(FINISHES[i].0));
        }
        let toggle = center(selector.right_center() + vec2(27., 0.), 36., 36.);
        let image = if enabled { "Image" } else { "ImageOff" };
        if tool(
            ui,
            toggle,
            Id::new("vinyl-label"),
            image,
            "Обложка на этикетке",
            enabled,
        )
        .clicked()
        {
            self.set("vinylArtwork", json!(!enabled));
        }
    }

    fn room_art(&mut self, ui: &mut Ui, r: Rect, track: &Value, vinyl: bool) {
        if !r.is_positive() {
            return;
        }
        let material = selected(self.settings(), "vinylFinish", &FINISHES);
        let w = r.width();
        let h = r.height();
        let compact = h < 455.;
        let margin = if compact { 5. } else { 13. };
        let controls = if vinyl { 40. + margin } else { 0. };
        let label = if compact { 72. } else { 99. };
        let image_space = (h - label - controls - margin * 2.).max(20.);
        let image_w = if vinyl {
            (image_space * 1.25).min(w - 16.).min(605.)
        } else {
            image_space.min((w * 0.86).max(28.)).min(465.)
        };
        let image_h = if vinyl { image_w * 0.8 } else { image_w };
        let top = r.center().y - (image_h + margin + label + controls) / 2.;
        let image = center(pos2(r.center().x, top + image_h / 2.), image_w, image_h);
        let metadata = rect(r.left(), image.bottom() + margin, w, label);
        if vinyl {
            self.turntable(ui, image, track, material);
        } else {
            let p = ui.painter();
            let radius = (image_w * 0.068).clamp(7., 26.);
            shadow(p, image, radius, 142);
            self.cover(p, image, track, radius);
            let play = if self.player.playing {
                "Пауза"
            } else {
                "Слушать"
            };
            let click = hit(ui, image, Id::new("album-play"), play, Sense::click());
            if click.clicked() {
                self.control("toggle");
            }
        }
        let tag = if !self.player.label.is_empty() {
            self.player.label.as_str()
        } else if track["file"].is_string() {
            tr("На устройстве")
        } else {
            tr("Яндекс Музыка")
        };
        let seconds = if self.player.duration > 0. {
            self.player.duration
        } else {
            num(&track["seconds"], 0.)
        };
        let format = format!("{tag} · {}", clock(seconds));
        info(
            ui.painter(),
            metadata,
            string(&track["title"]),
            string(&track["artist"]),
            &format,
        );
        if vinyl {
            let options = rect(r.left(), metadata.bottom() + margin, w, 40.);
            self.vinyl_settings(ui, options, material);
        }
    }

    pub(crate) fn listening_room(&mut self, ui: &mut Ui, r: Rect) {
        if !r.is_positive() {
            return;
        }
        let last = ui.ctx().cumulative_frame_nr();
        let entering = self.temp["roomVisible"]
            .as_u64()
            .is_none_or(|frame| frame + 1 < last);
        self.temp["roomVisible"] = json!(last);
        let exit_id = Id::new("leave-stage");
        let exit = tool(
            ui,
            center(pos2(r.right() - 13., 38.), 36., 36.),
            exit_id,
            "ChevronDown",
            "Вернуться к списку",
            false,
        );
        if entering && ui.ctx().input(|i| i.pointer.hover_pos().is_none()) {
            exit.request_focus();
        }
        if exit.clicked() {
            self.toggle_stage();
            return;
        }
        if r.width() < 200. || r.height() < 160. {
            return;
        }
        let mut stage = selected(self.settings(), "stage", &MODES);
        let bar = center(pos2(r.center().x, r.top() + 22.), r.width().min(348.), 42.);
        if let Some(next) = tabs(ui, bar, "stage", &MODES, stage, self.motion.dt) {
            stage = next;
            self.set("stage", json!(MODES[next].0));
            self.cue("tab_change");
        }
        let body = Rect::from_min_max(pos2(r.left(), bar.bottom() + 10.), r.max);
        let vinyl = stage == 1;
        let lyrics = stage == 2;
        if !vinyl {
            vinyl::release(ui.ctx());
        }
        let track = self.player.active.clone();
        if !track.is_object() {
            text(
                ui.painter(),
                body.center(),
                Align2::CENTER_CENTER,
                tr("Выберите трек"),
                17.,
                true,
                MUTED,
            );
            return;
        }
        let compact_lyrics = lyrics && body.width() < 620.;
        let left = if compact_lyrics {
            rect(body.left(), body.top(), body.width(), 77.)
        } else if lyrics {
            rect(body.left(), body.top(), body.width() * 0.39, body.height())
        } else {
            center(body.center(), body.width().min(620.), body.height())
        };
        let gesture = if lyrics { left } else { body };
        let slide = ui.interact(gesture, Id::new("close-room-gesture"), Sense::drag());
        if let Some(delta) = slide.total_drag_delta() {
            ui.data_mut(|d| d.insert_temp(slide.id, delta));
        }
        if slide.drag_stopped() {
            let delta = ui
                .data_mut(|d| d.remove_temp::<Vec2>(slide.id))
                .unwrap_or_default();
            if delta.y > 100. && delta.x.abs() < delta.y {
                self.toggle_stage();
                return;
            }
        }
        if compact_lyrics {
            let art = center(pos2(left.left() + 34., left.center().y), 66., 66.);
            self.cover(ui.painter(), art, &track, 12.);
            let details = Rect::from_min_max(pos2(art.right() + 12., left.top()), left.max);
            info(
                ui.painter(),
                details,
                string(&track["title"]),
                string(&track["artist"]),
                &clock(self.player.duration),
            );
        } else {
            self.room_art(ui, left, &track, vinyl);
        }
        if lyrics {
            let start = if compact_lyrics {
                left.left_bottom() + vec2(0., 8.)
            } else {
                left.right_top() + vec2(24., 0.)
            };
            let text_area = Rect::from_min_max(start, body.max);
            if text_area.height() > 50. {
                self.lyrics_stage(ui, text_area);
            }
        }
    }
}
