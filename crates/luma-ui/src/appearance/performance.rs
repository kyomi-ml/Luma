use super::{
    recorder::{self, PERIOD, Recorder},
    *,
};

#[derive(Default)]
enum Capture {
    #[default]
    Idle,
    Recording(Box<Recorder>),
    Finishing,
    Ready(Value),
}
#[derive(Default)]
pub(super) struct Performance {
    opened: Option<Instant>,
    startup: Value,
    next_hint: Option<Instant>,
    awake: Option<bool>,
    preview_until: Option<Instant>,
    memory: Value,
    reading: bool,
    capture: Capture,
    saving: bool,
    status: String,
}
impl Performance {
    fn total(&self) -> f64 {
        num(&self.startup["interactive"], 0.)
            + self
                .opened
                .map_or(0., |at| at.elapsed().as_secs_f64() * 1000.)
    }
}
impl Luma {
    pub(super) fn init_performance(&mut self) {
        let raw = &self.temp["startupMs"];
        let total = num(
            &raw["total"],
            num(&raw["profile"], 0.) + num(&raw["library"], 0.) + num(&raw["storage"], 0.),
        );
        let p = &mut self.appearance.performance;
        p.opened = Some(Instant::now());
        p.startup = json!({"profile":raw["profile"],"library":raw["library"],"storage":total,"interactive":total});
    }
    pub(crate) fn appearance_painted(&mut self) {
        if !self.ready || !self.nav.visible {
            return;
        }
        let p = &mut self.appearance.performance;
        if p.startup["firstFrame"].is_null() && p.opened.is_some() {
            p.startup["firstFrame"] = json!(p.total());
            p.opened = None;
        }
    }

    pub fn recording(&self) -> bool {
        self.ready
            && self.nav.visible
            && matches!(self.appearance.performance.capture, Capture::Recording(_))
    }
    pub fn input_delay(&mut self, ms: f64) {
        if self.nav.visible
            && let Capture::Recording(r) = &mut self.appearance.performance.capture
        {
            r.input(ms);
        }
    }

    pub(super) fn tick_performance(&mut self, ctx: &Context) {
        let now = Instant::now();
        if let Capture::Recording(session) = &mut self.appearance.performance.capture {
            let deadline = session.started + PERIOD;
            if now >= deadline {
                self.finish_capture(deadline);
            } else if self.nav.visible {
                let menu = !self.nav.modal.is_empty()
                    || !self.nav.drawer.is_empty()
                    || self.appearance.theme.preview.is_some()
                    || Popup::is_any_open(ctx);
                session.frame(now, ctx.cumulative_frame_nr(), recorder::kind(ctx, menu));
                ctx.request_repaint();
            } else {
                session.suspend();
                crate::motion::repaint_in(ctx, deadline - now);
            }
        }
        let enabled =
            self.settings()["batterySaver"] == true || self.settings()["fullscreenSaver"] == true;
        let permanent = recorder::reason(self.settings(), &self.remote["resource"], false);
        let eco_page = self.nav.page == "settings" && self.nav.prefs == "eco";
        let p = &mut self.appearance.performance;
        if !permanent.is_empty() || !eco_page || p.preview_until.is_some_and(|at| at <= now) {
            p.preview_until = None;
        }
        if let Some(deadline) = p.preview_until {
            crate::motion::repaint_in(ctx, deadline.saturating_duration_since(now));
        }
        if !enabled || !self.nav.visible {
            p.next_hint = None;
            p.awake = None;
            if !enabled && !self.remote["resource"].is_null() {
                self.remote["resource"] = Value::Null;
            }
            return;
        }
        let focused = ctx.input(|i| i.focused);
        if p.awake.replace(focused).is_some_and(|old| old != focused) {
            p.next_hint = Some(now + Duration::from_millis(150));
        }
        if p.next_hint.is_none_or(|t| t <= now) && self.temp["retrieving"]["resource"].is_null() {
            p.next_hint = Some(now + Duration::from_secs(10));
            crate::motion::repaint_in(ctx, Duration::from_secs(10));
            self.fetch("resourceHint", json!([]), "resource");
        } else if let Some(next) = p.next_hint.filter(|&t| t > now) {
            crate::motion::repaint_in(ctx, next - now);
        }
    }
    fn saving_reason(&self) -> &'static str {
        recorder::reason(
            self.settings(),
            &self.remote["resource"],
            self.appearance
                .performance
                .preview_until
                .is_some_and(|at| at > Instant::now()),
        )
    }
    pub(crate) fn eco_mode(&self) -> bool {
        !self.saving_reason().is_empty()
    }

    fn sample_memory(&mut self, finishing: Option<Value>) {
        if finishing.is_none() {
            self.appearance.performance.reading = true;
        }
        let textures = self
            .context
            .tex_manager()
            .read()
            .allocated()
            .map(|(_, m)| m.bytes_used())
            .sum::<usize>();
        let background = self.appearance.material.bytes();
        self.call("appearance.memory", json!([]), move |app, result| {
            let p = &mut app.appearance.performance;
            let mut raw = result
                .ok()
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
            raw["textureBytes"] = json!(textures);
            raw["backgroundBytes"] = json!(background);
            let data = recorder::memory(&raw);
            if let Some(mut report) = finishing {
                if matches!(p.capture, Capture::Finishing) {
                    report["memory"] = data.clone();
                    p.capture = Capture::Ready(report);
                }
            } else {
                p.reading = false;
            }
            p.memory = data;
        });
    }
    fn start_capture(&mut self) {
        if !matches!(self.appearance.performance.capture, Capture::Idle) {
            return;
        }
        let r = Recorder::new(
            Instant::now(),
            self.art.stats(),
            &self.settings()["performanceReference"],
        );
        self.appearance.performance.capture = Capture::Recording(Box::new(r));
        self.appearance.performance.status.clear();
        self.context.request_repaint();
    }
    fn finish_capture(&mut self, now: Instant) {
        let p = &mut self.appearance.performance;
        if !matches!(p.capture, Capture::Recording(_)) {
            return;
        }
        if let Capture::Recording(r) = std::mem::replace(&mut p.capture, Capture::Finishing) {
            let report = r.finish(now, &self.art.stats(), &p.startup);
            self.sample_memory(Some(report));
        }
    }

    pub(crate) fn performance_view(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 9.;
        self.preference(ui, "eco", say("Экономичный режим", "Power saving"), false);
        caption(
            ui,
            say(
                "Фон обновляется реже, видео останавливается. Через четыре секунды без действий движение фона замирает. Звук и управление остаются прежними.",
                "The background updates less often and stops after four idle seconds. Background video pauses. Audio and controls stay the same.",
            ),
        );
        match self.saving_reason() {
            "manual" => caption(ui, say("Экономия включена", "Power saving on")),
            "battery" => caption(ui, say("Экономия от батареи", "Saving power on battery")),
            "fullscreen" => caption(
                ui,
                say(
                    "Экономия при полноэкранном приложении",
                    "Saving power for a full-screen app",
                ),
            ),
            "preview" => {
                if action(ui, say("Завершить просмотр", "Stop preview")) {
                    self.appearance.performance.preview_until = None;
                }
            }
            _ => {
                if action(ui, say("Попробовать на 10 секунд", "Try for 10 seconds"))
                {
                    self.appearance.performance.preview_until =
                        Some(Instant::now() + Duration::from_secs(10));
                    self.context.request_repaint();
                }
            }
        }
        body(
            ui,
            "automatic",
            say("Автоматическая экономия", "Automatic power saving"),
            |ui| {
                self.preference(
                    ui,
                    "batterySaver",
                    say("При работе от батареи", "On battery power"),
                    false,
                );
                self.preference(
                    ui,
                    "fullscreenSaver",
                    say(
                        "Когда другое приложение открыто на весь экран",
                        "When another app is full-screen",
                    ),
                    false,
                );
                if self.temp["errors"]["resource"].is_string() {
                    caption(
                        ui,
                        say(
                            "Состояние Windows временно недоступно.",
                            "Windows power status is unavailable.",
                        ),
                    );
                }
                caption(
                    ui,
                    say(
                        "Проверяем только питание и наличие полноэкранного окна. Названия приложений не сохраняются.",
                        "Luma checks only the power state and whether a full-screen window is open. It does not record app names.",
                    ),
                );
            },
        );
        body(
            ui,
            "startup-times",
            say("Время запуска", "Startup time"),
            |ui| self.startup_table(ui),
        );
        body(
            ui,
            "ram",
            say("Оперативная память", "Memory usage"),
            |ui| self.memory_table(ui),
        );
        body(
            ui,
            "capture",
            say("Кадры и задержка ввода", "Frames and input delay"),
            |ui| self.capture_table(ui),
        );
    }

    fn startup_table(&mut self, ui: &mut Ui) {
        let p = &self.appearance.performance;
        let now = recorder::startup(&p.startup);
        if now.is_null() {
            caption(
                ui,
                say(
                    "Замер запуска недоступен.",
                    "Startup measurement unavailable.",
                ),
            );
            return;
        }
        let reference = recorder::startup(&self.settings()["performanceReference"]);
        let labels = [
            ("profile", say("Открытие профиля", "Open profile")),
            ("library", say("Подключение медиатеки", "Mount library")),
            ("storage", say("Хранилище целиком", "Total storage time")),
            ("interactive", say("Готовность ввода", "Input ready")),
            ("firstFrame", say("Первый кадр ≈", "First frame ≈")),
        ];
        values(
            ui,
            [
                say("Этап · мс", "Stage · ms"),
                say("Сейчас", "Now"),
                say("Образец", "Saved"),
            ],
            &labels,
            &now,
            &reference,
        );
        caption(
            ui,
            say(
                "Отсчёт начинается с открытия профиля. Сохраните результат холодного запуска и откройте тот же профиль повторно для сравнения.",
                "Timings start when Luma opens the profile. Save a cold start and reopen the same profile to compare.",
            ),
        );
        ui.horizontal_wrapped(|ui| {
            let label = if reference.is_null() {
                say("Запомнить запуск", "Save baseline")
            } else {
                say("Обновить образец", "Replace baseline")
            };
            if action(ui, label) {
                self.set("performanceReference", now);
            }
            if !reference.is_null() && action(ui, say("Забыть", "Clear")) {
                self.set("performanceReference", Value::Null);
            }
        });
    }

    fn memory_table(&mut self, ui: &mut Ui) {
        let p = &self.appearance.performance;
        if p.memory.is_null() || p.reading {
            if !p.reading {
                self.sample_memory(None);
            }
            caption(ui, say("Измеряю…", "Measuring…"));
            return;
        }
        let covers = self.art.stats();
        let data = &p.memory;
        let labels = [
            (
                "privateWorkingSetBytes",
                say("Частная память в ОЗУ", "Private working set"),
            ),
            (
                "workingSetBytes",
                say("Весь рабочий набор", "Total working set"),
            ),
            (
                "peakWorkingSetBytes",
                say("Пик рабочего набора", "Peak working set"),
            ),
            (
                "privateBytes",
                say("Выделенная частная память", "Private commit"),
            ),
            ("textureBytes", say("Все текстуры ≈", "All textures ≈")),
            ("backgroundBytes", say("Обои ≈", "Background ≈")),
        ];
        for (key, label) in labels {
            pair(ui, label, &bytes(&data[key]));
        }
        pair(
            ui,
            say("Обложки ≈", "Covers ≈"),
            &bytes(&covers["retainedBytes"]),
        );
        caption(
            ui,
            &format!(
                "{} · {}     {} · {}",
                say("Обложек в памяти", "Covers in memory"),
                covers["retainedCount"],
                say("Мягкий лимит", "Soft limit"),
                bytes(&covers["limitBytes"])
            ),
        );
        caption(
            ui,
            say(
                "Счётчики Windows относятся к процессу Luma. Обложки и обои входят в оценку текстур. Эти значения нельзя складывать. Прочерк означает, что измерение недоступно.",
                "Windows counters refer to the Luma process. The texture estimate includes covers and backgrounds. Values overlap. A dash means unavailable.",
            ),
        );
        if action(ui, say("Измерить снова", "Measure again")) {
            self.sample_memory(None);
        }
    }
    fn capture_table(&mut self, ui: &mut Ui) {
        let performance = &self.appearance.performance;
        match &performance.capture {
            Capture::Idle => {
                caption(
                    ui,
                    say(
                        "Начните замер и повторите действие, при котором изображение дёргается. Вернитесь сюда в течение минуты или дождитесь автоматической остановки.",
                        "Start recording and repeat the action that stutters. Come back here within a minute or let the recording stop automatically.",
                    ),
                );
                caption(
                    ui,
                    say(
                        "Только интервалы кадров, задержка ввода, память и время запуска. Всё остаётся на устройстве.",
                        "Only frame intervals, input delay, memory and startup timings. Everything stays on this device.",
                    ),
                );
                if action(ui, say("Начать замер", "Start recording")) {
                    self.start_capture();
                }
            }
            Capture::Recording(r) => {
                caption(
                    ui,
                    &format!(
                        "{} · {} / 60 {}",
                        say(
                            "Записываю кадры и задержку ввода",
                            "Measuring frames and input delay"
                        ),
                        r.started.elapsed().as_secs().min(60),
                        say("с", "s")
                    ),
                );
                if action(ui, say("Завершить замер", "Stop recording")) {
                    self.finish_capture(Instant::now());
                }
            }
            Capture::Finishing => caption(ui, say("Готовлю отчёт…", "Preparing report…")),
            Capture::Ready(data) => {
                let frames = &data["framesMs"];
                let input = &data["inputMs"];
                let labels = [
                    ("p50", say("Медиана", "Median")),
                    ("p95", "p95"),
                    ("p99", "p99"),
                    ("max", say("Максимум", "Maximum")),
                    ("count", say("Измерений", "Samples")),
                ];
                values(
                    ui,
                    [
                        say("Метрика · мс", "Metric · ms"),
                        say("Кадры", "Frames"),
                        say("Ввод", "Input"),
                    ],
                    &labels,
                    frames,
                    input,
                );
                caption(
                    ui,
                    say(
                        "Время ввода измеряется от поступления сообщения в очередь Windows до начала обработки в Luma.",
                        "Input timing runs from the Windows message queue timestamp to the start of handling in Luma.",
                    ),
                );
                let mut worst: Vec<_> = recorder::ACTIONS
                    .iter()
                    .filter_map(|&key| data["worstMs"][key].as_f64().map(|n| (key, n)))
                    .collect();
                worst.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
                if !worst.is_empty() {
                    heading(
                        ui,
                        say(
                            "Самый длинный кадр после действия · мс",
                            "Longest frame by action · ms",
                        ),
                    );
                }
                for (key, n) in worst {
                    let label = match key {
                        "navigation" => say("Навигация", "Navigation"),
                        "window" => say("Окно", "Window"),
                        "menu" => say("Меню", "Menu"),
                        "scroll" => say("Прокрутка", "Scroll"),
                        "keyboard" => say("Клавиши", "Keyboard"),
                        "seek" => say("Перемотка", "Seeking"),
                        _ => say("Прочее", "Other"),
                    };
                    pair(ui, label, &number(n));
                }
                let mut save = None;
                body(
                    ui,
                    "report",
                    say("Проверить отчёт", "Review report"),
                    |ui| {
                        if let Ok(pretty) = serde_json::to_string_pretty(data) {
                            ScrollArea::vertical()
                                .id_salt("report-preview")
                                .max_height(225.)
                                .show(ui, |ui| {
                                    ui.add(
                                        Label::new(RichText::new(&pretty).monospace().size(12.))
                                            .selectable(true)
                                            .wrap(),
                                    );
                                });
                            if ui
                                .add_enabled(
                                    !performance.saving,
                                    Button::new(say("Сохранить JSON", "Save JSON")),
                                )
                                .clicked()
                            {
                                save = Some(pretty);
                            }
                            if !performance.status.is_empty() {
                                caption(ui, &performance.status);
                            }
                        }
                    },
                );
                if let Some(text) = save {
                    self.appearance.performance.saving = true;
                    self.call(
                        "saveDocument",
                        json!([{"kind":"performance","text":text}]),
                        |app, r| {
                            let p = &mut app.appearance.performance;
                            p.saving = false;
                            p.status = match r {
                                Ok(Value::Bool(true)) => {
                                    say("Отчёт сохранён.", "Report saved.").into()
                                }
                                Ok(_) => String::new(),
                                Err(_) => say(
                                    "Не удалось сохранить. Выберите другую папку.",
                                    "Could not save. Choose a different folder.",
                                )
                                .into(),
                            };
                        },
                    );
                }
                if ui
                    .add_enabled(
                        !self.appearance.performance.saving,
                        Button::new(say("Удалить замер", "Discard recording")),
                    )
                    .clicked()
                {
                    self.appearance.performance.capture = Capture::Idle;
                }
            }
        }
    }
}

fn bytes(raw: &Value) -> String {
    raw.as_f64().map_or_else(
        || "—".into(),
        |n| {
            format!(
                "{} {}",
                number((n * 10. / 1_048_576.).round() / 10.),
                say("МиБ", "MiB")
            )
        },
    )
}
fn pair(ui: &mut Ui, label: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(label).size(13.5).color(MUTED));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.strong(value);
        });
    });
}
fn values(ui: &mut Ui, headers: [&str; 3], labels: &[(&str, &str)], now: &Value, then: &Value) {
    let render = |ui: &mut Ui, columns: [&str; 3], bold: bool| {
        let full = ui.available_width();
        let data = (full * 0.215).clamp(72., 130.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            for (i, column) in columns.into_iter().enumerate() {
                let w = if i == 0 {
                    (full - data * 2. - 12.).max(60.)
                } else {
                    data
                };
                ui.add_sized(
                    vec2(w, 21.),
                    Label::new(
                        RichText::new(column)
                            .font(font(13., bold || i > 0))
                            .color(if i == 0 && !bold { MUTED } else { WHITE }),
                    )
                    .wrap()
                    .halign(if i == 0 { Align::Min } else { Align::Max }),
                );
            }
        });
    };
    let value = |v: &Value| v.as_f64().map_or_else(|| "—".to_string(), number);
    render(ui, headers, true);
    for &(key, label) in labels {
        render(ui, [label, &value(&now[key]), &value(&then[key])], false);
    }
}
