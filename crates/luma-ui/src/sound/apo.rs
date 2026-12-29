//! Safe declarative subset of Equalizer APO. The host opens one user-picked
//! file. Paths, includes, executable commands and raw lines never leave here.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

static PEAK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^filter(?:\s+[0-9]+)?:\s*on\s+pk\s+fc\s+([+]?[0-9]+(?:[.,][0-9]+)?)\s*hz\s+gain\s+([+-]?[0-9]+(?:[.,][0-9]+)?)\s*db\s+q\s+([+]?[0-9]+(?:[.,][0-9]+)?)$").expect("literal PK number syntax")
});
static PRE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^preamp:\s*([+-]?[0-9]+(?:[.,][0-9]+)?)\s*db$").expect("literal Preamp syntax")
});
static OFF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^filter(?:\s+[0-9]+)?:\s*off\b").expect("literal disabled-filter syntax")
});
static KIND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:filter(?:\s+[0-9]+)?:\s*on\s+)?(pk|ls|hs|lp|hp|preamp|include|graphiceq|channel|device)\b").expect("literal directive list")
});

fn decimal(text: &str) -> Option<f64> {
    text.replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn parse(text: &str) -> Option<Value> {
    if text.len() > 65536 || text.contains('\0') {
        return None;
    }
    let normalized = text
        .trim_start_matches('\u{feff}')
        .trim_end()
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut preamp = None;
    let mut accepted = Vec::new();
    let mut off = 0;
    let mut unsupported = vec![];
    for (i, line) in normalized.split('\n').enumerate() {
        if i >= 256 {
            return None;
        }
        let input = line.split('#').next().unwrap_or("").trim();
        if input.is_empty() {
            continue;
        }
        if OFF.is_match(input) {
            off += 1;
            continue;
        }
        if preamp.is_none()
            && let Some(cap) = PRE.captures(input)
            && let Some(db) = decimal(&cap[1]).filter(|v| v.abs() <= 12.)
        {
            preamp = Some(db);
            continue;
        }
        if let Some(cap) = PEAK.captures(input)
            && let (Some(hz), Some(db), Some(q)) =
                (decimal(&cap[1]), decimal(&cap[2]), decimal(&cap[3]))
        {
            let row = json!({"hz":hz,"db":db,"q":q});
            if !super::parametric::bands(&json!([row])).is_empty() {
                accepted.push(json!({"line":i+1,"band":row,"checked":accepted.len()<6}));
                continue;
            }
        }
        let kind = KIND
            .captures(input)
            .map_or_else(|| "—".into(), |c| c[1].to_ascii_uppercase());
        unsupported.push(format!("#{} {kind}", i + 1));
    }
    if preamp.is_none() && accepted.is_empty() {
        return None;
    }
    Some(
        json!({"preamp":preamp,"off":off,"unsupported":unsupported.join(", "),"accepted":accepted}),
    )
}

fn patch(apo: &Value) -> Option<Value> {
    let mut change = json!({});
    if let Some(db) = apo["preamp"].as_f64().filter(|v| v.abs() <= 12.) {
        change["auto"] = json!(false);
        change["preamp"] = json!(db);
    }
    let picked: Vec<_> = rows(&apo["accepted"])
        .iter()
        .filter(|v| v["checked"] == true)
        .map(|v| v["band"].clone())
        .collect();
    if picked.len() > 6 {
        return None;
    }
    if !picked.is_empty() {
        change["peq"] = Value::Array(picked);
        change["peqBypass"] = json!(false);
    } else if change["preamp"].is_null() {
        return None;
    }
    Some(change)
}

impl Luma {
    fn choose_apo(&mut self) {
        if self.temp["openingApo"] == true {
            return;
        }
        self.temp["openingApo"] = json!(true);
        self.call("pickApo",json!([]),|app,result|{
            app.temp["openingApo"]=Value::Null;
            match result{
                Ok(Value::Null)=>{}
                Ok(text)=>{
                    if let Some(preview)=text.as_str().and_then(parse){
                        app.temp["apo"]=preview;
                    }else{
                        app.temp["apo"]=Value::Null;
                        app.notice(say("Проверьте кодировку, размер и наличие Preamp или включённых фильтров PK.","Check the encoding, file size and any Preamp or enabled PK entries."));
                    }
                }
                Err(message)=>app.notice(message),
            }
        });
    }

    pub(super) fn apo_page(&mut self, ui: &mut Ui) {
        caption(
            ui,
            say(
                "TXT или CFG в UTF-8/16. До 64 КиБ и 256 строк. Поддерживаются Preamp и включённые фильтры PK.",
                "UTF-8/16 TXT or CFG files up to 64 KiB and 256 lines. Supports Preamp and enabled PK filters.",
            ),
        );
        let label = if self.temp["apo"].is_object() {
            say("Выбрать другой файл", "Choose another file")
        } else {
            say("Выбрать файл APO", "Choose APO file")
        };
        if ui
            .add_enabled_ui(self.temp["openingApo"] != true, |ui| action(ui, label))
            .inner
        {
            self.choose_apo();
        }
        let preview = &mut self.temp["apo"];
        if !preview.is_object() {
            return;
        }
        if let Some(value) = preview["preamp"].as_f64() {
            caption(ui, &format!("{} · {}", tr("Предусиление EQ"), db(value)));
        }
        if let Some(accepted) = preview["accepted"].as_array_mut().filter(|v| !v.is_empty()) {
            let mut selected = accepted.iter().filter(|row| row["checked"] == true).count();
            caption(
                ui,
                &format!(
                    "{} · {selected} / 6",
                    say("Заменить текущие полосы PEQ", "Replace current PEQ bands")
                ),
            );
            ScrollArea::vertical()
                .id_salt("apo bands")
                .max_height(240.)
                .show(ui, |ui| {
                    for row in accepted {
                        let mut checked = row["checked"] == true;
                        let band = &row["band"];
                        let name = format!(
                            "#{} · {} · {} · Q {}",
                            row["line"],
                            hz(num(&band["hz"], 0.)),
                            db(num(&band["db"], 0.)),
                            number(num(&band["q"], 1.))
                        );
                        if ui
                            .add_enabled(checked || selected < 6, Checkbox::new(&mut checked, name))
                            .changed()
                        {
                            row["checked"] = json!(checked);
                            if checked {
                                selected += 1;
                            } else {
                                selected = selected.saturating_sub(1);
                            }
                        }
                    }
                });
        }
        if num(&preview["off"], 0.) > 0. {
            caption(
                ui,
                &format!("{} · {}", say("Отключено", "Disabled"), preview["off"]),
            );
        }
        if let Some(skipped) = preview["unsupported"].as_str().filter(|v| !v.is_empty()) {
            caption(
                ui,
                &format!("{} · {skipped}", say("Пропущенные строки", "Skipped lines")),
            );
        }
        let change = patch(preview);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled_ui(change.is_some(), |ui| {
                    action(ui, say("Применить APO", "Apply APO"))
                })
                .inner
                && let Some(change) = change
            {
                let mut eq = self.sound_eq();
                merge(&mut eq, change);
                self.replace_sound(eq);
                self.temp["apo"] = Value::Null;
                self.notice(say("Настройки APO применены", "APO settings applied"));
            }
            if action(ui, "Отмена") {
                self.temp["apo"] = Value::Null;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apo_never_resolves_or_reports_supplied_paths() {
        let text = "\u{feff}Preamp: -2,5 dB\r\nInclude: C:\\private.txt\r\nFilter 1: OFF PK\rFilter: ON PK Fc 250 Hz Gain +2,5 dB Q 0.8 # demo\nFilter 3: ON LS Fc 10 Hz";
        let result = parse(text).unwrap();
        assert_eq!(result["off"], 1);
        assert_eq!(result["unsupported"], "#2 INCLUDE, #5 LS");
        assert!(!result.to_string().contains("private"));
        assert_eq!(
            patch(&result).unwrap(),
            json!({"auto":false,"preamp":-2.5,"peq":[{"hz":250.0,"db":2.5,"q":0.8}],"peqBypass":false})
        );
    }
    #[test]
    fn apo_rejects_bad_values_and_caps_selected_filters() {
        for text in [
            "Preamp: 15 dB",
            "Preamp: 0 dB\0",
            "Include: test",
            "Filter: ON PK Fc 0 Hz Gain 2 dB Q 1",
        ] {
            assert!(parse(text).is_none());
        }
        assert!(parse(&format!("{}Preamp: 0 dB", "\n".repeat(256))).is_none());
        assert!(parse(&format!("Preamp: 0 dB#{}", "x".repeat(65536))).is_none());
        let mut result = parse(&"Filter: ON PK Fc 123 Hz Gain 1 dB Q 1\n".repeat(7)).unwrap();
        assert_eq!(rows(&patch(&result).unwrap()["peq"]).len(), 6);
        result["accepted"][6]["checked"] = json!(true);
        assert!(patch(&result).is_none());
    }
}
