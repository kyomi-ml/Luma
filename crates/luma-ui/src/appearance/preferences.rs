//! Portable settings, version 1. Theme exchange deliberately has a separate
//! schema. Never serialize the profile object, device map or the access tokens.
use super::*;
use crate::sound::{neutral_eq, portable_eq};

const FLAGS: [&str; 22] = [
    "autoplay",
    "motion",
    "backgroundMotion",
    "solid",
    "tray",
    "slowed",
    "normalize",
    "adaptiveTransition",
    "gapless",
    "skipSilence",
    "trimLong",
    "resume",
    "privateMode",
    "artMotion",
    "tint",
    "eco",
    "fullscreenSaver",
    "batterySaver",
    "sounds",
    "pauseDisconnect",
    "skipUnavailable",
    "vinylArtwork",
];

fn portable(settings: &Value, eq: &Value) -> Option<Value> {
    let mut out = json!({});
    for key in FLAGS {
        if settings[key].is_boolean() {
            out[key] = settings[key].clone();
        }
    }
    let options: [(&str, &[&str]); 7] = [
        ("language", &["ru", "en"]),
        ("silver", &["black", "graphite", "silver"]),
        ("vinylFinish", &["black", "graphite", "silver"]),
        ("stage", &["Обложка", "Винил", "Текст"]),
        ("replayGain", &["adaptive", "track", "album", "lufs"]),
        ("fadeCurve", &["linear", "equalPower"]),
        ("localContinuation", &["stop", "library", "catalog"]),
    ];
    for (key, choices) in options {
        if choices.contains(&string(&settings[key])) {
            out[key] = settings[key].clone();
        }
    }
    if settings["quality"] == "best"
        || matches!(settings["quality"].as_u64(), Some(128 | 192 | 320))
    {
        out["quality"] = settings["quality"].clone();
    }
    for (key, min, max) in [
        ("glass", 0., 100.),
        ("fade", 0., 8.),
        ("sleepFade", 0., 12.),
        ("lufsTarget", -23., -10.),
        ("rate", 0.5, 2.),
        ("soundVolume", 0., 1.),
        ("noRepeat", 0., 365.),
    ] {
        if settings[key]
            .as_f64()
            .is_some_and(|n| (min..=max).contains(&n))
        {
            out[key] = settings[key].clone();
        }
    }
    let sound = portable_eq(eq, true)?;
    Some(json!({"version":1,"settings":out,"eq":sound}))
}
fn parse(raw: &Value) -> Option<Value> {
    if raw["version"] != 1 || !raw["settings"].is_object() {
        return None;
    }
    portable(&raw["settings"], &raw["eq"])
}

impl Luma {
    /// An exchange file carries the profile's base EQ. Neither a per-track
    /// override nor a device-specific calibration may replace that base.
    fn export_preferences(&self) -> Option<Value> {
        let eq = &self.data["eq"];
        if eq.is_null() {
            portable(self.settings(), &neutral_eq())
        } else {
            portable(self.settings(), eq)
        }
    }
    fn apply_preferences(&mut self, raw: &Value) -> bool {
        let Some(mut clean) = parse(raw) else {
            return false;
        };
        let privacy = clean["settings"]["privateMode"].is_boolean()
            && clean["settings"]["privateMode"] != self.settings()["privateMode"];
        let tray = clean["settings"]["tray"].is_boolean()
            && clean["settings"]["tray"] != self.settings()["tray"];
        merge(&mut self.data["settings"], clean["settings"].take());
        self.put("eq", clean["eq"].take());
        self.changed("settings");
        self.temp["soundUndo"] = Value::Null;
        self.temp["soundSelection"] = Value::Null;
        if tray {
            self.fire("tray", json!([self.settings()["tray"] == true]));
        }
        if privacy {
            self.apply_settings("privateMode");
        } else {
            self.configure();
        }
        true
    }

    pub(crate) fn preferences_ui(&mut self, ui: &mut Ui) {
        ui.push_id("portable-preferences",|ui|{
            heading(ui,say("Перенос настроек","Transfer settings"));
            caption(ui,say("Эквалайзер, интерфейс и воспроизведение. Данные входа, история, обои, пути и привязки устройств исключены.",
                "Equalizer, appearance and playback only. Sign-in data, history, backgrounds, paths and device bindings stay on this PC."));
            if self.temp["portableSettings"].is_object(){
                let patch=&self.temp["portableSettings"];
                let count=patch["settings"].as_object().map_or(0,|m|m.len());
                caption(ui,&format!("{} · {count}     {} · {}",
                    say("Настройки","Settings"),say("Полосы эквалайзера","EQ bands"),
                    if patch["eq"]["activeGrid"].is_number(){&patch["eq"]["activeGrid"]}else{&patch["eq"]["bands"]}));
                if self.settings()["privateMode"]==true && patch["settings"]["privateMode"]==false{
                    caption(ui,say("После применения приватный режим выключится.","Applying these settings will disable private mode."));
                }
                ui.horizontal_wrapped(|ui|{
                    if action(ui,say("Применить настройки","Apply settings")){
                        let raw=self.temp["portableSettings"].take();
                        if self.apply_preferences(&raw){self.notice(say("Настройки загружены","Settings imported"));}
                    }
                    if action(ui,say("Отмена","Cancel")){self.temp["portableSettings"]=Value::Null;}
                });
                return
            }
            ui.add_enabled_ui(self.temp["settingsBusy"]!=true,|ui|{
                ui.horizontal_wrapped(|ui|{
                    if action(ui,say("Экспорт","Export")){
                        if let Some(data)=self.export_preferences(){
                            self.temp["settingsBusy"]=json!(true);
                            self.call("exportJson",json!(["settings",data]),|app,answer|{
                                app.temp["settingsBusy"]=Value::Null;
                                match answer{
                                    Ok(Value::Bool(true))=>app.notice(say("Настройки сохранены","Settings exported")),
                                    Err(e)=>app.notice(if english(){"Could not save your settings".into()}else{e}),
                                    _=>{}
                                }
                            });
                        }else{self.notice(say("Проверьте параметры эквалайзера.","Check your equalizer settings."));}
                    }
                    if action(ui,say("Импорт","Import")){
                        self.temp["settingsBusy"]=json!(true);
                        self.call("appearance.preferences",json!([]),|app,answer|{
                            app.temp["settingsBusy"]=Value::Null;
                            match answer{
                                Ok(Value::Null)=>{},
                                Ok(raw)=>if let Some(clean)=parse(&raw){app.temp["portableSettings"]=clean}
                                    else{app.notice(say("Проверьте файл настроек Luma версии 1.","Choose a valid version 1 Luma settings file."));},
                                Err(e)=>app.notice(if english(){"Could not open the settings file.".into()}else{e}),
                            }
                        });
                    }
                });
            });
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_account_device_or_unknown_data_in_exchange() {
        let settings = json!({"language":"en","silver":"silver","glass":20,"quality":320,"fade":2,"rate":0.85,
            "privateMode":true,"history":"private","keys":{"mute":"private"},"repo":"private","outputSound":{"id":"private"},
            "outputs":{"private":"x"},"updates":false,"materialId":"private","discord":true,
            "clientId":"private","lufsTarget":-50,"sleepFade":17,"soundVolume":"bad"});
        let mut eq = neutral_eq();
        eq["effect"] = json!("private");
        eq["profile"] = json!("private");
        eq["activeGrid"] = json!(10);
        eq["grids"] = json!({"10":[0,1,2,3,4,5,6,7,8,9],"15":[1,2,3]});
        eq["peq"] = json!([{"hz":1000,"q":1.1,"db":-2,"enabled":false,"debug":"private"},{"hz":40000,"q":1,"db":0}]);
        eq["balance"] = json!(0.8);
        eq["width"] = json!(3);
        eq["pitch"] = json!(-13);
        let clean = portable(&settings, &eq).unwrap();
        assert_eq!(parse(&clean).unwrap(), clean);
        assert_eq!(
            clean["settings"],
            json!({"language":"en","silver":"silver","glass":20,"quality":320,"fade":2,"rate":0.85,"privateMode":true})
        );
        assert_eq!(clean["eq"]["activeGrid"], 10);
        assert_eq!(clean["eq"]["pitch"], 0);
        assert_eq!(
            clean["eq"]["peq"],
            json!([{"hz":1000,"q":1.1,"db":-2,"enabled":false}])
        );
        assert!(clean["eq"].get("width").is_none());
        assert_eq!(clean["eq"]["balance"], 0.8);
        assert!(!clean.to_string().contains("\"private\""));
        eq["gains"][2] = json!(12.01);
        assert!(portable(&settings, &eq).is_none());
    }
    #[test]
    fn invalid_file_is_atomic_and_valid_patch_preserves_protected_values() {
        let mut app = Luma::with_context(Context::default(), Default::default());
        app.ready = true;
        app.data["settings"]["outputs"] = json!({"dev":"safe"});
        app.data["settings"]["discord"] = json!(false);
        let original = app.data.clone();
        let mut file = json!({"version":1,"settings":{"outputs":{},"language":"en","discord":true,"sounds":true},"eq":{}});
        assert!(!app.apply_preferences(&file));
        assert_eq!(app.data, original);
        file["eq"] = neutral_eq();
        file["version"] = json!(2);
        assert!(!app.apply_preferences(&file));
        file["version"] = json!(1);
        assert!(app.apply_preferences(&file));
        assert_eq!(app.settings()["language"], "en");
        assert_eq!(app.settings()["outputs"]["dev"], "safe");
        assert_eq!(app.settings()["discord"], false);
        assert_eq!(app.settings()["sounds"], true);
        assert!(app.requests().iter().all(|r| r.name == "configure"));
    }
}
