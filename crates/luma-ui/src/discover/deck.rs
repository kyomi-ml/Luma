use super::*;
use std::sync::atomic::AtomicBool;

mod card;
const STATE: &str = "discoveryDeck";
const PAGE: &str = "page";
const SERIAL: &str = "preview_serial";

fn current(page: &Value) -> usize {
    page["index"].as_u64().unwrap_or_default() as usize
}
fn row(page: &Value) -> &Value {
    &page["items"][current(page)]
}
fn playable(stage: &Value) -> bool {
    *stage == "playing" || *stage == "loading"
}

impl Luma {
    fn deck_state(&self, input: &Value) -> planning::Discovery<'_> {
        planning::create_discovery_from(
            input,
            rows(&self.data["files"]),
            rows(&self.remote["chart"]),
            rows(&self.data["journal"]),
        )
    }
    fn deck_open(&self) -> bool {
        self.nav.page == "discover"
            && !self.nav.stage
            && self.nav.visible
            && self.nav.drawer.is_empty()
            && self.nav.modal.is_empty()
            && self.temp["quick"] != true
    }
    fn deck_reset(&mut self, options: &Value, seeds: &Value, save: bool) {
        self.deck_stop();
        let private = self.discovery_private();
        let options = planning::discovery_options(options);
        if save && !private {
            self.set("discovery", options.clone());
        }
        let input = json!({"options":options,"seeds":seeds,"seed":seed(),"now":millis(),"account":self.remote["account"].is_object(),
            "privateMode":private,"noRepeat":self.settings()["noRepeat"]});
        let page = self.deck_state(&input).snapshot();
        let generation = self.discovery_mark(STATE);
        let tune = self.temp[STATE]["tune"] == true;
        self.temp[STATE] = json!({"generation":generation,"tune":tune,"uid":self.remote["account"]["uid"],
            "count":rows(&self.data["files"]).len(),"stage":"paused","active":true});
        self.temp[STATE]["input"] = input;
        self.temp[STATE][PAGE] = page;
        self.deck_more();
    }
    fn deck_more(&mut self) {
        if !self.deck_open()
            || self.temp[STATE]["busy"] == true
            || self.temp[STATE][PAGE]["complete"] == true
        {
            return;
        }
        let tickets = rows(&self.temp[STATE][PAGE]["requests"]).to_vec();
        let generation = self.discovery_mark(STATE);
        self.temp[STATE]["error"] = Value::Null;
        self.temp[STATE]["busy"] = json!(true);
        self.temp[STATE]["pending"] = json!(tickets.len());
        self.temp[STATE]["replies"] = Value::Array(vec![Value::Null; tickets.len()]);
        if tickets.is_empty() {
            self.deck_finish_page();
            return;
        }
        for (i, ticket) in tickets.into_iter().enumerate() {
            // The domain emits only numeric/public IDs. Submit a fresh argument
            // array so a local track object can never travel to a provider.
            let name = string(&ticket["name"]);
            if !matches!(name, "similar" | "wave") {
                self.deck_failure();
                return;
            }
            self.call(name, json!([ticket["args"][0]]), move |app, reply| {
                if app.temp[STATE]["generation"] != generation || app.nav.page != "discover" {
                    return;
                }
                let Ok(Value::Array(items)) = reply else {
                    app.deck_failure();
                    return;
                };
                app.temp[STATE]["replies"][i] = Value::Array(items);
                let remaining = app.temp[STATE]["pending"]
                    .as_u64()
                    .unwrap_or(1)
                    .saturating_sub(1);
                app.temp[STATE]["pending"] = json!(remaining);
                if remaining == 0 {
                    app.deck_finish_page();
                }
            });
        }
    }
    fn deck_failure(&mut self) {
        self.discovery_mark(STATE);
        self.temp[STATE]["busy"] = json!(false);
        self.temp[STATE]["replies"] = Value::Null;
        self.temp[STATE]["error"] =
            json!(say("Подборка недоступна", "Recommendations unavailable"));
        self.context.request_repaint();
    }
    fn deck_finish_page(&mut self) {
        let replies = self.temp[STATE]["replies"].take();
        self.temp[STATE]["busy"] = json!(false);
        let generation = &self.temp[STATE];
        let deck = self.deck_state(&generation["input"]);
        let previous = &generation[PAGE];
        let previous_key = row(previous)["key"].clone();
        // One bounded local slice per frame. An empty slice leaves its cursor
        // live and will continue at the next repaint.
        let result =
            planning::discovery_page(deck, previous, rows(&replies), &AtomicBool::new(false), 256);
        let Ok(mut page) = result else {
            self.deck_failure();
            return;
        };
        if self.temp[STATE]["wantsNext"] == true {
            let next = current(&page) + 1;
            if next < rows(&page["items"]).len() {
                page["index"] = json!(next);
                self.temp[STATE]["wantsNext"] = json!(false);
            } else if page["complete"] == true {
                self.temp[STATE]["wantsNext"] = json!(false);
            }
        }
        let changed = row(&page)["key"] != previous_key;
        self.temp[STATE][PAGE] = page;
        if changed {
            self.deck_schedule();
        }
        self.context.request_repaint();
    }
    fn deck_select(&mut self, index: usize) {
        self.temp[STATE]["wantsNext"] = json!(false);
        let page = &self.temp[STATE][PAGE];
        if index >= rows(&page["items"]).len() {
            if page["complete"] != true {
                self.temp[STATE]["wantsNext"] = json!(true);
                self.deck_more();
            }
            return;
        }
        let old = current(page);
        if old == index {
            return;
        }
        self.temp[STATE][PAGE]["index"] = json!(index);
        self.temp[STATE]["direction"] = json!(if index > old { 1 } else { -1 });
        self.deck_schedule();
    }
    fn deck_move(&mut self, step: i64) {
        if step == 0 {
            return;
        }
        let index = current(&self.temp[STATE][PAGE]);
        self.deck_select(index.saturating_add_signed(step.signum() as isize));
    }
    fn deck_hide(&mut self) {
        let page = &self.temp[STATE][PAGE];
        let i = current(page);
        if row(page).is_null() {
            return;
        }
        let options = planning::exclude_track(&page["options"], &row(page)["track"]);
        let Some(items) = self.temp[STATE][PAGE]["items"].as_array_mut() else {
            return;
        };
        let removed = items.remove(i);
        let next = i.min(items.len().saturating_sub(1));
        self.temp[STATE]["removed"] = json!({"row":removed,"index":i});
        self.temp[STATE][PAGE]["index"] = json!(next);
        self.temp[STATE][PAGE]["options"] = options.clone();
        self.temp[STATE]["input"]["options"] = options.clone();
        self.temp[STATE]["wantsNext"] = json!(false);
        if !self.discovery_private() {
            self.set("discovery", options);
        }
        self.deck_schedule();
    }
    fn deck_restore(&mut self, key: &Value) {
        let mut options = self.temp[STATE][PAGE]["options"].clone();
        if let Some(hidden) = options["hidden"].as_array_mut() {
            hidden.retain(|v| v["key"] != *key);
        }
        let removed = self.temp[STATE]["removed"].take();
        if removed["row"]["key"] != *key {
            let seeds = self.temp[STATE][PAGE]["selected"].clone();
            self.deck_reset(&options, &seeds, true);
            return;
        }
        if let Some(items) = self.temp[STATE][PAGE]["items"].as_array_mut() {
            let at = (removed["index"].as_u64().unwrap_or_default() as usize).min(items.len());
            items.insert(at, removed["row"].clone());
            items.truncate(240);
            self.temp[STATE][PAGE]["index"] = json!(at);
        }
        self.temp[STATE][PAGE]["options"] = options.clone();
        self.temp[STATE]["input"]["options"] = options.clone();
        if !self.discovery_private() {
            self.set("discovery", options);
        }
        self.deck_schedule();
    }
    fn deck_stop(&mut self) {
        if self.temp[STATE]["preview"].is_u64() {
            self.fire("stopPreview", json!([]));
        }
        self.temp[STATE]["preview"] = Value::Null;
        self.temp[STATE]["at"] = Value::Null;
        self.temp[STATE]["deadline"] = Value::Null;
        self.temp[STATE]["stage"] = json!("paused");
    }
    fn deck_schedule(&mut self) {
        self.deck_stop();
        self.temp[STATE]["moved"] = json!(millis());
        if !self.deck_open() || row(&self.temp[STATE][PAGE]).is_null() {
            return;
        }
        self.temp[STATE]["at"] = json!(millis() + 140);
        self.temp[STATE]["stage"] = json!("loading");
        self.temp[STATE]["transport"] = json!(self.player.serial);
        crate::motion::repaint_in(&self.context, Duration::from_millis(140));
    }
    fn deck_preview(&mut self, full: bool) {
        self.deck_stop();
        if !self.deck_open() {
            return;
        }
        let t = self.resolve(&row(&self.temp[STATE][PAGE])["track"]);
        if t["id"].is_null() {
            return;
        }
        let duration = num(&t["seconds"], 0.);
        let at = if full {
            0.
        } else {
            planning::preview_start(duration, &self.data["soundAnalysis"][planning::marker(&t)])
        };
        let seconds = if full {
            if duration > 0. { duration } else { 86400. }
        } else {
            30.
        };
        let serial = self.temp[SERIAL]
            .as_u64()
            .unwrap_or_default()
            .saturating_add(1);
        self.temp[SERIAL] = json!(serial);
        self.temp[STATE]["preview"] = json!(serial);
        self.temp[STATE]["transport"] = json!(self.player.serial);
        self.temp[STATE]["stage"] = json!("loading");
        self.temp[STATE]["deadline"] = json!(millis() + 15000);
        self.remote["preview"] = Value::Null;
        self.call(
            "previewTrack",
            json!([serial, t, at, seconds, self.settings()["quality"]]),
            move |app, res| {
                if app.temp[STATE]["preview"] != serial {
                    return;
                }
                if res.is_err() {
                    app.deck_stop();
                    app.temp[STATE]["stage"] = json!("offline");
                }
            },
        );
        crate::motion::repaint_in(&self.context, Duration::from_secs(15));
    }
    fn deck_toggle(&mut self) {
        if playable(&self.temp[STATE]["stage"]) {
            self.deck_stop();
        } else {
            self.deck_preview(false);
        }
    }
    pub(super) fn deck_tick(&mut self) {
        if self.temp[STATE]["active"] != true {
            return;
        }
        if self.nav.page != "discover"
            || self.discovery_private()
                != self.temp[STATE]["input"]["privateMode"]
                    .as_bool()
                    .unwrap_or_default()
        {
            self.deck_stop();
            self.discovery_mark(STATE);
            self.temp[STATE]["active"] = json!(false);
            self.temp[STATE]["busy"] = json!(false);
            self.temp[STATE]["replies"] = Value::Null;
            if self.discovery_private()
                || self.temp[STATE]["input"]["privateMode"] == true
                || self.temp[STATE]["expires"].is_null()
            {
                self.temp[STATE] = Value::Null;
            }
            return;
        }
        if !self.deck_open()
            || self.temp[STATE]["transport"]
                .as_u64()
                .is_some_and(|s| s != self.player.serial)
        {
            if playable(&self.temp[STATE]["stage"]) {
                self.deck_stop();
            }
            return;
        }
        let now = millis();
        if let Some(at) = self.temp[STATE]["at"].as_u64() {
            if now >= at {
                self.deck_preview(false);
            } else {
                crate::motion::repaint_in(
                    &self.context,
                    Duration::from_millis((at - now).min(140)),
                );
            }
        }
        if let Some(serial) = self.temp[STATE]["preview"].as_u64() {
            let event = &self.remote["preview"];
            if event["serial"] == serial {
                match string(&event["status"]) {
                    "playing" => {
                        self.temp[STATE]["stage"] = json!("playing");
                        self.temp[STATE]["deadline"] = Value::Null;
                    }
                    "ended" | "error" => {
                        let next = if event["status"] == "ended" {
                            "finished"
                        } else {
                            "offline"
                        };
                        self.temp[STATE]["stage"] = json!(next);
                        self.temp[STATE]["deadline"] = Value::Null;
                        self.temp[STATE]["preview"] = Value::Null;
                    }
                    _ => {}
                }
            }
            if self.temp[STATE]["deadline"]
                .as_u64()
                .is_some_and(|cutoff| now >= cutoff)
            {
                self.deck_stop();
                self.temp[STATE]["stage"] = json!("offline");
            }
        }
    }
    fn deck_exit(&mut self) {
        self.deck_stop();
        if self.nav.previous.is_empty() {
            self.navigate("home");
        } else {
            self.history_go(false);
        }
    }
    fn deck_artist(&mut self, track: &Value) {
        self.deck_stop();
        if !self.discovery_private() {
            self.temp[STATE]["expires"] = json!(millis() + 300000);
        }
        if track["file"].is_string() {
            self.navigate("files");
        } else if !track["artistId"].is_null() {
            self.go("artist", &crate::key(&track["artistId"]));
        }
    }
    fn deck_radio(&mut self) {
        let page = &self.temp[STATE][PAGE];
        let mut known = rows(&self.data["queue"])
            .iter()
            .map(id_of)
            .collect::<std::collections::HashSet<_>>();
        let tracks = rows(&page["items"])
            .iter()
            .skip(current(page))
            .take(12)
            .map(|r| &r["track"])
            .filter(|t| known.insert(id_of(t)))
            .cloned()
            .collect::<Vec<_>>();
        if tracks.is_empty() {
            self.notice(say(
                "Эти треки уже в очереди",
                "These tracks are already queued",
            ));
            return;
        }
        let count = tracks.len();
        self.insert_tracks(&tracks, true, true);
        self.notice(format!(
            "{} · {count}",
            say("Добавлено в очередь", "Added to queue")
        ));
        self.deck_exit();
    }
    pub(super) fn deck_view(&mut self, ui: &mut Ui) {
        let saved = &self.temp[STATE];
        let active = saved["active"] == true;
        let account = saved["uid"] == self.remote["account"]["uid"];
        let keep = saved["expires"].as_u64().unwrap_or_default() > millis()
            && account
            && !self.discovery_private();
        let changed = saved["count"] != rows(&self.data["files"]).len()
            || saved["input"]["privateMode"] != self.discovery_private();
        if (!active && !keep) || changed || !account {
            let options = self.settings()["discovery"].clone();
            self.deck_reset(&options, &json!([]), false);
        } else if !active {
            self.temp[STATE]["active"] = json!(true);
            self.temp[STATE]["expires"] = Value::Null;
            self.deck_schedule();
        } else if self.temp[STATE]["error"].is_null() {
            let page = &self.temp[STATE][PAGE];
            if rows(&page["items"]).len().saturating_sub(current(page)) <= 3 {
                self.deck_more();
            }
        }
        self.deck_card(ui);
        let offline = self.temp[STATE]["stage"] == "offline";
        let lost = self.temp[STATE]["error"].is_string();
        let removed = self.temp[STATE]["removed"]["row"].clone();
        if offline || lost || removed.is_object() {
            ui.horizontal_wrapped(|ui| {
                if lost || offline {
                    if pill(ui, "RefreshCw", say("Повторить", "Retry"), false) {
                        if lost {
                            self.deck_more();
                        } else {
                            self.deck_preview(false);
                        }
                    }
                    if !rows(&self.data["files"]).is_empty()
                        && self.temp[STATE][PAGE]["options"]["source"] != "files"
                        && pill(
                            ui,
                            "FolderOpen",
                            say("Попробовать мои файлы", "Try my files"),
                            false,
                        )
                    {
                        let mut options = self.temp[STATE][PAGE]["options"].clone();
                        options["source"] = json!("files");
                        self.deck_reset(&options, &json!([]), true);
                    }
                }
                if removed.is_object()
                    && pill(
                        ui,
                        "Undo2",
                        &format!(
                            "{} · {}",
                            say("Вернуть в подборку", "Include again"),
                            string(&removed["track"]["title"])
                        ),
                        false,
                    )
                {
                    self.deck_restore(&removed["key"]);
                }
            });
        }
        if self.temp[STATE]["tune"] == true {
            self.deck_tuning(ui);
        }
    }
}
