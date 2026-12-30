use crate::{Luma, kit::*, string};
use eframe::egui::*;
use serde_json::Value;

impl Luma {
    pub fn liked(&self, t: &Value) -> bool {
        self.catalog_liked(t)
    }
    pub fn toggle_like(&mut self, mut track: Value) {
        Self::strip_track_appearance(&mut track);
        self.submit_favorite(track);
    }
    pub(super) fn seek_bar(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let resp = hit(
            ui,
            r,
            Id::new("seek"),
            "Позиция воспроизведения",
            Sense::click_and_drag(),
        );
        let current = self.player.elapsed;
        let length = self.player.duration;
        let mut fraction = if length > 0. {
            (current / length).clamp(0., 1.) as f32
        } else {
            0.
        };
        if length > 0. {
            if let Some(pointer) = resp.interact_pointer_pos()
                && (resp.clicked() || resp.dragged() || resp.drag_stopped())
            {
                fraction = ((pointer.x - r.left()) / r.width()).clamp(0., 1.);
                if !resp.dragged() {
                    self.position(length * fraction as f64);
                }
            }
            if resp.has_focus() {
                let skip = ui.input(|i| {
                    i.key_pressed(Key::ArrowRight) as i32 - i.key_pressed(Key::ArrowLeft) as i32
                });
                if skip != 0 {
                    self.position(current + skip as f64 * 5.)
                }
            }
        }
        text(
            &p,
            r.left_center() - vec2(10., 0.),
            Align2::RIGHT_CENTER,
            &clock(current),
            11.,
            false,
            MUTED,
        );
        text(
            &p,
            r.right_center() + vec2(10., 0.),
            Align2::LEFT_CENTER,
            &clock(length),
            11.,
            false,
            MUTED,
        );
        let x = r.left() + fraction * r.width();
        let phase = self.motion.seek;
        let wave = |x: f32| {
            pos2(
                x,
                r.center().y
                    - 2.35 * (((x - r.left()) / 24. + phase) * std::f32::consts::TAU).sin(),
            )
        };
        let mut points = Vec::with_capacity((r.width() / 1.25) as usize + 2);
        let mut u = r.left();
        while u < r.right() {
            points.push(wave(u));
            u += 1.25;
        }
        points.push(wave(r.right()));
        // Give the tessellator both neighbours at the colour boundary,
        // without building a second copy of the invisible half of the wave.
        let split = points.partition_point(|p| p.x < x);
        if x > r.left() {
            p.with_clip_rect(p.clip_rect().intersect(rect(
                r.left(),
                r.top(),
                x - r.left(),
                r.height(),
            )))
            .add(Shape::line(
                points[..(split + 2).min(points.len())].to_vec(),
                Stroke::new(1.55_f32, WHITE),
            ));
        }
        if x < r.right() {
            points.drain(..split.saturating_sub(2));
            p.with_clip_rect(
                p.clip_rect()
                    .intersect(rect(x, r.top(), r.right() - x, r.height())),
            )
            .add(Shape::line(points, Stroke::new(1.55_f32, white(83))));
        }
        if resp.hovered()
            && length > 0.
            && let Some(pt) = resp.hover_pos()
        {
            round_fill(&p, center(wave(pt.x), 6., 6.), 3., WHITE);
            resp.on_hover_text(clock(
                length * ((pt.x - r.left()) / r.width()).clamp(0., 1.) as f64,
            ));
        }
    }

    pub(crate) fn dock(&mut self, ui: &mut Ui, r: Rect) {
        let t = self.player.active.clone();
        let compact = r.width() < 1150.;
        let small = r.width() < 955.;
        let p = ui.painter().clone();
        let mid = r.center();
        let cover = center(pos2(r.left() + 47., mid.y), 62., 62.);
        self.cover(
            &p,
            cover,
            &t,
            DOCK_RADIUS - (r.height() - cover.height()) * 0.5,
        );
        let width = (r.width() * 0.33).clamp(210., 492.);
        let side = (r.width() - width) * 0.5;
        let info = rect(cover.right() + 12., mid.y - 30., side - 182., 61.);
        let trigger = hit(
            ui,
            cover,
            Id::new("expand"),
            "Сейчас играет",
            Sense::click(),
        );
        let names = hit(
            ui,
            rect(info.left(), info.top(), info.width(), 38.),
            Id::new("dock-titles"),
            "Сейчас играет",
            Sense::click(),
        );
        if trigger.clicked() || names.clicked() {
            self.toggle_stage();
        }
        if t.is_null() {
            label(&p, info, "Выберите трек", 14., true, MUTED);
        } else {
            line(
                &p,
                rect(info.left(), info.top() + 1., info.width(), 20.),
                string(&t["title"]),
                14.,
                true,
                WHITE,
            );
            let by = rect(info.left(), info.top() + 21., info.width(), 20.);
            line(&p, by, string(&t["artist"]), 13., false, MUTED);
            let source = rect(info.left(), info.top() + 39., info.width(), 20.);
            if !self.dock_transport(ui, source) {
                let tag = if !self.player.label.is_empty() {
                    &self.player.label
                } else if t["file"].is_string() {
                    tr("Файл")
                } else {
                    tr("Яндекс Музыка")
                };
                line(&p, source, tr_status(tag).as_ref(), 11., false, QUIET);
                if hit(
                    ui,
                    source,
                    Id::new("format"),
                    "Путь сигнала",
                    Sense::click(),
                )
                .clicked()
                {
                    self.drawer("signal");
                }
            }
            let liked = self.liked(&t);
            let favorite = center(pos2(info.right() + 28., mid.y), 34., 34.);
            if tool(
                ui,
                favorite,
                Id::new("like"),
                if liked { "HeartFill" } else { "Heart" },
                "Мне нравится",
                liked,
            )
            .clicked()
            {
                self.toggle_like(t);
            }
        }
        let y = r.top() + 32.;
        let cx = mid.x;
        let dx = if small { 39. } else { 51. };
        let repeat = self.data["repeat"].as_u64().unwrap_or_default();
        for (i, key, symbol, name, active) in [
            (
                -2.,
                "shuffle",
                "Shuffle",
                "Перемешать",
                self.data["shuffle"] == true,
            ),
            (-1., "prev", "SkipBackFill", "Предыдущий трек", false),
            (1., "next", "SkipForwardFill", "Следующий трек", false),
            (
                2.,
                "repeat",
                if repeat == 2 { "Repeat1" } else { "Repeat" },
                "Повтор",
                repeat != 0,
            ),
        ] {
            let button = center(pos2(cx + i * dx, y), 34., 34.);
            if tool(ui, button, Id::new(key), symbol, name, active).clicked() {
                self.control(key);
            }
        }
        let play = center(pos2(cx, y), 42., 42.);
        let on = self.player.playing || self.player.loading;
        let press = hit(
            ui,
            play,
            Id::new("toggle"),
            if on {
                "Пауза"
            } else {
                "Воспроизвести"
            },
            Sense::click(),
        );
        let over = anim(ui.ctx(), Id::new("play-hover"), press.hovered(), 0.15);
        let scale = if press.is_pointer_button_down_on() {
            -1.0
        } else {
            over * 1.35
        };
        glass(&p, play.expand(scale), 21. + scale, over, true);
        icon(
            &p,
            if on { "PauseFill" } else { "PlayFill" },
            play.center() + vec2(if on { 0. } else { 1. }, 0.),
            20. + scale,
            INK,
        );
        if press.clicked() {
            self.control("toggle");
        }
        self.seek_bar(ui, center(pos2(cx, r.bottom() - 16.), width, 24.));
        let end = r.right() - 26.;
        let volume_width = if compact { 65. } else { 90. };
        let volume = center(pos2(end - volume_width * 0.5, mid.y), volume_width, 20.);
        let response = hit(
            ui,
            volume,
            Id::new("volume"),
            "Громкость",
            Sense::click_and_drag(),
        );
        if let Some(point) = response.interact_pointer_pos()
            && (response.clicked() || response.dragged())
        {
            self.change_volume((point.x - volume.left()) / volume.width());
        }
        if response.hovered() {
            let delta = ui.input(|i| i.raw_scroll_delta.y);
            if delta != 0. {
                self.change_volume(self.volume() + 0.025 * delta.signum());
            }
            response.on_hover_text(format!("{} %", (self.volume() * 100.).round()));
        }
        round_fill(
            &p,
            center(volume.center(), volume.width(), 4.),
            2.,
            white(61),
        );
        let value = self.volume();
        let thumb = pos2(volume.left() + value * volume.width(), mid.y);
        round_fill(
            &p,
            rect(volume.left(), mid.y - 2., value * volume.width(), 4.),
            2.,
            white(183),
        );
        round_fill(&p, center(thumb, 14., 14.), 7., white(66));
        round_fill(&p, center(thumb, 10., 10.), 5., WHITE);
        let gap = if compact { 32. } else { 38. };
        for (i, (cmd, symbol, name)) in [
            (
                "mute",
                if value > 0. { "Volume2" } else { "VolumeX" },
                "Звук",
            ),
            ("sound", "SlidersVertical", "Эквалайзер"),
            ("queue", "ListMusic", "Очередь"),
            ("sleep", "Moon", "Таймер сна"),
            ("info", "Info", "О треке"),
            ("lyrics", "Mic2", "Текст песни"),
        ]
        .into_iter()
        .enumerate()
        {
            let button = center(
                pos2(volume.left() - 23. - i as f32 * gap, mid.y),
                gap - 2.,
                34.,
            );
            if small && i >= 3 {
                if i == 3 && tool(ui, button, Id::new("more"), "Ellipsis", "Ещё", false).clicked()
                {
                    self.drawer("more");
                }
                continue;
            }
            let active = self.nav.drawer == cmd
                || cmd == "sleep" && (self.player.at_end || self.player.sleep.is_some());
            if tool(ui, button, Id::new(("footer", cmd)), symbol, name, active).clicked() {
                if cmd == "mute" {
                    self.control(cmd)
                } else {
                    self.drawer(cmd)
                }
            }
        }
    }
}
