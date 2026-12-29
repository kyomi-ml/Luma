//! Windows and opt-in publications. Secrets such as QR data are held only
//! for the active local connection, never in the SQLite preferences.
use crate::{Luma, kit::*, rows, string};
use eframe::egui::*;
use qrcode::{Color, QrCode};
use serde_json::{Value, json};

const KEYS: [(&str, &str, &str); 8] = [
    ("prev", "Предыдущий", "Ctrl+Alt+Left"),
    ("toggle", "Играть / пауза", "Ctrl+Alt+Space"),
    ("next", "Следующий", "Ctrl+Alt+Right"),
    ("mute", "Выключить звук", "Ctrl+Alt+M"),
    ("like", "Поставить или убрать лайк", ""),
    ("sound", "Следующий профиль звука", ""),
    ("back10", "На 10 секунд назад", ""),
    ("forward10", "На 10 секунд вперёд", ""),
];
fn keys(saved: &Value) -> Value {
    let mut result = json!({});
    for (name, _, default) in KEYS {
        result[name] = if saved.is_null() {
            json!(default)
        } else {
            json!(string(&saved[name]))
        };
    }
    result
}
fn code_image(link: &str) -> Option<ColorImage> {
    let code = QrCode::new(link).ok()?;
    let width = code.width();
    let mut out = ColorImage::filled([width + 8, width + 8], Color32::WHITE);
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == Color::Dark {
                out[(x + 4, y + 4)] = Color32::BLACK;
            }
        }
    }
    Some(out)
}
fn app_id(text: &str) -> bool {
    text.is_empty()
        || (17..=20).contains(&text.len())
            && text.bytes().all(|c| c.is_ascii_digit())
            && text.parse::<u64>().is_ok()
}
fn copy(ui: &mut Ui, label: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        if action(ui, label) {
            ui.ctx().copy_text(value.to_owned());
        }
        ui.add(
            Label::new(RichText::new(value).small().color(MUTED))
                .wrap()
                .selectable(true),
        );
    });
}
#[derive(Default)]
pub(super) struct Connections {
    qr: Option<TextureHandle>,
    waiting: bool,
    binding: bool,
}
impl Luma {
    pub(super) fn hotkeys_init(&mut self) {
        let bindings = if self.settings()["keysOn"] == true {
            keys(&self.settings()["keys"])
        } else {
            json!({})
        };
        self.action("hotkeys", json!([bindings]));
    }
    fn save_keys(&mut self, active: bool, bindings: Value) {
        if self.connections.binding {
            return;
        }
        self.connections.binding = true;
        let next = if active { bindings.clone() } else { json!({}) };
        self.call("hotkeys", json!([next]), move |app, response| {
            app.connections.binding = false;
            match response {
                Ok(_) => {
                    app.set("keysOn", json!(active));
                    app.set("keys", bindings);
                    app.temp["keyDraft"] = Value::Null;
                    app.temp["keyError"] = Value::Null;
                }
                Err(error) => app.temp["keyError"] = json!(error),
            }
        });
    }
    fn key_editor(&mut self, ui: &mut Ui) {
        ui.collapsing(tr("Глобальные сочетания клавиш"),|ui|{
            let mut active=self.settings()["keysOn"]==true;
            let current=keys(&self.settings()["keys"]);
            let mut draft=if self.temp["keyDraft"].is_object(){self.temp["keyDraft"].clone()}else{current.clone()};
            ui.add_enabled_ui(!self.connections.binding,|ui|{
                if check(ui,"Управлять плеером из других программ",&mut active){
                    self.save_keys(active,draft.clone());
                }
                message(ui,"Укажите сочетание с Ctrl, Alt или Shift. Оставьте поле пустым, чтобы снять назначение.");
                for (id,name,_) in KEYS{
                    let mut text=string(&draft[id]).to_owned();
                    ui.push_id(id,|ui|split(ui,name,|ui|{
                        if ui.add(TextEdit::singleline(&mut text).hint_text("Ctrl+Alt+…").char_limit(60).desired_width(152.)).changed(){
                            draft[id]=json!(text.trim());self.temp["keyDraft"]=draft.clone();
                        }
                    }));
                }
                if let Some(msg)=self.temp["keyError"].as_str(){message(ui,msg);}
                ui.horizontal_wrapped(|ui|{
                    if ui.add_enabled_ui(draft!=current,|ui|action(ui,"Применить")).inner{self.save_keys(active,draft);}
                    if action(ui,"По умолчанию"){self.temp["keyDraft"]=keys(&Value::Null);}
                    if action(ui,"Отмена"){self.temp["keyDraft"]=Value::Null;self.temp["keyError"]=Value::Null;}
                });
            });
        });
    }
    fn startup_editor(&mut self, ui: &mut Ui) {
        let state = self.remote["startupStatus"].clone();
        if self.temp["errors"]["startupStatus"].is_string() {
            message(
                ui,
                "Не удалось изменить параметры запуска. Проверьте доступ и повторите.",
            );
            if action(ui, "Повторить") {
                self.fetch("startupStatus", json!([]), "startupStatus");
            }
        }
        let supported = state["supported"] == true;
        let problem = state["conflict"] == true;
        let tray = state["tray"] == true;
        for (key, name, enabled) in [
            (
                "enabled",
                "Открывать при входе в Windows",
                supported && !problem,
            ),
            (
                "hidden",
                "Запускать в трее",
                tray || state["hidden"] == true,
            ),
        ] {
            let mut value = state[key] == true;
            if ui
                .add_enabled_ui(
                    enabled && self.temp["retrieving"]["startupStatus"].is_null(),
                    |ui| check(ui, name, &mut value),
                )
                .inner
            {
                self.fetch(
                    "startupSet",
                    json!([{"key":key,"value":value}]),
                    "startupStatus",
                );
            }
        }
        if problem {
            message(
                ui,
                "Эта запись автозапуска уже занята. Измените её в настройках Windows.",
            );
        } else if !supported && !state.is_null() {
            message(ui, "Для автозапуска установите Luma из MSI.");
        } else if !tray {
            message(ui, "Значок трея недоступен. При запуске откроется окно.");
        } else {
            message(
                ui,
                "Настройки действуют на этом компьютере для текущего пользователя Windows.",
            );
        }
        ui.add_enabled_ui(self.nav.tray, |ui| {
            self.option(ui, "tray", "Сворачивать в трей при закрытии", false)
        });
        self.key_editor(ui);
    }
    fn discord_editor(&mut self, ui: &mut Ui) {
        ui.heading("Discord");
        self.option(ui, "discord", "Показывать, что я слушаю", false);
        if self.settings()["discord"] != true {
            return;
        }
        let hidden = self.player.private || self.settings()["privateMode"] == true;
        self.option(ui, "discordCover", "Обложка в Discord", true);
        self.option(ui, "discordArtist", "Исполнитель", true);
        self.option(ui, "discordLyrics", "Текст песни в статусе", false);
        if self.settings()["discordLyrics"] == true {
            message(ui, "Discord может обновлять строки с задержкой.");
        }
        message(
            ui,
            if hidden {
                "В приватном режиме сведения о треке скрыты."
            } else if !self.player.playing {
                "Включите трек"
            } else {
                match string(&self.remote["discord-status"]["status"]) {
                    "connected" => "Подключено",
                    "retrying" => "Повторное подключение…",
                    "error" => "Проверьте Discord и Application ID",
                    _ => "Подключение…",
                }
            },
        );
        ui.collapsing(tr("Дополнительно"),|ui|{
            let mut text=self.temp["appId"].as_str().unwrap_or_else(||string(&self.settings()["clientId"])).to_owned();
            ui.label("Application ID");
            ui.horizontal_wrapped(|ui|{
                if ui.add(TextEdit::singleline(&mut text).char_limit(20).hint_text("Luma")).changed(){self.temp["appId"]=json!(text.trim());}
                if ui.add_enabled_ui(app_id(text.trim()),|ui|action(ui,"Применить")).inner{
                    self.set("clientId",json!(text.trim()));self.temp["appId"]=Value::Null;
                }
                if action(ui,"Сбросить"){self.temp["appId"]=Value::Null;self.set("clientId",json!(""));}
            });
            if !app_id(text.trim()){message(ui,"Проверьте Application ID");}
            message(ui,"По умолчанию используется приложение Luma. Нужен только числовой ID, без токена и пароля.");
        });
    }
    fn widget_options(&mut self, ui: &mut Ui) {
        ui.collapsing(tr("Файлы для виджетов"), |ui| {
            self.option(ui, "widgetNow", "Текущий трек", false);
            if self.settings()["widgetNow"] != true {
                return;
            }
            self.option(ui, "widgetLyrics", "Текущая строка", false);
            if let Some(dir) = self.remote["widgets"]["folder"].as_str() {
                copy(ui, "JSON", &format!(r"{dir}\now-playing.json"));
                copy(ui, "Трек", &format!(r"{dir}\now-playing.txt"));
                if self.settings()["widgetLyrics"] == true {
                    copy(ui, "Текст", &format!(r"{dir}\lyrics.txt"));
                }
            } else if let Some(msg) = self.remote["widgets"]["error"].as_str() {
                message(ui, msg);
            } else {
                message(ui, "Путь к файлам появится при воспроизведении.");
            }
        });
    }
    fn obs_editor(&mut self, ui: &mut Ui) {
        ui.collapsing("OBS", |ui| {
            if self.settings()["privateMode"] == true {
                message(ui, "В приватном режиме сведения о треке скрыты.");
                return;
            }
            message(
                ui,
                "Добавьте в OBS источник «Браузер». Адрес действует только на этом компьютере.",
            );
            if self.remote["obs"]["url"].is_null() {
                if ui
                    .add_enabled_ui(!self.connections.waiting, |ui| {
                        action(ui, "Запустить источник OBS")
                    })
                    .inner
                {
                    self.connections.waiting = true;
                    let session = uuid::Uuid::new_v4().to_string();
                    self.call("obsStart", json!([session]), move |app, res| {
                        app.connections.waiting = false;
                        match res {
                            Ok(_) if app.settings()["privateMode"] == true => {
                                app.fire("obsStop", json!([session]))
                            }
                            Ok(mut obs) => {
                                obs["session"] = json!(session);
                                app.remote["obs"] = obs;
                                app.player.old_status.clear();
                            }
                            Err(e) => app.notice(e),
                        }
                    });
                }
            } else {
                copy(ui, "Скопировать адрес", string(&self.remote["obs"]["url"]));
                if action(ui, "Остановить") {
                    self.fire("obsStop", json!([self.remote["obs"]["session"]]));
                    self.remote["obs"] = Value::Null;
                }
            }
        });
    }
    fn phone(&mut self, ui: &mut Ui) {
        ui.collapsing(tr("Пульт"),|ui|{
            let link=string(&self.remote["remoteStatus"]["current"]).to_string();
            if !link.is_empty(){
                if self.connections.qr.is_none() && let Some(image)=code_image(&link){
                    self.connections.qr=Some(ui.ctx().load_texture("remote",image,TextureOptions::NEAREST));
                }
                message(ui,"Наведите камеру телефона на QR-код. Любой, у кого есть эта ссылка, может управлять плеером в вашей сети.");
                if let Some(qr)=&self.connections.qr{
                    let unit=ui.ctx().pixels_per_point();
                    let side=qr.size_vec2().x;
                    let size=(unit*192./side).ceil()*side/unit;
                    ui.image((qr.id(),Vec2::splat(size)));
                }
                copy(ui,"Скопировать ссылку",&link);
                if ui.add_enabled_ui(!self.connections.waiting,|ui|action(ui,"Выключить пульт")).inner{self.remote_control(Value::Null);}
            }else{
                self.connections.qr=None;
                message(ui,"Выберите Wi-Fi или Ethernet с локальным адресом");
                let ips=rows(&self.remote["remoteStatus"]["addresses"]).to_vec();
                ui.add_enabled_ui(!self.connections.waiting,|ui|{
                    for ip in ips{
                        if action(ui,string(&ip)){self.remote_control(ip);}
                    }
                    if action(ui,"Обновить список"){self.fetch("remoteStatus",json!([]),"remoteStatus");}
                });
                if let Some(e)=self.temp["errors"]["remoteStatus"].as_str(){message(ui,e);}
            }
        });
    }
    fn remote_control(&mut self, value: Value) {
        self.connections.waiting = true;
        self.connections.qr = None;
        self.call("remote", json!([value]), |app, res| {
            app.connections.waiting = false;
            app.temp["retrieving"]["remoteStatus"] = Value::Null;
            match res {
                Ok(url) => app.remote["remoteStatus"]["current"] = url,
                Err(e) => app.notice(e),
            }
        });
    }
    pub(super) fn drop_connections(&mut self) {
        self.connections.qr = None;
        self.remote["widgets"] = Value::Null;
        self.remote["obs"] = Value::Null;
        self.remote["remoteStatus"]["current"] = Value::Null;
        self.temp["retrieving"]["remoteStatus"] = Value::Null;
    }
    pub(super) fn integration_view(&mut self, ui: &mut Ui) {
        ui.heading("Windows");
        self.startup_editor(ui);
        self.option(ui, "smoothLyrics", "Текст в Smooth", false);
        if self.settings()["smoothLyrics"] == true {
            message(
                ui,
                "Текущая строка передаётся через медиасессию Windows. Для этого нужен синхронизированный текст.",
            );
        }
        self.discord_editor(ui);
        ui.heading(tr("Виджеты"));
        self.widget_options(ui);
        self.obs_editor(ui);
        self.phone(ui);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retained_bindings_and_opt_out() {
        let values = keys(&json!({"next":"Ctrl+Shift+N","retired":"Ctrl+Alt+L"}));
        assert_eq!(values["next"], "Ctrl+Shift+N");
        assert_eq!(values["prev"], "");
        assert!(values["retired"].is_null());
        assert_eq!(keys(&Value::Null)["prev"], "Ctrl+Alt+Left");
    }
    #[test]
    fn no_credentials_in_app_id() {
        assert!(!app_id("token"));
        assert!(!app_id("123"));
        assert!(app_id(""));
        assert!(app_id("1587174823493243142"));
    }
    #[test]
    fn qr_has_four_module_border() {
        let image = code_image("http://127.0.0.1/test").unwrap();
        assert_eq!(image.width(), image.height());
        for i in 0..image.width() {
            for j in 0..4 {
                assert_eq!(image[(i, j)], Color32::WHITE);
                assert_eq!(image[(j, i)], Color32::WHITE);
            }
        }
        assert_eq!(image[(4, 4)], Color32::BLACK);
    }
}
