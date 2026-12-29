use crate::{Luma, millis, string};
use luma_links::media;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const CLIENT: &str = "1587174823493243142";
impl Luma {
    #[cfg(feature = "qa")]
    pub fn test_line(&mut self, value: &str) {
        self.temp["testLine"] = json!(value);
        self.player.old_status.clear();
    }
    pub fn clear_links(&mut self) {
        self.player.old_status.clear();
        self.player.sequence += 1;
        self.player.revision += 1;
        self.temp["trayTicket"] = Value::Null;
        self.temp["mediaIdentity"] = Value::Null;
        self.fire(
            "mediaSync",
            json!([{
            "epoch":self.epoch,"serial":self.player.sequence,"revision":self.player.revision,
            "private":true,"title":"Luma","status":"stopped","position":0.0,"duration":0.0,
            "en":self.settings()["language"]=="en"
        },""]),
        );
        self.drop_connections();
        self.fire("revoke", json!([]));
    }
    pub(super) fn publish_links(&mut self) {
        let t = &self.player.active;
        let hidden = self.player.private || self.settings()["privateMode"] == true;
        let state = if t.is_null() {
            "stopped"
        } else if self.player.loading {
            "loading"
        } else if self.player.playing {
            "playing"
        } else {
            "paused"
        };
        let line = if !hidden
            && self.player.playing
            && (self.settings()["smoothLyrics"] == true
                || self.settings()["discordLyrics"] == true
                || self.settings()["widgetLyrics"] == true)
        {
            self.current_line()
        } else {
            String::new()
        };
        #[cfg(feature = "qa")]
        let line = if !hidden
            && self.player.playing
            && let Some(s) = self.temp["testLine"].as_str()
        {
            s.to_owned()
        } else {
            line
        };
        let favorite = self.liked(t);
        let delta = self.player.last_publication.elapsed();
        let same_recording = self.player.serial == self.player.last_media_id;
        let rate = luma_discovery::play_rate(self.settings());
        let expected = self.player.last_position
            + if self.player.playing {
                delta.as_secs_f64() * rate
            } else {
                0.
            };
        let changed = self.temp["favorite"] != favorite
            || !same_recording
            || self.player.old_status != state
            || self.player.old_lyric != line
            || self.temp["mediaRate"].as_f64() != Some(rate)
            || (self.player.elapsed - expected).abs() > 1.5;
        let heartbeat = self.settings()["widgetNow"] == true
            || !self.remote["obs"].is_null()
            || self.player.playing;
        if !changed && (!heartbeat || delta < Duration::from_secs(5)) {
            return;
        }
        let mut track = if !hidden {
            media::visible(t).unwrap_or_default()
        } else {
            Value::Null
        };
        let caption = if !track.is_null() {
            media::line(&json!(line))
        } else {
            String::new()
        };
        let raw_art = if !track.is_null() {
            string(&t["cover"]).to_owned()
        } else {
            String::new()
        };
        let previous = self.temp["mediaIdentity"].clone();
        let identity = json!([
            self.player.serial,
            self.player.index,
            hidden,
            track["title"],
            track["artist"],
            raw_art
        ]);
        if identity != previous || self.player.sequence == 0 {
            self.player.sequence += 1;
            self.temp["mediaIdentity"] = identity;
            self.temp["trayTicket"] = json!(uuid::Uuid::new_v4().to_string());
        }
        let has = !t.is_null();
        let status = &mut self.player;
        status.old_status = state.to_owned();
        status.old_lyric = line;
        status.last_media_id = status.serial;
        status.last_position = status.elapsed;
        status.last_publication = Instant::now();
        status.revision += 1;
        let position = status.elapsed.max(0.);
        let duration = status.duration.max(0.);

        let mut windows = json!({
            "epoch":self.epoch,"serial":status.sequence,"revision":status.revision,
            "private":hidden,"status":state,"rate":rate,"duration":duration,"position":position,
            "title":track["title"].as_str().unwrap_or("Luma"),
            "artist":string(&track["artist"]),"album":string(&track["album"]),
            "canPlay":has&&!status.playing&&!status.loading,"canPause":status.playing||status.loading,
            "canPrevious":has,"canNext":has,"canSeek":has&&!status.loading&&duration>0.
        });
        windows["en"] = json!(self.settings()["language"] == "en");
        if self.settings()["smoothLyrics"] == true {
            windows["line"] = json!(caption);
        }
        self.temp["favorite"] = json!(favorite);
        self.temp["mediaRate"] = json!(rate);
        windows["favorite"] = json!(favorite);
        windows["ticket"] = self.temp["trayTicket"].clone();
        self.fire("mediaSync", json!([windows, raw_art]));
        if !track.is_null() {
            track["status"] = json!(state);
            track["duration"] = json!(duration);
            track["position"] = json!(position);
            track["rate"] = json!(rate);
        }
        if changed {
            let enabled = self.settings()["discord"] == true && !hidden;
            let client = string(&self.settings()["clientId"]);
            let id = if enabled {
                json!(if client.is_empty() { CLIENT } else { client })
            } else {
                Value::Null
            };
            if enabled && state == "playing" && !track.is_null() {
                let mut rpc = track.clone();
                if self.settings()["discordArtist"] == false {
                    rpc["artist"] = Value::Null;
                }
                if self.settings()["discordCover"] == false {
                    rpc["cover"] = Value::Null;
                }
                if self.settings()["discordLyrics"] == true {
                    rpc["line"] = json!(caption);
                }
                let timestamp = millis() as f64 / 1000.;
                rpc["start"] = json!((timestamp - position / rate).floor() as u64);
                if duration > position {
                    rpc["end"] = json!((timestamp + (duration - position) / rate).ceil() as u64);
                }
                self.call("presence", json!([id, rpc]), |app, result| {
                    if let Err(message) = result {
                        app.remote["discord-status"] = json!({"status":"error","message":message});
                    }
                });
            } else {
                self.fire("presence", json!([id, null]));
            }
        }
        if let Some(session) = self.remote["obs"]["session"].as_str() {
            self.fire("obsUpdate", json!([session, self.player.revision, track]));
        }
        if self.settings()["widgetNow"] == true && !track.is_null() {
            if self.settings()["widgetLyrics"] == true {
                track["line"] = json!(caption);
            }
            self.call("widgetNow", json!([track]), |app, reply| match reply {
                Ok(v) => app.remote["widgets"] = v,
                Err(e) => app.remote["widgets"] = json!({"error":e}),
            });
        } else if changed {
            self.fire("widgetNow", json!([null]));
            self.remote["widgets"] = Value::Null;
        }
    }
}
