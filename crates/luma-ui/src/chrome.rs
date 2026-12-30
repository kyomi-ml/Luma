use crate::{
    Luma, id_of,
    kit::*,
    motion::MotionInput,
    num, rows,
    scene::{self, Scene},
    string,
};
use eframe::egui::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[cfg(test)]
pub(crate) mod tests;

pub const ITEMS: [(&str, &str, &str); 6] = [
    ("home", "Главная", "House"),
    ("browse", "Поиск", "Search"),
    ("library", "Медиатека", "Library"),
    ("likes", "Мне нравится", "Heart"),
    ("history", "История", "History"),
    ("files", "Мои файлы", "FolderOpen"),
];
pub const SECTIONS: [(&str, &str, &str, &str); 9] = [
    (
        "account",
        "Аккаунт",
        "UserRound",
        "яндекс войти профиль приватный yandex login account private",
    ),
    (
        "audio",
        "Звук",
        "Headphones",
        "качество выход наушники устройство громкость headphones volume output quality",
    ),
    (
        "eq",
        "Эквалайзер",
        "SlidersVertical",
        "eq частоты калибровка слух полосы баланс стерео sound preset balance mono stereo bands",
    ),
    (
        "fx",
        "Эффекты",
        "WandSparkles",
        "8d тональность усиление баса нормализация эхо скорость pitch bass echo speed lufs",
    ),
    (
        "play",
        "Воспроизведение",
        "Play",
        "очередь позиция переход тишина пауза автопродолжение свои файлы коллекция каталог playlist play pause queue gapless",
    ),
    (
        "look",
        "Интерфейс",
        "Paintbrush",
        "прозрачность масштаб анимации цвета акцент оформление обои стекло фон темы язык виджеты language themes motion glass wallpaper widgets",
    ),
    (
        "eco",
        "Производительность",
        "Activity",
        "энергия экономия батарея память скорость запуск фоновый eco ram battery",
    ),
    (
        "connect",
        "Интеграции",
        "MonitorSmartphone",
        "пульт телефон discord дискорд windows obs текст виджеты клавиши трей трее автозапуск widgets shortcuts startup",
    ),
    (
        "data",
        "Хранилище",
        "Database",
        "обновления сброс импорт экспорт кеш кэш резервная копия папки офлайн история storage update backup restore data cache",
    ),
];

struct Layout {
    screen: Rect,
    rail: Rect,
    dock: Rect,
    search: Rect,
    body: Rect,
    drawer: Rect,
    tabs: Rect,
    small: bool,
    prefs: bool,
    height: f32,
    gap: f32,
}
impl Layout {
    fn new(screen: Rect, prefs: bool, drawer: bool, stage: bool) -> Self {
        let (w, h) = (screen.width(), screen.height());
        let small = w < 1040. && !prefs;
        let width = if small {
            78.
        } else if w < 960. {
            212.
        } else {
            230.
        };
        let dock = rect(12., h - 100., w - 24., 88.);
        let rail = if stage {
            Rect::NOTHING
        } else {
            rect(12., 12., width, h - 120.)
        };
        let x = if stage { 12. } else { rail.right() + 26. };
        let search = if stage {
            Rect::NOTHING
        } else {
            rect(x + 64., 21., (w - x - 225.).clamp(195., 490.), 34.)
        };
        let overlay = w - x < 760.;
        let panel_width = if drawer {
            (w * 0.27).clamp(326., 395.)
        } else {
            0.
        };
        let drawer = if drawer {
            rect(w - 12. - panel_width, 73., panel_width, dock.top() - 81.)
        } else {
            Rect::NOTHING
        };
        let right = if !overlay && drawer.is_positive() {
            drawer.left() - 16.
        } else {
            w - 22.
        };
        let body = rect(x, 73., right - x, dock.top() - 81.);
        let gap = if h < 705. { 2. } else { 4. };
        let height = if prefs {
            if h < 700. { 32. } else { 37. }
        } else if h < 625. {
            31.
        } else if h < 700. {
            35.
        } else {
            39.
        };
        let y = if prefs {
            if h < 700. { 140. } else { 172. }
        } else {
            72.
        };
        let tabs = if stage {
            Rect::NOTHING
        } else {
            rect(
                rail.left() + 10.,
                y,
                rail.width() - 20.,
                (height + gap) * if prefs { 9. } else { 6. } - gap,
            )
        };
        Self {
            screen,
            rail,
            dock,
            search,
            body,
            drawer,
            tabs,
            small,
            prefs,
            height,
            gap,
        }
    }
    fn tab(&self, n: usize) -> Rect {
        rect(
            self.tabs.left(),
            self.tabs.top() + n as f32 * (self.height + self.gap),
            self.tabs.width(),
            self.height,
        )
    }
}

impl Luma {
    #[cfg(feature = "qa")]
    fn test_layout(&self) -> Layout {
        Layout::new(
            self.context.content_rect(),
            self.nav.page == "settings",
            false,
            false,
        )
    }

    #[cfg(feature = "qa")]
    pub fn test_tab_point(&self, row: f32) -> Pos2 {
        let l = self.test_layout();
        l.tab(0).center() + vec2(0., row * (l.gap + l.height))
    }

    #[cfg(feature = "qa")]
    pub fn test_lens(&self) -> (Option<usize>, f32, bool, bool, bool) {
        let l = self.test_layout();
        let pos = (self.motion.nav.center_y() - l.tab(0).center().y) / (l.gap + l.height);
        (
            self.tab_index(l.prefs),
            pos,
            self.motion.nav.dragging,
            self.motion.nav.active(),
            self.animations(),
        )
    }

    pub fn render(&mut self, ctx: &Context) {
        self.spectrum_visible = false;
        self.art.begin_frame();
        self.appearance_tick(ctx);
        self.tick_save();
        let animation = self.animations();
        let solid = self.settings()["solid"] == true || self.nav.reduced_transparency;
        let eco = self.eco_mode();
        let fabric = animation
            && !self.graphics.software()
            && self.settings()["backgroundMotion"] != false
            && !self.safe_background()
            && !(eco && self.motion.last_input.elapsed() >= Duration::from_secs(4));
        kit_appearance(self, animation, solid);
        let screen = ctx.content_rect();
        let real_width = screen.width() * ctx.zoom_factor();
        let real_height = screen.height() * ctx.zoom_factor();
        let zoom = (num(&self.effective_look()["uiScale"], 100.) as f32 / 100.)
            .clamp(1., 1.5)
            .min(real_width / 810.)
            .min(real_height / 565.)
            .max(0.75);
        if (ctx.zoom_factor() - zoom).abs() > 0.005 {
            ctx.set_zoom_factor(zoom)
        }
        if self.interactive() {
            self.hotkeys(ctx);
            self.tick_player();
            self.tick_views();
        }
        let lay = Layout::new(
            screen,
            self.nav.page == "settings",
            !self.nav.drawer.is_empty(),
            self.nav.stage,
        );
        let (point, active, focused) = ctx.input(|i| {
            // Raw device motion and accessibility snapshots can arrive even
            // while the player is idle. Only actual gestures accelerate it.
            let gesture = i.events.iter().any(|e| {
                matches!(
                    e,
                    Event::PointerButton { .. }
                        | Event::MouseWheel { .. }
                        | Event::Touch { .. }
                        | Event::Key { .. }
                        | Event::Text(_)
                        | Event::Ime(_)
                        | Event::Zoom(_)
                        | Event::Rotate(_)
                )
            });
            (
                i.pointer.hover_pos(),
                gesture || i.pointer.any_down() || i.pointer.delta() != Vec2::ZERO,
                i.focused,
            )
        });
        self.motion.tick(MotionInput {
            active,
            playing: self.player.playing,
            enabled: animation,
            fabric,
            pointer: point.map(|pt| pt.to_vec2() / screen.size()),
            level: self.player.peak,
        });
        let selected = self.tab_index(lay.prefs);
        let target = if self.nav.stage {
            Rect::NOTHING
        } else if self.motion.nav.dragging {
            let y = point.map_or(lay.tabs.center().y, |p| {
                p.y.clamp(
                    lay.tabs.top() + lay.height * 0.5,
                    lay.tabs.bottom() - lay.height * 0.5,
                )
            });
            center(pos2(lay.tabs.center().x, y), lay.tabs.width(), lay.height)
        } else {
            selected.map(|i| lay.tab(i)).unwrap_or(Rect::NOTHING)
        };
        let highlight = self
            .motion
            .nav
            .position(target, lay.prefs, self.motion.dt, animation);
        let loading =
            self.loading || (!self.interactive() && self.storage.failed.is_none()) || !self.ready;
        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            self.background(ui, &lay, highlight, solid);
            self.window_buttons(ui, &lay);
            if loading {
                self.start_view(ui, screen);
                return;
            }
            if self.nav.stage {
                self.stage(ui, lay.body);
            } else {
                self.navigation(ui, &lay, highlight);
                self.header(ui, &lay);
                let body = lay.body;
                let top = body.translate(vec2(self.motion.offset(), 0.));
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt(("body", &self.nav.page, &self.nav.target))
                        .max_rect(top),
                    |ui| {
                        ui.set_clip_rect(body.expand2(vec2(5., 0.)));
                        self.body(ui, top);
                    },
                );
            }
            self.dock(ui, lay.dock);
            if self
                .startup
                .device_pending(self.temp["retrieving"]["devices"].as_u64())
                && self.nav.modal.is_empty()
                && self.notice.is_none()
                && let Some(message) = self.startup.text()
            {
                let r = center(
                    pos2(lay.body.center().x, lay.dock.top() - 32.),
                    width(ui.painter(), message, 13., false) + 44.,
                    36.,
                );
                paint_contour(
                    ui.painter(),
                    r,
                    18.,
                    [Color32::from_gray(31); 2],
                    &[white(49)],
                );
                ui.put(
                    r,
                    Label::new(RichText::new(message).font(font(13., false)).color(WHITE))
                        .halign(Align::Center)
                        .sense(Sense::hover()),
                );
            }
            if lay.drawer.is_positive() {
                self.side_panel(ctx, lay.drawer);
            }
            if !self.nav.modal.is_empty() {
                self.dialog(ctx);
            }
            self.theme_dialog(ctx);
            if let Some((msg, expiry)) = &self.notice {
                if Instant::now() >= *expiry {
                    self.notice = None;
                } else {
                    let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("notice")));
                    let w = (width(&p, msg, 14., false) + 40.).min(screen.width() - 42.);
                    let r = center(pos2(screen.center().x, lay.dock.top() - 34.), w, 41.);
                    shadow(&p, r, 20., 75);
                    paint_contour(&p, r, 20., [Color32::from_gray(31); 2], &[white(49)]);
                    line(&p, r.shrink2(vec2(18., 0.)), msg, 14., false, WHITE);
                }
            }
        });
        if self.nav.visible
            && let Some(delay) = self.motion.delay(
                eco,
                self.player.playing,
                animation
                    && (self.player.playing
                        || fabric
                        || (self.nav.page == "home" && !self.graphics.software())),
                focused,
            )
        {
            crate::motion::repaint_in(ctx, delay);
        }
        if self.loading {
            crate::motion::repaint_in(ctx, Duration::from_millis(32));
        }
        if self.ready {
            self.appearance_painted();
        }
    }
    fn background(&self, ui: &mut Ui, l: &Layout, highlight: Rect, solid: bool) {
        let s = self.effective_look();
        let r = l.screen;
        let p = ui.painter();
        let base = match string(&s["silver"]) {
            "black" => 0.70,
            "silver" => 1.19,
            _ => 1.,
        };
        let scene = Scene {
            viewport: [r.width(), r.height(), self.motion.time, 1.],
            pointer: [
                self.motion.cursor.x,
                self.motion.cursor.y,
                self.motion.presence,
                12. + num(&s["frost"], 50.) as f32 * 0.4,
            ],
            rail: scene::lens(l.rail),
            dock: scene::lens(l.dock),
            tab: scene::lens(highlight),
            search: scene::lens(l.search),
            menu: [0.; 4],
            tone: [
                if solid {
                    0.
                } else {
                    num(&s["glass"], 100.) as f32 / 100.
                },
                base,
                num(&s["grain"], 0.) as f32 / 100.,
                num(&s["shimmer"], 50.) as f32 / 100.,
            ],
            wave: [0.; 4],
        };
        if !self.paint_material(p, r) && !self.graphics.paint(p, r, false, scene) {
            gradient(p, r, 0., Color32::from_gray(31), Color32::from_gray(5))
        }
        self.paint_ambience(p, r);
        if !self.nav.stage {
            panel(p, l.rail, 22.);
        }
        panel(p, l.dock, DOCK_RADIUS);
    }

    pub(crate) fn shortcuts_blocked(&self, ctx: &Context) -> bool {
        !self.nav.modal.is_empty() || self.appearance_dialog_open() || Popup::is_any_open(ctx)
    }

    fn hotkeys(&mut self, ctx: &Context) {
        if self.shortcuts_blocked(ctx) {
            return;
        }
        self.quick_keys(ctx);
        let (search, space, full) = ctx.input(|i| {
            (
                i.modifiers.command && i.key_pressed(Key::K),
                i.key_pressed(Key::Space),
                i.key_pressed(Key::F11),
            )
        });
        if full {
            self.window("toggleFullscreen")
        }
        if search {
            self.nav.stage = false;
            self.nav.search_focus = true;
            self.temp["quick"] = json!(true);
        }
        let overlay = self.temp["quick"] == true || !self.nav.drawer.is_empty() || self.nav.stage;
        let cards = self.nav.page == "discover" && !overlay;
        let dismiss = overlay || (self.nav.fullscreen && !cards && !self.bulk_active());
        if dismiss && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.temp["quick"] == true {
                self.temp["quick"] = json!(false);
                ctx.memory_mut(|m| m.surrender_focus(Id::new("search-text")));
            } else if !self.nav.drawer.is_empty() {
                self.nav.drawer.clear()
            } else if self.nav.stage {
                self.toggle_stage()
            } else {
                self.window("exitFullscreen");
            }
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        let (next, previous, back, forward) = ctx.input_mut(|input| {
            // egui's consume_key allows extra Alt/Shift. Match each event before
            // consuming it so global combinations never run a local shortcut.
            let mut take = |key, pattern| {
                let before = input.events.len();
                input.events.retain(|event| {
                    !matches!(event, Event::Key { key: k, pressed: true, modifiers, .. }
                        if *k == key && modifiers.matches_exact(pattern))
                });
                input.events.len() != before
            };
            (
                take(Key::ArrowRight, Modifiers::CTRL),
                take(Key::ArrowLeft, Modifiers::CTRL),
                take(Key::ArrowLeft, Modifiers::ALT)
                    || input.pointer.button_pressed(PointerButton::Extra1),
                take(Key::ArrowRight, Modifiers::ALT)
                    || input.pointer.button_pressed(PointerButton::Extra2),
            )
        });
        if space && !cards {
            self.control("toggle")
        }
        if next {
            self.control("next")
        }
        if previous {
            self.control("prev")
        }
        if back {
            self.history_go(false)
        }
        if forward {
            self.history_go(true)
        }
    }
    fn start_view(&mut self, ui: &mut Ui, r: Rect) {
        let at = r.center();
        self.avatar(ui.painter(), center(at - vec2(0., 74.), 64., 64.));
        if let Some(message) = self.error.clone() {
            text(
                ui.painter(),
                at,
                Align2::CENTER_CENTER,
                tr("Не удалось открыть медиатеку"),
                19.,
                true,
                WHITE,
            );
            line(
                ui.painter(),
                center(at + vec2(0., 36.), (r.width() - 84.).min(520.), 30.),
                tr(&message),
                13.,
                false,
                MUTED,
            );
            if btn(
                ui,
                center(at + vec2(-86., 87.), 150., 36.),
                Id::new("retry"),
                "RefreshCw",
                "Повторить",
                true,
            )
            .clicked()
            {
                self.load()
            }
            if btn(
                ui,
                center(at + vec2(88., 87.), 177., 36.),
                Id::new("folder"),
                "FolderOpen",
                "Папка профиля",
                false,
            )
            .clicked()
            {
                self.action("showProfileFolder", json!([]));
            }
        } else {
            text(
                ui.painter(),
                at,
                Align2::CENTER_CENTER,
                "Luma",
                32.,
                true,
                WHITE,
            );
            if let Some(message) = self.startup.text() {
                ui.put(
                    center(at + vec2(0., 43.), r.width().min(480.), 30.),
                    Label::new(RichText::new(message).font(font(14., false)).color(MUTED))
                        .halign(Align::Center),
                );
            }
        }
    }
    fn window(&mut self, name: &str) {
        if name == "close" {
            if self.tray() {
                self.fire("window", json!(["tray", self.animations()]))
            } else {
                self.close();
            }
        } else {
            self.action("window", json!([name, self.animations()]))
        }
    }
    fn drag(&mut self, ui: &mut Ui, r: Rect, id: Id) {
        let response = ui.interact(r, id, Sense::click_and_drag());
        if response.double_clicked() {
            self.window("max")
        } else if response.drag_started_by(PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }
    fn window_buttons(&mut self, ui: &mut Ui, l: &Layout) {
        let pos = ui.input(|i| i.pointer.hover_pos());
        let x = if l.small { 31. } else { 36. };
        let group = rect(x - 10., 25., 60., 26.);
        let over = pos.is_some_and(|p| group.expand(3.).contains(p));
        let colors = [
            Color32::from_rgb(255, 95, 87),
            Color32::from_rgb(255, 189, 46),
            Color32::from_rgb(40, 200, 64),
        ];
        for (i, (cmd, name)) in [
            ("close", "Закрыть"),
            ("min", "Свернуть"),
            (
                "max",
                if self.nav.fullscreen {
                    "Выйти из полноэкранного режима"
                } else if ui.input(|i| i.modifiers.alt) {
                    if self.nav.maximized {
                        "Восстановить"
                    } else {
                        "Развернуть"
                    }
                } else {
                    "Во весь экран"
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let at = pos2(x + i as f32 * 20., 38.);
            let id = Id::new(("traffic", i));
            let hit =
                hit(ui, center(at, 20., 26.), id, name, Sense::click()).on_hover_text(tr(name));
            let t = pos
                .map(|p| (1. - p.distance(at) / 52.).clamp(0., 1.))
                .unwrap_or_default();
            let scale = if motion() {
                1. + 0.40 * t * t * (3. - 2. * t)
            } else {
                1.
            };
            let p = ui.painter();
            let opacity = anim(ui.ctx(), id.with("sign"), over, 0.10);
            let d = 6. * scale;
            // The traffic lights grow through fractional radii on pointer
            // approach. A separate stroke would darken the AA fringe twice.
            paint_contour(
                p,
                center(at, 2. * d, 2. * d),
                d,
                [colors[i]; 2],
                &[black(30)],
            );
            let color = black((opacity * 165.) as u8);
            let line = Stroke::new(1.13 * scale, color);
            let q = 2.55 * scale;
            match i {
                0 => {
                    p.line_segment([at - vec2(q, q), at + vec2(q, q)], line);
                    p.line_segment([at - vec2(q, -q), at + vec2(q, -q)], line);
                }
                1 => {
                    p.line_segment([at - vec2(q * 1.25, 0.), at + vec2(q * 1.25, 0.)], line);
                }
                _ => {
                    let alt = ui.input(|i| i.modifiers.alt);
                    if alt {
                        for delta in [vec2(0., q), vec2(q, 0.)] {
                            p.line_segment([at - delta, at + delta], line);
                        }
                    } else {
                        for sign in [-1., 1.] {
                            let a = sign * scale;
                            let (m, k) = if self.nav.fullscreen {
                                (0.65, -3.75)
                            } else {
                                (3., -1.6)
                            };
                            p.add(Shape::convex_polygon(
                                vec![
                                    at + vec2(m, m) * a,
                                    at + vec2(m, k) * a,
                                    at + vec2(k, m) * a,
                                ],
                                color,
                                Stroke::NONE,
                            ));
                        }
                    }
                }
            }
            if hit.clicked() {
                self.window(if cmd == "max" && !ui.input(|i| i.modifiers.alt) {
                    "toggleFullscreen"
                } else {
                    cmd
                })
            }
        }
        let x = group.right();
        if l.small && !self.nav.stage {
            return;
        }
        let end = if self.nav.stage {
            l.screen.right() - 165.
        } else {
            l.rail.right()
        };
        if !self.nav.stage {
            text(
                ui.painter(),
                pos2(x + 16., 38.),
                Align2::LEFT_CENTER,
                "Luma",
                17.,
                true,
                WHITE,
            );
        }
        self.drag(ui, rect(x, 10., end - x, 51.), Id::new("drag-brand"));
    }

    fn header(&mut self, ui: &mut Ui, l: &Layout) {
        let x = l.body.left() + 5.;
        for (n, next) in [false, true].into_iter().enumerate() {
            let r = center(pos2(x + n as f32 * 29., 38.), 28., 32.);
            let enabled = if next {
                !self.nav.future.is_empty()
            } else {
                !self.nav.previous.is_empty()
            };
            let symbol = if next { "ChevronRight" } else { "ChevronLeft" };
            if enabled {
                if tool(
                    ui,
                    r,
                    Id::new(("arrow", next)),
                    symbol,
                    if next { "Вперёд" } else { "Назад" },
                    false,
                )
                .clicked()
                {
                    self.history_go(next);
                }
            } else {
                icon(ui.painter(), symbol, r.center(), 16., white(48));
            }
        }
        let r = l.search;
        glass(ui.painter(), r, 17., 0., false);
        icon(
            ui.painter(),
            "Search",
            r.left_center() + vec2(23., 0.),
            16.,
            WHITE,
        );
        let id = Id::new("search-text");
        let target = r.shrink2(vec2(42., 4.));
        let editor = ui.put(
            target,
            TextEdit::singleline(&mut self.nav.query)
                .id(id)
                .frame(false)
                .vertical_align(Align::Center)
                .hint_text(RichText::new(tr("Поиск музыки")).color(MUTED))
                .font(font(13., false))
                .text_color(WHITE),
        );
        if self.nav.search_focus {
            editor.request_focus();
            self.nav.search_focus = false;
        }
        if editor.gained_focus() || editor.clicked() {
            self.temp["quick"] = json!(true);
        }
        if editor.changed() {
            self.quick_changed();
            self.nav.requested = Some(Instant::now() + Duration::from_millis(210));
            self.temp["quick"] = json!(true);
        }
        if editor.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.quick_submit();
        }
        if self.nav.query.is_empty() {
            let hint = center(r.right_center() - vec2(33., 0.), 39., 20.);
            ui.painter().rect_filled(hint, 7., white(11));
            text(
                ui.painter(),
                hint.center(),
                Align2::CENTER_CENTER,
                "Ctrl K",
                11.,
                false,
                WHITE,
            );
        } else if tool(
            ui,
            center(r.right_center() - vec2(17., 0.), 24., 24.),
            Id::new("clear-search"),
            "X",
            "Очистить",
            false,
        )
        .clicked()
        {
            self.nav.query.clear();
            self.nav.search_focus = true;
            self.run_search();
        }
        let edge = l.screen.right() - 39.;
        self.drag(
            ui,
            rect(r.right() + 5., 7., edge - r.right() - 74., 54.),
            Id::new("drag"),
        );
        if tool(
            ui,
            center(pos2(edge - 46., 38.), 34., 34.),
            Id::new("focus"),
            "ScanLine",
            "Качество и дубли",
            self.nav.page == "tools" && self.nav.target == "quality",
        )
        .clicked()
        {
            self.open_quality_tools();
        }
        if tool(
            ui,
            center(pos2(edge, 38.), 34., 34.),
            Id::new("history"),
            "History",
            "Статистика",
            self.nav.page == "stats",
        )
        .clicked()
        {
            self.navigate("stats")
        }
        if self.temp["quick"] == true {
            self.quick_search(ui.ctx(), r, editor.has_focus());
        }
    }
    fn prefs_rows(&self) -> Vec<(&'static str, &'static str, &'static str)> {
        let term = self.nav.search_settings.trim().to_lowercase();
        SECTIONS
            .iter()
            .filter(|(_, name, _, terms)| {
                term.is_empty() || terms.contains(&term) || tr(name).to_lowercase().contains(&term)
            })
            .map(|&(k, n, i, _)| (k, n, i))
            .collect()
    }
    fn tab_index(&self, prefs: bool) -> Option<usize> {
        if prefs {
            self.prefs_rows()
                .iter()
                .position(|(key, ..)| *key == self.nav.prefs)
        } else {
            let target = match self.nav.page.as_str() {
                "search" | "artist" | "album" | "chart" => "browse",
                "smart" | "stats" | "tools" | "shared" => "library",
                other => other,
            };
            ITEMS.iter().position(|(key, ..)| *key == target)
        }
    }
    fn navigation(&mut self, ui: &mut Ui, l: &Layout, highlight: Rect) {
        let rail = l.rail;
        let prefs = l.prefs;
        let items = if prefs {
            let compact = l.screen.height() < 700.;
            let back = rect(
                rail.left() + 10.,
                if compact { 58. } else { 72. },
                rail.width() - 20.,
                if compact { 30. } else { 37. },
            );
            let return_action = hit(ui, back, Id::new("return"), "В плеер", Sense::click());
            if return_action.hovered() {
                ui.painter().rect_filled(back, 11., white(12));
            }
            icon(
                ui.painter(),
                "ArrowLeft",
                back.left_center() + vec2(21., 0.),
                16.,
                MUTED,
            );
            text(
                ui.painter(),
                back.left_center() + vec2(40., 0.),
                Align2::LEFT_CENTER,
                tr("В плеер"),
                14.,
                false,
                MUTED,
            );
            if return_action.clicked() {
                if self.nav.previous.is_empty() {
                    self.navigate("home")
                } else {
                    self.history_go(false)
                }
            }
            let search = rect(
                rail.left() + 16.,
                l.tabs.top() - 47.,
                rail.width() - 32.,
                35.,
            );
            paint_contour(ui.painter(), search, 12., [white(9); 2], &[white(30)]);
            ui.put(
                search.shrink2(vec2(12., 3.)),
                TextEdit::singleline(&mut self.nav.search_settings)
                    .id(Id::new("filter-settings"))
                    .frame(false)
                    .vertical_align(Align::Center)
                    .font(font(13., false))
                    .hint_text(tr("Поиск настроек")),
            );
            self.prefs_rows()
        } else {
            ITEMS.to_vec()
        };
        let p = ui.painter().clone();
        if items.is_empty() {
            label(
                &p,
                l.tab(0).shrink2(vec2(10., 0.)),
                "Ничего не найдено",
                13.,
                false,
                MUTED,
            );
        }
        if highlight.is_positive() {
            lens(&p, highlight);
        }
        let mut target = None;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        for (i, &(key, name, symbol)) in items.iter().enumerate() {
            let r = l.tab(i);
            let id = Id::new(("navigation", prefs, key));
            let resp = hit(ui, r, id, name, Sense::click_and_drag());
            let over = anim(ui.ctx(), id.with("over"), resp.hovered(), 0.13);
            let active = self.tab_index(prefs) == Some(i);
            let bright = anim(ui.ctx(), id.with("current"), active, 0.12);
            if !active && over > 0. && !self.motion.nav.dragging {
                round_fill(&p, r, r.height() * 0.5, white((12. * over) as u8));
            }
            let x = if l.small {
                r.center().x
            } else {
                r.left() + 21.
            };
            let color = Color32::from_gray(if prefs { 188 } else { 202 })
                .lerp_to_gamma(WHITE, (bright + over * 0.68).min(1.));
            icon(&p, symbol, pos2(x, r.center().y), 16., color);
            if l.small {
                resp.clone().on_hover_text(tr(name));
            } else {
                label(
                    &p,
                    rect(x + 20., r.top(), r.right() - x - 26., r.height()),
                    name,
                    if prefs { 13. } else { 14. },
                    active,
                    color,
                );
            }
            if resp.clicked() {
                target = Some(i);
            }
            if resp.drag_started() {
                self.motion.nav.dragging = true;
                self.motion.nav.drag = Some((r.center().y, i));
            }
            if resp.drag_stopped() {
                self.motion.nav.dragging = false;
                self.motion.nav.drag = None;
                if let Some(pos) = pointer
                    && l.tabs.expand(10.).contains(pos)
                {
                    target = Some(
                        (((pos.y - l.tabs.top()) / (l.height + l.gap)) as usize)
                            .min(items.len() - 1),
                    );
                }
            }
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.motion.nav.dragging = false;
        }
        if let Some(i) = target {
            let key = items[i].0;
            if prefs {
                if self.nav.prefs != key {
                    self.motion
                        .change_page(if self.tab_index(true).is_none_or(|old| i > old) {
                            1.
                        } else {
                            -1.
                        });
                    self.nav.prefs = key.into();

                    self.settings_entry();
                }
            } else {
                self.navigate(key);
            }
        }
        if prefs {
            return;
        }
        let width = l.tabs.width();
        let base = rail.bottom();
        let top = l.tabs.bottom() + 12.;
        let left = l.tabs.left();
        for y in [top, base - 67.] {
            p.line_segment(
                [pos2(left, y), pos2(left + width, y)],
                Stroke::new(1.0_f32, white(27)),
            );
        }
        let row = rect(left, top + 9., width, 35.);
        if !l.small {
            label(
                &p,
                row.shrink2(vec2(11., 0.)),
                "Плейлисты",
                12.,
                true,
                QUIET,
            );
        }
        let at = if l.small {
            row.center()
        } else {
            row.right_center() - vec2(18., 0.)
        };
        if tool(
            ui,
            center(at, 32., 32.),
            Id::new("playlist-add"),
            "Plus",
            "Создать плейлист",
            false,
        )
        .clicked()
        {
            self.new_playlist();
        }
        let area = rect(left, row.bottom(), width, base - 125. - row.bottom());
        if area.height() >= 38. {
            ui.scope_builder(UiBuilder::new().id_salt("saved").max_rect(area), |ui| {
                ui.set_clip_rect(area);
                let count = rows(&self.data["lists"]).len();
                if count == 0 {
                    if !l.small {
                        let r = rect(area.left(), area.top(), area.width(), 34.);
                        let create = hit(
                            ui,
                            r,
                            Id::new("list-first"),
                            "Создать плейлист",
                            Sense::click(),
                        );
                        let color = if create.hovered() { WHITE } else { MUTED };
                        icon(
                            ui.painter(),
                            "Plus",
                            r.left_center() + vec2(20., 0.),
                            15.,
                            color,
                        );
                        text(
                            ui.painter(),
                            r.left_center() + vec2(39., 0.),
                            Align2::LEFT_CENTER,
                            tr("Создать плейлист"),
                            13.,
                            false,
                            color,
                        );
                        if create.clicked() {
                            self.new_playlist();
                        }
                    }
                    return;
                }
                ui.spacing_mut().item_spacing.y = 2.;
                if self.temp["sidebarLists"].is_null()
                    || self.temp["sidebarListRevision"] != self.temp["listsRevision"]
                {
                    let mut order: Vec<usize> = (0..count).collect();
                    order.sort_by_key(|&i| self.data["lists"][i]["pinned"] != true);
                    self.temp["sidebarLists"] = json!(order);
                    self.temp["sidebarListRevision"] = self.temp["listsRevision"].clone();
                }
                ScrollArea::vertical()
                    .id_salt("shortcuts")
                    .auto_shrink([false, false])
                    .show_rows(ui, 38., count, |ui, range| {
                        for i in range {
                            let i =
                                self.temp["sidebarLists"][i].as_u64().unwrap_or(i as u64) as usize;
                            let list = &self.data["lists"][i];
                            let k = id_of(list);
                            let title = string(&list["title"]).to_string();
                            let cover = if list["cover"].is_string() {
                                list["cover"].clone()
                            } else {
                                list["tracks"][0]["cover"].clone()
                            };
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 38.),
                                Sense::hover(),
                            );
                            let response = raw_hit(
                                ui,
                                r,
                                Id::new(("playlist-short", &k)),
                                &title,
                                Sense::click(),
                            );
                            if response.hovered()
                                || (self.nav.page == "list" && self.nav.target == k)
                            {
                                ui.painter().rect_filled(r, 10., white(15));
                            }
                            let x = if l.small {
                                r.center().x
                            } else {
                                r.left() + 26.
                            };
                            self.cover_path(
                                ui.painter(),
                                center(pos2(x, r.center().y), 29., 29.),
                                string(&cover),
                                7.,
                            );
                            if !l.small {
                                line(
                                    ui.painter(),
                                    rect(x + 23., r.top(), r.right() - x - 28., r.height()),
                                    &title,
                                    14.,
                                    false,
                                    MUTED,
                                );
                            }
                            if response.clicked() {
                                self.go("list", &k);
                            }
                            if response.secondary_clicked() {
                                self.playlist_editor_for(&k);
                            }
                        }
                    });
            });
        }
        let prefs = rect(left, base - 117., width, 39.);
        let resp = hit(ui, prefs, Id::new("prefs"), "Настройки", Sense::click());
        if resp.hovered() {
            p.rect_filled(prefs, 18., white(12));
        }
        let x = if l.small {
            prefs.center().x
        } else {
            prefs.left() + 22.
        };
        icon(&p, "Settings2", pos2(x, prefs.center().y), 16., WHITE);
        if !l.small {
            text(
                &p,
                pos2(x + 20., prefs.center().y),
                Align2::LEFT_CENTER,
                tr("Настройки"),
                14.,
                false,
                WHITE,
            );
        }
        if resp.clicked() {
            self.navigate("settings");
        }
        let area = rect(left, base - 62., width, 52.);
        let profile = &self.profile;
        let account = &self.remote["account"];
        let name = [
            &profile["current"]["name"],
            &profile["name"],
            &account["name"],
            &account["displayName"],
        ]
        .into_iter()
        .find_map(Value::as_str)
        .unwrap_or(tr("Локальный профиль"))
        .to_owned();
        let provider = if account.is_null() {
            "Локальный профиль"
        } else {
            "Яндекс Музыка"
        };
        let resp = hit(
            ui,
            area,
            Id::new("profile"),
            "Сменить профиль",
            Sense::click(),
        );
        if resp.hovered() {
            p.rect_filled(area, 15., white(11));
        }
        self.avatar(
            &p,
            center(
                pos2(
                    if l.small {
                        area.center().x
                    } else {
                        area.left() + 28.
                    },
                    area.center().y,
                ),
                38.,
                38.,
            ),
        );
        if !l.small {
            let x = area.left() + 57.;
            line(
                &p,
                rect(x, area.top() + 8., width - 83., 18.),
                &name,
                13.5,
                true,
                WHITE,
            );
            label(
                &p,
                rect(x, area.top() + 27., width - 83., 17.),
                provider,
                11.5,
                false,
                MUTED,
            );
            icon(
                &p,
                "ChevronRight",
                area.right_center() - vec2(19., 0.),
                16.,
                MUTED,
            );
        }
        if resp.clicked() {
            self.nav.prefs = "account".into();
            self.navigate("settings");
        }
    }
}
fn kit_appearance(app: &Luma, motion: bool, solid: bool) {
    appearance(app.settings()["language"] == "en", motion, solid)
}
