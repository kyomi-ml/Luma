//! One background metadata read at a time. The UI never queues media
//! downloads. Both automatic recovery and stale callbacks are profile scoped.
use super::*;
#[cfg(test)]
mod tests;
const BACKOFF: [u64; 5] = [5, 15, 45, 120, 300];

#[derive(Default)]
pub(super) struct Connectivity {
    pub(super) epoch: u64,
    serial: u64,
    private: bool,
    next: Option<Instant>,
    attempt: usize,
    connecting: bool,
    queue: VecDeque<Value>,
    warm: bool,
    due: Option<Instant>,
    failures: usize,
    retry_warm: bool,
    not_saved: bool,
    pub(super) index_cached: bool,
    pub(super) likes_cached: bool,
}

impl Luma {
    pub(super) fn reset_catalog_network(&mut self) {
        let epoch = millis().max(self.catalog_state.network.epoch.saturating_add(1));
        self.catalog_state.network = Connectivity {
            epoch,
            private: self.updates_private(),
            ..Default::default()
        };
    }

    pub(super) fn cache_options(&self) -> Option<Value> {
        if self.updates_private() {
            return None;
        }
        let owner = key(&self.remote["account"]["uid"]);
        ((1..=32).contains(&owner.len()) && owner.bytes().all(|c| c.is_ascii_digit())).then(|| {
            json!({
                "owner":owner, "cache":self.catalog_state.network.epoch.max(1)
            })
        })
    }

    pub(super) fn prepare_saved_playlist(&mut self, args: &mut Value) {
        let force = self.temp["forcePlaylistRefresh"].take() == true;
        let Some(mut opts) = self.cache_options() else {
            return;
        };
        let (id, uid) = (key(&args[0]), key(&args[1]));
        if !rows(&self.remote["playlists"])
            .iter()
            .any(|item| id_of(item) == id && key(&item["uid"]) == uid)
        {
            return;
        }
        if self.catalog_state.network.index_cached
            && !force
            && !self.catalog_state.provider.restricted
            && self.temp["retrieving"]["playlists"].is_null()
        {
            let flag = if self.remote["account"]["offline"] == true {
                "localOnly"
            } else {
                "preferCache"
            };
            opts[flag] = json!(true);
        }
        self.catalog_state
            .network
            .queue
            .retain(|pair| key(&pair[0]) != id || key(&pair[1]) != uid);
        if let Some(fields) = args.as_array_mut() {
            fields.push(opts);
        }
    }

    pub(super) fn schedule_catalog_recovery(&mut self) {
        if self.updates_private() || !self.remote["account"].is_object() {
            return;
        }
        let net = &mut self.catalog_state.network;
        if net.next.is_none()
            && !net.connecting
            && let Some(&delay) = BACKOFF.get(net.attempt)
        {
            let delay = Duration::from_secs(delay);
            net.next = Some(Instant::now() + delay);
            crate::motion::repaint_in(&self.context, delay);
        }
    }

    pub(super) fn request_library_retry(&mut self, manual: bool) {
        let owner = key(&self.remote["account"]["uid"]);
        let net = &mut self.catalog_state.network;
        if net.connecting || owner.is_empty() {
            return;
        }
        if manual {
            net.attempt = 0;
        }
        net.next = None;
        if self.remote["account"]["offline"] != true {
            self.refresh_yandex_library();
            return;
        }
        let epoch = net.epoch;
        net.connecting = true;
        self.call("reconnect", json!([owner]), move |app, result| {
            if app.catalog_state.network.epoch != epoch
                || key(&app.remote["account"]["uid"]) != owner
            {
                return;
            }
            app.catalog_state.network.connecting = false;
            if app.remote["account"]["offline"] != true {
                return;
            }
            if let Ok(value) = result
                && key(&value["uid"]) == owner
                && value["offline"] != true
            {
                // The runtime also sends "account"; notify is idempotent.
                app.notify("account", value);
            } else {
                if manual {
                    app.notice(say(
                        "Яндекс пока недоступен. Сохранённые списки остаются на устройстве.",
                        "Yandex is unavailable. Saved lists are still on this device.",
                    ));
                }
                app.schedule_catalog_recovery();
            }
        });
    }

    pub(super) fn stop_playlist_warm(&mut self) {
        let state = &mut self.catalog_state.network;
        state.serial = state.serial.wrapping_add(1);
        state.queue.clear();
        state.warm = false;
        state.failures = 0;
        state.retry_warm = false;
        state.due = None;
    }

    pub(super) fn index_received(&mut self, response: &mut Value) {
        self.stop_playlist_warm();
        let private = self.updates_private();
        let net = &mut self.catalog_state.network;
        net.index_cached = response["cached"] == true;
        net.not_saved = response["notSaved"] == true;
        if net.index_cached || response["partial"] == true {
            if response["restricted"] != true {
                self.schedule_catalog_recovery();
            }
            return;
        }
        if !private && let Value::Array(work) = response["pendingCache"].take() {
            net.queue = work.into();
        }
    }

    pub(super) fn tick_catalog_network(&mut self) {
        let private = self.updates_private();
        if private != self.catalog_state.network.private {
            let previous = self.catalog_state.network.epoch.max(1);
            self.reset_catalog_network();
            if private {
                self.fire(
                    "cancelCatalogCache",
                    json!([previous, self.remote["account"]["uid"]]),
                );
            } else if self.remote["account"].is_object() {
                self.refresh_yandex_library();
            }
        }
        if private || self.remote["account"].is_null() {
            return;
        }
        let now = Instant::now();
        let net = &mut self.catalog_state.network;
        if (net.next.is_some() || net.attempt != 0)
            && !net.connecting
            && !net.likes_cached
            && !net.index_cached
            && !net.not_saved
            && !net.warm
            && net.queue.is_empty()
            && !self.catalog_state.provider.partial
            && self.remote["account"]["offline"] != true
            && self.remote["collection"]["cached"] != true
            && self.temp["retrieving"]["playlists"].is_null()
            && self.temp["retrieving"]["favorites"].is_null()
            && self.temp["retrieving"]["collection"].is_null()
            && self.temp["errors"]["favorites"].is_null()
            && self.temp["errors"]["playlists"].is_null()
        {
            net.next = None;
            net.attempt = 0;
        }
        if let Some(at) = net.next {
            if at <= now
                && self.nav.modal != "login"
                && self.temp["retrieving"]["playlists"].is_null()
                && self.temp["retrieving"]["favorites"].is_null()
            {
                net.attempt += 1;
                self.request_library_retry(false);
                return;
            }
            if at > now {
                crate::motion::repaint_in(&self.context, at.duration_since(now));
            }
        }
        if net.warm || net.queue.is_empty() || self.remote["account"]["offline"] == true {
            return;
        }
        if let Some(at) = net.due
            && at > now
        {
            crate::motion::repaint_in(&self.context, at.duration_since(now));
            return;
        }
        let Some(opts) = self.cache_options() else {
            return;
        };
        let net = &mut self.catalog_state.network;
        let Some(pair) = net.queue.pop_front() else {
            return;
        };
        let (epoch, serial) = (net.epoch, net.serial);
        net.warm = true;
        self.call(
            "playlistWarm",
            json!([pair[0], pair[1], opts]),
            move |app, result| {
                let net = &mut app.catalog_state.network;
                if net.epoch != epoch
                    || net.serial != serial
                    || key(&app.remote["account"]["uid"]) != opts["owner"]
                {
                    return;
                }
                net.warm = false;
                net.due = Some(Instant::now() + Duration::from_millis(450));
                if result.is_err() {
                    net.not_saved = true;
                    net.retry_warm = true;
                    net.failures += 1;
                    if net.failures >= 2 {
                        net.queue.clear();
                    }
                } else {
                    net.not_saved |= result.is_ok_and(|v| v == false);
                    net.failures = 0;
                }
                // A later success resets consecutive failures, not the need
                // to retry a missed entry once this pass is complete.
                if net.queue.is_empty() && net.retry_warm {
                    app.schedule_catalog_recovery();
                }
            },
        );
    }

    pub(super) fn retry_catalog_page(&mut self) {
        if self.nav.page == "playlist" && self.remote["account"]["offline"] == true {
            self.request_library_retry(true);
        } else {
            if self.nav.page == "playlist" {
                self.temp["forcePlaylistRefresh"] = json!(true);
            }
            self.catalog_enter();
        }
    }
    pub(crate) fn saved_song_label(&self, track: &Value) -> Option<&'static str> {
        let cached = match self.nav.page.as_str() {
            "playlist" => self.remote["collection"]["cached"] == true,
            "likes" => self.catalog_state.network.likes_cached,
            "library" if matches!(string(&self.temp["libraryTab"]), "liked" | "tracks") => {
                self.catalog_state.network.likes_cached
            }
            _ => return None,
        };
        if !cached && self.remote["account"]["offline"] != true {
            return None;
        }
        Some(if track["file"].as_str().is_some_and(|s| !s.is_empty()) {
            say("На устройстве", "On this device")
        } else if track["unavailable"] == true {
            say("Недоступен", "Unavailable")
        } else {
            say("Нужна сеть", "Internet required")
        })
    }

    pub(super) fn saved_playlist_notice(&mut self, ui: &mut Ui) {
        let state = &self.remote["collection"];
        let label = if state["cached"] == true {
            say(
                "Сохранённый список. Без сети доступны треки с локальным файлом.",
                "Saved list. Tracks with a local file can play offline.",
            )
        } else if state["partial"] == true {
            say(
                "Получена только часть треков.",
                "Only some tracks were returned.",
            )
        } else if state["notSaved"] == true {
            say(
                "Не удалось сохранить список на устройстве.",
                "Couldn’t save this list on the device.",
            )
        } else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            message(ui, label);
            if self.catalog_state.network.connecting {
                ui.spinner();
            } else if glyph(
                ui,
                "RefreshCw",
                say("Обновить список", "Refresh list"),
                false,
            ) {
                self.retry_catalog_page();
            }
        });
    }
    pub(super) fn cache_status(&mut self, ui: &mut Ui, likes: bool) {
        let net = &self.catalog_state.network;
        let cached = if likes {
            net.likes_cached
        } else {
            net.index_cached
        };
        if cached {
            message(ui, say("Сохранено на устройстве", "Saved on this device"));
        } else if !likes && (net.warm || !net.queue.is_empty()) {
            message(ui, say("Сохраняю списки…", "Saving lists…"));
        } else if !likes && net.not_saved {
            message(
                ui,
                say("Не все списки сохранены", "Some lists couldn’t be saved"),
            );
        }
        if self.remote["account"]["offline"] == true {
            if net.connecting {
                ui.spinner();
            } else if glyph(
                ui,
                "RefreshCw",
                say("Восстановить соединение", "Reconnect"),
                false,
            ) {
                self.request_library_retry(true);
            }
        }
    }
}
