//! Track the requested source separately from the format the service actually
//! returned. A legitimate fallback must not restart on unrelated catalog edits.
use crate::{Luma, num};
use serde_json::Value;

#[derive(PartialEq)]
struct Requested {
    file: Value,
    audio: Value,
}

impl Requested {
    fn from(t: &Value) -> Self {
        Self {
            file: t["file"].clone(),
            audio: t["audio"].clone(),
        }
    }
}

#[derive(Default)]
pub(super) struct Versions {
    revision: Option<u64>,
    active: Option<Requested>,
    prepared: Option<(Requested, Value)>,
    pub(super) same_listen: bool,
}
impl Versions {
    pub(super) fn request(&mut self, track: &Value, same_listen: bool) {
        self.active = Some(Requested::from(track));
        self.prepared = None;
        self.same_listen = same_listen;
    }
    pub(super) fn prepare(&mut self, track: &Value) {
        self.prepared = Some((Requested::from(track), track["quality"].clone()));
    }
    pub(super) fn transition(&mut self, track: &Value) {
        self.active = Some(
            self.prepared
                .take()
                .map_or_else(|| Requested::from(track), |p| p.0),
        );
        self.same_listen = false;
    }
}

impl Luma {
    /// Apply a recording choice once, without reselecting the queue slot.
    /// Keeping this event-driven also avoids resolving track metadata per frame.
    pub(crate) fn refresh_recording(&mut self) {
        if !self.interactive() || self.storage.pending_close {
            return;
        }
        let revision = self.temp["catalogRevision"].as_u64().unwrap_or_default();
        if self.player.versions.revision == Some(revision) {
            return;
        }
        self.player.versions.revision = Some(revision);
        if let Some((_, index)) = self.player.prepared
            && let Some((source, quality)) = &self.player.versions.prepared
        {
            let next = self.resolve(&self.data["queue"][index]);
            if Requested::from(&next) != *source
                || next["quality"] != *quality
                || self.following_changed()
            {
                self.cancel_next();
            }
        }
        let row = &self.data["queue"][self.player.index];
        if !row.is_object() || row["pinned"] == true || row["id"] != self.player.active["id"] {
            return;
        }
        let track = self.resolve(row);
        let source = Requested::from(&track);
        let current = &self.player.active;
        let same_recording = current["file"] == source.file && current["audio"] == source.audio;
        if self
            .player
            .versions
            .active
            .as_ref()
            .map_or(same_recording, |old| *old == source)
        {
            // Metadata can arrive after restoring the queue. Keep the playing
            // source intact, including a catalog fallback for a failed override.
            if same_recording && current.is_object() && current["cover"] != track["cover"] {
                self.player.active["cover"] = track["cover"].clone();
            }
            return;
        }
        let same_listen = self.player.started || self.player.versions.same_listen;
        self.pause_interval();
        self.player.private |= self.settings()["privateMode"] == true;
        if self.player.playing || self.player.loading {
            self.open_recording(track, 0., same_listen);
            return;
        }
        // An already paused source cannot be resumed after a change. Retire
        // its serial immediately and wait for an explicit Play before opening.
        if self.player.started {
            self.cancel_next();
            self.fire("stop", serde_json::json!([]));
        }
        self.player.versions.request(&track, same_listen);
        self.player.active = track;
        self.player.duration = num(&self.player.active["seconds"], 0.);
        self.player.label.clear();
        self.player.transport = None;
        self.player.old_status.clear();
        self.temp["lyricDoc"] = Value::Null;
        self.remote["stream"] = Value::Null;
        if same_listen {
            self.player.serial = 0;
            self.player.elapsed = 0.;
            self.player.started = false;
            self.checkpoint();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Event, Luma};
    use serde_json::{Value, json};

    const ART: &str = "https://avatars.yandex.net/get-music-content/42/sample/400x400";

    fn restored() -> Luma {
        let mut a = Luma::with_context(Default::default(), Default::default());
        a.ready = true;
        a.epoch = 4;
        a.data["queue"] = json!([{"id":"42","title":"Saved","seconds":125,"cover":""}]);
        a.data["resume"] = json!({"id":"42","time":31.});
        a.restore_player();
        a.refresh_recording();
        a.requests();
        a
    }

    fn versions(a: &mut Luma, entry: Value) {
        a.fetch("versions", json!([]), "versions");
        let req = a
            .requests()
            .into_iter()
            .find(|r| r.name == "versions")
            .unwrap();
        a.receive(Event::Result(req.id, Ok(json!({"tracks":{"42":entry}}))));
        a.refresh_recording();
    }

    #[test]
    fn delayed_versions_update_only_the_restored_dock_cover() {
        let mut a = restored();
        let queue = a.data["queue"].clone();
        let mut expected = a.player.active.clone();
        expected["cover"] = json!(ART);
        versions(&mut a, json!({"cover":ART,"title":"Other","seconds":210}));
        assert_eq!(a.player.active, expected);
        assert_eq!(a.player.elapsed, 31.);
        assert_eq!(a.player.serial, 0);
        assert_eq!(a.data["queue"], queue);
        assert!(a.storage.dirty.is_empty() && a.requests().is_empty());
    }

    #[test]
    fn changing_and_resetting_a_private_current_cover_does_not_restart_the_track() {
        let mut a = restored();
        a.set("privateMode", true.into());
        a.select_slot(0, 17.);
        let serial = a.player.serial;
        a.player_event(json!({"event":"started","serial":serial}));
        a.set("privateMode", false.into());
        a.requests();
        for cover in [ART, ""] {
            a.data["edits"]["42"] = json!({"cover":cover});
            a.changed("edits");
            a.refresh_recording();
            assert_eq!(a.player.active["cover"], cover);
            assert_eq!(a.player.elapsed, 17.);
            assert_eq!(a.player.serial, serial);
            assert!(a.player.playing && a.player.private);
            assert!(a.requests().is_empty());
        }
    }

    #[test]
    fn delayed_cover_does_not_replace_pinned_or_fallback_artwork() {
        let mut pinned = restored();
        pinned.data["queue"][0]["pinned"] = true.into();
        versions(&mut pinned, json!({"cover":ART}));
        assert_eq!(pinned.player.active["cover"], "");
        assert!(pinned.requests().is_empty());

        let mut a = restored();
        a.remote["versions"] = json!({"tracks":{"42":{"audio":true}}});
        a.select_slot(0, 0.);
        a.stream_ready(json!({"tag":"MP3"}));
        assert_eq!(a.temp["streamFallback"]["catalog"], true);
        a.requests();
        // The transient fallback message can be dismissed before metadata arrives.
        a.temp["streamFallback"] = Value::Null;
        versions(&mut a, json!({"audio":true,"cover":ART}));
        assert_eq!(a.player.active["cover"], "");
        assert!(a.player.active["audio"].is_null());
        assert!(a.requests().is_empty());
    }
}
