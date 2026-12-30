use crate::{Luma, kit::*, string};
use eframe::egui::accesskit::{Action, ActionData};
use eframe::egui::*;
use serde_json::Value;

/// Values exposed to assistive technology are seconds or percentage points.
struct DockSlider {
    response: Response,
    current: f64,
    max: f64,
    step: f64,
}

impl DockSlider {
    fn adjustment(&self) -> Option<f64> {
        let response = &self.response;
        if !response.enabled() || self.max <= 0. {
            return None;
        }
        let focused = response.has_focus();
        let mut arrow = false;
        let mut value = self.current;
        response.ctx.input_mut(|input| {
            if focused {
                input.events.retain(|event| {
                    let Event::Key {
                        key,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                        ..
                    } = event
                    else {
                        return true;
                    };
                    match key {
                        Key::ArrowUp | Key::ArrowRight => value += self.step,
                        Key::ArrowDown | Key::ArrowLeft => value -= self.step,
                        _ => return true,
                    }
                    arrow = true;
                    false
                });
            }
            input.consume_accesskit_action_requests(response.id, |request| {
                match (&request.action, &request.data) {
                    (Action::Increment, _) => value += self.step,
                    (Action::Decrement, _) => value -= self.step,
                    (Action::SetValue, Some(ActionData::NumericValue(n))) if n.is_finite() => {
                        value = *n;
                    }
                    _ => return false,
                }
                true
            });
        });
        if arrow {
            // egui queues spatial navigation before the widget sees the key,
            // including the very first frame after Tab.
            response
                .ctx
                .memory_mut(|m| m.move_focus(FocusDirection::None));
        }
        if value == self.current {
            return None;
        }
        let value = value.clamp(0., self.max);
        (value != self.current).then_some(value)
    }

    fn finish(mut self, name: &str, value: f64, text: impl FnOnce() -> String) -> Response {
        if self.current != value {
            self.response.mark_changed();
        }
        let response = self.response;
        let enabled = response.enabled() && self.max > 0.;
        response.widget_info(|| WidgetInfo::slider(enabled, value, tr(name)));
        response.ctx.accesskit_node_builder(response.id, |node| {
            node.remove_action(Action::Click);
            node.set_value(text());
            node.set_min_numeric_value(0.);
            node.set_max_numeric_value(self.max);
            node.set_numeric_value_step(self.step);
            if enabled {
                node.add_action(Action::SetValue);
                if value < self.max {
                    node.add_action(Action::Increment);
                }
                if value > 0. {
                    node.add_action(Action::Decrement);
                }
            }
        });
        response
    }
}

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
        let length = self.player.duration.max(0.);
        let slider = DockSlider {
            response: focusable_hit(ui, r, Id::new("seek"), Sense::click_and_drag()),
            current: self.player.elapsed,
            max: length,
            step: 5.,
        };
        let resp = &slider.response;
        let mut preview = None;
        if length > 0. {
            if let Some(pointer) = resp.interact_pointer_pos()
                && (resp.clicked() || resp.dragged() || resp.drag_stopped())
            {
                let at = length * f64::from(((pointer.x - r.left()) / r.width()).clamp(0., 1.));
                if resp.dragged() {
                    preview = Some(at);
                } else {
                    self.position(at);
                }
            } else if let Some(at) = slider.adjustment() {
                self.position(at);
            }
        }
        let current = preview.unwrap_or(self.player.elapsed);
        let fraction = if length > 0. {
            (current / length).clamp(0., 1.) as f32
        } else {
            0.
        };
        let resp = slider.finish("Позиция воспроизведения", current, || clock(current));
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
        let percent = |v: f32| f64::from((v * 10_000.).round()) / 100.;
        let slider = DockSlider {
            response: focusable_hit(ui, volume, Id::new("volume"), Sense::click_and_drag()),
            current: percent(self.volume()),
            max: 100.,
            step: 2.5,
        };
        let response = &slider.response;
        if let Some(point) = response.interact_pointer_pos()
            && (response.clicked() || response.dragged())
        {
            self.change_volume((point.x - volume.left()) / volume.width());
        } else if let Some(level) = slider.adjustment() {
            self.change_volume((level / 100.) as f32);
        }
        if response.hovered() {
            let delta = ui.input(|i| i.raw_scroll_delta.y);
            if delta != 0. {
                self.change_volume(self.volume() + 0.025 * delta.signum());
            }
        }
        let value = self.volume();
        let level = percent(value);
        let response = slider.finish("Громкость", level, || format!("{level} %"));
        if response.hovered() {
            response.on_hover_text(format!("{} %", level.round()));
        }
        round_fill(
            &p,
            center(volume.center(), volume.width(), 4.),
            2.,
            white(61),
        );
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

#[cfg(test)]
mod accessibility_tests {
    use super::*;
    use accesskit::{Action, ActionData, ActionRequest, Role, TreeUpdate};
    use serde_json::json;

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn frame(app: &mut Luma, event: Event) -> TreeUpdate {
        app.context
            .clone()
            .run(
                RawInput {
                    events: vec![event],
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        app.dock(ui, rect(10., 10., 1200., 88.));
                    });
                },
            )
            .platform_output
            .accesskit_update
            .unwrap()
    }

    #[test]
    fn tab_reaches_both_sliders_and_arrows_update_the_engine_and_tree() {
        let ctx = Context::default();
        let mut app = Luma::with_context(ctx.clone(), crate::Graphics::default());
        appearance(true, false, false);
        ctx.enable_accesskit();
        app.player.active = json!({"id":"fixture"});
        app.player.duration = 90.;
        app.player.elapsed = 10.;
        app.player.started = true;
        app.data["volume"] = json!(0.5);
        ctx.memory_mut(|m| m.request_focus(Id::new("toggle")));

        let seek = frame(&mut app, key(Key::Tab));
        assert_eq!(seek.focus.0, Id::new("seek").value());
        let moved = frame(&mut app, key(Key::ArrowRight));
        assert_eq!(moved.focus, seek.focus);
        let (_, node) = moved
            .nodes
            .iter()
            .find(|(id, _)| *id == moved.focus)
            .unwrap();
        assert_eq!(node.role(), Role::Slider);
        assert_eq!(node.label(), Some("Playback position"));
        assert_eq!(node.numeric_value(), Some(15.));
        assert_eq!(node.max_numeric_value(), Some(90.));
        assert!(
            app.requests()
                .iter()
                .any(|r| r.name == "seek" && r.args == json!([15.]))
        );

        let volume = frame(&mut app, key(Key::Tab));
        assert_eq!(volume.focus.0, Id::new("volume").value());
        let up = frame(&mut app, key(Key::ArrowUp));
        assert_eq!(up.focus, volume.focus);
        let (_, node) = up.nodes.iter().find(|(id, _)| *id == up.focus).unwrap();
        assert_eq!(node.role(), Role::Slider);
        assert_eq!(node.label(), Some("Volume"));
        assert_eq!(node.numeric_value(), Some(52.5));
        assert_eq!(node.max_numeric_value(), Some(100.));
        assert_eq!(app.volume(), 0.525);
        assert!(
            app.requests()
                .iter()
                .any(|r| r.name == "volume" && r.args[0] == app.data["volume"])
        );
        frame(&mut app, key(Key::ArrowLeft));
        assert_eq!(app.volume(), 0.5);
        assert!(node.supports_action(Action::SetValue));
        frame(
            &mut app,
            Event::AccessKitActionRequest(ActionRequest {
                target: volume.focus,
                action: Action::SetValue,
                data: Some(ActionData::NumericValue(-1.)),
            }),
        );
        assert_eq!(app.volume(), 0.);
        assert_eq!(app.data["beforeMute"], 0.5);
        appearance(false, true, false);
    }
}
