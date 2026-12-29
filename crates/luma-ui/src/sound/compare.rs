//! Compare the catalogue/file source and a chosen alternative without
//! altering queue history, scrobbling a clip or saving the transient source.
use super::*;
use std::time::Duration;

const KEY: &str = "soundCompare";
const SERIAL: &str = "preview_serial";

fn source(base: &Value, data: &Value, id: &str) -> Option<Value> {
    let mut row = base.clone();
    if !row.is_object() {
        return None;
    }
    let fields = state::object(&mut row);
    // Compare against the unmodified queue entry, even when B is selected.
    fields.remove("audio");
    fields.remove("changed");
    if id == "B" {
        if data["variant"] == "original" {
            let alternative = &data["original"];
            if alternative["audio"].is_null() {
                return None;
            }
            fields.remove("file");
            fields.remove("digest");
            fields.remove("replayGain");
            fields.remove("analysis");
            for k in ["audio", "seconds", "format"] {
                if !alternative[k].is_null() {
                    fields.insert(k.to_owned(), alternative[k].clone());
                }
            }
            fields.insert("changed".into(), json!(true));
        } else {
            let other = &data["other"];
            if string(&other["file"]).is_empty() {
                return None;
            }
            for k in [
                "file",
                "digest",
                "seconds",
                "format",
                "replayGain",
                "lyrics",
                "analysis",
                "filename",
            ] {
                fields.remove(k);
                if !other[k].is_null() {
                    fields.insert(k.to_owned(), other[k].clone());
                }
            }
        }
    }
    Some(row)
}

fn clip_range(state: &Value, track: &Value, side: &str) -> Result<(f64, u64), &'static str> {
    let start = num(&state["from"], 0.)
        + if side == "B" {
            num(&state["offset"], 0.)
        } else {
            0.
        };
    let duration = num(&track["seconds"], 0.);
    if start < 0. {
        return Err("Начало фрагмента раньше начала записи. Уменьшите сдвиг.");
    }
    if start > 604800. || duration > 0. && start >= duration {
        return Err("Начало фрагмента за пределами записи.");
    }
    let seconds = state["duration"]
        .as_u64()
        .filter(|v| matches!(v, 5 | 10 | 15 | 30))
        .unwrap_or(10);
    Ok((start, seconds))
}

fn field_seconds(ui: &mut Ui, name: &str, v: &mut Value, lo: f64) -> bool {
    let mut value = num(v, 0.);
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(RichText::new(tr(name)).font(font(13., true)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let control = DragValue::new(&mut value)
                .range(lo..=604800.)
                .speed(0.1)
                .max_decimals(2)
                .suffix(say(" с", " s"))
                .custom_parser(|s| {
                    s.trim()
                        .replace(',', ".")
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                });
            let response = ui.add_sized([100., 30.], control).labelled_by(label.id);
            if response.changed() {
                *v = json!(value);
                changed = true;
            }
        });
    });
    changed
}

impl Luma {
    pub(crate) fn compare_recording(&mut self, track: &Value) {
        if id_of(track).is_empty() {
            return;
        }
        self.stop_comparison();
        self.temp[KEY] = Value::Null;
        self.temp["compareTarget"] = track.clone();
        if self.nav.drawer != "compare" {
            self.drawer("compare");
        }
    }

    fn stop_comparison(&mut self) {
        if let Some(serial) = self.temp[KEY]["preview"].as_u64()
            && self.temp[SERIAL] == serial
        {
            self.fire("stopPreview", json!([]));
        }
        if self.temp[KEY].is_object() {
            self.temp[KEY]["preview"] = Value::Null;
            self.temp[KEY]["stage"] = Value::Null;
            self.temp[KEY]["side"] = Value::Null;
        }
    }

    pub(super) fn tick_comparison(&mut self) {
        if self.nav.drawer != "compare" && self.temp["compareTarget"].is_object() {
            self.temp["compareTarget"] = Value::Null;
        }
        if !self.temp[KEY].is_object() {
            return;
        }
        let target = if self.temp["compareTarget"].is_object() {
            &self.temp["compareTarget"]
        } else {
            &self.player.active
        };
        if self.nav.drawer != "compare" || self.temp[KEY]["key"] != id_of(target) {
            self.stop_comparison();
            self.temp[KEY] = Value::Null;
            return;
        }
        let Some(serial) = self.temp[KEY]["preview"].as_u64() else {
            return;
        };
        if self.temp[SERIAL] != serial
            || self.temp[KEY]["transport"] != self.player.serial
            || !self.nav.visible
        {
            self.stop_comparison();
            return;
        }
        let status = &self.remote["preview"];
        if status["serial"] == serial {
            match string(&status["status"]) {
                "playing" => self.temp[KEY]["stage"] = json!("playing"),
                "ended" => {
                    self.temp[KEY]["preview"] = Value::Null;
                    self.temp[KEY]["stage"] = Value::Null;
                }
                "error" => {
                    self.temp[KEY]["error"]=status["message"].as_str().filter(|s|!s.is_empty()).map_or_else(||json!(tr("Версия недоступна. Проверьте файл или подключение и выберите другую запись.")),|s|json!(s));
                    self.stop_comparison();
                }
                _ => {}
            }
        } else if self.temp[KEY]["deadline"]
            .as_u64()
            .is_some_and(|deadline| deadline < crate::millis())
        {
            self.stop_comparison();
            self.temp[KEY]["error"] = json!(say(
                "Сервис не ответил вовремя. Повторите попытку.",
                "No response. Please try again."
            ));
        }
    }

    fn init_compare(&mut self, track: &Value) {
        let key = id_of(track);
        if self.temp[KEY]["key"] == key {
            return;
        }
        self.stop_comparison();
        let other = &self.data["edits"][&key];
        let original = &self.remote["versions"]["tracks"][&key];
        let variant = if other["file"].is_string() || original["audio"].is_null() {
            "custom"
        } else {
            "original"
        };
        self.temp[KEY] = json!({"key":key,"other":other,"original":original,"variant":variant,
            "from":0,"offset":num(&other["compareOffset"],0.),"duration":10});
    }

    fn compare_file(&mut self) {
        if self.temp[KEY]["picking"] == true {
            return;
        }
        self.stop_comparison();
        let request = self.channel.next + 1;
        self.temp[KEY]["picking"] = json!(true);
        self.temp[KEY]["request"] = json!(request);
        self.call("pick", json!(["audio"]), move |app, reply| {
            if app.temp[KEY]["request"] != request || app.nav.drawer != "compare" {
                return;
            }
            app.temp[KEY]["picking"] = json!(false);
            match reply {
                Ok(items) => {
                    if let Some(item) = rows(&items).first().filter(|v| v["file"].is_string()) {
                        app.temp[KEY]["other"] = item.clone();
                        app.temp[KEY]["variant"] = json!("custom");
                        app.temp[KEY]["error"] = Value::Null;
                    }
                }
                Err(message) => app.temp[KEY]["error"] = json!(message),
            }
        });
    }

    fn compare_preview(&mut self, base: &Value, side: &str) {
        let same = self.temp[KEY]["side"] == side && self.temp[KEY]["preview"].is_u64();
        self.stop_comparison();
        self.temp[KEY]["error"] = Value::Null;
        if same {
            return;
        }
        let Some(track) = source(base, &self.temp[KEY], side) else {
            return;
        };
        let (start, seconds) = match clip_range(&self.temp[KEY], &track, side) {
            Ok(at) => at,
            Err(error) => {
                self.temp[KEY]["error"] = json!(if english()
                    && error.starts_with("Начало фрагмента за")
                {
                    "The clip starts after the end of the track."
                } else {
                    tr(error)
                });
                return;
            }
        };
        // A/B is deliberately distinct from Discover. The main player stays
        // paused after a comparison, as it did in the 3.4 source editor.
        self.control("pause");
        let serial = self.temp[SERIAL]
            .as_u64()
            .unwrap_or_default()
            .saturating_add(1);
        self.temp[SERIAL] = json!(serial);
        self.temp[KEY]["preview"] = json!(serial);
        self.temp[KEY]["transport"] = json!(self.player.serial);
        self.temp[KEY]["side"] = json!(side);
        self.temp[KEY]["stage"] = json!("loading");
        self.temp[KEY]["deadline"] = json!(crate::millis() + 15_000);
        self.remote["preview"] = Value::Null;
        self.call(
            "previewTrack",
            json!([serial, track, start, seconds, self.settings()["quality"]]),
            move |app, res| {
                if app.temp[KEY]["preview"] != serial {
                    return;
                }
                if let Err(message) = res {
                    app.stop_comparison();
                    app.temp[KEY]["error"] = json!(message);
                }
            },
        );
        crate::motion::repaint_in(&self.context, Duration::from_secs(15));
    }

    fn save_comparison(&mut self, base: &Value) {
        let key = id_of(base);
        let variant = self.temp[KEY]["variant"].clone();
        if key.is_empty()
            || self.temp[KEY]["key"] != key
            || source(base, &self.temp[KEY], "B").is_none()
        {
            return;
        }
        self.stop_comparison();
        let old = &self.temp[KEY]["other"];
        let mut patch = self.data["edits"][&key].clone();
        let fields = state::object(&mut patch);
        if variant == "custom" {
            for k in [
                "file",
                "seconds",
                "format",
                "replayGain",
                "lyrics",
                "digest",
            ] {
                fields.remove(k);
                if !old[k].is_null() {
                    fields.insert(k.to_owned(), old[k].clone());
                }
            }
            let name = old["filename"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| string(&old["title"]));
            fields.insert("filename".into(), json!(name));
        }
        fields.insert("compareOffset".into(), self.temp[KEY]["offset"].clone());
        state::object(&mut self.data["edits"]).insert(key.clone(), patch);
        state::object(&mut self.data["choices"]).insert(key.clone(), variant);
        self.changed("edits");
        self.changed("choices");
        self.refresh_recording();
        self.temp[KEY] = Value::Null;
        self.temp["compareTarget"] = Value::Null;
        if self.nav.drawer == "compare" {
            self.drawer("compare");
        }
        self.notice("Версия выбрана");
    }

    pub(crate) fn compare_sound(&mut self, ui: &mut Ui, base: &Value) {
        if id_of(base).is_empty() {
            caption(ui, "Выберите трек");
            return;
        }
        if base["pinned"] == true {
            caption(
                ui,
                say(
                    "У закреплённой версии источник зафиксирован.",
                    "A pinned version has a fixed source.",
                ),
            );
            return;
        }
        self.init_compare(base);
        caption(ui, &format!("A · {}", string(&base["title"])));
        let picking = self.temp[KEY]["picking"] == true;
        if ui
            .add_enabled_ui(!picking, |ui| action(ui, "Открыть файл B"))
            .inner
        {
            self.compare_file();
        }
        let state = &mut self.temp[KEY];
        let other = &state["other"];
        let title = other["filename"]
            .as_str()
            .or_else(|| other["title"].as_str())
            .unwrap_or_else(|| tr("Выберите свой файл"));
        let mut choices = vec![(title, json!("custom"))];
        if !state["original"]["audio"].is_null() {
            choices.push(("Другая версия", json!("original")));
        }
        let mut changed = false;
        if let Some(selected) = choice(ui, "versionB", "B", &state["variant"], &choices) {
            state["variant"] = selected;
            changed = true;
        }
        changed |= field_seconds(ui, "Начало, с", &mut state["from"], 0.);
        changed |= field_seconds(ui, "Сдвиг B, с", &mut state["offset"], -604800.);
        let lengths = [
            ("5", json!(5)),
            ("10", json!(10)),
            ("15", json!(15)),
            ("30", json!(30)),
        ];
        if let Some(value) = choice(ui, "clipLength", "Длина, с", &state["duration"], &lengths)
        {
            state["duration"] = value;
            changed = true;
        }
        let can_b = source(base, state, "B").is_some();
        if changed {
            self.stop_comparison();
            self.temp[KEY]["error"] = Value::Null;
        }
        ui.horizontal_wrapped(|ui| {
            for side in ["A", "B"] {
                let active = self.temp[KEY]["side"] == side && self.temp[KEY]["preview"].is_u64();
                let enabled = !picking && (side == "A" || can_b);
                let label = format!(
                    "{} {side}",
                    if active {
                        tr("Стоп")
                    } else {
                        tr("Слушать")
                    }
                );
                if ui.add_enabled_ui(enabled, |ui| action(ui, &label)).inner {
                    self.compare_preview(base, side);
                }
            }
        });
        if ui
            .add_enabled_ui(!picking && can_b, |ui| action(ui, "Выбрать B"))
            .inner
        {
            self.save_comparison(base);
            return;
        }
        let state = &self.temp[KEY];
        if let Some(error) = state["error"].as_str() {
            caption(ui, error);
        } else if state["stage"] == "loading" {
            caption(ui, "Загрузка…");
        } else if state["stage"] == "playing" {
            caption(
                ui,
                &format!(
                    "{} · {} · {} {}",
                    say("Играет", "Playing"),
                    string(&state["side"]),
                    state["duration"],
                    say("с", "s")
                ),
            );
        } else {
            caption(ui, "Основная очередь останется на паузе.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_selected_source_supplies_clip_metadata() {
        let base = json!({"id":"a","title":"Test","seconds":148,"digest":"primary","audio":true});
        let state = json!({"variant":"custom","other":{"file":"secondary","seconds":60,"lyrics":"alternate"},
            "from":10,"duration":5,"offset":-5.5});
        let a = source(&base, &state, "A").unwrap();
        let b = source(&base, &state, "B").unwrap();
        assert!(a["audio"].is_null() && a["file"].is_null());
        assert_eq!(b["file"], "secondary");
        assert_eq!(b["lyrics"], "alternate");
        assert!(b["digest"].is_null() && b["audio"].is_null());
        assert_eq!(clip_range(&state, &a, "A"), Ok((10., 5)));
        assert_eq!(clip_range(&state, &b, "B"), Ok((4.5, 5)));
        assert!(clip_range(&json!({"from":2,"offset":-4}), &b, "B").is_err());
        assert!(clip_range(&json!({"from":62}), &b, "B").is_err());
    }
}
