use super::*;

const STATE: &str = "discoveryMix";
fn timing(settings: &Value) -> Value {
    let mut result = json!({});
    for k in [
        "rate",
        "slowed",
        "gapless",
        "fade",
        "adaptiveTransition",
        "trimLong",
        "skipSilence",
        "skipStart",
        "skipEnd",
    ] {
        result[k] = settings[k].clone();
    }
    result
}
fn finish(now: u64, seconds: f64, end: u64) -> String {
    let at = now.saturating_add((seconds * 1000.).round() as u64);
    let offset = ((at as f64 - end as f64) / 1000.).round();
    let tomorrow = planning::different_day(now as i64, at as i64);
    let prefix = if tomorrow {
        say("Завтра в", "Tomorrow at")
    } else {
        say("В", "At")
    };
    let difference = if offset == 0. {
        say("точно к цели", "on time").to_owned()
    } else {
        format!(
            "{} {}",
            clock(offset.abs()),
            if offset < 0. {
                say("раньше", "early")
            } else {
                say("позже", "late")
            }
        )
    };
    format!(
        "{prefix} {}  ·  {difference}",
        planning::local_time(at as i64, true)
    )
}
fn hint(s: &str) -> String {
    if let Some((note, count)) = s.split_once(" (+") {
        format!("{} (+{}", tr(note), count)
    } else {
        tr(s).to_owned()
    }
}
fn selector(ui: &mut Ui, id: &str, label: &str, v: &mut Value, values: &[(String, String)]) {
    // User-named playlists and genres are data, never translation keys.
    let current = values.iter().position(|(key, _)| key == string(v));
    if let Some(i) = crate::sound::widgets::choice_rows(ui, id, label, current, values.len(), |i| {
        values[i].1.as_str().into()
    }) {
        *v = json!(values[i].0);
    }
}
fn bpm(v: &Value) -> Option<u16> {
    let s = string(v).trim();
    if s.is_empty() {
        Some(0)
    } else {
        s.parse().ok().filter(|n| (30..=300).contains(n))
    }
}
impl Luma {
    fn mix_sources(&self) -> Vec<(String, String)> {
        let mut sources = Vec::new();
        if self.nav.page != "home" && !rows(self.collection()).is_empty() {
            sources.push((
                "current".to_owned(),
                say("Открытая подборка", "Current selection").into(),
            ));
        }
        let likes = self.discovery_favorites().next().is_some();
        if likes || !rows(&self.remote["chart"]).is_empty() {
            sources.push((
                "all".to_owned(),
                say("Чарт и любимые", "Chart and favorites").into(),
            ));
        }
        if likes {
            sources.push(("likes".to_owned(), say("Мне нравится", "Favorites").into()));
        }
        if !rows(&self.data["files"]).is_empty() {
            sources.push(("files".to_owned(), say("Мои файлы", "My files").into()));
        }
        sources.extend(
            rows(&self.data["lists"])
                .iter()
                .filter(|v| !rows(&v["tracks"]).is_empty())
                .map(|v| (format!("list:{}", id_of(v)), string(&v["title"]).to_owned())),
        );
        sources
    }
    fn mix_input(&self, source: &str) -> Value {
        match source {
            "files" => self.data["files"].clone(),
            "likes" => Value::Array(self.discovery_favorites().cloned().collect()),
            "all" => Value::Array(
                self.discovery_favorites()
                    .chain(rows(&self.remote["chart"]))
                    .cloned()
                    .collect(),
            ),
            "current"
                if matches!(
                    self.nav.page.as_str(),
                    "search" | "likes" | "library" | "files"
                ) =>
            {
                Value::Array(
                    (0..rows(self.collection()).len())
                        .map(|i| self.track_at(i).clone())
                        .collect(),
                )
            }
            "current" => self.collection().clone(),
            other => {
                let Some(id) = other.strip_prefix("list:") else {
                    return Value::Null;
                };
                rows(&self.data["lists"])
                    .iter()
                    .find(|v| id_of(v) == id)
                    .map(|v| v["tracks"].clone())
                    .unwrap_or_default()
            }
        }
    }
    pub(super) fn mix_view(&mut self, ui: &mut Ui) {
        let now = millis();
        if self.nav.drawer != "mix" {
            title(ui, say("Микс на время", "Timed mix"));
        }
        self.mix_progress(ui);
        let sources = self.mix_sources();
        if sources.is_empty() {
            message(
                ui,
                say(
                    "Добавьте файлы или откройте подборку с музыкой.",
                    "Add files or open a collection of music.",
                ),
            );
            if pill(ui, "FolderOpen", say("Мои файлы", "My files"), true) {
                self.navigate("files");
            }
            return;
        }
        let private = self.discovery_private();
        if self.temp[STATE]["private"] != private {
            self.temp[STATE] = json!({"generation":seed(),"private":private,"input":{"source":sources[0].0,
                "mode":"duration","minutes":30,"when":planning::local_time((now+1800000) as i64,false),
                "seed":seed(),"filters":{"mood":"","genre":"","maxMinutes":0,"minBpm":"","maxBpm":""}}});
        }
        let mut rule = self.temp[STATE]["input"].clone();
        if !sources.iter().any(|(s, _)| rule["source"] == *s) {
            rule["source"] = json!(sources[0].0);
        }
        group(ui, |ui| {
            selector(
                ui,
                "mix-source",
                say("Источник", "Source"),
                &mut rule["source"],
                &sources,
            );
            let changed = rule["source"] != self.temp[STATE]["input"]["source"];
            if changed {
                rule["filters"]["genre"] = json!("");
            }
            choices(
                ui,
                &mut rule["mode"],
                &[
                    ("duration", say("Длительность", "Length")),
                    ("deadline", say("Ко времени", "By time")),
                ],
            );
            if rule["mode"] == "deadline" {
                let next = rule["end"]
                    .as_i64()
                    .is_some_and(|end| planning::different_day(now as i64, end));
                ui.horizontal_wrapped(|ui| {
                    subtitle(
                        ui,
                        if next {
                            say("Закончить завтра", "Finish tomorrow")
                        } else {
                            say("Закончить к", "Finish by")
                        },
                    );
                    let field = edit(ui, &mut rule["when"], "HH:MM", 5, 71.);
                    if field.changed() || self.temp[STATE]["input"]["mode"] != "deadline" {
                        rule["end"] =
                            json!(planning::deadline_at(string(&rule["when"]), now as i64));
                    }
                });
            } else {
                subtitle(ui, say("Минуты", "Minutes"));
                ui.horizontal_wrapped(|ui| {
                    for minutes in [15, 30, 45, 60, 90] {
                        if pill(ui, "", &minutes.to_string(), rule["minutes"] == minutes) {
                            rule["minutes"] = json!(minutes);
                        }
                    }
                });
            }
            subtitle(ui, say("Настроение", "Mood"));
            choices(
                ui,
                &mut rule["filters"]["mood"],
                &[
                    ("", say("Любое", "Any")),
                    ("Спокойное", say("Спокойное", "Calm")),
                    ("Ровное", say("Ровное", "Steady")),
                    ("Бодрое", say("Бодрое", "Upbeat")),
                ],
            );
            let genres = rows(&self.temp[STATE]["genres"]);
            if !changed && !genres.is_empty() {
                let mut options = vec![(String::new(), say("Любой", "Any").to_owned())];
                options.extend(
                    genres
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|s| (s.into(), s.into())),
                );
                selector(
                    ui,
                    "mix-genre",
                    say("Жанр", "Genre"),
                    &mut rule["filters"]["genre"],
                    &options,
                );
            }
            ui.horizontal_wrapped(|ui| {
                subtitle(ui, say("Темп · BPM", "Tempo · BPM"));
                edit(ui, &mut rule["filters"]["minBpm"], say("от", "min"), 3, 44.);
                edit(ui, &mut rule["filters"]["maxBpm"], say("до", "max"), 3, 44.);
            });
            if ["minBpm", "maxBpm", "mood"]
                .iter()
                .any(|k| !string(&rule["filters"][*k]).is_empty())
            {
                message(
                    ui,
                    say(
                        "Настроение оценивается по тегам, названию и темпу. Для BPM нужны теги или анализ записи.",
                        "Mood uses tags, title and tempo. BPM requires tags or audio analysis.",
                    ),
                );
            }
            subtitle(ui, say("Один трек", "Track length"));
            duration_choices(
                ui,
                &mut rule["filters"]["maxMinutes"],
                &[0, 2, 3, 4, 5, 7, 10],
            );
            if !private {
                field_switch(
                    ui,
                    &mut rule["fresh"],
                    say("Без последних 30 треков", "Skip last 30 tracks"),
                );
            }
        });
        let by_clock = rule["mode"] == "deadline";
        let target = if by_clock {
            rule["end"].as_u64().unwrap_or_default()
        } else {
            now + rule["minutes"].as_u64().unwrap_or(30) * 60000
        };
        let limit = target.saturating_sub(now).div_ceil(1000);
        let min = bpm(&rule["filters"]["minBpm"]);
        let max = bpm(&rule["filters"]["maxBpm"]);
        let timed = timing(self.settings());
        let mark = json!([
            rule,
            limit / 15,
            timed,
            self.nav.page,
            self.nav.target,
            self.temp["discoveryRevision"],
            rows(&self.data["files"]).len(),
            rows(&self.remote["favorites"]).len(),
            rows(&self.remote["chart"]).len(),
            rows(self.collection()).len(),
            if rule["fresh"] == true {
                self.data["history"][0]["id"].clone()
            } else {
                Value::Null
            }
        ]);
        self.temp[STATE]["input"] = rule.clone();
        if self.temp[STATE]["mark"] != mark {
            self.discovery_mark(STATE);
            self.temp[STATE]["mark"] = mark;
            self.temp[STATE]["fetchAt"] = json!(now + 125);
            self.temp[STATE]["busy"] = json!(false);
            self.temp[STATE]["error"] = Value::Null;
            self.temp[STATE]["plan"] = Value::Null;
        }
        if min.is_none() || max.is_none() {
            message(
                ui,
                say(
                    "Укажите темп от 30 до 300 BPM.",
                    "Enter a tempo from 30 to 300 BPM.",
                ),
            );
            return;
        }
        if max != Some(0) && min > max {
            message(
                ui,
                say(
                    "Минимальный темп выше максимального.",
                    "Minimum tempo exceeds maximum.",
                ),
            );
            return;
        }
        if limit == 0 {
            message(ui, say("Выберите время окончания.", "Select an end time."));
            return;
        }
        crate::motion::repaint_in(ui.ctx(), Duration::from_secs(1));
        if let Some(at) = self.temp[STATE]["fetchAt"].as_u64() {
            if at > now {
                crate::motion::repaint_in(ui.ctx(), Duration::from_millis((at - now).min(125)));
            } else {
                self.temp[STATE]["fetchAt"] = Value::Null;
                self.compile_mix(&rule, limit, timed);
            }
        }
        failure(ui, &self.temp[STATE]["error"]);
        if self.temp[STATE]["error"].is_string() {
            if pill(ui, "RefreshCw", say("Повторить", "Retry"), false) {
                self.temp[STATE]["mark"] = Value::Null;
            }
            return;
        }
        let mut plan = self.temp[STATE]["plan"].take();
        if !plan.is_object() {
            message(ui, say("Собираем микс…", "Building mix…"));
            return;
        }
        let mut play = None;
        group(ui, |ui| {
            let items = &plan["rows"];
            let duration = num(&plan["seconds"], 0.);
            let estimate = hint(string(&plan["hint"]));
            if rows(items).is_empty() {
                message(
                    ui,
                    &format!(
                        "{} {estimate}.",
                        say(
                            "Нет подходящих треков. Увеличьте время или",
                            "No matches. Allow more time or"
                        )
                    ),
                );
                return;
            }
            let (r, out) = ui.allocate_exact_size(vec2(ui.available_width(), 54.), Sense::hover());
            let mut x = r.left();
            for track in rows(items)
                .iter()
                .filter(|t| !string(&t["cover"]).is_empty())
                .take(3)
            {
                self.cover(ui.painter(), rect(x, r.top() + 4., 46., 46.), track, 9.);
                x += 14.;
            }
            if x > r.left() {
                x += 40.;
            }
            let w = (r.right() - x - 36.).max(20.);
            line(
                ui.painter(),
                rect(x, r.top(), w, 30.),
                &clock(duration.round()),
                20.,
                true,
                WHITE,
            );
            line(
                ui.painter(),
                rect(x, r.top() + 30., w, 22.),
                &format!(
                    "{} {} · {}×",
                    say("Треков", "Tracks"),
                    rows(items).len(),
                    planning::play_rate(self.settings())
                ),
                12.,
                false,
                MUTED,
            );
            if tool(
                ui,
                center(r.right_center() - vec2(16., 0.), 32., 32.),
                out.id.with("shuffle"),
                "RefreshCw",
                say("Другой вариант", "Another version"),
                false,
            )
            .clicked()
            {
                self.temp[STATE]["input"]["seed"] = json!(seed());
            }
            message(ui, &finish(now, duration, target));
            if duration + 30. < limit as f64 {
                message(
                    ui,
                    &format!(
                        "{} {estimate}.",
                        say("Чтобы продлить микс,", "To extend the mix,")
                    ),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if pill(ui, "PlayFill", say("Слушать", "Play"), true) {
                    play = Some(0);
                }
                if pill(ui, "Library", say("Сохранить", "Save"), false) {
                    self.copy_selection(
                        &format!("{} · {}", say("Микс", "Mix"), clock(duration.round())),
                        items,
                    );
                }
            });
            if let Some(i) = self.planned_rows(ui, items, &Value::Null, "timed-mix") {
                play = Some(i);
            }
        });
        if let Some(i) = play {
            self.play_selection(&plan["rows"], i, true);
            if by_clock {
                let mut goal = json!({"end":target});
                goal["pool"] = plan["pool"].take();
                self.temp["mixGoal"] = goal;
                self.temp[STATE]["mark"] = Value::Null;
            }
            if self.nav.drawer == "mix" {
                self.drawer("mix");
            }
        }
        self.temp[STATE]["plan"] = plan;
    }
    fn compile_mix(&mut self, rule: &Value, limit: u64, timed: Value) {
        let mut filter = rule["filters"].clone();
        filter["minBpm"] = json!(bpm(&filter["minBpm"]));
        filter["maxBpm"] = json!(bpm(&filter["maxBpm"]));
        if rule["fresh"] == true && !self.discovery_private() {
            filter["recent"] = Value::Array(
                rows(&self.data["history"])
                    .iter()
                    .take(30)
                    .map(|t| t["id"].clone())
                    .collect(),
            );
        }
        let items = self.mix_input(string(&rule["source"]));
        let mut options =
            json!({"settings":timed,"seed":rule["seed"],"nearest":rule["mode"]=="deadline"});
        options["analyses"] = self.data["soundAnalysis"].clone();
        let request = args(
            "buildMix",
            vec![items, filter, json!(limit as f64 / 60.), options],
        );
        let generation = self.discovery_mark(STATE);
        self.temp[STATE]["busy"] = json!(true);
        self.call("discovery", request, move |app, res| {
            if app.temp[STATE]["generation"] != generation {
                return;
            }
            app.temp[STATE]["busy"] = json!(false);
            match res {
                Ok(mut plan) => {
                    app.temp[STATE]["genres"] = plan["genres"].take();
                    app.temp[STATE]["plan"] = plan;
                }
                Err(err) => app.temp[STATE]["error"] = json!(err),
            }
        });
    }
    pub(super) fn mix_seconds_left(&self) -> f64 {
        let available = rows(&self.data["queue"])
            .get(self.player.index..)
            .unwrap_or_default();
        planning::seconds_left(
            available,
            self.settings(),
            &self.data["soundAnalysis"],
            self.player.elapsed,
            self.player.duration,
        )
    }
    pub(crate) fn mix_progress(&self, ui: &mut Ui) {
        let Some(end) = self.temp["mixGoal"]["end"].as_u64() else {
            return;
        };
        let left = self.mix_seconds_left();
        group(ui, |ui| {
            subtitle(
                ui,
                &format!(
                    "{} · {}",
                    say("Цель", "Target"),
                    planning::local_time(end as i64, false)
                ),
            );
            message(
                ui,
                &format!(
                    "{} {} · {}×",
                    say("Осталось", "Remaining"),
                    clock(left.round()),
                    planning::play_rate(self.settings())
                ),
            );
            message(ui, &finish(millis(), left, end));
            if self.temp["mixGoal"]["manual"] == true {
                return;
            }
            message(
                ui,
                if !self.player.playing {
                    say(
                        "Пересчитаем очередь при продолжении",
                        "Recalculated on resume",
                    )
                } else {
                    say(
                        "План уточняется при смене скорости",
                        "Plan follows playback speed",
                    )
                },
            );
        });
        if !self.player.playing {
            crate::motion::repaint_in(ui.ctx(), Duration::from_secs(1));
        }
    }
    pub(super) fn mix_tick(&mut self) {
        let Some(end) = self.temp["mixGoal"]["end"].as_u64() else {
            return;
        };
        if self.temp["mixGoal"]["manual"] == true {
            return;
        }
        if !self.player.playing {
            self.temp["mixGoal"]["paused"] = json!(true);
            return;
        }
        let timed = timing(self.settings());
        if self.temp["mixGoal"]["busy"] == true {
            return;
        }
        let resume = self.temp["mixGoal"]["paused"] == true;
        let old = &self.temp["mixGoal"]["timing"];
        let changed = old.is_object() && *old != timed;
        if !resume && !changed {
            if old.is_null() {
                self.temp["mixGoal"]["timing"] = timed;
            }
            return;
        }
        self.temp["mixGoal"]["timing"] = timed.clone();
        self.temp["mixGoal"]["paused"] = json!(false);
        self.temp["mixGoal"]["busy"] = json!(true);
        let serial = self.player.serial;
        let slot = self.player.index;
        let parameters = vec![
            self.temp["mixGoal"].clone(),
            self.data["queue"].clone(),
            json!(slot),
            timed,
            self.data["soundAnalysis"].clone(),
            json!(self.player.elapsed),
            json!(self.player.duration),
            json!(millis()),
        ];
        self.call(
            "discovery",
            args("replan", parameters),
            move |app, result| {
                if app.temp["mixGoal"]["end"] != end || app.temp["mixGoal"]["manual"] == true {
                    return;
                }
                app.temp["mixGoal"]["busy"] = json!(false);
                if app.player.serial != serial || app.player.index != slot || !app.player.playing {
                    return;
                }
                match result {
                    Ok(queue)
                        if queue[slot]["id"] == app.player.active["id"]
                            && app.data["queue"] != queue =>
                    {
                        app.put("queue", queue);
                        app.update_queue();
                    }
                    Err(e) => app.notice(e),
                    _ => {}
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn styled_mix_selector_accepts_keyboard_selection_on_a_narrow_panel() {
        let options = vec![
            ("tracks".to_owned(), "Tracks".to_owned()),
            (
                "list-42".to_owned(),
                "Название пользовательского плейлиста ".repeat(5),
            ),
        ];
        for en in [false, true] {
            let app = super::super::tests::fixture("mix");
            appearance(en, false, false);
            let ctx = app.context.clone();
            let mut selected = json!("tracks");
            let mut frame = |key: Option<Key>, first: bool| {
                let mut input = RawInput {
                    screen_rect: Some(rect(0., 0., 296., 380.)),
                    ..Default::default()
                };
                if let Some(key) = key {
                    for pressed in [true, false] {
                        input.events.push(eframe::egui::Event::Key {
                            key,
                            physical_key: Some(key),
                            pressed,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                        });
                    }
                }
                let _ = ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let id = ui.make_persistent_id("test-mix");
                        if first {
                            ui.memory_mut(|m| m.request_focus(id));
                        }
                        selector(
                            ui,
                            "test-mix",
                            say("Источник", "Source"),
                            &mut selected,
                            &options,
                        );
                        assert!(ui.min_rect().width() <= ui.max_rect().width() + 0.5);
                    });
                });
            };
            frame(None, true);
            frame(Some(Key::Enter), false);
            frame(None, false);
            assert!(Popup::is_any_open(&ctx));
            frame(Some(Key::ArrowDown), false);
            frame(None, false);
            frame(Some(Key::Enter), false);
            frame(None, false);
            assert_eq!(selected, "list-42");
            assert!(!Popup::is_any_open(&ctx));
        }
        appearance(false, true, false);
    }
}
