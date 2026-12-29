//! Native Home. Layout previews are isolated from the saved profile and
//! local listening summaries never open an online analytics connection.
use crate::{Luma, id_of, kit::*, rows, scene::Scene, string, transfer::local};
use eframe::egui::*;
use serde_json::{Value, json};
use std::collections::HashSet;
mod editor;
mod releases;
mod replay;
mod sense;
mod shelves;
mod start;
#[cfg(test)]
mod tests;
pub(super) const BLOCKS: [(&str, &str); 11] = [
    ("resume", "Продолжить"),
    ("wave", "Моя волна"),
    ("sense", "Sense"),
    ("replay", "Replay"),
    ("recent", "Недавно слушали"),
    ("repeat", "На повторе"),
    ("lists", "Мои плейлисты"),
    ("albums", "Альбомы из чарта"),
    ("chart", "Чарт Яндекс Музыки"),
    ("files", "На устройстве"),
    ("releases", "Новые релизы"),
];

pub(super) fn layout(raw: &Value) -> Value {
    editor::clean(raw)
}
pub(super) fn section(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

impl Luma {
    /// A month already shown may stay visible until the user leaves Home.
    fn keep_month_while_open(&mut self, ui: &Ui) {
        let now = ui.ctx().cumulative_frame_nr();
        if self.temp["homeLastDraw"]
            .as_u64()
            .is_some_and(|last| last + 1 < now)
        {
            self.temp["homeMonthPresented"] = Value::Null;
        }
        self.temp["homeLastDraw"] = now.into();
    }
    pub(super) fn home(&mut self, ui: &mut Ui) {
        self.keep_month_while_open(ui);
        self.home_header(ui);
        if self.nav.page != "home" {
            return;
        }
        let private = self.updates_private();
        if private {
            self.temp["homeWeek"] = Value::Null;
            self.temp["homeSense"] = Value::Null;
        }
        let editing = self.nav.drawer == "home";
        let plan = layout(if editing {
            &self.temp["draft"]
        } else {
            &self.data["homeLayout"]
        });
        let mut any = self.home_widgets(ui);
        for key in rows(&plan["order"]) {
            if self.nav.page != "home" {
                return;
            }
            if rows(&plan["hidden"]).contains(key) {
                continue;
            }
            let block = string(key);
            match block {
                "resume" if self.player.active.is_object() && !private => self.home_resume(ui),
                "wave" => self.hero(ui),
                "sense"
                    if !rows(&self.data["files"]).is_empty()
                        || !private && !rows(&self.settings()["senseLast"]).is_empty() =>
                {
                    self.home_sense(ui)
                }
                "replay" if !private && !rows(&self.data["journal"]).is_empty() => {
                    self.home_replay(ui)
                }
                "chart" => self.chart_home(ui),
                "releases" => {
                    if !self.home_releases(ui) {
                        continue;
                    }
                }
                "lists" | "albums" | "files" | "recent" | "repeat" => {
                    if (block == "recent" || block == "repeat") && private {
                        continue;
                    }
                    if !self.home_shelf(ui, block) {
                        continue;
                    }
                }
                _ => continue,
            }
            any = true;
            ui.add_space(13.);
        }
        if !any {
            message(ui, local("Нет доступных блоков", "No available sections"));
            if !editing && action(ui, local("Выбрать блоки", "Choose sections")) {
                self.begin_layout();
            }
        }
        self.home_footer(ui);
        ui.add_space(18.);
    }
    fn home_resume(&mut self, ui: &mut Ui) {
        let r = section(ui, 58.);
        if !ui.is_rect_visible(r) {
            return;
        }
        let p = ui.painter().clone();
        panel(&p, r, 17.);
        let t = self.player.active.clone();
        self.cover(
            &p,
            center(r.left_center() + vec2(29., 0.), 39., 39.),
            &t,
            8.,
        );
        label(
            &p,
            rect(r.left() + 61., r.top() + 6., r.width() - 130., 20.),
            "Продолжить",
            12.,
            false,
            MUTED,
        );
        let title = format!("{} · {}", string(&t["title"]), string(&t["artist"]));
        line(
            &p,
            rect(r.left() + 61., r.top() + 26., r.width() - 130., 23.),
            &title,
            13.,
            true,
            WHITE,
        );
        if hit(
            ui,
            r.with_max_x(r.right() - 51.),
            Id::new("resume"),
            &title,
            Sense::click(),
        )
        .clicked()
        {
            self.toggle_stage();
        }
        let playing = self.player.playing;
        if tool(
            ui,
            center(r.right_center() - vec2(28., 0.), 36., 36.),
            Id::new("resume-play"),
            if playing { "PauseFill" } else { "PlayFill" },
            if playing {
                "Приостановить"
            } else {
                "Продолжить воспроизведение"
            },
            false,
        )
        .clicked()
        {
            self.control("toggle");
        }
    }
    fn hero(&mut self, ui: &mut Ui) {
        let size = ui.ctx().content_rect().size();
        let r = section(ui, (size.y * 0.27).clamp(196., 335.));
        if !ui.is_rect_visible(r) {
            return;
        }
        let p = ui.painter().clone();
        let small = r.width() < 720.;
        shadow(&p, r, 24., 62);
        let scene = Scene {
            viewport: [r.width(), r.height(), self.motion.time, 1.],
            wave: [self.motion.ribbon, self.motion.bass, 1., 24.],
            ..bytemuck::Zeroable::zeroed()
        };
        if !self.graphics.paint(&p, r, true, scene) {
            gradient(&p, r, 24., Color32::from_gray(17), Color32::from_gray(50));
            let sun = pos2(r.left() + r.width() * 0.71, r.top() + r.height() * 0.48);
            p.circle_filled(sun, r.height() * 0.37, black(147));
            p.circle_stroke(sun, r.height() * 0.37, Stroke::new(1.0_f32, white(172)));
        }
        border(&p, r, 24., white(38));
        let x = r.left() + r.width() * 0.04;
        let y = r.center().y;
        let active = self.player.wave && !self.player.active.is_null();
        let ty = y - if active { 16. } else { 9. };
        let overline = if self.remote["account"].is_null() {
            local("По мотивам чарта", "Inspired by the chart")
        } else {
            local("Для вас · Яндекс Музыка", "For you · Yandex Music")
        };
        icon(&p, "AudioLines", pos2(x + 10., ty - 53.), 18., MUTED);
        line(
            &p,
            rect(
                x + 29.,
                ty - 64.,
                r.right() - x - if small { 93. } else { 205. },
                22.,
            ),
            overline,
            14.,
            false,
            MUTED,
        );
        text(
            &p,
            pos2(x, ty - 6.),
            Align2::LEFT_CENTER,
            tr("Моя волна"),
            (r.width() * 0.0505).clamp(36., 65.),
            true,
            WHITE,
        );
        if active && !self.updates_private() {
            let status = if self.player.loading {
                local("Подбираем", "Searching")
            } else if self.player.playing {
                local("Играет", "Playing")
            } else {
                local("Пауза", "Paused")
            };
            let t = self.player.active.clone();
            let s = format!(
                "{status} · {} · {}",
                string(&t["title"]),
                string(&t["artist"])
            );
            self.cover(&p, center(pos2(x + 10., ty + 33.), 20., 20.), &t, 5.);
            line(
                &p,
                rect(x + 27., ty + 23., r.width() * 0.60, 20.),
                &s,
                12.,
                false,
                MUTED,
            );
        }
        let cy = if active {
            (ty + 77.).min(r.bottom() - 32.)
        } else {
            ty + 61.
        };
        let word = if active && self.player.playing {
            "Пауза"
        } else if active {
            "Продолжить"
        } else {
            "Слушать"
        };
        let play = rect(
            x,
            cy - 21.5,
            (width(&p, tr(word), 15., true) + 61.).max(129.),
            43.,
        );
        if btn(
            ui,
            play,
            Id::new("wave-play"),
            if active && self.player.playing {
                "PauseFill"
            } else {
                "PlayFill"
            },
            word,
            true,
        )
        .clicked()
        {
            self.start_wave(None);
        }
        let dial = center(play.right_center() + vec2(34., 0.), 43., 43.);
        let resp = hit(
            ui,
            dial,
            Id::new("tune-wave"),
            "Настроить подборку",
            Sense::click(),
        )
        .on_hover_text(tr("Настроить подборку"));
        glass(
            &p,
            dial,
            21.5,
            anim(ui.ctx(), resp.id.with("over"), resp.hovered(), 0.13),
            false,
        );
        icon(&p, "SlidersVertical", dial.center(), 17., WHITE);
        if resp.clicked() {
            self.drawer("wave");
        }
        for (i, key, symbol, name) in [
            (0, "discover", "Compass", "Открытия"),
            (1, "mix", "Timer", "Микс на время"),
        ] {
            let w = if small {
                36.
            } else {
                width(&p, tr(name), 13., true) + 50.
            };
            let area = rect(
                r.right() - w - 22.,
                if i == 0 {
                    r.top() + 16.
                } else {
                    r.bottom() - 55.
                },
                w,
                35.,
            );
            let id = Id::new(("wave-action", key));
            let response = hit(ui, area, id, name, Sense::click()).on_hover_text(tr(name));
            glass(
                &p,
                area,
                17.5,
                anim(ui.ctx(), id.with("over"), response.hovered(), 0.14),
                false,
            );
            icon(&p, symbol, area.left_center() + vec2(19., 0.), 16., WHITE);
            if !small {
                text(
                    &p,
                    area.left_center() + vec2(33., 0.),
                    Align2::LEFT_CENTER,
                    tr(name),
                    13.,
                    true,
                    WHITE,
                );
            }
            if response.clicked() {
                if i == 0 {
                    self.navigate(key)
                } else {
                    self.drawer(key)
                }
            }
        }
    }

    fn chart_home(&mut self, ui: &mut Ui) {
        let size = rows(&self.remote["chart"]).len();
        let p = ui.painter().clone();
        let h = section(ui, 33.);
        let narrow = h.width() < 405.;
        let reserve = if size == 0 {
            0.
        } else if narrow {
            38.
        } else {
            116.
        };
        line(
            &p,
            h.with_max_x(h.right() - reserve),
            tr("Чарт Яндекс Музыки"),
            20.,
            true,
            WHITE,
        );
        if size == 0 {
            if !self.temp["retrieving"]["chart"].is_null() {
                message(ui, "Загружаю чарт…");
            } else if action(ui, "Загрузить чарт ещё раз") {
                self.fetch("chart", json!([]), "chart");
            }
            return;
        }
        let link = rect(h.right() - reserve, h.top(), reserve, h.height());
        if !narrow {
            text(
                &p,
                link.center() - vec2(8., 0.),
                Align2::CENTER_CENTER,
                tr("Все треки"),
                13.,
                false,
                MUTED,
            );
        }
        icon(
            &p,
            "ChevronRight",
            link.right_center() - vec2(12., 0.),
            16.,
            MUTED,
        );
        if hit(ui, link, Id::new("chart-all"), "Все треки", Sense::click()).clicked() {
            self.navigate("chart");
            return;
        }
        let cols = if h.width() > 715. { 2 } else { 1 };
        let area = section(ui, size.min(4) as f32 * 56.);
        if !ui.is_rect_visible(area) {
            return;
        }
        let w = (area.width() - (cols - 1) as f32 * 20.) / cols as f32;
        for i in 0..size.min(4 * cols) {
            let t = self.resolve(&self.remote["chart"][i]);
            let r = rect(
                area.left() + (i / 4) as f32 * (w + 20.),
                area.top() + (i % 4) as f32 * 56.,
                w,
                54.,
            );
            if self.song_row(ui, r, ("chart", i), &t, Some(i + 1)) {
                if self.player.playing && self.player.active["id"] == t["id"] {
                    self.control("pause");
                } else {
                    self.play_rows(self.remote["chart"].clone(), i, false);
                }
            }
        }
    }
}
