//! User profiles contain sound settings only. Source, headphone correction
//! and volume are never copied from a preset into another physical device.
use super::*;
use uuid::Uuid;

const LIMIT: usize = 32;
const CENTERS: [u32; 4] = [125, 500, 2000, 8000];

fn normalize_name(name: &str) -> String {
    name.split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(48)
        .collect()
}
pub(crate) fn portable_eq(eq: &Value, include_profile: bool) -> Option<Value> {
    if !state::valid(&eq["gains"], 12) || !(eq["bands"] == 6 || eq["bands"] == 12) {
        return None;
    }
    let mut result = json!({"gains":eq["gains"],"bands":eq["bands"]});
    let valid =
        |k: &str, min: f64, max: f64| eq[k].as_f64().is_some_and(|db| (min..=max).contains(&db));
    for (k, min, max) in [
        ("balance", -1., 1.),
        ("width", 0., 2.),
        ("wet", 0., 1.),
        ("lofi", 0., 1.),
        ("treble", 0., 12.),
    ] {
        if valid(k, min, max) {
            result[k] = eq[k].clone();
        }
    }
    if eq["mono"].is_boolean() {
        result["mono"] = eq["mono"].clone();
    }
    if matches!(eq["room"].as_f64(), Some(0.65 | 1.6 | 2.6)) {
        result["room"] = eq["room"].clone();
    }
    for n in [10, 15, 31] {
        let key = n.to_string();
        let data = &eq["grids"][&key];
        if state::valid(data, n) {
            result["grids"][&key] = data.clone();
            if eq["activeGrid"] == n {
                result["activeGrid"] = json!(n);
            }
        }
    }
    if eq["peq"].is_array() {
        result["peq"] = Value::Array(super::parametric::bands(&eq["peq"]));
    }
    if eq["peqBypass"] == true {
        result["peqBypass"] = json!(true);
    }
    for k in ["auto", "level", "orbit", "limiter"] {
        result[k] = json!(eq[k] == true);
    }
    if include_profile
        && let Some(profile) = eq["profile"].as_str()
        && luma_engine::headphone_profiles().any(|name| name == profile)
    {
        result["profile"] = json!(profile);
    }
    if matches!(
        string(&eq["effect"]),
        "Без эффекта"
            | "Под водой"
            | "Волны"
            | "Lo-Fi"
            | "Телефон"
            | "Эхо"
            | "Хорус"
            | "Реверберация"
            | "Высокие частоты"
    ) {
        result["effect"] = eq["effect"].clone();
    }
    for k in ["bass", "pitch", "preamp"] {
        result[k] = if valid(k, if k == "bass" { 0. } else { -12. }, 12.) {
            eq[k].clone()
        } else {
            json!(0)
        };
    }
    Some(result)
}
fn snapshot(eq: &Value) -> Option<Value> {
    portable_eq(eq, false)
}

fn profiles(value: &Value) -> Vec<Value> {
    let mut result: Vec<Value> = Vec::new();
    for row in rows(value).iter().take(LIMIT * 2) {
        let id = string(&row["id"]);
        let name = normalize_name(string(&row["name"]));
        if name.is_empty()
            || id.is_empty()
            || id.len() > 64
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || result
                .iter()
                .any(|e| e["id"] == id || string(&e["name"]).to_lowercase() == name.to_lowercase())
        {
            continue;
        }
        if let Some(eq) = snapshot(&row["eq"]) {
            result.push(json!({"id":id,"name":name,"eq":eq}));
            if result.len() == LIMIT {
                break;
            }
        }
    }
    result
}

impl Luma {
    pub(crate) fn quick_sound_profiles(&self) -> Vec<(String, String)> {
        let mut items: Vec<_> = profiles(&self.data["soundProfiles"])
            .into_iter()
            .map(|row| {
                (
                    format!("saved/{}", string(&row["id"])),
                    string(&row["name"]).to_owned(),
                )
            })
            .collect();
        items.extend(
            graphic::PRESETS
                .iter()
                .enumerate()
                .map(|(i, (name, _))| (format!("preset/{i}"), tr(name).to_owned())),
        );
        items
    }

    pub(crate) fn apply_quick_sound(&mut self, key: &str) -> bool {
        if let Some(id) = key.strip_prefix("saved/") {
            if let Some(mut item) = profiles(&self.data["soundProfiles"])
                .into_iter()
                .find(|row| row["id"] == id)
            {
                self.temp["soundSelection"] = item["id"].take();
                self.replace_sound(item["eq"].take());
                return true;
            }
        } else if let Some(i) = key
            .strip_prefix("preset/")
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&i| i < graphic::PRESETS.len())
        {
            let mut eq = self.sound_eq();
            let n = graphic::size(&eq);
            graphic::apply_preset(&mut eq, n, i);
            self.temp["soundSelection"] = Value::Null;
            self.replace_sound(eq);
            return true;
        }
        false
    }

    pub(crate) fn can_undo_quick_sound(&self) -> bool {
        self.temp["soundUndo"]["eq"].is_object()
            && self.temp["soundUndo"]["scope"] == self.sound_scope()
    }
    pub(crate) fn undo_quick_sound(&mut self) {
        if self.can_undo_quick_sound() {
            self.undo_profile();
        }
    }

    pub(super) fn replace_sound(&mut self, mut eq: Value) {
        if !eq.is_object() {
            return;
        }
        let current = self.sound_eq();
        eq["profile"] = current["profile"].clone();
        let mark = (self.player.duration > 0. && self.player.started && !self.player.loading)
            .then_some(self.player.elapsed);
        self.temp["soundUndo"] = json!({"scope":self.sound_scope(),"eq":current,"serial":self.player.serial,"mark":mark});
        self.sound_commit(eq);
    }

    fn undo_profile(&mut self) {
        if self.temp["soundUndo"]["scope"] != self.sound_scope() {
            return;
        }
        let undo = self.temp["soundUndo"].take();
        self.replace_sound(undo["eq"].clone());
        if let Some(mark) = undo["mark"].as_f64().filter(|_| {
            undo["serial"] == self.player.serial && self.player.started && !self.player.loading
        }) {
            self.temp["soundUndo"]["mark"] = json!(mark);
            self.position(mark);
        }
    }

    pub(super) fn sound_undo_button(&mut self, ui: &mut Ui) {
        let undo = &self.temp["soundUndo"];
        if !undo.is_object() || undo["scope"] != self.sound_scope() {
            return;
        }
        let mark = undo["mark"]
            .as_f64()
            .filter(|_| undo["serial"] == self.player.serial);
        let label = mark
            .map(|v| format!("A/B · {}", clock(v)))
            .unwrap_or_else(|| say("Вернуть предыдущий", "Swap with previous").into());
        if action(ui, &label) {
            self.undo_profile();
        }
    }

    /// The "next sound profile" keyboard shortcut shares the same path as
    /// pressing Apply. It leaves the remembered volume and output unchanged.
    pub(crate) fn cycle_sound_profile(&mut self) {
        let entries = profiles(&self.data["soundProfiles"]);
        if entries.is_empty() {
            self.notice(say(
                "Сохраните профиль звука в эквалайзере",
                "Save a sound profile in the equalizer first",
            ));
            return;
        }
        let current = entries
            .iter()
            .position(|v| v["id"] == self.temp["soundSelection"]);
        let next = current.map_or(0, |i| (i + 1) % entries.len());
        let entry = &entries[next];
        self.temp["soundSelection"] = entry["id"].clone();
        self.replace_sound(entry["eq"].clone());
        self.notice(format!(
            "{} · {}",
            say("Профиль звука", "Sound profile"),
            string(&entry["name"])
        ));
    }

    fn save_sound_profile(&mut self, name: &str, mut entries: Vec<Value>) {
        let name = normalize_name(name);
        if name.is_empty() {
            return;
        }
        if entries.len() >= LIMIT {
            self.notice(say(
                "Сохранено 32 профиля. Удалите ненужный.",
                "32 profiles saved. Remove an unused profile.",
            ));
            return;
        }
        if entries
            .iter()
            .any(|v| string(&v["name"]).to_lowercase() == name.to_lowercase())
        {
            self.notice(say("Такое имя уже занято", "This name is already in use"));
            return;
        }
        let Some(eq) = snapshot(&self.sound_eq()) else {
            return;
        };
        let id = Uuid::new_v4().to_string();
        entries.push(json!({"id":id,"name":name,"eq":eq}));
        self.put("soundProfiles", Value::Array(entries));
        self.temp["soundSelection"] = json!(id);
        self.temp["removeSound"] = Value::Null;
        self.temp["soundName"] = Value::Null;
        self.notice(say("Профиль звука сохранён", "Sound profile saved"));
    }

    pub(super) fn profile_page(&mut self, ui: &mut Ui) {
        let mut entries = profiles(&self.data["soundProfiles"]);
        let mut draft = string(&self.temp["soundName"]).to_owned();
        let response = ui.add(
            TextEdit::singleline(&mut draft)
                .id_salt("soundName")
                .char_limit(48)
                .hint_text(say("Например, для работы", "For example, Focus"))
                .desired_width((ui.available_width() - 18.).max(60.))
                .margin(Margin::symmetric(10, 8)),
        );
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::TextEdit,
                response.enabled(),
                say("Имя профиля звука", "Sound profile name"),
            )
        });
        if response.changed() {
            self.temp["soundName"] = json!(draft);
        }
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let can_save = !normalize_name(&draft).is_empty();
        let save = ui
            .add_enabled_ui(can_save, |ui| {
                action(ui, say("Сохранить звук", "Save sound"))
            })
            .inner;
        if can_save && (save || enter) {
            self.save_sound_profile(&draft, entries);
            return;
        }
        if entries.is_empty() {
            return;
        }
        let selected = entries
            .iter()
            .position(|e| e["id"] == self.temp["soundSelection"])
            .unwrap_or(0);
        let entry = &entries[selected];
        if let Some(i) = choice_rows(
            ui,
            "soundProfile",
            say("Мой профиль", "My profile"),
            Some(selected),
            entries.len(),
            |i| string(&entries[i]["name"]).into(),
        ) {
            self.temp["soundSelection"] = entries[i]["id"].clone();
            self.temp["removeSound"] = Value::Null;
            return;
        }
        let mut remove = false;
        ui.horizontal_wrapped(|ui| {
            if action(ui, say("Применить", "Apply")) {
                self.temp["soundSelection"] = entry["id"].clone();
                self.replace_sound(entry["eq"].clone());
                self.notice(say("Профиль применён", "Profile applied"));
            }
            self.sound_undo_button(ui);
            if self.sound_device()["id"].is_string()
                && action(ui, say("Назначить выходу", "Assign to output"))
            {
                self.sound_remember(true, Some(entry["eq"].clone()));
                self.notice(if self.sound_specific() {
                    say(
                        "Сохранено для выхода. Для этой записи выбран отдельный звук.",
                        "Output saved. This track has its own sound settings.",
                    )
                } else {
                    say(
                        "Профиль сохранён для этого выхода",
                        "Profile saved for this output",
                    )
                });
            }
            if self.temp["removeSound"] == entry["id"] {
                if action(ui, say("Подтвердить удаление", "Confirm removal")) {
                    remove = true;
                }
                if action(ui, "Отмена") {
                    self.temp["removeSound"] = Value::Null;
                }
            } else if action(ui, say("Удалить профиль", "Remove profile")) {
                self.temp["removeSound"] = entry["id"].clone();
            }
        });
        if remove {
            entries.remove(selected);
            self.put("soundProfiles", Value::Array(entries));
            self.temp["removeSound"] = Value::Null;
            self.temp["soundSelection"] = Value::Null;
        }
        caption(
            ui,
            say(
                "A/B переключает два набора с той же позиции.",
                "A/B switches between two settings from the same position.",
            ),
        );
        if let Some(name) = self.sound_device()["name"].as_str() {
            caption(
                ui,
                &format!("{} · {name}", say("Текущий выход", "Current output")),
            );
        }
    }

    fn calibration_answer(&mut self, answer: i8) {
        self.fire("calibration", json!([null]));
        let mut answers = rows(&self.temp["calibration"]).to_vec();
        answers.push(json!(answer));
        if answers.len() < 4 {
            self.temp["calibration"] = Value::Array(answers);
            return;
        }
        let mut eq = self.sound_eq();
        eq["bands"] = json!(12);
        state::object(&mut eq).remove("activeGrid");
        eq["gains"] = Value::Array(
            answers
                .iter()
                .take(4)
                .flat_map(|v| std::iter::repeat_n(v.clone(), 3))
                .collect(),
        );
        self.replace_sound(eq);
        self.temp["calibration"] = Value::Null;
        self.notice("Персональная коррекция применена");
    }

    pub(super) fn calibration_page(&mut self, ui: &mut Ui) {
        if !self.temp["calibration"].is_array() {
            caption(
                ui,
                "Оцените комфортную громкость четырёх полос на одном звуке. Это настройка по предпочтениям.",
            );
            if action(ui, "Начать тест") {
                self.temp["calibration"] = json!([]);
                self.temp["calibrationScope"] = self.sound_scope();
            }
            return;
        }
        if self.temp["calibrationScope"] != self.sound_scope() {
            self.temp["calibration"] = Value::Null;
            self.fire("calibration", json!([null]));
            return;
        }
        let index = rows(&self.temp["calibration"]).len().min(3);
        let center = CENTERS[index];
        caption(ui, &format!("{} / 4 · {}", index + 1, hz(center as f64)));
        let enabled = self.volume() > 0. && center * 2 < self.sample_rate();
        if !enabled {
            caption(
                ui,
                say(
                    "Проверьте громкость и частоту вывода.",
                    "Check volume and output sample rate.",
                ),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled_ui(enabled, |ui| action(ui, "Послушать"))
                .inner
            {
                self.action("calibration", json!([center]));
            }
            for (name, answer) in [("Тихо", 3), ("Комфортно", 0), ("Громко", -3)]
            {
                if action(ui, name) {
                    self.calibration_answer(answer);
                }
            }
            if action(ui, "Отмена") {
                self.fire("calibration", json!([null]));
                self.temp["calibration"] = Value::Null;
            }
        });
    }
}
