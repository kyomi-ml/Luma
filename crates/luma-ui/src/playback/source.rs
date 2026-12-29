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
            if Requested::from(&next) != *source || next["quality"] != *quality {
                self.cancel_next();
            }
        }
        let row = &self.data["queue"][self.player.index];
        if !row.is_object() || row["pinned"] == true || row["id"] != self.player.active["id"] {
            return;
        }
        let track = self.resolve(row);
        let source = Requested::from(&track);
        if self.player.versions.active.as_ref().map_or_else(
            || Requested::from(&self.player.active) == source,
            |old| *old == source,
        ) {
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
