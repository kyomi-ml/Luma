//! At most two future occurrences in the same profile. No speculative state is
//! persisted. Serial checks protect against reordered replies and queue edits.
use super::{Luma, Stage};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Ahead {
    following: Option<(u64, usize)>,
    source: Value,
    checked_first: bool,
    checked_second: bool,
    network_first: bool,
    network_second: bool,
    held: bool,
    retry_at: Option<Instant>,
}

fn source(track: &Value) -> Value {
    json!([track["file"], track["audio"], track["quality"]])
}

impl Luma {
    /// Consume the selected slot immediately, so that another Next, shuffle
    /// or pause sent in the same frame sees the new queue position. The
    /// journal remains untouched until the mixer delivers the first sample.
    pub(super) fn advance_preloaded(&mut self, index: usize) -> bool {
        let Some((to, slot)) = self.player.prepared else {
            return false;
        };
        let from = self.player.serial;
        let d = &self.player.details;
        if slot != index
            || !self.player.playing
            || self.player.loading
            || !self.player.started
            || !self.preload_enabled()
            || self.temp["preloadQuality"] != self.settings()["quality"]
            || d["serial"] != from
            || d["prepared_count"].as_u64().unwrap_or_default() == 0
            || d["preview"].is_object()
            || !self.remote["prepared"].is_object()
        {
            return false;
        }
        self.call("advanceTrack", json!([from, to]), move |app, result| {
            if result.is_err() {
                app.advance_missed(to);
            }
        });
        self.player_event(json!({"event":"transition","serial":from,"to":to}));
        self.player.playing = false;
        self.player.loading = true;
        true
    }
    pub(super) fn advance_missed(&mut self, serial: u64) {
        if self.player.serial == serial && self.player.loading && !self.player.started {
            self.open_recording(self.player.active.clone(), 0., false);
        }
    }
    pub(super) fn following_changed(&self) -> bool {
        self.player.ahead.following.is_some_and(|(_, i)| {
            self.player.ahead.source != source(&self.resolve(&self.data["queue"][i]))
        })
    }
    pub(super) fn discard_preloads(&mut self) {
        self.player.prepared = None;
        self.player.ahead = Ahead::default();
        self.remote["prepared"] = Value::Null;
        self.remote["following"] = Value::Null;
    }
    pub(super) fn promote_preload(&mut self) {
        let network_first = self.player.ahead.network_second;
        self.player.prepared = self.player.ahead.following.take();
        self.player.ahead = Ahead {
            network_first,
            ..Default::default()
        };
        self.remote["prepared"] = self.remote["following"].take();
        if let Some((_, index)) = self.player.prepared {
            let item = self.resolve(&self.data["queue"][index]);
            self.player.versions.prepare(&item);
        }
    }
    pub(super) fn failed_preload(&mut self, serial: u64) {
        if self.player.prepared.is_some_and(|(s, _)| s == serial) {
            self.cancel_next();
            // Metadata and decoder retries are already bounded by their owners.
            // Avoid an infinite per-frame restart, or skipping to the second song.
            self.player.ahead.checked_first = true;
        } else if self
            .player
            .ahead
            .following
            .is_some_and(|(s, _)| s == serial)
        {
            self.player.ahead.following = None;
            self.player.ahead.network_second = false;
            self.remote["following"] = Value::Null;
        }
    }
    // Cancel speculative streams before asking for anything else. A local
    // next track survives a lost connection even if the second one was online.
    fn network_ready(&mut self) -> bool {
        let offline = self.remote["account"]["offline"] == true;
        let current = self.player.details["serial"] == self.player.serial;
        let pressure = current && self.player.details["preload_pressure"] == true;
        if (offline || pressure)
            && (self.player.ahead.network_first || self.player.ahead.network_second)
        {
            if self.player.ahead.network_first {
                self.cancel_next();
            } else {
                self.fire("clearFollowing", json!([]));
                self.player.ahead.following = None;
                self.player.ahead.network_second = false;
                self.remote["following"] = Value::Null;
            }
            self.player.ahead.held = true;
            if pressure {
                self.player.ahead.retry_at = Some(Instant::now() + Duration::from_secs(8));
            }
        }
        let ready = !offline
            && !pressure
            && current
            && self.player.details["preload_ready"] == true
            && self
                .player
                .ahead
                .retry_at
                .is_none_or(|t| Instant::now() >= t);
        if ready && self.player.ahead.held {
            self.player.ahead.held = false;
            self.player.ahead.checked_first = false;
            self.player.ahead.checked_second = false;
        }
        ready
    }
    fn preload_reply(&mut self, serial: u64, data: Value) {
        if self.player.serial == serial {
            self.stream_ready(data);
        } else if !data.is_object() {
            self.failed_preload(serial);
        } else if self.player.prepared.is_some_and(|(s, _)| s == serial) {
            self.remote["prepared"] = data;
        } else if self
            .player
            .ahead
            .following
            .is_some_and(|(s, _)| s == serial)
        {
            self.remote["following"] = data;
        }
    }
    pub(super) fn tick_preload(&mut self) {
        let network_ready = self.network_ready();
        if !self.player.playing || !self.player.started || !self.preload_enabled() {
            return;
        }
        // Avoid opening speculative network connections while the listener is
        // rapidly skipping songs. Very short tracks must still preload promptly.
        if (self.player.elapsed < 2. || self.settings()["gapless"] == false) && !self.preload_due()
        {
            return;
        }
        if let Some((previous, index)) = self.player.prepared {
            if self.player.ahead.checked_second
                || !self.remote["prepared"].is_object()
                || self.player.details["serial"] != self.player.serial
                || self.player.details["prepared_count"]
                    .as_u64()
                    .unwrap_or_default()
                    == 0
            {
                return;
            }
            self.player.ahead.checked_second = true;
            let repeat = self.data["repeat"].as_u64().unwrap_or_default().min(2) as u8;
            let Some(n) = self.upcoming(repeat, true, Some(index)) else {
                return;
            };
            if n == index || n == self.player.index {
                return;
            }
            let next = self.resolve(&self.data["queue"][n]);
            if !network_ready && !next["file"].is_string() {
                self.player.ahead.held = true;
                return;
            }
            let serial = self.serial();
            self.player.ahead.network_second = !next["file"].is_string();
            self.player.ahead.source = source(&next);
            self.player.ahead.following = Some((serial, n));
            self.call(
                "prepareFollowing",
                json!([serial, next, 0, self.settings()["quality"], previous]),
                move |app, result| app.preload_reply(serial, result.unwrap_or_default()),
            );
        } else if !self.player.ahead.checked_first {
            self.player.ahead.checked_first = true;
            let Some(n) = self.next_slot(true) else {
                return;
            };
            if n == self.player.index {
                return;
            }
            let next = self.resolve(&self.data["queue"][n]);
            if !network_ready && !next["file"].is_string() {
                self.player.ahead.held = true;
                return;
            }
            self.player.ahead.network_first = !next["file"].is_string();
            let serial = self.serial();
            self.player.prepared = Some((serial, n));
            self.player.versions.prepare(&next);
            self.temp["preloadQuality"] = self.settings()["quality"].clone();
            self.call(
                "prepareTrack",
                json!([serial, next, 0, self.settings()["quality"]]),
                move |app, result| app.preload_reply(serial, result.unwrap_or_default()),
            );
        }
    }
    /// An upload can leave an automatic link to its local original. If the
    /// original is gone, try the same authorized catalog entry once. Explicit
    /// local choices must never cause a hidden change of source.
    pub(super) fn try_uploaded_copy(&mut self, msg: &str, reason: &str) -> bool {
        let active = &self.player.active;
        let row = &self.data["queue"][self.player.index];
        let account = &self.remote["account"];
        if active["uploadedSource"] != true
            || active["changed"] != true
            || !active["file"].is_string()
            || active["pinned"] == true
            || row["id"] != active["id"]
            || row["file"].is_string()
            || self.data["edits"][crate::id_of(active)]["uploadedSource"] != true
            || account["offline"] == true
            || crate::key(&account["uid"]).is_empty()
            || crate::key(&account["uid"])
                != crate::key(&self.data["edits"][crate::id_of(active)]["uploader"])
            || self.player.private
            || self.settings()["privateMode"] == true
            || !(reason == "missing"
                || (reason.is_empty()
                    && luma_queue::playback_failure(&json!(msg), active, &Value::Null)
                        == "missing"))
        {
            return false;
        }
        let requested = active.clone();
        let mut track = super::select_version(row, &json!("catalog"), &Value::Null, &Value::Null);
        self.apply_track_appearance(&mut track);
        let same = self.player.started || self.player.versions.same_listen;
        self.pause_interval();
        self.open_recording_with_policy(track, self.player.elapsed, same, true);
        self.player.versions.request(&requested, same);
        true
    }
    /// Only a previously authorized media URL can be renewed. An API login
    /// denial, local file, or second expiry never enters this retry.
    pub(super) fn renew_stream(&mut self, event: &Value) -> bool {
        if event["refreshStream"] != true
            || self.player.renewed
            || self.player.active["file"].is_string()
            || !self.player.active.is_object()
        {
            return false;
        }
        let same = self.player.started || self.player.versions.same_listen;
        self.pause_interval();
        self.open_recording(self.player.active.clone(), self.player.elapsed, same);
        self.player.renewed = true;
        self.player.transport = Some(Stage::Retrying(1));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, Request, rows};

    fn app(settings: Value) -> Luma {
        let mut a = Luma::with_context(Default::default(), Default::default());
        a.install(&mut json!({
            "profile":{"epoch":1, "owner":321},
            "data":{"settings":settings,"position":0,"queue":[
                {"id":"11","seconds":124},{"id":"12","seconds":140},
                {"id":"13","seconds":143},{"id":"14","seconds":126}]}
        }))
        .unwrap();
        a.remote["account"] = json!({"uid":321});
        a.requests();
        a
    }

    fn request(a: &mut Luma, name: &str) -> Request {
        let reqs = a.requests();
        let names = reqs.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        let mut found = reqs.into_iter().filter(|r| r.name == name);
        let req = found
            .next()
            .unwrap_or_else(|| panic!("{name} missing in {names:?}"));
        assert!(found.next().is_none(), "duplicate {name}");
        req
    }

    fn started(a: &mut Luma) {
        a.player_event(json!({"event":"started","serial":a.player.serial}));
        a.player.elapsed = 3.;
        a.player.details =
            json!({"serial":a.player.serial,"preload_ready":true,"prepared_count":0});
    }

    fn playing() -> Luma {
        let mut a = app(json!({}));
        a.select_slot(0, 0.);
        let request = request(&mut a, "playTrack");
        a.receive(Event::Result(request.id, Ok(json!({"tag":"MP3"}))));
        started(&mut a);
        a
    }

    fn two(a: &mut Luma) -> (u64, Request) {
        a.tick_player();
        let first = request(a, "prepareTrack");
        assert_eq!(first.args[1]["id"], "12");
        let serial = first.args[0].as_u64().unwrap();
        a.receive(Event::Result(first.id, Ok(json!({"tag":"WAV"}))));
        a.tick_player();
        assert!(!a.requests().iter().any(|r| r.name.starts_with("prepare")));
        a.player.details =
            json!({"serial":a.player.serial,"prepared_count":1,"preload_ready":true});
        a.tick_player();
        let second = request(a, "prepareFollowing");
        assert_eq!(second.args[1]["id"], "13");
        assert_eq!(second.args[4], serial);
        (serial, second)
    }

    #[test]
    fn active_stream_wins_and_recovery_waits_for_a_stable_buffer() {
        let mut a = playing();
        a.player.details["preload_ready"] = false.into();
        for _ in 0..10 {
            a.tick_player();
        }
        assert!(!a.requests().iter().any(|r| r.name.starts_with("prepare")));
        a.player.details["preload_ready"] = true.into();
        let (_, late) = two(&mut a);
        a.player.details["preload_pressure"] = true.into();
        a.player.details["preload_ready"] = false.into();
        a.player.playing = false;
        a.player.loading = true;
        a.tick_player();
        request(&mut a, "clearNext");
        a.receive(Event::Result(late.id, Ok(json!({"tag":"stale"}))));
        assert!(a.remote["following"].is_null());
        a.player.details["preload_pressure"] = false.into();
        a.player.details["preload_ready"] = true.into();
        a.player.playing = true;
        a.player.loading = false;
        for _ in 0..10 {
            a.tick_player();
        }
        assert!(!a.requests().iter().any(|r| r.name.starts_with("prepare")));
        a.player.ahead.retry_at = Some(Instant::now());
        a.tick_player();
        assert_eq!(request(&mut a, "prepareTrack").args[1]["id"], "12");
    }

    #[test]
    fn losing_connectivity_keeps_the_local_preload_and_rebuilds_only_remote_work() {
        let mut a = playing();
        a.data["edits"]["12"] = json!({"file":"linked"});
        let (first, late) = two(&mut a);
        a.remote["account"]["offline"] = true.into();
        a.tick_player();
        request(&mut a, "clearFollowing");
        assert_eq!(a.player.prepared, Some((first, 1)));
        assert!(a.player.ahead.following.is_none());
        a.receive(Event::Result(late.id, Ok(json!({"tag":"discarded"}))));
        assert!(a.remote["following"].is_null());
        a.remote["account"]["offline"] = false.into();
        a.tick_player();
        let again = request(&mut a, "prepareFollowing");
        assert_eq!(again.args[4], first);
        assert_ne!(again.args[0], late.args[0]);
    }

    #[test]
    fn following_metadata_survives_handoff_and_replenishes_one_slot() {
        for late in [false, true] {
            let mut a = playing();
            let (first, second) = two(&mut a);
            let next = second.args[0].as_u64().unwrap();
            if !late {
                a.receive(Event::Result(second.id, Ok(json!({"tag":"AAC"}))));
            }
            a.player_event(json!({"serial":a.player.serial,"event":"transition","to":first}));
            started(&mut a);
            assert_eq!(a.player.prepared, Some((next, 2)));
            assert_eq!(a.remote["stream"]["tag"], "WAV");
            if late {
                a.receive(Event::Result(second.id, Ok(json!({"tag":"AAC"}))));
            }
            assert_eq!(a.remote["prepared"]["tag"], "AAC");
            a.player.details = json!({"serial":first,"prepared_count":1,"preload_ready":true});
            a.tick_player();
            let last = request(&mut a, "prepareFollowing");
            assert_eq!(last.args[1]["id"], "14");
            assert_eq!(last.args[4], next);
            a.player_event(json!({"serial":first,"event":"transition","to":next}));
            started(&mut a);
            assert_eq!(a.player.index, 2);
            assert_eq!(a.remote["stream"]["tag"], "AAC");
            assert_eq!(rows(&a.data["journal"]).len(), 3);
        }
    }

    #[test]
    fn late_replies_cannot_restart_a_private_or_reordered_queue() {
        for mode in ["private", "reorder", "quality", "stop"] {
            let mut a = playing();
            let (_, second) = two(&mut a);
            match mode {
                "private" => a.set("privateMode", json!(true)),
                "reorder" => a.control("shuffle"),
                "quality" => a.set("quality", json!(128)),
                _ => a.control("stop"),
            }
            a.tick_player();
            a.receive(Event::Result(second.id, Ok(json!({"tag":"stale"}))));
            assert!(a.remote["following"].is_null());
            assert!(a.remote["prepared"].is_null());
            assert!(a.player.ahead.following.is_none());
            if matches!(mode, "private" | "stop") {
                assert!(a.player.prepared.is_none());
                assert!(!a.requests().iter().any(|r| r.name.starts_with("prepare")));
            }
        }
    }

    #[test]
    fn preload_error_does_not_skip_the_next_song_or_poll_in_a_tight_loop() {
        let mut a = playing();
        let (first, second) = two(&mut a);
        a.player_event(json!({"event":"failed","serial":first,"reason":"offline"}));
        a.receive(Event::Result(second.id, Ok(json!({"tag":"late"}))));
        for _ in 0..30 {
            a.tick_player();
        }
        assert!(a.player.prepared.is_none());
        assert_eq!(a.player.index, 0);
        assert!(a.player.playing);
        assert!(!a.requests().iter().any(|r| r.name.starts_with("prepare")));
        a.player_event(json!({"event":"ended","serial":a.player.serial}));
        assert_eq!(request(&mut a, "playTrack").args[1]["id"], "12");
    }

    #[test]
    fn expired_url_renews_once_at_last_position_without_duplicate_listen() {
        let mut a = playing();
        let old = a.player.serial;
        let id = a.player.event_id.clone();
        a.player.elapsed = 45.25;
        a.player_event(
            json!({"event":"failed","serial":old,"reason":"login","refreshStream":true}),
        );
        let replacement = request(&mut a, "playTrack");
        assert_ne!(replacement.args[0], old);
        assert_eq!(replacement.args[1]["id"], "11");
        assert_eq!(replacement.args[2], 45.25);
        assert_eq!(a.data["resume"]["time"], 45.25);
        a.player_event(json!({"event":"failed","serial":old,"reason":"offline"}));
        a.receive(Event::Result(replacement.id, Ok(json!({"tag":"MP3"}))));
        started(&mut a);
        assert_eq!(a.player.event_id, id);
        assert_eq!(rows(&a.data["journal"]).len(), 1);
        a.player_event(json!({"event":"failed","serial":a.player.serial,"reason":"login","refreshStream":true}));
        assert!(!a.requests().iter().any(|r| r.name == "playTrack"));
        assert_eq!(a.player.transport, Some(Stage::Login));
    }

    #[test]
    fn network_outage_stops_on_the_failed_occurrence_and_retains_last_position() {
        for (reason, stage) in [("offline", Stage::Offline), ("timeout", Stage::Timeout)] {
            let mut a = playing();
            a.set("skipUnavailable", json!(true));
            a.player.elapsed = 77.75;
            a.player_event(json!({"event":"failed","serial":a.player.serial,"reason":reason}));
            assert_eq!(a.data["resume"], json!({"time":77.75,"id":"11"}));
            assert_eq!(a.player.transport, Some(stage));
            assert!(!a.requests().iter().any(|r| r.name == "playTrack"));
            a.control("play");
            let retry = request(&mut a, "playTrack");
            assert_eq!(retry.args[1]["id"], "11");
            assert_eq!(retry.args[2], 77.75);
        }
    }

    #[test]
    fn manual_next_consumes_preloaded_audio_once_and_miss_falls_back_to_selected_slot() {
        for missed in [true, false] {
            let mut a = playing();
            let (first, second) = two(&mut a);
            let previous = a.player.serial;
            a.control("next");
            let skip = request(&mut a, "advanceTrack");
            assert_eq!(skip.args, json!([previous, first]));
            assert_eq!(a.player.index, 1);
            assert_eq!(a.player.serial, first);
            assert_eq!(rows(&a.data["journal"]).len(), 1);
            if missed {
                a.player_event(json!({"event":"advanceMissed","serial":first}));
                let retry = request(&mut a, "playTrack");
                assert_eq!(retry.args[1]["id"], "12");
                assert!(a.player.prepared.is_none());
            } else {
                a.player_event(json!({"event":"transition","serial":previous,"to":first}));
                a.receive(Event::Result(second.id, Ok(json!({"tag":"AAC"}))));
                assert_eq!(a.remote["prepared"]["tag"], "AAC");
                assert!(!a.requests().iter().any(|r| r.name == "playTrack"));
            }
            started(&mut a);
            a.player_event(json!({"event":"advanceMissed","serial":first}));
            assert_eq!(a.player.index, 1);
            assert_eq!(rows(&a.data["journal"]).len(), 2);
            assert!(!a.requests().iter().any(|r| r.name == "playTrack"));
        }
    }

    fn upload(a: &mut Luma, key: &str) {
        a.data["files"] =
            json!([{"id":"local-key","file":key,"digest":"a".repeat(64),"seconds":124}]);
        a.reindex();
        a.data["edits"]["11"] = json!({"file":key,"uploadedSource":true,"uploader":"321","localId":"local-key","digest":"a".repeat(64)});
    }

    #[test]
    fn cached_yandex_list_resolves_bound_originals_and_preloads_offline() {
        let mut a = app(json!({}));
        a.remote["account"] = json!({"uid":321,"offline":true});
        a.data["edits"] = json!({"12":{"file":"localB"},"13":{"file":"localC"}});
        upload(&mut a, "localA");
        let cache = json!({"cached":true,"savedAt":100,"id":"7","uid":321,"kind":"playlist","tracks":[
            {"id":"11","title":"A","seconds":124},{"id":"12","title":"B","seconds":122},
            {"id":"13","title":"C","seconds":120},{"id":"14","title":"D","seconds":125}]});
        a.play_rows(cache["tracks"].clone(), 0, false);
        let current = request(&mut a, "playTrack");
        assert_eq!(current.args[1]["file"], "localA");
        a.receive(Event::Result(current.id, Ok(json!({"tag":"WAV"}))));
        started(&mut a);
        a.tick_player();
        let first = request(&mut a, "prepareTrack");
        assert_eq!(first.args[1]["file"], "localB");
        a.receive(Event::Result(first.id, Ok(json!({"tag":"WAV"}))));
        a.player.details = json!({"serial":a.player.serial,"prepared_count":1});
        a.tick_player();
        let second = request(&mut a, "prepareFollowing");
        assert_eq!(second.args[1]["file"], "localC");
        a.receive(Event::Result(second.id, Ok(json!({"tag":"WAV"}))));
        a.player_event(json!({"event":"transition","serial":a.player.serial,"to":first.args[0]}));
        started(&mut a);
        a.player.details = json!({"serial":a.player.serial,"prepared_count":1});
        a.tick_player();
        assert!(!a.requests().iter().any(|r| r.name.starts_with("prepare")));
        assert_eq!(a.data["queue"], cache["tracks"]);
    }

    #[test]
    fn missing_upload_uses_authorized_catalog_only_for_an_automatic_public_binding() {
        for mode in ["auto", "manual", "private", "offline", "signed-out"] {
            let mut a = app(json!({"privateMode":mode=="private","skipUnavailable":false}));
            upload(&mut a, "fileKey");
            if mode == "manual" {
                a.data["edits"]["11"] = json!({"file":"fileKey"});
            }
            if mode == "offline" {
                a.remote["account"]["offline"] = json!(true);
            }
            a.select_slot(0, 23.);
            let current = request(&mut a, "playTrack");
            assert_eq!(current.args[1]["file"], "fileKey");
            if mode == "signed-out" {
                a.remote["account"] = Value::Null;
            }
            a.receive(Event::Result(
                current.id,
                Err("Нет доступа к файлу в этом профиле".into()),
            ));
            if mode == "auto" {
                let retry = request(&mut a, "playTrack");
                assert_eq!(retry.args[1]["id"], "11");
                assert!(retry.args[1]["file"].is_null());
                assert_eq!(retry.args[2], 23.);
                assert_eq!(retry.args[4], "once");
                a.revise("versions");
                a.refresh_recording();
                a.receive(Event::Result(retry.id, Err("HTTP 401".into())));
                assert_eq!(a.player.transport, Some(Stage::Login));
            }
            assert!(
                !a.requests().iter().any(|r| r.name == "playTrack"),
                "{mode}"
            );
            assert_eq!(a.data["edits"]["11"]["file"], "fileKey");
        }
    }
}
