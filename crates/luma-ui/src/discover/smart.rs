use super::*;
use std::collections::HashSet;
use std::time::Instant;

const STATE: &str = "discoverySmart";
const WINDOW: Duration = Duration::from_millis(2);

/// Only source offsets are carried between frames. A query may scan 100k
/// rows, but it doesn't need 100k more track objects or a lock on the library.
#[derive(Clone, Default)]
struct Results {
    revision: Value,
    source: usize,
    offset: usize,
    seen: HashSet<String>,
    hits: Vec<(usize, usize)>,
    done: bool,
}
fn source(app: &Luma, i: usize) -> &[Value] {
    match i {
        0 => rows(&app.remote["favorites"]),
        1 => rows(&app.data["likes"]),
        2 => rows(&app.data["files"]),
        _ => rows(&app.data["lists"][i - 3]["tracks"]),
    }
}
impl Results {
    fn advance(&mut self, app: &Luma, filter: &Value, now: Instant) {
        let check = planning::SmartFilter::new(filter, &app.remote["formats"]);
        let end = rows(&app.data["lists"]).len() + 3;
        let mut scanned = 0;
        while self.source < end {
            let tracks = source(app, self.source);
            while let Some(t) = tracks.get(self.offset) {
                let index = self.offset;
                self.offset += 1;
                if self.seen.insert(id_of(t)) && check.matches(t) {
                    self.hits.push((self.source, index));
                }
                scanned += 1;
                if scanned % 64 == 0 && now.elapsed() >= WINDOW {
                    return;
                }
            }
            self.offset = 0;
            self.source += 1;
            if now.elapsed() >= WINDOW {
                return;
            }
        }
        self.seen = HashSet::new();
        self.done = true;
    }
    fn track<'a>(&self, app: &'a Luma, index: usize) -> Option<&'a Value> {
        let &(pool, i) = self.hits.get(index)?;
        source(app, pool).get(i)
    }
    fn materialize(&self, app: &Luma) -> Value {
        Value::Array(
            (0..self.hits.len())
                .filter_map(|i| self.track(app, i))
                .cloned()
                .collect(),
        )
    }
}
impl Luma {
    pub(super) fn smart_view(&mut self, ui: &mut Ui) {
        title(ui, say("Умные плейлисты", "Smart playlists"));
        if !self.temp[STATE]["rule"].is_object() {
            self.temp[STATE] = json!({"rule":{"term":"","duration":0,"mode":""},"name":""});
        }
        let mut rule = self.temp[STATE]["rule"].clone();
        let initial = rule.clone();
        let mut name = self.temp[STATE]["name"].clone();
        let rules = rows(&self.data["rules"]);
        if !rules.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for row in rules.iter().filter(|t| t["rule"].is_object()) {
                    if pill(
                        ui,
                        "ListFilter",
                        string(&row["name"]),
                        row["name"] == name && row["rule"] == rule,
                    ) {
                        rule = row["rule"].clone();
                        name = row["name"].clone();
                    }
                }
            });
        }
        group(ui, |ui| {
            edit(
                ui,
                &mut rule["term"],
                say("Исполнитель, альбом, трек", "Artist, album or track"),
                180,
                ui.available_width(),
            );
            choices(
                ui,
                &mut rule["mode"],
                &[
                    ("", say("Вся коллекция", "All music")),
                    ("local", say("Мои файлы", "My files")),
                    ("explicit", "Explicit"),
                    ("clean", say("Без пометки E", "No E label")),
                    ("lossless", say("Без потерь", "Lossless")),
                ],
            );
            duration_choices(ui, &mut rule["duration"], &[0, 2, 3, 4, 5, 8, 15]);
            if rule["mode"] == "lossless"
                && pill(
                    ui,
                    "ScanLine",
                    say("Проверить форматы Яндекса", "Check Yandex formats"),
                    false,
                )
            {
                self.open_quality_tools();
            }
            message(
                ui,
                say(
                    "Состав пересчитывается по любимым трекам, файлам и локальным плейлистам.",
                    "Updated automatically from favorites, files and local playlists.",
                ),
            );
            let field = edit(
                ui,
                &mut name,
                say("Название правила", "Rule name"),
                80,
                ui.available_width(),
            );
            let name_key = string(&name).trim().to_owned();
            let existing = rows(&self.data["rules"])
                .iter()
                .any(|r| r["name"] == name_key);
            ui.horizontal_wrapped(|ui| {
                let save = ui
                    .add_enabled_ui(!name_key.is_empty(), |ui| {
                        pill(ui, "Save", say("Сохранить правило", "Save rule"), false)
                    })
                    .inner;
                let remove =
                    existing && pill(ui, "Trash2", say("Удалить правило", "Delete rule"), false);
                if (save || remove || is_enter(ui, &field)) && !name_key.is_empty() {
                    let mut list = rows(&self.data["rules"])
                        .iter()
                        .filter(|row| row["name"] != name_key)
                        .cloned()
                        .collect::<Vec<_>>();
                    if remove {
                        name = json!("");
                    } else {
                        list.insert(0, json!({"name":name_key,"rule":rule}));
                        name = json!(name_key);
                    }
                    self.put("rules", Value::Array(list));
                    self.notice(if remove {
                        say("Правило удалено", "Rule deleted")
                    } else {
                        say("Правило сохранено", "Rule saved")
                    });
                }
            });
        });
        let mut fetch_at = self.temp[STATE]["fetchAt"].as_u64().unwrap_or_default();
        let now = millis();
        if rule != initial {
            fetch_at = now
                + if rule["term"] != initial["term"] {
                    140
                } else {
                    0
                };
        }
        self.temp[STATE]["rule"] = rule.clone();
        self.temp[STATE]["name"] = name.clone();
        self.temp[STATE]["fetchAt"] = json!(fetch_at);
        if fetch_at > now {
            crate::motion::repaint_in(ui.ctx(), Duration::from_millis((fetch_at - now).min(160)));
            message(ui, say("Обновляем список…", "Updating playlist…"));
            return;
        }
        let token = Id::new("luma-discovery-smart");
        let revision = json!([
            self.epoch,
            self.temp["discoveryRevision"],
            rule,
            rows(&self.data["files"]).len(),
            rows(&self.data["likes"]).len(),
            rows(&self.remote["favorites"]).len(),
            self.remote["favorites"][0]["id"],
            self.remote["formats"].as_object().map(|m| m.len()),
            self.temp["formatsRevision"],
            rows(&self.data["lists"]).len()
        ]);
        let mut result = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<Results>(token))
            .unwrap_or_default();
        if result.revision != revision {
            result = Results {
                revision,
                ..Default::default()
            };
        }
        if !result.done {
            result.advance(self, &rule, Instant::now());
            if !result.done {
                ui.ctx().request_repaint();
            }
        }
        let count = result.hits.len();
        if !result.done {
            message(
                ui,
                &format!("{} · {count}", say("Обновляем список", "Updating playlist")),
            );
        } else if count == 0 {
            message(
                ui,
                say(
                    "Нет совпадений. Попробуйте другое условие или добавьте файлы.",
                    "No matches. Change the rule or add files.",
                ),
            );
            if pill(ui, "FolderOpen", say("Мои файлы", "My files"), false) {
                self.navigate("files");
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                if pill(
                    ui,
                    "PlayFill",
                    &format!("{} · {count}", say("Слушать", "Play")),
                    true,
                ) {
                    self.play_rows(result.materialize(self), 0, false);
                }
                if pill(ui, "Copy", say("Сохранить копию", "Save copy"), false) {
                    let title = string(&name).trim();
                    self.temp["listName"] = json!(if title.is_empty() {
                        say("Подборка", "Mix")
                    } else {
                        title
                    });
                    self.temp["copyTracks"] = result.materialize(self);
                    self.temp["attachTrack"] = Value::Null;
                    self.modal("create");
                }
            });
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                ScrollArea::vertical()
                    .id_salt(("smart-rows", self.epoch))
                    .auto_shrink([false, true])
                    .max_height(560.)
                    .show_rows(ui, 52., count, |ui, range| {
                        for i in range {
                            let Some(t) = result.track(self, i).cloned() else {
                                continue;
                            };
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 52.),
                                Sense::hover(),
                            );
                            if self.song_row(
                                ui,
                                r,
                                ("smart-result", self.epoch, i),
                                &t,
                                Some(i + 1),
                            ) && !self.toggle_current_row(&t)
                            {
                                self.play_rows(result.materialize(self), i, false);
                            }
                        }
                    });
            });
        }
        ui.ctx().data_mut(|d| d.insert_temp(token, result));
    }
}
