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
// QR modules have crisp square edges. Merge runs so even a fractional
// display scale produces only whole, adjacent physical pixels.
struct PairingCode {
    side: usize,
    runs: Vec<[usize; 3]>,
}
impl PairingCode {
    fn new(link: &str) -> Option<Self> {
        let code = QrCode::new(link).ok()?;
        let width = code.width();
        let mut runs = Vec::new();
        for y in 0..width {
            let mut x = 0;
            while x < width {
                if code[(x, y)] != Color::Dark {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < width && code[(x, y)] == Color::Dark {
                    x += 1;
                }
                runs.push([start + 4, y + 4, x - start]);
            }
        }
        Some(Self {
            side: width + 8,
            runs,
        })
    }
    fn show(&self, ui: &mut Ui) {
        let scale = ui.ctx().pixels_per_point();
        let cell = (192. * scale / self.side as f32).ceil() / scale;
        let size = Vec2::splat(cell * self.side as f32);
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        if !ui.is_rect_visible(r) {
            return;
        }
        let origin = (r.min * scale).round() / scale;
        let mut mesh = epaint::Mesh::default();
        mesh.add_colored_rect(Rect::from_min_size(origin, size), Color32::WHITE);
        for &[x, y, width] in &self.runs {
            let start = origin + vec2(x as f32, y as f32) * cell;
            mesh.add_colored_rect(
                Rect::from_min_size(start, vec2(cell * width as f32, cell)),
                Color32::BLACK,
            );
        }
        ui.painter().add(mesh);
    }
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
    qr: Option<PairingCode>,
    waiting: bool,
    binding: bool,
    keys_active: bool,
}
impl Luma {
    pub(super) fn hotkeys_init(&mut self) {
        self.bind_keys(
            self.settings()["keysOn"] == true,
            keys(&self.settings()["keys"]),
            false,
        );
    }
    fn save_keys(&mut self, active: bool, bindings: Value) {
        self.bind_keys(active, bindings, true);
    }
    fn bind_keys(&mut self, active: bool, bindings: Value, save: bool) {
        if self.connections.binding {
            return;
        }
        self.connections.binding = true;
        let next = if active { bindings.clone() } else { json!({}) };
        self.call("hotkeys", json!([next]), move |app, response| {
            app.connections.binding = false;
            match response {
                Ok(_) => {
                    app.connections.keys_active = active;
                    if save {
                        app.set("keysOn", json!(active));
                        app.set("keys", bindings);
                    }
                    app.temp["keyDraft"] = Value::Null;
                    app.temp["keyError"] = Value::Null;
                }
                Err(error) => {
                    // Shell retains the previously registered set on conflict.
                    // A failed startup has no active set, even if keysOn is saved.
                    app.temp["keyError"] = json!(error);
                    if !save {
                        app.notice(error);
                    }
                }
            }
        });
    }
    fn key_editor(&mut self, ui: &mut Ui) {
        ui.collapsing(tr("Глобальные сочетания клавиш"),|ui|{
            let mut active=self.connections.keys_active;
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
                if self.connections.qr.is_none() {
                    self.connections.qr=PairingCode::new(&link);
                }
                message(ui,"Наведите камеру телефона на QR-код. Любой, у кого есть эта ссылка, может управлять плеером в вашей сети.");
                if let Some(qr)=&self.connections.qr{
                    qr.show(ui);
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
    fn startup_conflict_preserves_saved_keys_and_allows_one_retry() {
        let mut a = Luma::with_context(Default::default(), Default::default());
        let saved = json!({"next":"Ctrl+Shift+N"});
        a.data["settings"]["keys"] = saved.clone();
        a.data["settings"]["keysOn"] = json!(true);
        a.hotkeys_init();
        let init = a.requests().pop().unwrap();
        assert_eq!(init.name, "hotkeys");
        a.receive(crate::Event::Result(init.id, Err("conflict".into())));
        assert!(!a.connections.keys_active);
        assert_eq!(a.temp["keyError"], "conflict");
        assert_eq!(a.settings()["keys"], saved);
        assert_eq!(a.settings()["keysOn"], true);
        a.save_keys(true, keys(&saved));
        a.save_keys(true, keys(&saved));
        let mut requests = a.requests();
        assert_eq!(requests.len(), 1);
        let retry = requests.pop().unwrap();
        assert_eq!(retry.args, init.args);
        a.receive(crate::Event::Result(retry.id, Ok(json!(true))));
        assert!(a.connections.keys_active);
        assert!(a.temp["keyError"].is_null());
        a.requests();
        a.save_keys(true, keys(&Value::Null));
        let edit = a.requests().pop().unwrap();
        a.receive(crate::Event::Result(edit.id, Err("conflict".into())));
        assert!(a.connections.keys_active);
        assert_eq!(a.settings()["keys"]["next"], saved["next"]);
    }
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
        let url = "http://127.0.0.1/test";
        let code = PairingCode::new(url).unwrap();
        let qr = QrCode::new(url).unwrap();
        assert_eq!(code.side, qr.width() + 8);
        let mut image = ColorImage::filled([code.side; 2], Color32::WHITE);
        for [x, y, width] in code.runs {
            assert!(x >= 4 && y >= 4 && x + width <= code.side - 4 && y < code.side - 4);
            for i in x..x + width {
                image[(i, y)] = Color32::BLACK;
            }
        }
        for y in 0..qr.width() {
            for x in 0..qr.width() {
                assert_eq!(
                    image[(x + 4, y + 4)] == Color32::BLACK,
                    qr[(x, y)] == Color::Dark
                );
            }
        }
        assert_eq!(image[(4, 4)], Color32::BLACK);
    }
}
