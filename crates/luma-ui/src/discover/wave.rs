use super::*;
const STATE: &str = "discoveryWave";

fn public_query(s: &str) -> bool {
    let s = s.to_lowercase();
    !s.trim().is_empty()
        && !s.contains(['\\', '/', '@', '='])
        && !s.contains("token")
        && !s.contains("://")
        && !s.contains("oauth")
        && !s.contains("bearer ")
}
impl Luma {
    pub(super) fn wave_view(&mut self, ui: &mut Ui) {
        let account = self.remote["account"].is_object();
        let private = self.discovery_private();
        if self.temp[STATE]["private"] != private {
            self.temp[STATE] = json!({"private":private,"generation":seed()});
        }
        if self.nav.drawer != "wave" {
            title(ui, say("Подборка", "Mixes"));
        }
        group(ui, |ui| {
            if pill(
                ui,
                "AudioLines",
                say("Sense · из своих файлов", "Sense · from your files"),
                false,
            ) {
                self.navigate("sense");
            }
            if pill(ui, "Timer", say("Микс по времени", "Timed mix"), false) {
                self.drawer("mix");
            }
            if pill(ui, "Compass", say("Открытия", "Discover"), false) {
                self.navigate("discover");
            }
        });
        if !private {
            group(ui, |ui| {
                subtitle(ui, say("По описанию", "Describe the music"));
                let field = edit(
                    ui,
                    &mut self.temp[STATE]["query"],
                    say("Музыка или настроение", "Music or mood"),
                    180,
                    ui.available_width(),
                );
                let query = string(&self.temp[STATE]["query"]).trim().to_owned();
                if field.changed() {
                    self.discovery_mark(STATE);
                    self.temp[STATE]["busy"] = json!(false);
                    self.temp[STATE]["error"] = Value::Null;
                }
                let allowed = public_query(&query);
                if self.temp[STATE]["busy"] == true {
                    if pill(ui, "X", say("Отменить подбор", "Cancel"), false) {
                        self.discovery_mark(STATE);
                        self.temp[STATE]["busy"] = json!(false);
                    }
                } else if allowed {
                    if pill(ui, "Search", say("Собрать по описанию", "Make a mix"), true)
                        || is_enter(ui, &field)
                    {
                        self.wave_from_query(&query);
                    }
                } else if !query.is_empty() {
                    message(
                        ui,
                        say(
                            "Укажите музыкальный стиль или настроение без ссылок и путей к файлам.",
                            "Use a genre or mood without links or file paths.",
                        ),
                    );
                } else {
                    message(
                        ui,
                        say(
                            "Поиск по каталогу Яндекс Музыки",
                            "Search the Yandex Music catalog",
                        ),
                    );
                }
                failure(ui, &self.temp[STATE]["error"]);
                subtitle(ui, say("Без повторов", "Avoid repeats"));
                ui.horizontal_wrapped(|ui| {
                    for (n, ru, en) in [
                        (0, "Выкл.", "Off"),
                        (1, "Сутки", "Day"),
                        (7, "Неделя", "Week"),
                        (30, "Месяц", "Month"),
                    ] {
                        let active = num(&self.settings()["noRepeat"], 0.) == n as f64;
                        if pill(ui, "", say(ru, en), active) {
                            self.set("noRepeat", json!(n));
                        }
                    }
                });
            });
        } else {
            message(
                ui,
                say(
                    "В приватном режиме используйте Sense для поиска по описанию на устройстве.",
                    "For private queries use Sense on this device.",
                ),
            );
        }
        group(ui, |ui| {
            let label = if account {
                say("Моя волна", "My wave")
            } else {
                say("На основе чарта", "Based on the chart")
            };
            if pill(ui, "Radio", label, true) {
                self.close_wave();
                self.start_wave(None);
            }
            if self.discovery_favorites().next().is_some()
                && pill(ui, "Heart", say("Из любимых", "From favorites"), false)
            {
                let mut ids = std::collections::HashSet::new();
                let mut list = self
                    .discovery_favorites()
                    .filter(|t| t["unavailable"] != true && ids.insert(id_of(t)))
                    .cloned()
                    .collect::<Vec<_>>();
                let mut rng = planning::Random::Seed(seed());
                for i in (1..list.len()).rev() {
                    list.swap(i, (rng.draw() * (i + 1) as f64) as usize);
                }
                if list.is_empty() {
                    self.notice(say(
                        "Любимые треки недоступны.",
                        "Your favorites are unavailable.",
                    ));
                } else {
                    self.close_wave();
                    self.play_rows(Value::Array(list), 0, true);
                }
            }
            let t = &self.player.active;
            if t.is_object()
                && !t["file"].is_string()
                && pill(
                    ui,
                    "AudioLines",
                    &format!(
                        "{} «{}»",
                        say("Похожие на", "Similar to"),
                        string(&t["title"])
                    ),
                    false,
                )
            {
                let seed = t.clone();
                self.close_wave();
                self.start_wave(Some(seed));
            }
            if !account
                && pill(
                    ui,
                    "UserRound",
                    say("Войти через Яндекс", "Sign in with Yandex"),
                    false,
                )
            {
                self.close_wave();
                self.begin_login();
            }
        });
    }
    fn close_wave(&mut self) {
        self.discovery_mark(STATE);
        self.temp[STATE]["busy"] = json!(false);
        if self.nav.drawer == "wave" {
            self.drawer("wave");
        }
    }
    fn wave_from_query(&mut self, query: &str) {
        if self.discovery_private() || !public_query(query) || self.temp[STATE]["busy"] == true {
            return;
        }
        let terms = planning::describe(query);
        if terms.is_empty() {
            return;
        }
        let serial = self.player.serial;
        let gen_id = self.discovery_mark(STATE);
        self.temp[STATE]["busy"] = json!(true);
        self.temp[STATE]["error"] = Value::Null;
        self.temp[STATE]["pending"] = json!(terms.len());
        self.temp[STATE]["pages"] = Value::Array(vec![Value::Null; terms.len()]);
        for (i, q) in terms.into_iter().enumerate() {
            self.call("search", json!([q, 0]), move |app, res| {
                if app.temp[STATE]["generation"] != gen_id {
                    return;
                }
                if app.discovery_private()
                    || serial != app.player.serial
                    || (app.nav.drawer != "wave" && app.nav.page != "wave")
                {
                    app.discovery_mark(STATE);
                    app.temp[STATE]["busy"] = json!(false);
                    app.temp[STATE]["pages"] = Value::Null;
                    return;
                }
                app.temp[STATE]["pages"][i] = res.unwrap_or_default();
                let pending = app.temp[STATE]["pending"]
                    .as_u64()
                    .unwrap_or_default()
                    .saturating_sub(1);
                app.temp[STATE]["pending"] = json!(pending);
                if pending != 0 {
                    return;
                }
                app.temp[STATE]["busy"] = json!(false);
                let pages = app.temp[STATE]["pages"].take();
                let days = num(&app.settings()["noRepeat"], 0.);
                match planning::discover(
                    rows(&pages),
                    rows(&app.data["journal"]),
                    days,
                    millis() as i64,
                ) {
                    Ok(list) if !list.is_empty() => {
                        app.close_wave();
                        app.play_rows(Value::Array(list), 0, true);
                    }
                    Ok(_) => {
                        app.temp[STATE]["error"] = json!(say(
                            "Попробуйте другой запрос или сократите срок без повторов.",
                            "Change your query or shorten the no-repeat period."
                        ))
                    }
                    Err(err) => app.temp[STATE]["error"] = json!(err),
                }
            });
        }
    }
}
