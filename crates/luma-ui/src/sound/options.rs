use super::*;
use luma_engine::Config;

pub(super) fn effect_name(effect: &str) -> &str {
    match effect {
        "Высокие частоты" => say("Высокие частоты", "Treble boost"),
        name => tr(name),
    }
}

fn balance(value: f64) -> String {
    if value == 0. {
        say("Центр", "Centre").into()
    } else {
        format!(
            "{} {}",
            if value < 0. {
                say("Л", "L")
            } else {
                say("П", "R")
            },
            percent(value.abs())
        )
    }
}
fn album_key(track: &Value) -> Option<String> {
    let id = crate::key(&track["albumId"]);
    if !id.is_empty() && id != "0" {
        Some(format!("id:{id}"))
    } else if !string(&track["artist"]).is_empty() && !string(&track["album"]).is_empty() {
        Some(json!([track["artist"], track["album"]]).to_string())
    } else {
        None
    }
}

impl Luma {
    pub(super) fn track_switch(&mut self, ui: &mut Ui) {
        if id_of(&self.player.active).is_empty() {
            return;
        }
        let title = format!(
            "{} · {}",
            say("Отдельные эффекты и EQ", "Track effects and EQ"),
            string(&self.player.active["title"])
        );
        let current = self.sound_specific();
        if toggle(ui, "trackEQ", &title, current) {
            self.sound_toggle_track(!current);
        }
    }
    pub(super) fn effect_picker(&mut self, ui: &mut Ui) {
        let names = [
            "Без эффекта",
            "Под водой",
            "Волны",
            "Lo-Fi",
            "Телефон",
            "Эхо",
            "Хорус",
            "Реверберация",
            "Высокие частоты",
        ];
        let effects = names.map(|name| (effect_name(name), json!(name)));
        let eq = self.sound_eq();
        let selected = if eq["effect"].is_string() {
            &eq["effect"]
        } else {
            &effects[0].1
        };
        if self.settings()["slowed"] == true {
            caption(
                ui,
                say(
                    "В режиме Slowed + Reverb действует реверберация.",
                    "Slowed + Reverb applies reverb while enabled.",
                ),
            );
        } else if let Some(value) = choice(ui, "effect", "Эффект", selected, &effects) {
            self.sound_patch(json!({"effect":value}));
        }
        self.effect_depth(ui);
    }
    fn effect_depth(&mut self, ui: &mut Ui) {
        let eq = self.sound_eq();
        let selected = if self.settings()["slowed"] == true {
            "Реверберация"
        } else {
            string(&eq["effect"])
        };
        match selected {
            "Реверберация" => {
                self.eq_level(
                    ui,
                    "wet",
                    say("Доля реверберации", "Reverb mix"),
                    Scale::new(0., 1., 0.01, 0.32, percent),
                );
                let options = [
                    (say("Комната", "Room"), json!(0.65)),
                    (say("Студия", "Studio"), json!(1.6)),
                    (say("Зал", "Hall"), json!(2.6)),
                ];
                let selected = if eq["room"].is_null() {
                    &options[1].1
                } else {
                    &eq["room"]
                };
                if let Some(value) = choice(
                    ui,
                    "room",
                    say("Помещение", "Room size"),
                    selected,
                    &options,
                ) {
                    self.sound_patch(json!({"room":value}));
                }
            }
            "Lo-Fi" => self.eq_level(
                ui,
                "lofi",
                say("Глубина Lo-Fi", "Lo-Fi intensity"),
                Scale::new(0., 1., 0.01, 1., percent),
            ),
            "Высокие частоты" => self.eq_level(
                ui,
                "treble",
                say("Усиление высоких", "Treble gain"),
                Scale::new(0., 12., 0.5, 3., db),
            ),
            _ => {}
        }
    }

    pub(super) fn headroom(&mut self, ui: &mut Ui, always: bool) {
        let eq = self.effective_eq();
        let plan = Config::from_json(self.settings(), &eq);
        let recommended = plan.recommended_preamp(self.sample_rate()) as f64;
        let manual = eq["auto"] == false;
        let preamp = if manual {
            num(&eq["preamp"], recommended)
        } else {
            recommended
        };
        let warn = preamp > recommended + 0.001;
        if !always && !warn && recommended.abs() < 0.001 {
            return;
        }
        let value = format!("{} · {}", tr("Предусиление EQ"), db(preamp));
        caption(ui, &value);
        if warn {
            caption(
                ui,
                "Предусиление выше рекомендованного. Возможны искажения.",
            );
            let label = format!(
                "{} · {}",
                say("Включить авто", "Enable auto"),
                db(recommended)
            );
            if action(ui, &label) {
                self.sound_patch(json!({"auto":true}));
            }
        }
    }
    pub(super) fn stereo_page(&mut self, ui: &mut Ui) {
        self.eq_level(
            ui,
            "balance",
            say("Баланс", "Balance"),
            Scale::new(-1., 1., 0.01, 0., balance),
        );
        self.eq_switch(ui, "mono", say("Свести в моно", "Fold to mono"), false);
        if self.sound_eq()["mono"] != true {
            self.eq_level(
                ui,
                "width",
                say("Ширина стерео", "Stereo width"),
                Scale::new(0., 2., 0.01, 1., percent),
            );
        }
        if action(ui, say("Вернуть обычное стерео", "Restore standard stereo"))
        {
            self.sound_patch(json!({"balance":0,"mono":false,"width":1}));
        }
        if self.sound_specific() {
            caption(
                ui,
                say(
                    "Изменения относятся только к этой записи.",
                    "Changes apply only to this track.",
                ),
            );
        } else if self.sound_device()["id"].is_string() {
            if self.correction().is_some() {
                caption(
                    ui,
                    &format!("{} · {}", tr("Вывод"), string(&self.sound_device()["name"])),
                );
            } else if action(
                ui,
                say(
                    "Запомнить звук и громкость для выхода",
                    "Remember sound and volume for output",
                ),
            ) {
                self.sound_remember(true, None);
            }
        }
    }

    fn loudness_page(&mut self, ui: &mut Ui) {
        self.setting_level(
            ui,
            "lufsTarget",
            say("Целевая громкость", "Target loudness"),
            Scale::TARGET,
        );
        caption(
            ui,
            say(
                "Локальные записи измеряются автоматически. До получения результата действует адаптивный режим. Усиление ограничено 6 дБ и запасом 1 дБ по оценке пика.",
                "Local recordings are measured automatically. Adaptive gain remains active until a result is available. Gain is limited to 6 dB with 1 dB of estimated peak headroom.",
            ),
        );
        let info = if self.temp["measurementSerial"] == self.player.serial && self.player.serial > 0
        {
            &self.temp["measurement"]
        } else {
            &self.player.active["analysis"]
        };
        if !info["interPeak"].is_number() {
            return;
        }
        let title = format!(
            "{} · {} LUFS",
            say("Измерение громкости", "Loudness measurement"),
            info["lufs"].as_f64().map_or_else(|| "—".to_owned(), number)
        );
        body(ui, "measure", &title, |ui| {
            for (key, name) in [
                ("samplePeak", say("Пик отсчётов", "Sample peak")),
                (
                    "interPeak",
                    say("Межсэмпловый пик, оценка", "Estimated inter-sample peak"),
                ),
            ] {
                caption(
                    ui,
                    &format!("{name} · {}", super::output::dbfs(num(&info[key], 0.))),
                );
            }
            caption(
                ui,
                &format!(
                    "{} · {}",
                    say("Частота анализа", "Analysis rate"),
                    hz(num(&info["rate"], 0.))
                ),
            );
            caption(
                ui,
                say(
                    "Оценка до эффектов по декодированному сигналу. Между отсчётами используется кубическая интерполяция.",
                    "Measured before effects on decoded audio. Inter-sample peaks use cubic interpolation.",
                ),
            );
        });
    }

    pub(super) fn fx_page(&mut self, ui: &mut Ui) {
        self.track_switch(ui);
        self.eq_switch(ui, "orbit", "Объёмный звук 8D", false);
        self.preference(ui, "slowed", "Slowed + Reverb", false);
        self.effect_picker(ui);
        self.preference(ui, "normalize", "Нормализация громкости", false);
        if self.settings()["normalize"] == true {
            self.sound_choice(
                ui,
                "replayGain",
                "Режим нормализации",
                &[
                    ("По уровню записи", json!("adaptive")),
                    ("ReplayGain · трек", json!("track")),
                    ("ReplayGain · альбом", json!("album")),
                    (say("LUFS · По измерению", "LUFS · Measured"), json!("lufs")),
                ],
            );
            if self.settings()["replayGain"] == "lufs" {
                self.loudness_page(ui);
            } else {
                caption(
                    ui,
                    "ReplayGain использует теги локальных файлов. Если нет тега альбома, берётся тег трека. Без подходящего тега плеер подстраивается по уровню записи. Усиление ограничено 6 дБ.",
                );
            }
        }
        self.eq_switch(ui, "level", "Компрессор динамики", false);
        self.eq_level(ui, "bass", "Усиление баса", Scale::new(0., 12., 1., 0., db));
        self.headroom(ui, false);
        self.eq_level(ui, "pitch", "Тональность", Scale::PITCH);
        if self.settings()["slowed"] == true {
            caption(
                ui,
                say(
                    "Slowed + Reverb временно меняет скорость на 0,8×.",
                    "Slowed + Reverb temporarily changes speed to 0.8×.",
                ),
            );
        } else {
            self.setting_level(
                ui,
                "rate",
                say("Скорость воспроизведения", "Playback speed"),
                Scale::SPEED,
            );
        }
    }

    fn preserve_pauses(&mut self, ui: &mut Ui) {
        if let Some(key) = album_key(&self.player.active) {
            let mut albums = rows(&self.settings()["keepAlbumEdges"]).to_vec();
            let kept = albums.iter().any(|v| *v == key);
            let name = string(&self.player.active["album"]);
            let mut title = say("Сохранить паузы альбома", "Preserve album pauses").to_owned();
            if !name.is_empty() {
                title.push_str(&format!(" · {name}"));
            }
            if toggle(ui, "albumPause", &title, kept) {
                if kept {
                    albums.retain(|v| *v != key);
                } else {
                    albums.push(Value::String(key));
                }
                self.set("keepAlbumEdges", Value::Array(albums));
            }
        }
        caption(
            ui,
            say(
                "Для пропуска тишины плеер анализирует запись. При воспроизведении из сети это увеличивает трафик.",
                "Removing silence requires analyzing the recording and may use more data for network streams.",
            ),
        );
    }

    fn sleep_options(&mut self, ui: &mut Ui) {
        self.sound_choice(
            ui,
            "fadeCurve",
            say("Обычный переход", "Standard crossfade"),
            &[
                (say("Линейный", "Linear"), json!("linear")),
                (say("Равномощный", "Equal power"), json!("equalPower")),
            ],
        );
        if self.settings()["adaptiveTransition"] == true {
            caption(
                ui,
                say(
                    "Адаптивные переходы всегда используют равномощную кривую.",
                    "Adaptive transitions always use equal power.",
                ),
            );
        }
        self.setting_level(
            ui,
            "sleepFade",
            say("Затухание перед сном", "Sleep fade"),
            Scale::SLEEP,
        );
        let status = if self.player.at_end {
            tr("До конца трека").to_owned()
        } else if let Some(at) = self.player.sleep {
            clock(
                at.saturating_duration_since(std::time::Instant::now())
                    .as_secs_f64(),
            )
        } else {
            say("Выкл.", "Off").into()
        };
        if action(ui, &format!("{} · {status}", tr("Таймер сна"))) {
            self.drawer("sleep");
        }
    }

    pub(super) fn playback_page(&mut self, ui: &mut Ui) {
        self.preference(ui, "resume", "Восстанавливать позицию при запуске", true);
        let shuffle = self.data["shuffle"] == true;
        if toggle(ui, "shuffle", say("Случайный порядок", "Shuffle"), shuffle) {
            self.control("shuffle");
        }
        let repeated = self.data["repeat"].as_u64().unwrap_or(0) % 3;
        let options = [
            (say("Выкл.", "Off"), json!(0)),
            (say("Вся очередь", "All tracks"), json!(1)),
            (say("Один трек", "One track"), json!(2)),
        ];
        if let Some(v) = choice(
            ui,
            "repeat",
            say("Повтор", "Repeat"),
            &json!(repeated),
            &options,
        ) {
            let target = v.as_u64().unwrap_or(0);
            for _ in 0..(target + 3 - repeated) % 3 {
                self.control("repeat");
            }
        }
        self.preference(
            ui,
            "autoplay",
            "Продолжать музыку после конца очереди",
            true,
        );
        if self.settings()["autoplay"] != false {
            self.sound_choice(
                ui,
                "localContinuation",
                "После локального трека",
                &[
                    ("Своя коллекция", json!("library")),
                    ("Каталог", json!("catalog")),
                    ("Стоп", json!("stop")),
                ],
            );
            let help = match string(&self.settings()["localContinuation"]) {
                "catalog" => "После последнего файла включим трек из чарта Яндекс Музыки.",
                "stop" => "Если последний трек в очереди локальный, воспроизведение остановится.",
                _ => {
                    "Выберем из «Моих файлов» трек вне очереди. Сначала ищем того же исполнителя, затем тот же жанр. Если записей нет, остановимся."
                }
            };
            caption(ui, help);
        } else {
            caption(ui, "Автопродолжение выключено для всех источников.");
        }
        self.preference(
            ui,
            "skipUnavailable",
            say("Пропускать недоступные записи", "Skip unavailable tracks"),
            false,
        );
        heading(ui, say("Переходы", "Transitions"));
        self.preference(ui, "gapless", "Переход без паузы · предзагрузка", true);
        if self.settings()["gapless"] != false {
            caption(
                ui,
                say(
                    "Luma заранее готовит начало двух следующих треков в памяти. При слабой связи приоритет у текущего трека. В приватном режиме предзагрузка отключена.",
                    "Luma keeps the start of up to two upcoming tracks in memory. The current track takes priority on a slow connection. Private mode disables preloading.",
                ),
            );
        }
        self.preference(ui, "adaptiveTransition", "Адаптивные переходы", false);
        if self.settings()["adaptiveTransition"] == true {
            caption(
                ui,
                "Плеер учитывает темп соседних записей и их длину. Треки одного альбома предзагружаются и играют без наложения.",
            );
        }
        self.setting_level(ui, "fade", "Плавный переход", Scale::FADE);
        body(
            ui,
            "fadeOptions",
            say(
                "Кривая перехода и таймер сна",
                "Crossfade curve and sleep timer",
            ),
            |ui| self.sleep_options(ui),
        );
        self.preference(ui, "skipSilence", "Пропускать тишину по краям", false);
        self.preference(
            ui,
            "trimLong",
            "Сокращать тихие вступления и концовки",
            false,
        );
        if self.settings()["trimLong"] == true || self.settings()["skipSilence"] == true {
            self.preserve_pauses(ui);
        }
    }
}
