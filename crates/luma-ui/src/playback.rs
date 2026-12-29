use crate::{Luma, id_of, merge, millis, num, rows, string};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use uuid::Uuid;
mod dock;
mod edits;
mod links;
mod listening;
mod order;
mod preload;
#[cfg(test)]
mod privacy_tests;
mod source;
mod transport;
use transport::Stage;

pub struct Status {
    pub serial: u64,
    pub playing: bool,
    pub loading: bool,
    pub elapsed: f64,
    pub duration: f64,
    pub peak: [f32; 2],
    pub spectrum: [f32; 64],
    pub details: Value,
}
pub(super) struct Player {
    pub order: luma_queue::QueueOrder,
    pub order_saved: u64,
    undo: Option<edits::Edit>,
    radio: Option<edits::Radio>,
    pub active: Value,
    pub serial: u64,
    pub counter: u64,
    pub index: usize,
    pub elapsed: f64,
    pub duration: f64,
    pub playing: bool,
    pub loading: bool,
    pub started: bool,
    pub private: bool,
    pub wave: bool,
    pub label: String,
    pub peak: f32,
    pub spectrum: [f32; 64],
    pub prepared: Option<(u64, usize)>,
    ahead: preload::Ahead,
    renewed: bool,
    pub sleep: Option<Instant>,
    pub at_end: bool,
    pub details: Value,
    checkpoint: Instant,
    interval: Option<listening::Interval>,
    began: u64,
    pub(super) event_id: String,
    consecutive: usize,
    pub last_publication: Instant,
    pub old_status: String,
    pub old_lyric: String,
    pub last_position: f64,
    pub last_media_id: u64,
    pub sequence: u64,
    pub revision: u64,
    versions: source::Versions,
    continuation: Option<order::Offer>,
    transport: Option<Stage>,
}
impl Default for Player {
    fn default() -> Self {
        Self {
            order: luma_queue::QueueOrder::default(),
            order_saved: u64::MAX,
            undo: None,
            radio: None,
            active: Value::Null,
            serial: 0,
            counter: 0,
            index: 0,
            elapsed: 0.,
            duration: 0.,
            playing: false,
            loading: false,
            started: false,
            private: false,
            wave: false,
            label: String::new(),
            peak: 0.,
            spectrum: [0.; 64],
            prepared: None,
            ahead: Default::default(),
            renewed: false,
            sleep: None,
            at_end: false,
            details: Value::Null,
            checkpoint: Instant::now(),
            interval: None,
            began: 0,
            event_id: String::new(),
            consecutive: 0,
            last_publication: Instant::now(),
            old_status: String::new(),
            old_lyric: String::new(),
            last_position: 0.,
            last_media_id: 0,
            sequence: 0,
            revision: 0,
            versions: Default::default(),
            continuation: None,
            transport: None,
        }
    }
}

fn override_metadata(track: &mut Value, patch: &Value) {
    let Value::Object(fields) = patch else { return };
    for (field, v) in fields {
        if field != "id" && v != "" && v != 0 && !v.is_null() {
            track[field] = v.clone();
        }
    }
}
pub fn select_version(source: &Value, choice: &Value, catalog: &Value, patch: &Value) -> Value {
    let mut track = source.clone();
    if !track.is_object() || track["pinned"] == true {
        return track;
    }
    let was_file = track["file"].is_string();
    if choice == "catalog" {
        if let Some(fields) = track.as_object_mut() {
            fields.remove("audio");
            fields.remove("changed");
        }
        return track;
    }
    let base =
        !was_file && choice != "custom" && catalog.as_object().is_some_and(|o| !o.is_empty());
    let custom = choice != "original" && patch.as_object().is_some_and(|o| !o.is_empty());
    if base {
        override_metadata(&mut track, catalog);
    }
    if custom {
        override_metadata(&mut track, patch);
    }
    if track["file"].is_string() {
        track.as_object_mut().unwrap().remove("audio");
    }
    if base || custom {
        track["changed"] = json!(true);
    }
    track
}

impl Luma {
    pub fn resolve(&self, item: &Value) -> Value {
        let mut track = self.resolve_source(item);
        self.apply_track_appearance(&mut track);
        track
    }

    pub(crate) fn resolve_source(&self, item: &Value) -> Value {
        let id = id_of(item);
        let mut track = item.clone();
        Self::strip_track_appearance(&mut track);
        if item["pinned"] != true
            && item["file"].is_string()
            && let Some(n) = self.temp["filesIndex"][&id].as_u64()
            && let f = &self.data["files"][n as usize]
            && f["id"] == item["id"]
            && f["file"] == item["file"]
        {
            merge(&mut track, f.clone());
        }
        self.file_metadata(&mut track);
        let patch = &self.data["edits"][&id];
        let uploaded = patch["uploadedSource"] == true;
        let mut result = select_version(
            &track,
            &self.data["choices"][&id],
            &self.remote["versions"]["tracks"][&id],
            if uploaded { &Value::Null } else { patch },
        );
        if uploaded {
            self.apply_uploaded_source(&mut result, patch, &self.data["choices"][&id]);
        }
        if let Some(key) = result["digest"].as_str().filter(|s| s.len() == 64)
            && result["changed"] != true
        {
            let analysis =
                &self.data["soundAnalysis"][format!("pcm1:{}", key.to_ascii_lowercase())];
            if analysis.is_object() {
                result["analysis"] = analysis.clone();
            }
        }
        result
    }
    pub fn reindex(&mut self) {
        self.temp["filesIndex"] = Self::prepare_file_index(&self.data["files"]);
    }
    pub fn restore_player(&mut self) {
        self.restore_player_with_index(Value::Null);
    }
    pub(crate) fn restore_player_with_index(&mut self, index: Value) {
        self.install_file_index(index);
        let size = rows(&self.data["queue"]).len();
        let i = (self.data["position"].as_u64().unwrap_or(0) as usize).min(size.saturating_sub(1));
        self.player.index = i;
        self.restore_order(i);
        self.player.active = self.resolve(&self.data["queue"][i]);
        self.player.duration = num(&self.player.active["seconds"], 0.);
        self.player.private = self.settings()["privateMode"] == true;
        if self.settings()["resume"] != false
            && self.data["resume"]["id"] == self.player.active["id"]
            && self.settings()["privateMode"] != true
        {
            let saved = num(&self.data["resume"]["time"], 0.);
            self.player.elapsed =
                if saved > 0. && (self.player.duration <= 0. || saved < self.player.duration) {
                    saved
                } else {
                    0.
                };
        }
        self.action("output", json!([self.settings()["outputDevice"]]));
        self.fetch("devices", json!([]), "devices");
        self.fire("volume", json!([self.volume().min(0.25)]));
    }
    pub fn configure(&mut self) {
        let eq = self.effective_eq();
        self.fire("configure", json!([self.settings(), eq]));
    }
    pub fn volume(&self) -> f32 {
        num(&self.data["volume"], 0.7).clamp(0., 1.) as f32
    }
    pub fn change_volume(&mut self, value: f32) {
        let v = value.clamp(0., 1.);
        if v == 0. && self.volume() > 0. {
            self.put("beforeMute", json!(self.volume()));
        }
        self.put("volume", json!(v));
        self.remember_volume(v);
        self.fire("volume", json!([v]));
    }
    pub fn position(&mut self, value: f64) {
        if self.player.active.is_null() {
            return;
        }
        self.player.continuation = None;
        self.player.elapsed = value.clamp(0., self.player.duration.max(0.));
        if self.player.started {
            self.action("seek", json!([self.player.elapsed]));
        }
        self.player.old_status.clear();
        self.checkpoint();
    }
    pub fn control(&mut self, action: &str) {
        if matches!(
            action,
            "pause" | "toggle" | "stop" | "prev" | "previous" | "shuffle" | "repeat"
        ) {
            self.player.continuation = None;
        }
        if matches!(
            action,
            "pause" | "toggle" | "stop" | "next" | "prev" | "previous"
        ) && self.cancel_catalog_queue()
            && action == "toggle"
            && !self.player.playing
            && !self.player.loading
        {
            return;
        }
        match action {
            "pause" | "toggle" if self.player.playing || self.player.loading => {
                self.player.transport = None;
                if self.player.loading && !self.player.started {
                    self.fire("stop", json!([]));
                    self.player.serial = 0;
                } else {
                    self.action("pause", json!([]));
                }
                self.pause_interval();
                self.player.playing = false;
                self.player.loading = false;
                self.checkpoint();
            }
            "play" | "toggle" if !self.player.playing && !self.player.loading => {
                if self.player.started {
                    self.resume_output();
                } else if self.player.versions.same_listen && !self.player.active.is_null() {
                    self.open_recording(self.player.active.clone(), self.player.elapsed, true);
                } else if self.player.transport.is_some()
                    && let Some((index, at)) = self.retry_target()
                    && index == self.player.index
                {
                    self.retry_slot(index, at);
                } else if !self.player.active.is_null() {
                    self.select_slot(self.player.index, self.player.elapsed)
                } else if !rows(&self.data["files"]).is_empty() {
                    self.play_all_files(0);
                } else {
                    self.start_wave(None)
                }
            }
            "next" => self.step(1, false),
            "back10" => self.position(self.player.elapsed - 10.),
            "forward10" => self.position(self.player.elapsed + 10.),
            "sound" => self.cycle_sound_profile(),
            "prev" | "previous" => self.step(-1, false),
            "like" => self.toggle_like(self.player.active.clone()),
            "shuffle" => {
                self.put("shuffle", json!(self.data["shuffle"] != true));
                self.cancel_next();
                self.player.order.set_shuffle(self.data["shuffle"] == true);
                self.save_order();
            }
            "repeat" => {
                self.put(
                    "repeat",
                    json!((self.data["repeat"].as_u64().unwrap_or(0) + 1) % 3),
                );
                self.cancel_next();
            }
            "mute" => self.change_volume(if self.volume() > 0. {
                0.
            } else {
                num(&self.data["beforeMute"], 0.65) as f32
            }),
            "volUp" => self.change_volume(self.volume() + 0.05),
            "volDown" => self.change_volume(self.volume() - 0.05),
            "stop" => {
                self.suspend();
                self.player.elapsed = 0.;
                self.player.started = false;
                self.player.playing = false;
                self.player.loading = false;
            }
            _ => {}
        }
    }
    pub(crate) fn serial(&mut self) -> u64 {
        self.player.counter += 1;
        self.player.counter
    }
    pub fn select_slot(&mut self, index: usize, at: f64) {
        self.player.consecutive = 0;
        self.play_slot(index, at, "select")
    }
    pub(crate) fn retry_slot(&mut self, index: usize, at: f64) {
        self.player.consecutive = 0;
        self.play_slot(index, at, "retry")
    }
    fn play_slot(&mut self, index: usize, at: f64, direction: &str) {
        self.cancel_catalog_queue();
        let track = self.resolve(&self.data["queue"][index]);
        if track.is_null() {
            return;
        }
        self.end_listening();
        self.player.undo = None;
        if self.player.index != index || self.player.active["id"] != track["id"] {
            self.player.at_end = false;
        }
        self.player.order.select(index, direction, true);
        self.player.index = index;
        let private = self.settings()["privateMode"] == true
            || (direction == "retry" && self.temp["failedOccurrence"]["private"] == true);
        if private {
            self.pause_queue_writes();
        }
        self.player.private = private;
        self.open_recording(track, at, false);
    }
    fn open_recording(&mut self, track: Value, at: f64, same_listen: bool) {
        self.open_recording_with_policy(track, at, same_listen, false);
    }
    fn open_recording_with_policy(&mut self, track: Value, at: f64, same_listen: bool, once: bool) {
        self.player.continuation = None;
        let serial = self.serial();
        self.player.playing = false;
        self.player.loading = true;
        self.player.started = false;
        self.player.serial = serial;
        self.discard_preloads();
        self.player.renewed = once;
        self.player.versions.request(&track, same_listen);
        self.player.active = track.clone();
        self.player.label.clear();
        self.player.elapsed = at;
        self.player.duration = num(&track["seconds"], 0.);
        self.temp["lyricDoc"] = Value::Null;
        self.player.transport = None;
        self.checkpoint();
        self.configure();
        self.remote["stream"] = Value::Null;
        let mut args = vec![
            json!(serial),
            track,
            json!(at),
            self.settings()["quality"].clone(),
        ];
        if once {
            args.push(json!("once"));
        }
        self.call("playTrack", Value::Array(args), move |app, result| {
            if app.player.serial != serial {
                return;
            }
            match result {
                Ok(data) => app.stream_ready(data),
                Err(message) => app.play_failure(message),
            }
        });
        self.restore_sleep();
    }
    pub(crate) fn cancel_next(&mut self) {
        if self.player.prepared.is_some() {
            self.fire("clearNext", json!([]));
        }
        self.discard_preloads();
    }
    fn play_failure(&mut self, msg: String) {
        self.play_failure_kind(&msg, "");
    }
    fn play_failure_kind(&mut self, msg: &str, reason: &str) {
        if self.player.serial == 0 {
            return;
        }
        if self.try_uploaded_copy(msg, reason) {
            return;
        }
        self.player.versions.same_listen = false;
        self.player.continuation = None;
        self.checkpoint();
        self.end_listening();
        self.record_failure();
        self.temp["failedOccurrence"] = json!({"occurrence":self.player.order.occurrence(),
            "id":self.player.active["id"],"elapsed":self.player.elapsed,"private":self.player.private});
        self.player.serial = 0;
        self.player.loading = false;
        self.player.playing = false;
        self.player.started = false;
        self.player.consecutive += 1;
        self.cancel_next();
        self.present_failure(msg, reason);
    }
    pub fn start_wave(&mut self, seed: Option<Value>) {
        if seed.is_none() && self.player.wave {
            self.control("toggle");
            return;
        }
        let serial = self.player.serial;
        let method = if seed.is_some() { "similar" } else { "wave" };
        let key = seed.map(|item| item["id"].clone()).unwrap_or_else(|| {
            if self.remote["account"].is_null() {
                self.remote["chart"][0]["id"].clone()
            } else {
                Value::Null
            }
        });
        self.call(method, json!([key]), move |app, result| {
            if serial != app.player.serial {
                return;
            }
            let mut list = result.unwrap_or_default();
            if rows(&list).is_empty() {
                list = app.remote["chart"].clone();
            }
            if rows(&list).is_empty() {
                app.notice("Подборка недоступна. Проверьте подключение или откройте «Мои файлы».");
                return;
            }
            if app.settings()["privateMode"] != true {
                list = Value::Array(luma_discovery::fresh(
                    rows(&list),
                    rows(&app.data["journal"]),
                    num(&app.settings()["noRepeat"], 0.),
                    millis() as i64,
                ));
            }
            app.play_rows(list, 0, true);
        });
    }
    pub(crate) fn checkpoint(&mut self) {
        self.player.checkpoint = Instant::now();
        if self.player.private || self.settings()["privateMode"] == true {
            // No position or queue metadata from a private play may reach
            // SQLite. The prior public resume is still valid on disk.
            self.data["resume"] = Value::Null;
            return;
        }
        let t = &self.player.active;
        let point = if self.settings()["resume"] != false
            && !t.is_null()
            && self.player.elapsed > 0.
            && (self.player.duration == 0. || self.player.elapsed < self.player.duration - 1.)
        {
            json!({"id":t["id"],"time":self.player.elapsed})
        } else {
            Value::Null
        };
        self.save_interval();
        self.data["position"] = json!(self.player.index);
        self.data["resume"] = point;
        self.changed("position");
        self.changed("resume");
        self.save_order();
    }
    pub fn suspend(&mut self) {
        self.end_listening();
        self.player.continuation = None;
        self.player.transport = None;
        self.player.versions.same_listen = false;
        if !self.player.active.is_null() {
            self.checkpoint()
        }
        self.player.playing = false;
        self.player.loading = false;
        self.player.serial = 0;
        self.player.started = false;
        self.discard_preloads();
        self.remote["stream"] = Value::Null;
        self.fire("stop", json!([]));
        self.clear_links();
    }
    fn record_play(&mut self) {
        if self.player.private || self.settings()["privateMode"] == true {
            return;
        }
        let t = &self.player.active;
        let at = millis();
        self.player.began = at;
        self.player.event_id = Uuid::new_v4().to_string();
        let mut history = t.clone();
        Self::strip_track_appearance(&mut history);
        history["at"] = json!(at);
        history["source"] = json!(self.player.label);
        history["failed"] = json!(false);
        let mut journal = json!({"at":at,"title":history["title"],"artist":history["artist"],"seconds":self.player.duration,"eventId":self.player.event_id,"skipped":false});
        if luma_links::media::hidden(t) {
            journal["titleFromFile"] = json!(true);
        }
        if let Some(data) = self.data["history"].as_array_mut() {
            data.insert(0, history);
            data.truncate(350);
        }
        if let Some(data) = self.data["journal"].as_array_mut() {
            data.insert(0, journal);
            data.truncate(12000);
        }
        for (k, v) in [
            ("played", 1),
            ("replaced", u64::from(t["changed"] == true)),
            ("failed", 0),
        ] {
            self.data["counts"][k] = json!(self.data["counts"][k].as_u64().unwrap_or_default() + v);
        }
        for k in ["history", "journal", "counts"] {
            self.changed(k)
        }
        self.begin_interval();
        self.checkpoint();
    }
    pub(super) fn player_event(&mut self, value: Value) {
        let serial = value["serial"].as_u64().unwrap_or(0);
        if serial != self.player.serial || serial == 0 {
            if value["event"] == "failed" {
                self.failed_preload(serial);
            }
            return;
        }
        match string(&value["event"]) {
            "started" => {
                self.player.transport = None;
                let new = !self.player.started;
                if let Some(id) = self.player.order.occurrence()
                    && self.temp["failedOccurrence"]["occurrence"] == id
                    && self.temp["failedOccurrence"]["id"] == self.player.active["id"]
                {
                    self.temp["failedOccurrence"] = Value::Null;
                }
                self.player.order.set_heard(true);
                self.save_order();
                self.player.started = true;
                self.player.loading = false;
                self.player.playing = true;
                self.player.consecutive = 0;
                let keep = std::mem::take(&mut self.player.versions.same_listen);
                if new && !keep {
                    self.record_play();
                } else {
                    self.begin_interval();
                }
                if new {
                    if let Some((_, index)) = self.player.prepared
                        && self.next_slot(true) != Some(index)
                    {
                        self.cancel_next();
                    }
                    self.load_lyrics(false);
                }
            }
            "transition" => {
                if let Some((next, index)) = self.player.prepared
                    && value["to"] == next
                {
                    self.end_listening();
                    self.player.serial = next;
                    self.player.renewed = false;
                    self.player.undo = None;
                    self.player.order.select(index, "next", true);
                    self.player.index = index;
                    self.player.active = self.resolve(&self.data["queue"][index]);
                    self.player.versions.transition(&self.player.active);
                    self.player.transport = None;
                    self.player.label.clear();
                    self.player.elapsed = 0.;
                    self.player.duration = num(&self.player.active["seconds"], 0.);
                    self.player.private = self.settings()["privateMode"] == true;
                    self.player.started = false;
                    let prepared = self.remote["prepared"].take();
                    self.remote["stream"] = Value::Null;
                    self.stream_ready(prepared);
                    self.promote_preload();
                    self.temp["lyricDoc"] = Value::Null;
                    self.configure();
                    self.checkpoint();
                }
            }
            "ended" => {
                self.player.transport = None;
                self.cancel_next();
                self.end_listening();
                self.player.playing = false;
                self.player.started = false;
                self.player.elapsed = 0.;
                self.checkpoint();
                if self.player.at_end {
                    self.player.at_end = false;
                    self.notice("Таймер сна завершён");
                } else {
                    self.step(1, true);
                }
            }
            "failed"
                if self.renew_stream(&value)
                    || (!self.player.renewed && self.retry_format(&value)) => {}
            "failed" => self.play_failure_kind(string(&value["message"]), string(&value["reason"])),
            "advanceMissed" => self.advance_missed(serial),
            "retrying" => {
                self.pause_interval();
                self.player.loading = true;
                self.player.playing = false;
                self.player.transport = Some(Stage::Retrying(
                    value["attempt"].as_u64().unwrap_or(1).clamp(1, 3) as u8,
                ));
            }
            "analysis" => self.measured(value["measurement"].clone()),
            "sleep" => {
                self.player.transport = None;
                self.cancel_next();
                self.pause_interval();
                self.player.at_end = false;
                self.player.playing = false;
                self.player.sleep = None;
                self.checkpoint();
            }
            _ => {}
        }
    }
    pub fn status(&mut self, s: Status) {
        if self.player.serial == 0 || s.serial != self.player.serial {
            return;
        }
        if s.playing && self.player.started && !s.loading {
            self.player.transport = None;
            self.begin_interval()
        } else if self.player.interval.is_some() {
            self.pause_interval();
        }
        if self.player.duration <= 0. && s.duration > 0. {
            self.complete_duration(s.duration)
        }
        let p = &mut self.player;
        if s.duration > 0. {
            p.duration = s.duration
        }
        if s.elapsed >= 0. {
            p.elapsed = s.elapsed;
        }
        p.playing = s.playing;
        p.loading = s.loading;
        p.peak = (s.peak[0] + s.peak[1]) * 0.5;
        p.spectrum = s.spectrum;
        let changed = p.details["device"] != s.details["device"];
        p.details = s.details;
        if changed {
            self.on_device();
        }
    }
    pub(super) fn tick_player(&mut self) {
        self.tick_sound();
        if self.storage.pending_close || self.storage.reload || self.storage.exit {
            return;
        }
        self.refresh_recording();
        self.check_continuation();
        if self.player.playing && self.player.checkpoint.elapsed() > Duration::from_secs(8) {
            self.checkpoint();
        }
        self.publish_links();
        self.tick_preload();
    }
    fn measured(&mut self, info: Value) {
        self.temp["measurement"] = info.clone();
        self.temp["measurementSerial"] = json!(self.player.serial);
        let k = string(&self.player.active["digest"]);
        if k.len() == 64 && self.player.active["changed"] != true {
            self.data["soundAnalysis"][format!("pcm1:{}", k.to_ascii_lowercase())] = info;
            self.changed("soundAnalysis");
        }
    }
}
