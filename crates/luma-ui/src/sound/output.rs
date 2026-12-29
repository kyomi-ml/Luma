use super::*;
use luma_engine::headphone_profiles;

pub(super) fn dbfs(linear: f64) -> String {
    if linear <= 0. {
        "−∞ dBFS".into()
    } else {
        format!("{:.1} dBFS", 20. * linear.log10()).replace('.', say(",", "."))
    }
}
fn rate(number_hz: f64) -> String {
    format!("{} {}", number(number_hz / 1000.), say("кГц", "kHz"))
}
fn level_name(source: &str) -> &'static str {
    match source {
        "off" => say("Отключена", "Off"),
        "track" => say("ReplayGain · трек", "ReplayGain · track"),
        "album" => say("ReplayGain · альбом", "ReplayGain · album"),
        "adaptive" => say("По уровню", "Adaptive"),
        "lufs" => "LUFS",
        _ => say("Ожидание", "Waiting"),
    }
}

fn readout(ui: &mut Ui, title: &str, detail: &str) {
    let available = ui.available_width();
    let w = available - 28.;
    let long = w < 410.;
    let label_width = if long { w } else { (w * 0.34).min(210.) };
    let text_width = if long { w } else { w - label_width - 16. };
    let p = ui.painter();
    let name = p.layout(
        tr(title).into(),
        font(12., false),
        MUTED,
        label_width.max(24.),
    );
    let value = p.layout(detail.into(), font(13.5, true), WHITE, text_width.max(24.));
    let line_height = if long {
        name.size().y + value.size().y + 3.
    } else {
        name.size().y.max(value.size().y)
    };
    let (r, _) = ui.allocate_exact_size(vec2(available, line_height + 19.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 13., white(9));
    let x = r.left() + 14.;
    let name_y = if long {
        r.top() + 9.
    } else {
        r.center().y - name.size().y / 2.
    };
    let at = if long {
        pos2(x, name_y + name.size().y + 3.)
    } else {
        pos2(x + label_width + 16., r.center().y - value.size().y / 2.)
    };
    p.galley(pos2(x, name_y), name, MUTED);
    p.galley(at, value, WHITE);
}

impl Luma {
    pub(super) fn sample_rate(&self) -> u32 {
        self.player.details["rate"]
            .as_u64()
            .filter(|v| (8000..=384000).contains(v))
            .unwrap_or(48_000) as u32
    }

    fn output_choice(&mut self, ui: &mut Ui) {
        let s = self.settings();
        let wanted = &s["outputDevice"];
        let current = if string(wanted).is_empty() {
            &Value::Null
        } else {
            wanted
        };
        let devices = rows(&self.remote["devices"]);
        let default = devices.iter().find(|row| row["is_default"] == true);
        let mut options = vec![(say("Системный выход", "System output"), Value::Null)];
        options.extend(
            devices
                .iter()
                .filter(|row| !string(&row["id"]).is_empty())
                .map(|device| (string(&device["name"]), device["id"].clone())),
        );
        let missing = current.is_string() && !options.iter().any(|(_, v)| v == current);
        if missing {
            options.push((say("Недоступен", "Unavailable"), current.clone()));
        }
        let loading =
            self.temp["retrieving"]["devices"].is_number() || self.temp["switchOutput"] == true;
        let picked = ui
            .add_enabled_ui(!loading, |ui| {
                choice_rows(
                    ui,
                    "outputDevice",
                    say("Устройство вывода", "Output device"),
                    options.iter().position(|(_, value)| value == current),
                    options.len(),
                    |i| options[i].0.into(),
                )
                .map(|i| options[i].1.clone())
            })
            .inner;
        ui.horizontal_wrapped(|ui| {
            if let Some(device) = default {
                let title = format!(
                    "{} · {}",
                    say("По умолчанию", "Default"),
                    string(&device["name"])
                );
                caption(ui, &title);
            }
            if loading {
                caption(ui, "Загрузка…");
            }
        });
        if missing || (!loading && devices.is_empty()) || !self.temp["errors"]["devices"].is_null()
        {
            caption(
                ui,
                say(
                    "Проверьте подключение устройства или выберите системный выход.",
                    "Check the device connection or select the system output.",
                ),
            );
        }
        if ui
            .add_enabled_ui(!loading, |ui| {
                action(ui, say("Обновить список", "Refresh devices"))
            })
            .inner
        {
            self.action("refreshDevices", json!([]));
        }
        if let Some(id) = picked {
            self.temp["switchOutput"] = json!(true);
            self.temp["wantedOutput"] = id.clone();
            self.call("output", json!([id, "select"]), move |app, res| {
                if let Err(error) = res {
                    app.temp["switchOutput"] = Value::Null;
                    app.temp["wantedOutput"] = Value::Null;
                    app.notice(error);
                    app.fetch("devices", json!([]), "devices");
                }
            });
        }
    }

    pub(super) fn audio_page(&mut self, ui: &mut Ui) {
        heading(ui, "Устройство Windows");
        self.output_choice(ui);
        let mut corrections = vec![(say("Без коррекции", "No correction"), json!(""))];
        corrections.extend(headphone_profiles().map(|name| (name, json!(name))));
        let eq = self.effective_eq();
        let value = json!(string(&eq["profile"]));
        if let Some(name) = choice(
            ui,
            "headphones",
            "Коррекция наушников",
            &value,
            &corrections,
        ) {
            self.sound_correction(string(&name));
        }
        if !self.sound_device()["id"].is_null() {
            let remembered = self.correction().is_some();
            if toggle(
                ui,
                "remember",
                "Запомнить профиль для этого устройства",
                remembered,
            ) {
                self.sound_remember(!remembered, None);
            }
        }
        caption(
            ui,
            say(
                "Плеер запоминает коррекцию, эквалайзер и громкость. На новом выходе громкость при переключении ограничена 25 %.",
                "Luma remembers correction, equalizer settings and volume. New outputs start at 25% volume or less.",
            ),
        );
        self.preference(
            ui,
            "pauseDisconnect",
            "Пауза при отключении или смене устройства",
            false,
        );
        heading(ui, "Источник");
        self.sound_choice(
            ui,
            "quality",
            "Качество Яндекс Музыки",
            &[
                (
                    say("Лучшее доступное · FLAC", "Best available · FLAC"),
                    json!("best"),
                ),
                (say("128 кбит/с", "128 kbps"), json!(128)),
                (say("192 кбит/с", "192 kbps"), json!(192)),
                (say("320 кбит/с", "320 kbps"), json!(320)),
            ],
        );
        caption(
            ui,
            say(
                "Качество меняется со следующей записи. Свои файлы и подмены имеют приоритет.",
                "Quality changes from the next track. Local files and replacements take priority.",
            ),
        );
        body(ui, "signal", "Путь сигнала", |ui| {
            self.signal_page(ui)
        });
    }

    fn sound_processing(&self) -> String {
        let eq = self.effective_eq();
        let mut effects = vec![];
        if let Some(name) = eq["profile"].as_str().filter(|name| !name.is_empty()) {
            effects.push(name.to_owned());
        }
        let size = super::graphic::size(&eq);
        if super::graphic::gains(&eq, size).iter().any(|g| *g != 0.) {
            effects.push(format!("EQ × {size}"));
        }
        let peq = num(&self.player.details["filters"], 0.) as usize;
        if peq > 0 {
            effects.push(format!("PEQ × {peq}"));
        }
        if num(&eq["bass"], 0.) > 0. {
            effects.push(tr("Бас").to_owned());
        }
        if eq["level"] == true {
            effects.push(tr("Компрессор").to_owned());
        }
        if eq["orbit"] == true {
            effects.push("8D".to_owned());
        }
        let effect = if self.settings()["slowed"] == true {
            "Реверберация"
        } else {
            string(&eq["effect"])
        };
        if !effect.is_empty() && effect != "Без эффекта" {
            effects.push(super::options::effect_name(effect).to_owned());
        }
        if eq["mono"] == true {
            effects.push(say("Моно", "Mono").into());
        } else if num(&eq["width"], 1.) != 1. {
            effects.push(format!(
                "{} {}",
                say("Ширина", "Width"),
                percent(num(&eq["width"], 1.))
            ));
        }
        if num(&eq["balance"], 0.) != 0. {
            effects.push(format!(
                "{} {}",
                say("Баланс", "Balance"),
                percent(num(&eq["balance"], 0.))
            ));
        }
        if eq["limiter"] != false {
            effects.push(tr("Лимитер").to_owned());
        }
        let pitch = num(&self.player.details["pitch"], 0.);
        if pitch != 0. {
            effects.push(format!(
                "{} {}",
                tr("Тональность"),
                (Scale::PITCH.format)(pitch)
            ));
        }
        if effects.is_empty() {
            return tr("Нет активных эффектов").to_owned();
        }
        effects.join(" · ")
    }

    pub(super) fn signal_page(&mut self, ui: &mut Ui) {
        self.transport_panel(ui);
        let d = &self.player.details;
        let live = num(&d["rate"], 0.) > 0.
            && (d["serial"].is_null() || d["serial"] == self.player.serial);
        let mut tag = if !self.player.label.is_empty() {
            tr_status(&self.player.label).into_owned()
        } else if !string(&self.player.active["format"]).is_empty() {
            tr_status(string(&self.player.active["format"])).into_owned()
        } else if self.player.loading {
            if self.player.active["file"].is_string() {
                tr("Файл").to_owned()
            } else {
                tr("Яндекс Музыка").to_owned()
            }
        } else if self.player.active.is_object() {
            string(&self.player.active["title"]).to_owned()
        } else {
            tr("Нет активной записи").into()
        };
        if live && num(&d["source_rate"], 0.) > 0. {
            let mut decoded = vec![];
            let codec = string(&d["codec"]);
            if !codec.is_empty() {
                decoded.push(codec.to_owned());
            }
            decoded.push(rate(num(&d["source_rate"], 0.)));
            if num(&d["bits"], 0.) > 0. {
                decoded.push(format!("{} {}", d["bits"], say("бит", "bit")));
            }
            if num(&d["source_channels"], 0.) > 0. {
                decoded.push(format!("{} {}", d["source_channels"], say("кан.", "ch")));
            }
            tag.push('\n');
            tag.push_str(&decoded.join(" · "));
        }
        readout(ui, "Источник", &tag);
        if live {
            let state = if self.player.playing {
                ""
            } else {
                say(" · пауза", " · paused")
            };
            readout(
                ui,
                say("Движок", "Engine"),
                &format!(
                    "{} · Float32 · {}×{state}",
                    rate(num(&d["rate"], 0.)),
                    number(num(&d["rate_factor"], 1.))
                ),
            );
            let level = string(&d["level"]);
            let mut details = level_name(level).to_owned();
            if !level.is_empty() && level != "off" {
                let gain = num(&d["gain"], 1.);
                let gain_text = if gain > 0. {
                    db(20. * gain.log10())
                } else {
                    say("−∞ дБ", "−∞ dB").to_owned()
                };
                details.push_str(&format!(" · {gain_text}"));
            }
            if level == "lufs" {
                details.push_str(&format!(
                    " · {} LUFS",
                    number(num(&self.settings()["lufsTarget"], -16.))
                ));
            } else if level == "adaptive" {
                match string(&self.settings()["replayGain"]) {
                    "lufs" => {
                        details.push_str(say(" · пока нет измерения", " · no measurement yet"))
                    }
                    "track" | "album" => details.push_str(say(" · нет тега", " · no tag")),
                    _ => {}
                }
            }
            readout(ui, "Нормализация", &details);
            readout(ui, "Обработка", &self.sound_processing());
            readout(ui, "Предусиление EQ", &db(num(&d["preamp"], 0.)));
            let v = num(&d["volume"], self.volume() as f64);
            let mut volume = format!(
                "{} · {}",
                percent(v),
                if v > 0. {
                    db(20. * v.log10())
                } else {
                    say("−∞ дБ", "−∞ dB").to_owned()
                }
            );
            if num(&d["sleep"], 1.) < 0.999 {
                volume.push_str(&format!(
                    " · {} × {}",
                    tr("Таймер сна"),
                    number(num(&d["sleep"], 1.))
                ));
            }
            readout(ui, "Громкость плеера", &volume);
        }
        readout(
            ui,
            "Вывод",
            if live {
                tr("Микшер Windows")
            } else {
                tr("Движок ещё не запущен")
            },
        );
        if let Some(name) = self.sound_device()["name"]
            .as_str()
            .filter(|n| !n.is_empty())
        {
            readout(ui, say("Устройство", "Device"), name);
        }
        if live && d["buffered_ms"].is_number() {
            let detail = format!(
                "{} {} · {} {}",
                d["buffered_ms"],
                say("мс", "ms"),
                say("Опустошений буфера", "Underruns"),
                d["underruns"].as_u64().unwrap_or(0)
            );
            readout(ui, say("Буфер", "Buffer"), &detail);
        }
        caption(
            ui,
            "Формат записи и выходной формат могут отличаться. Конечный формат системного микшера здесь не измеряется.",
        );
    }
}
