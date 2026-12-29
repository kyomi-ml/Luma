use super::*;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[derive(Clone)]
struct Pending {
    job: planning::SenseScan,
    epoch: u64,
    serial: u64,
    generation: u64,
    revision: Value,
    autoplay: bool,
    private: bool,
    stage: usize,
    offset: usize,
}
impl Pending {
    fn advance(&mut self, app: &Luma) -> Result<Option<Value>, String> {
        let stop = AtomicBool::new(false);
        let now = Instant::now();
        let sources = [
            if self.private {
                &[] as &[Value]
            } else {
                rows(&app.data["journal"])
            },
            rows(&app.data["likes"]),
            rows(&app.remote["favorites"]),
        ];
        loop {
            if let Some(items) = sources.get(self.stage) {
                if self.offset >= items.len() {
                    self.offset = 0;
                    self.stage += 1;
                    continue;
                }
                let end = (self.offset + 256).min(items.len());
                if self.stage == 0 {
                    self.job.history(&items[self.offset..end], &stop)?;
                } else {
                    self.job.favorites(&items[self.offset..end])?;
                }
                self.offset = end;
            } else if let Some(plan) = self.job.advance(
                rows(&app.data["files"]),
                &app.data["soundAnalysis"],
                256,
                2,
                &stop,
            )? {
                return Ok(Some(plan));
            }
            if now.elapsed() >= Duration::from_millis(2) {
                return Ok(None);
            }
        }
    }
}

const STATE: &str = "discoverySense";
const SCENES: [(&str, &str, &str); 5] = [
    ("personal", "Для меня", "For me"),
    ("focus", "Работа", "Focus"),
    ("road", "Дорога", "On the road"),
    ("train", "Тренировка", "Workout"),
    ("evening", "Вечер", "Evening"),
];

fn scene_title(id: &str) -> &'static str {
    SCENES
        .iter()
        .find(|r| r.0 == id)
        .map_or("Sense", |r| say(r.1, r.2))
}
fn summary(spec: &Value) -> String {
    let mut parts = vec![scene_title(string(&spec["scene"])).to_owned()];
    if let Some(end) = spec["end"].as_i64() {
        parts.push(format!(
            "{} {}",
            say("К", "By"),
            planning::local_time(end, false)
        ));
    } else {
        parts.push(format!("{} {}", spec["minutes"], say("мин", "min")));
    }
    if spec["liked"] == true {
        parts.push(say("Только любимые", "Favorites only").into());
    }
    if num(&spec["days"], 0.) > 0. {
        parts.push(format!(
            "{} {} {}",
            say("Без повторов", "No repeats for"),
            spec["days"],
            say("дн.", "days")
        ));
    }
    let (a, b) = (num(&spec["min"], 0.), num(&spec["max"], 0.));
    if a > 0. || b > 0. {
        parts.push(format!(
            "{}–{} BPM",
            a.max(30.),
            if b == 0. { 300. } else { b }
        ));
    }
    for (field, caption) in [
        ("include", ""),
        ("exclude", say("Исключить · ", "Exclude · ")),
        ("terms", say("В тегах · ", "Tags · ")),
    ] {
        parts.extend(rows(&spec[field]).iter().map(|t| {
            format!(
                "{}{}",
                caption,
                if field == "terms" {
                    string(t)
                } else {
                    tr(string(t))
                }
            )
        }));
    }
    parts.join("  /  ")
}
pub(super) fn explain(reason: &str) -> String {
    if !english() {
        return reason.to_owned();
    }
    reason
        .split(" / ")
        .map(|s| {
            for (ru, en) in [
                ("Совпадение · ", "Match · "),
                ("Запусков в журнале · ", "Plays · "),
                ("Пропусков · ", "Skips · "),
            ] {
                if let Some(tail) = s.strip_prefix(ru) {
                    return format!("{en}{tail}");
                }
            }
            if let Some(tags) = s.strip_prefix("Теги · ") {
                return format!(
                    "Tags · {}",
                    tags.split(", ").map(tr).collect::<Vec<_>>().join(", ")
                );
            }
            if let Some((bpm, note)) = s.split_once(" BPM · ") {
                return format!("{bpm} BPM · {}", tr(note));
            }
            tr(s).to_owned()
        })
        .collect::<Vec<_>>()
        .join(" / ")
}
fn tempo_graph(ui: &mut Ui, plan: &Value) {
    let points = rows(&plan["points"]);
    let known: Vec<f64> = points
        .iter()
        .filter_map(|t| t["bpm"].as_f64().filter(|v| *v > 0.))
        .collect();
    if known.is_empty() {
        message(
            ui,
            say(
                "В записях нет данных о темпе.",
                "No tempo data for these tracks.",
            ),
        );
        return;
    }
    let min = known.iter().copied().fold(f64::INFINITY, f64::min);
    let max = known.iter().copied().fold(0., f64::max);
    let seconds = num(&plan["seconds"], 1.).max(1.);
    let range = if min == max {
        format!("{min:.0}")
    } else {
        format!("{min:.0}–{max:.0}")
    };
    message(
        ui,
        &format!(
            "{} BPM  ·  {} {} / {}",
            range,
            say("известно", "known"),
            known.len(),
            points.len()
        ),
    );
    let (r, out) = ui.allocate_exact_size(vec2(ui.available_width(), 80.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 14., black(36));
    let graph = r.shrink(10.);
    let mut prev = None;
    let mut tip = None;
    for (i, v) in points.iter().enumerate() {
        let bpm = num(&v["bpm"], 0.);
        if bpm == 0. {
            prev = None;
            continue;
        }
        let x = graph.left() + graph.width() * (num(&v["at"], 0.) / seconds) as f32;
        let y = if min == max {
            graph.center().y
        } else {
            graph.bottom() - graph.height() * ((bpm - min) / (max - min)) as f32
        };
        let at = pos2(x, y);
        if let Some(from) = prev {
            p.line_segment([from, at], Stroke::new(1.7_f32, white(192)));
        }
        let selected = out.hover_pos().is_some_and(|p| p.distance(at) < 12.);
        if selected {
            tip = Some(format!("{} · {bpm} BPM", string(&plan["rows"][i]["title"])))
        }
        p.circle_filled(at, if selected { 5. } else { 3.1 }, WHITE);
        prev = Some(at);
    }
    if let Some(label) = tip {
        out.on_hover_text(label);
    }
    if known.len() < points.len() {
        message(
            ui,
            say(
                "Пропуски означают, что данных о темпе нет.",
                "Gaps mark songs with unknown BPM.",
            ),
        );
    }
}
impl Luma {
    pub(super) fn sense_view(&mut self, ui: &mut Ui) {
        title(ui, "Sense");
        if rows(&self.data["files"]).is_empty() {
            message(
                ui,
                say(
                    "Подборки Sense работают с локальной музыкой.",
                    "Sense makes mixes from your local music.",
                ),
            );
            if pill(
                ui,
                "FolderOpen",
                say("К моим файлам", "Open my files"),
                true,
            ) {
                self.navigate("files");
            }
            return;
        }
        let private = self.discovery_private();
        if self.temp[STATE]["private"] != private {
            self.temp[STATE] =
                json!({"input":planning::initial_sense(),"private":private,"generation":seed()});
        }
        let count = rows(&self.data["files"]).len();
        if self.temp[STATE]["count"] != count
            || self.temp[STATE]["revision"] != self.temp["discoveryRevision"]
        {
            self.invalidate_sense();
            self.temp[STATE]["count"] = json!(count);
            self.temp[STATE]["revision"] = self.temp["discoveryRevision"].clone();
        }
        let mut rule = self.temp[STATE]["input"].clone();
        let mut start = false;
        let busy = self.temp[STATE]["busy"] == true;
        if private {
            message(
                ui,
                say(
                    "Приватный режим · без истории и сохранения сценариев. Запрос остаётся на этом компьютере.",
                    "Private mode · no history or saved scenarios. Your query stays on this device.",
                ),
            );
        } else {
            message(
                ui,
                &format!(
                    "{} · {}  /  {}",
                    say("Профиль", "Profile"),
                    string(&self.profile["name"]),
                    say(
                        "Учитываем любимые треки, запуски и пропуски. Запрос остаётся на этом компьютере.",
                        "Uses favorites, plays and skips. Your query stays on this device."
                    )
                ),
            );
            let saved = planning::sense_presets(self.settings());
            if !saved.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for item in &saved {
                        let title = string(&item["name"]);
                        if pill(ui, "", title, rule["name"] == title) {
                            rule = item.clone();
                            start = true;
                        }
                        if !busy
                            && glyph(
                                ui,
                                "Play",
                                &format!("{} {title}", say("Слушать", "Play")),
                                false,
                            )
                        {
                            rule = item.clone();
                            self.start_sense_preset(rule.clone());
                        }
                        if glyph(
                            ui,
                            "Trash2",
                            &format!("{} {title}", say("Удалить сценарий", "Delete scenario")),
                            false,
                        ) {
                            let retained = saved
                                .iter()
                                .filter(|x| x["name"] != title)
                                .cloned()
                                .collect();
                            self.set("sensePresets", Value::Array(retained));
                            self.temp[STATE]["removed"] = item.clone();
                        }
                    }
                });
            }
            if self.temp[STATE]["removed"].is_object() {
                let old = self.temp[STATE]["removed"].clone();
                if pill(
                    ui,
                    "Undo2",
                    &format!("{} «{}»", say("Вернуть", "Restore"), string(&old["name"])),
                    false,
                ) {
                    self.save_sense(&old["name"], &old);
                }
            }
            if !rows(&self.settings()["senseLast"]).is_empty()
                && pill(
                    ui,
                    "History",
                    say("Повторить последний микс", "Replay last mix"),
                    false,
                )
            {
                self.restore_last_sense();
            }
        }
        group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (id, ru, en) in SCENES {
                    if pill(ui, "", say(ru, en), rule["scene"] == id) {
                        rule["scene"] = json!(id);
                    }
                }
            });
            let scenes = planning::scenes();
            let hint = string(&scenes[string(&rule["scene"])]["hint"]);
            message(
                ui,
                &format!(
                    "{}. {}",
                    tr(hint),
                    say(
                        "Сценарий и время в запросе имеют приоритет.",
                        "A scene or time in the prompt takes priority."
                    )
                ),
            );
            let input = edit(
                ui,
                &mut rule["query"],
                say(
                    "В дорогу на 27 минут без повторов за неделю",
                    "On the road for 27 minutes, no repeats for a week",
                ),
                180,
                ui.available_width(),
            );
            start |= is_enter(ui, &input);
            message(
                ui,
                say(
                    "Пишите по-русски или по-английски. Имена и названия берите в кавычки.",
                    "Use English or Russian. Put artist and song names in quotes.",
                ),
            );
            ui.horizontal_wrapped(|ui| {
                subtitle(ui, say("Минут", "Minutes"));
                number(ui, &mut rule["minutes"], 1, 360, "");
                for m in [15, 30, 45, 60, 90] {
                    if pill(ui, "", &m.to_string(), rule["minutes"] == m) {
                        rule["minutes"] = json!(m);
                    }
                }
            });
            field_switch(
                ui,
                &mut rule["liked"],
                say("Только любимые", "Favorites only"),
            );
            if busy {
                message(
                    ui,
                    say(
                        "Подбираем треки из «Моих файлов»…",
                        "Finding tracks in your library…",
                    ),
                );
                if let Some(scanned) = self.temp[STATE]["scanned"].as_u64() {
                    ui.add(
                        ProgressBar::new(scanned as f32 / count.max(1) as f32).show_percentage(),
                    );
                }
                if pill(ui, "X", say("Отменить подбор", "Cancel"), false) {
                    self.invalidate_sense();
                }
            } else if self.temp[STATE]["plan"].is_object() {
                start |= pill(
                    ui,
                    "RefreshCw",
                    say("Другой вариант", "Another version"),
                    true,
                )
            } else {
                start |= pill(ui, "AudioLines", say("Собрать микс", "Build mix"), true);
            }
            ui.collapsing(tr("Как подбираются треки"),|ui|{
                message(ui,say("Например, «Спокойный джаз для работы на полчаса» или «Тренировка от 105 до 140 BPM». Остальные слова ищем в тегах.","Try “Calm jazz for focus for 30 minutes” or “Workout from 105 to 140 BPM”. Other terms are matched to tags."));
                message(ui,say("Для темпа используем теги или анализ записи. Чередуем исполнителей и снижаем приоритет часто пропускаемых песен. Длительность учитывает скорость и переходы. Треки играют целиком.","Tempo comes from tags or audio analysis. We alternate artists and demote frequently skipped songs. Duration accounts for speed, transitions and whole tracks."));
            });
        });
        if rule != self.temp[STATE]["input"] {
            self.invalidate_sense();
            self.temp[STATE]["input"] = rule.clone();
        }
        if start {
            self.build_sense(rule.clone(), false);
        }
        failure(ui, &self.temp[STATE]["error"]);
        let plan = self.temp[STATE]["plan"].take();
        if plan.is_object() {
            group(ui, |ui| {
                message(ui, &summary(&plan["spec"]));
                let items = &plan["rows"];
                if rows(items).is_empty() {
                    subtitle(
                        ui,
                        say(
                            "Подходящих записей нет. Измените запрос или увеличьте время.",
                            "No matches. Adjust the query or allow more time.",
                        ),
                    );
                    for (key, label) in [
                        ("recent", say("Недавних записей", "Recently played")),
                        ("missingBpm", say("Без данных о темпе", "Unknown tempo")),
                        ("tooLong", say("Длиннее подборки", "Longer than requested")),
                        ("unknownLength", say("Без длительности", "Unknown duration")),
                    ] {
                        if num(&plan["rejected"][key], 0.) > 0. {
                            message(ui, &format!("{label} · {}", plan["rejected"][key]));
                        }
                    }
                    return;
                }
                let duration = num(&plan["seconds"], 0.);
                subtitle(
                    ui,
                    &format!(
                        "{}  ·  {} {}",
                        clock(duration.round()),
                        say("Треков", "Tracks"),
                        rows(items).len()
                    ),
                );
                ui.horizontal_wrapped(|ui| {
                    if pill(ui, "PlayFill", say("Слушать микс", "Play mix"), true) {
                        self.play_sense(&plan, 0);
                    }
                    if !private && pill(ui, "ListPlus", say("В плейлист", "Save playlist"), false)
                    {
                        let name = string(&self.temp[STATE]["name"]).trim();
                        let name = if name.is_empty() {
                            format!("Sense · {}", scene_title(string(&plan["spec"]["scene"])))
                        } else {
                            name.to_owned()
                        };
                        self.copy_selection(&name, items);
                    }
                });
                if num(&plan["spec"]["minutes"], 0.) * 60. - duration > 30. {
                    message(
                        ui,
                        say(
                            "Микс короче цели. Ещё один трек целиком не поместился или подходящие записи закончились.",
                            "The mix is shorter than requested. No other matching track fits in full.",
                        ),
                    );
                }
                tempo_graph(ui, &plan);
                if let Some(index) = self.planned_rows(ui, items, &plan["points"], "sense") {
                    self.play_sense(&plan, index);
                }
            });
        }
        self.temp[STATE]["plan"] = plan;
        if !private {
            group(ui, |ui| {
                subtitle(ui, say("Сценарий", "Scenario"));
                let field = edit(
                    ui,
                    &mut self.temp[STATE]["name"],
                    say("Название сценария", "Scenario name"),
                    48,
                    ui.available_width(),
                );
                let name = self.temp[STATE]["name"].clone();
                let save = ui
                    .add_enabled_ui(!string(&name).trim().is_empty(), |ui| {
                        pill(
                            ui,
                            "Save",
                            say("Сохранить сценарий", "Save scenario"),
                            false,
                        )
                    })
                    .inner;
                if save || is_enter(ui, &field) {
                    self.save_sense(&name, &rule);
                }
            });
        }
    }

    fn invalidate_sense(&mut self) {
        self.context
            .data_mut(|d| d.remove::<Option<Pending>>(Id::new("sense-scan")));
        self.temp[STATE]["scanned"] = Value::Null;
        self.discovery_mark(STATE);
        self.temp[STATE]["busy"] = json!(false);
        self.temp[STATE]["plan"] = Value::Null;
        self.temp[STATE]["error"] = Value::Null;
    }
    fn save_sense(&mut self, name: &Value, rule: &Value) {
        if self.discovery_private() {
            return;
        }
        match planning::save_scenario(self.settings(), name, rule) {
            Ok(new) => {
                self.set("sensePresets", Value::Array(new));
                self.temp[STATE]["name"] = Value::Null;
                self.temp[STATE]["removed"] = Value::Null;
                self.temp[STATE]["error"] = Value::Null;
                self.notice(say(
                    "Сценарий сохранён. Каждый запуск заново подбирает записи.",
                    "Saved. A fresh mix is built every time.",
                ));
            }
            Err(err) => self.temp[STATE]["error"] = json!(err),
        }
    }
    pub(crate) fn restore_last_sense(&mut self) {
        if self.discovery_private() {
            return;
        }
        let mut index = json!({});
        for id in rows(&self.settings()["senseLast"])
            .iter()
            .take(300)
            .filter_map(Value::as_str)
        {
            if let Some(n) = self.temp["filesIndex"][id].as_u64() {
                index[id] = self.data["files"][n as usize].clone();
            }
        }
        let plan = planning::restore_sense(self.settings(), &index, &self.data["soundAnalysis"]);
        if rows(&plan["rows"]).is_empty() {
            self.notice(say(
                "Записи больше недоступны.",
                "These tracks are no longer available.",
            ));
            return;
        }
        self.play_selection(&plan["rows"], 0, true);
        if num(&plan["missing"], 0.) > 0. {
            self.notice(format!(
                "{} · {}",
                say("Недоступно", "Unavailable"),
                plan["missing"]
            ));
        }
    }
    pub(crate) fn start_sense_preset(&mut self, rule: Value) {
        if self.discovery_private() {
            return;
        }
        self.navigate("sense");
        self.temp[STATE] = json!({"input":rule,"private":false,"count":rows(&self.data["files"]).len(),"generation":seed(),
            "revision":self.temp["discoveryRevision"]});
        self.build_sense(rule, true);
    }
    fn build_sense(&mut self, rule: Value, autoplay: bool) {
        if self.temp[STATE]["busy"] == true {
            return;
        }
        self.invalidate_sense();
        let private = self.discovery_private();
        let gen_id = self.discovery_mark(STATE);
        let serial = self.player.serial;
        self.temp[STATE]["busy"] = json!(true);
        let mut request = json!({"now":millis(),"seed":seed()});
        request["input"] = rule;
        request["settings"] = self.settings().clone();
        request["settings"]["privateMode"] = json!(private);
        let large = ["files", "journal", "likes"]
            .iter()
            .any(|k| rows(&self.data[*k]).len() > 1024)
            || rows(&self.remote["favorites"]).len() > 1024
            || self.data["soundAnalysis"]
                .as_object()
                .is_some_and(|t| t.len() > 1024);
        if large {
            let job = match planning::SenseScan::begin(&request, &[], &AtomicBool::new(false)) {
                Ok(job) => job,
                Err(err) => {
                    self.temp[STATE]["busy"] = json!(false);
                    self.temp[STATE]["error"] = json!(err);
                    return;
                }
            };
            let pending = Pending {
                job,
                epoch: self.epoch,
                serial,
                generation: gen_id,
                revision: self.temp["discoveryRevision"].clone(),
                autoplay,
                private,
                stage: 0,
                offset: 0,
            };
            self.temp[STATE]["scanned"] = json!(0);
            self.context
                .data_mut(|d| d.insert_temp(Id::new("sense-scan"), Some(pending)));
            self.context.request_repaint();
            return;
        }
        request["likedIds"] = Value::Array(
            self.discovery_favorites()
                .map(|t| t["id"].clone())
                .collect(),
        );
        if !private {
            request["journal"] = self.data["journal"].clone();
        }
        request["files"] = self.data["files"].clone();
        request["analyses"] = self.data["soundAnalysis"].clone();
        self.call(
            "discovery",
            args("planSense", vec![request]),
            move |app, result| {
                if app.temp[STATE]["generation"] != gen_id {
                    return;
                }
                app.temp[STATE]["busy"] = json!(false);
                if app.discovery_private() != private {
                    return;
                }
                match result {
                    Ok(plan) => {
                        if autoplay
                            && app.nav.page == "sense"
                            && app.player.serial == serial
                            && !rows(&plan["rows"]).is_empty()
                        {
                            app.play_sense(&plan, 0);
                        }
                        app.temp[STATE]["plan"] = plan;
                    }
                    Err(e) => app.temp[STATE]["error"] = json!(e),
                }
            },
        );
    }
    pub(super) fn sense_tick(&mut self) {
        if self.temp[STATE]["scanned"].is_null() {
            return;
        }
        let token = Id::new("sense-scan");
        let Some(mut pending) = self
            .context
            .data_mut(|d| d.remove_temp::<Option<Pending>>(token))
            .flatten()
        else {
            self.invalidate_sense();
            return;
        };
        if pending.epoch != self.epoch
            || pending.generation != self.temp[STATE]["generation"]
            || pending.private != self.discovery_private()
            || pending.revision != self.temp["discoveryRevision"]
            || self.nav.page != "sense"
        {
            self.invalidate_sense();
            return;
        }
        match pending.advance(self) {
            Ok(None) => {
                self.temp[STATE]["scanned"] = json!(pending.job.scanned());
                self.context
                    .data_mut(|d| d.insert_temp(token, Some(pending)));
                self.context.request_repaint();
                return;
            }
            Ok(Some(plan)) => {
                if pending.autoplay
                    && self.player.serial == pending.serial
                    && !rows(&plan["rows"]).is_empty()
                {
                    self.play_sense(&plan, 0);
                }
                self.temp[STATE]["plan"] = plan;
            }
            Err(err) => self.temp[STATE]["error"] = json!(err),
        }
        self.temp[STATE]["busy"] = json!(false);
        self.temp[STATE]["scanned"] = Value::Null;
    }
    fn play_sense(&mut self, plan: &Value, start: usize) {
        let end = plan["spec"]["end"].as_u64().unwrap_or_default();
        if end != 0 && millis() >= end {
            self.notice(say(
                "Время окончания прошло. Соберите подборку снова.",
                "The deadline has passed. Build the mix again.",
            ));
            return;
        }
        let items = &plan["rows"];
        if !self.discovery_private() {
            let ids = planning::remember_sense(self.settings(), rows(items));
            if ids.is_array() {
                self.set("senseLast", ids);
            }
        }
        self.play_selection(items, start, true);
        if end != 0 {
            self.temp["mixGoal"] = json!({"end":end,"pool":[]});
        }
    }
}
