//! The host owns the physical device. These helpers implement profile
//! precedence and volume recall for the device it actually reported.
use super::*;

pub(crate) fn neutral() -> Value {
    json!({"bands":12, "gains":[0,0,0,0,0,0,0,0,0,0,0,0], "auto":true,
        "limiter":true, "effect":"Без эффекта", "preamp":0})
}

pub(super) fn valid(gains: &Value, n: usize) -> bool {
    let v = rows(gains);
    v.len() == n
        && v.iter()
            .all(|v| v.as_f64().is_some_and(|db| db.abs() <= 12.))
}

fn recalled(settings: &Value, device: &Value, volume: f32, before: f32) -> (f32, f32) {
    let id = string(&device["id"]);
    let profiled = profile(settings, device).is_some();
    let valid = |v: &f32| *v > 0. && *v <= 1.;
    let previous = [volume, before].into_iter().find(valid).unwrap_or(0.25);
    let known = settings["lastSoundOutput"] == id && !id.is_empty();
    let level = profiled
        .then(|| num(&settings["outputSound"][id]["volume"], 0.) as f32)
        .filter(valid)
        .unwrap_or(if known { previous } else { previous.min(0.25) });
    (if volume == 0. { 0. } else { level }, level)
}

fn profile<'a>(settings: &'a Value, device: &Value) -> Option<&'a str> {
    [string(&device["id"]), string(&device["name"])]
        .into_iter()
        .filter(|s| !s.is_empty())
        .find_map(|s| settings["outputs"][s].as_str())
}

pub(super) fn object(value: &mut Value) -> &mut serde_json::Map<String, Value> {
    if !value.is_object() {
        *value = json!({});
    }
    value.as_object_mut().expect("initialized JSON object")
}

impl Luma {
    /// Resolve a failed replacement only for this playback. The persisted
    /// queue entry, version choice and preferred quality stay untouched.
    fn catalog_recording(&self) -> Value {
        let row = &self.data["queue"][self.player.index];
        let mut track =
            if row.is_object() && row["id"] == self.player.active["id"] && !row["file"].is_string()
            {
                row.clone()
            } else {
                self.player.active.clone()
            };
        if let Some(fields) = track.as_object_mut() {
            fields.remove("audio");
            fields.remove("changed");
        }
        self.apply_track_appearance(&mut track);
        track
    }

    pub(crate) fn stream_ready(&mut self, data: Value) {
        if !data.is_object() {
            return;
        }
        self.transport_source_ready();
        let active = &self.player.active;
        if !active["file"].is_string()
            && (active["audio"] == true || !string(&active["audio"]).is_empty())
            && data["tag"] != "Оригинал"
        {
            self.player.active = self.catalog_recording();
            self.temp["streamFallback"] = json!({"serial":self.player.serial,"catalog":true});
        }
        self.player.label = string(&data["tag"]).to_owned();
        let id = id_of(&self.player.active);
        if self.remote["verifiedFormats"][&id] != true {
            self.remote["formats"][&id] = data["tag"].clone();
        }
        self.remote["stream"] = data;
    }

    /// Retry only a decoding failure before the first sample. Never replace
    /// a local file, an already audible track, or an authentication failure.
    pub(crate) fn retry_format(&mut self, failure: &Value) -> bool {
        if failure["canRetryStream"] != true
            || self.player.serial == 0
            || failure["serial"] != self.player.serial
            || self.player.started
            || self.player.active["file"].is_string()
            || !self.player.active.is_object()
        {
            return false;
        }
        let active = &self.player.active;
        let alternative = active["audio"] == true || !string(&active["audio"]).is_empty();
        let original = alternative && failure["original"] == true;
        let previous = &self.temp["streamFallback"];
        let repeated = previous["serial"] == self.player.serial;
        if !original && (failure["preferred"] != true || (repeated && previous["reduced"] == true))
        {
            return false;
        }
        let catalog = alternative || (repeated && previous["catalog"] == true);
        let mut track = if alternative {
            self.catalog_recording()
        } else {
            active.clone()
        };
        let quality = if original {
            self.settings()["quality"].clone()
        } else {
            if track["quality"] == 320 || track["quality"] == "320" {
                return false;
            }
            if let Some(fields) = track.as_object_mut() {
                fields.remove("quality");
            }
            json!(320)
        };
        let serial = self.serial();
        self.transport_source_ready();
        self.player.serial = serial;
        self.player.active = track.clone();
        self.player.label.clear();
        self.player.loading = true;
        self.player.playing = false;
        self.remote["stream"] = Value::Null;
        self.temp["streamFallback"] =
            json!({"serial":serial,"catalog":catalog,"reduced":!original});
        self.call(
            "playTrack",
            json!([serial, track, self.player.elapsed, quality]),
            move |app, result| {
                if app.player.serial != serial {
                    return;
                }
                match result {
                    Ok(data) => app.stream_ready(data),
                    Err(message) => app
                        .player_event(json!({"event":"failed","serial":serial,"message":message})),
                }
            },
        );
        self.restore_sleep();
        true
    }

    pub(super) fn inform_fallback(&mut self) {
        let fallback = &self.temp["streamFallback"];
        if !fallback.is_object() {
            return;
        }
        if fallback["serial"] != self.player.serial {
            self.temp["streamFallback"] = Value::Null;
        } else if self.player.started && self.player.playing {
            let message = if fallback["catalog"] == true {
                say(
                    "Оригинал недоступен. Играет версия Яндекса.",
                    "The original is unavailable. Playing the Yandex version.",
                )
            } else {
                say(
                    "Выбрано следующее доступное качество.",
                    "Switched to the next available quality.",
                )
            };
            self.temp["streamFallback"] = Value::Null;
            self.notice(message);
        }
    }

    /// Prefer the live device, then the saved endpoint until the first stream.
    pub(crate) fn sound_device(&self) -> &Value {
        let d = &self.player.details["device"];
        if !string(&d["id"]).is_empty() {
            return d;
        }
        let wanted = string(&self.settings()["outputDevice"]);
        let devices = rows(&self.remote["devices"]);
        devices
            .iter()
            .find(|row| {
                if wanted.is_empty() {
                    row["is_default"] == true
                } else {
                    row["id"] == wanted
                }
            })
            .unwrap_or(&Value::Null)
    }

    pub(super) fn correction(&self) -> Option<&str> {
        profile(self.settings(), self.sound_device())
    }

    pub(super) fn sound_specific(&self) -> bool {
        let id = id_of(&self.player.active);
        !id.is_empty() && self.data["trackEq"][id].is_object()
    }

    fn local_sound(&self) -> Value {
        let id = string(&self.sound_device()["id"]);
        let output = &self.settings()["outputSound"][id]["eq"];
        if self.correction().is_some()
            && (output["bands"] == 6 || output["bands"] == 12)
            && valid(&output["gains"], 12)
        {
            output.clone()
        } else if self.data["eq"].is_object() {
            self.data["eq"].clone()
        } else {
            neutral()
        }
    }

    pub(super) fn sound_eq(&self) -> Value {
        let mut eq = if self.sound_specific() {
            self.data["trackEq"][id_of(&self.player.active)].clone()
        } else {
            self.local_sound()
        };
        if !valid(&eq["gains"], 12) {
            eq["gains"] = neutral()["gains"].take();
        }
        if eq["bands"] != 6 {
            eq["bands"] = json!(12);
        }
        eq
    }

    /// The headphone correction belongs to an output, even for per-track EQ.
    pub(crate) fn effective_eq(&self) -> Value {
        let mut eq = self.sound_eq();
        if let Some(profile) = self.correction() {
            eq["profile"] = json!(profile);
        }
        eq
    }

    pub(super) fn sound_scope(&self) -> Value {
        json!([
            self.sound_device()["id"],
            self.sound_specific().then(|| id_of(&self.player.active)),
            self.correction()
        ])
    }

    pub(super) fn sound_toggle_track(&mut self, active: bool) {
        let id = id_of(&self.player.active);
        if id.is_empty() {
            return;
        }
        let eq = self.sound_eq();
        let tracks = object(&mut self.data["trackEq"]);
        if active {
            tracks.insert(id, eq);
        } else {
            tracks.remove(&id);
        }
        self.changed("trackEq");
        self.configure();
    }

    pub(super) fn sound_commit(&mut self, eq: Value) {
        let id = string(&self.sound_device()["id"]).to_owned();
        if self.sound_specific() {
            let track = id_of(&self.player.active);
            object(&mut self.data["trackEq"]).insert(track, eq);
            self.changed("trackEq");
        } else if !id.is_empty() && self.correction().is_some() {
            let level = self.saved_level();
            let entry = self.output_entry(&id);
            entry.insert("eq".into(), eq);
            entry.entry("volume").or_insert(json!(level));
            self.changed("settings");
        } else {
            self.put("eq", eq);
        }
        self.configure();
    }

    pub(super) fn sound_patch(&mut self, patch: Value) {
        let mut eq = self.sound_eq();
        merge(&mut eq, patch);
        self.sound_commit(eq);
    }

    pub(super) fn sound_correction(&mut self, profile: &str) {
        let id = string(&self.sound_device()["id"]).to_owned();
        if !id.is_empty() && self.correction().is_some() {
            object(&mut self.data["settings"]["outputs"]).insert(id, json!(profile));
            self.changed("settings");
            self.configure();
        } else {
            self.sound_patch(json!({"profile":profile}));
        }
    }

    fn saved_level(&self) -> f32 {
        if self.volume() > 0. {
            self.volume()
        } else {
            num(&self.data["beforeMute"], 0.25).clamp(0., 1.) as f32
        }
    }

    fn output_entry(&mut self, id: &str) -> &mut serde_json::Map<String, Value> {
        let map = object(&mut self.data["settings"]["outputSound"]);
        object(map.entry(id).or_insert(Value::Null))
    }

    pub(super) fn sound_remember(&mut self, enabled: bool, assigned: Option<Value>) {
        let id = string(&self.sound_device()["id"]).to_owned();
        if id.is_empty() {
            return;
        }
        let name = string(&self.sound_device()["name"]).to_owned();
        if enabled {
            let mut eq = self.local_sound();
            if let Some(mut next) = assigned {
                next["profile"] = eq["profile"].clone();
                eq = next;
            }
            let profile = json!(self.correction().unwrap_or_else(|| string(&eq["profile"])));
            let saved = json!({"eq":eq,"volume":self.saved_level()});
            object(&mut self.data["settings"]["outputs"]).insert(id.clone(), profile);
            object(&mut self.data["settings"]["outputSound"]).insert(id, saved);
        } else {
            let profiles = object(&mut self.data["settings"]["outputs"]);
            profiles.remove(&id);
            profiles.remove(&name);
            object(&mut self.data["settings"]["outputSound"]).remove(&id);
        }
        self.temp["soundUndo"] = Value::Null;
        self.changed("settings");
        self.configure();
    }

    /// Called only when the user explicitly changes the level. Muting keeps
    /// the remembered nonzero level intact and never overrides another output.
    pub(crate) fn remember_volume(&mut self, v: f32) {
        if v <= 0. || v > 1. || !v.is_finite() || self.correction().is_none() {
            return;
        }
        let id = string(&self.sound_device()["id"]).to_owned();
        if id.is_empty() {
            return;
        }
        let entry = self.output_entry(&id);
        if entry.get("volume") != Some(&json!(v)) {
            entry.insert("volume".into(), json!(v));
            self.changed("settings");
        }
    }

    /// Submitting the command only puts it in the engine queue. Commit the
    /// selection after the mixer has confirmed the route and keep the previous
    /// profile intact on rejection. A missing output is not a failed song.
    pub(crate) fn output_event(&mut self, value: Value) {
        let error = || string(&value["message"]).to_owned();
        match string(&value["kind"]) {
            "accepted" | "rejected" => {
                if self.temp["switchOutput"] == true {
                    if value["kind"] == "accepted" && value["id"] != self.temp["wantedOutput"] {
                        return;
                    }
                    self.temp["switchOutput"] = Value::Null;
                    self.temp["wantedOutput"] = Value::Null;
                    if value["kind"] == "accepted" {
                        self.set("outputDevice", value["id"].clone());
                        self.on_device();
                    }
                }
                if value["kind"] == "rejected" {
                    self.notice(error());
                }
            }
            "scan-failed" => {
                self.temp["errors"]["devices"] = json!(error());
            }
            "missing" => {
                if self.player.serial != 0 && value["serial"] == self.player.serial {
                    self.cancel_next();
                    self.control("pause");
                    self.transport_output_paused();
                    self.notice(error());
                }
            }
            _ => {
                self.player.details["device"] = value["device"].clone();
                if value["device"].is_null() {
                    self.temp["soundDevice"] = Value::Null;
                    self.remote["devices"] = json!([]);
                    if self.player.started || self.player.loading {
                        self.control("pause");
                        self.transport_output_paused();
                    }
                } else {
                    self.on_device();
                }
            }
        }
    }

    /// Idempotent for high frequency player ticks and repeated device scans.
    pub(crate) fn on_device(&mut self) {
        let device = self.sound_device();
        let id = string(&device["id"]);
        if id.is_empty() || self.temp["soundDevice"] == id {
            return;
        }
        let before = num(&self.data["beforeMute"], 0.25) as f32;
        let (volume, unmuted) = recalled(self.settings(), device, self.volume(), before);
        let id = json!(id);
        let switched = self.temp["soundDevice"].is_string();
        self.temp["soundDevice"] = id.clone();
        if switched && (volume > 0.25 || self.settings()["pauseDisconnect"] == true) {
            let active = self.player.playing || self.player.loading;
            self.control("pause");
            if active {
                self.transport_output_paused();
            }
        }
        self.put("beforeMute", json!(unmuted));
        self.put("volume", json!(volume));
        self.fire("volume", json!([volume]));
        if self.settings()["lastSoundOutput"] != id {
            self.data["settings"]["lastSoundOutput"] = id;
            self.changed("settings");
        }
        self.configure();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_is_keyed_by_id_and_preserves_mute() {
        let mut s = json!({"outputs":{"Headphones":""},"lastSoundOutput":"old","outputSound":{"old":{"volume":0.76}}});
        let d = json!({"id":"new","name":"Headphones"});
        assert_eq!(recalled(&s, &d, 0.7, 0.), (0.25, 0.25));
        assert_eq!(recalled(&s, &d, 0., 0.2), (0., 0.2));
        s["lastSoundOutput"] = json!("new");
        assert_eq!(recalled(&s, &d, 0.7, 0.), (0.7, 0.7));
        s["outputSound"]["new"] = json!({"volume":0.45});
        assert_eq!(recalled(&s, &d, 0., 0.2), (0., 0.45));
        s["outputs"] = json!({});
        assert_eq!(recalled(&s, &d, 0.7, 0.), (0.7, 0.7));
    }
}
