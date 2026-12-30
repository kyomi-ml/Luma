//! Listening time follows the running audio clock, independent of the media
//! position and speed. A pause ends an interval, not the underlying play event.
use crate::{Luma, id_of, millis, rows, string};
use serde_json::{Value, json};
use std::time::Instant;
use uuid::Uuid;

pub(super) struct Interval {
    id: String,
    wall: u64,
    tick: Instant,
}
impl Luma {
    fn can_record(&self) -> bool {
        !self.player.private
            && self.settings()["privateMode"] != true
            && !self.player.active.is_null()
    }
    pub(super) fn begin_interval(&mut self) {
        if self.player.event_id.is_empty() || self.player.interval.is_some() || !self.can_record() {
            return;
        }
        self.player.interval = Some(Interval {
            id: Uuid::new_v4().to_string(),
            wall: millis(),
            tick: Instant::now(),
        });
        self.save_interval();
    }
    pub(super) fn save_interval(&mut self) {
        let Some(interval) = &self.player.interval else {
            return;
        };
        if !self.can_record() || self.player.event_id.is_empty() {
            return;
        }
        let track = &self.player.active;
        let source = if !self.player.label.trim().is_empty() {
            &self.player.label
        } else if track["file"].is_string() {
            "file"
        } else if track["changed"] == true {
            "original"
        } else {
            "catalog"
        };
        self.data["listening"][&interval.id] = json!({
            "id":self.player.event_id,"started":self.player.began,"track":id_of(track),
            "at":interval.wall,"source":source,"played":interval.tick.elapsed().as_millis() as u64
        });
        self.changed("listening");
    }
    pub(super) fn pause_interval(&mut self) {
        self.save_interval();
        self.player.interval = None;
    }
    pub(crate) fn end_listening(&mut self) {
        self.pause_interval();
        self.player.event_id.clear();
    }
    pub(crate) fn clear_history(&mut self) {
        self.player.interval = None;
        self.player.event_id.clear();
        self.data["listening"] = json!({});
        self.data["clearListening"] = json!(true);
        self.changed("clearListening");
        self.put("journal", json!([]));
        self.put("history", json!([]));
        self.put("counts", json!({"played":0,"failed":0,"replaced":0}));
        self.forget_last_mix();
        self.temp["replay"] = Value::Null;
        self.temp["filterKey"] = Value::Null;
    }
    pub(super) fn mark_skipped(&mut self) {
        let id = &self.player.event_id;
        if !id.is_empty()
            && self.can_record()
            && self.player.duration - self.player.elapsed > 3.
            && string(&self.data["journal"][0]["eventId"]) == id
        {
            self.data["journal"][0]["skipped"] = json!(true);
            self.changed("journal");
        }
    }
    pub(super) fn complete_duration(&mut self, duration: f64) {
        if duration.is_finite()
            && duration > 0.
            && self.can_record()
            && !self.player.event_id.is_empty()
            && self.data["journal"][0]["seconds"]
                .as_f64()
                .unwrap_or_default()
                <= 0.
            && self.data["journal"][0]["eventId"] == self.player.event_id
        {
            self.data["journal"][0]["seconds"] = json!(duration);
            self.changed("journal");
        }
    }
    pub(super) fn record_failure(&mut self) {
        if !self.can_record() {
            return;
        }
        let mut row = self.player.active.clone();
        Self::strip_track_appearance(&mut row);
        row["at"] = json!(millis());
        row["source"] = json!(self.player.label);
        row["failed"] = json!(true);
        if let Some(history) = self.data["history"].as_array_mut() {
            history.insert(0, row);
            history.truncate(350);
        }
        let count = self.data["counts"]["failed"].as_u64().unwrap_or(0);
        self.data["counts"]["failed"] = json!(count.saturating_add(1));
        self.changed("history");
        self.changed("counts");
    }
    pub(crate) fn history_options(&mut self, ui: &mut eframe::egui::Ui) {
        use crate::kit::{action, message};
        if action(ui, "Статистика") {
            self.navigate("stats");
        }
        if rows(&self.data["history"]).is_empty() {
            return;
        }
        if self.temp["clearHistoryConfirm"] == true {
            message(
                ui,
                "Удалить историю и статистику прослушивания этого профиля?",
            );
            if action(ui, "Удалить историю") {
                self.clear_history();
                self.temp["clearHistoryConfirm"] = Value::Null;
                self.notice("История очищена");
            }
            if action(ui, "Отмена") {
                self.temp["clearHistoryConfirm"] = Value::Null;
            }
        } else if action(ui, "Очистить историю") {
            self.temp["clearHistoryConfirm"] = json!(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, Status};
    use std::time::Duration;
    fn start() -> Luma {
        let mut a = Luma::with_context(Default::default(), Default::default());
        a.epoch = 42;
        a.ready = true;
        for key in ["files", "history", "journal", "queue"] {
            a.data[key] = json!([]);
        }
        a.data["counts"] = json!({});
        a.data["settings"]["rate"] = json!(2.);
        let track = json!({"id":"local-0","seconds":80,"file":"sample","title":"Sample"});
        a.play_rows(json!([track, track]), 0, false);
        a.player_event(json!({"event":"started","serial":a.player.serial}));
        a.requests();
        a
    }
    #[test]
    fn one_start_two_intervals_and_no_seek_credit() {
        let mut a = start();
        let event = a.player.event_id.clone();
        let interval = a.player.interval.as_mut().unwrap();
        interval.wall = 1_767_225_599_000;
        interval.tick = Instant::now() - Duration::from_secs(2);
        let first = interval.id.clone();
        a.position(70.);
        a.control("pause");
        let initial = &a.data["listening"][&first];
        assert!((2000..5000).contains(&initial["played"].as_u64().unwrap()));
        assert_eq!(initial["id"], event);
        assert!(a.player.interval.is_none());
        a.control("play");
        a.status(Status {
            serial: a.player.serial,
            playing: true,
            loading: false,
            elapsed: 71.,
            duration: 80.,
            peak: [0.; 2],
            spectrum: [0.; 64],
            details: json!({}),
        });
        let resumed = a.player.interval.as_mut().unwrap();
        resumed.wall = 1_767_254_400_000;
        let second = resumed.id.clone();
        assert_ne!(first, second);
        a.checkpoint();
        assert_eq!(a.data["listening"][&second]["id"], event);
        assert_eq!(a.data["listening"][&second]["at"], 1_767_254_400_000_u64);
        assert_eq!(a.data["listening"].as_object().unwrap().len(), 2);
        assert_eq!(a.data["counts"]["played"], 1);
    }
    #[test]
    fn only_acknowledged_values_are_forgotten() {
        let mut a = start();
        let key = a.player.interval.as_ref().unwrap().id.clone();
        a.after_save(|_| {});
        let first = a
            .requests()
            .into_iter()
            .find(|r| r.name == "storageWrite")
            .unwrap();
        a.player.interval.as_mut().unwrap().tick = Instant::now() - Duration::from_secs(6);
        a.control("pause");
        a.receive(Event::Result(first.id, Ok(json!(true))));
        assert!(a.data["listening"][&key]["played"].as_u64().unwrap() >= 6000);
        a.after_save(|_| {});
        let saved = a
            .requests()
            .into_iter()
            .find(|r| r.name == "storageWrite")
            .unwrap();
        assert!(saved.args[0]["listening"][&key]["played"].as_u64().unwrap() >= 6000);
        a.receive(Event::Result(saved.id, Ok(json!(true))));
        assert!(a.data["listening"][&key].is_null());
    }
    #[test]
    fn skip_updates_the_right_occurrence_and_privacy_ends_the_event() {
        let mut a = start();
        a.control("next");
        assert_eq!(a.data["journal"][0]["skipped"], true);
        a.player_event(json!({"event":"started","serial":a.player.serial}));
        assert_eq!(a.data["journal"][0]["skipped"], false);
        assert_ne!(
            a.data["journal"][0]["eventId"],
            a.data["journal"][1]["eventId"]
        );
        a.set("privateMode", json!(true));
        a.set("privateMode", json!(false));
        a.checkpoint();
        assert!(a.player.event_id.is_empty() && a.player.interval.is_none());
        a.clear_history();
        a.begin_interval();
        a.checkpoint();
        assert_eq!(a.data["counts"]["played"], 0);
        assert!(a.data["listening"].as_object().unwrap().is_empty());
        assert_eq!(a.data["clearListening"], true);
    }
    #[test]
    fn failure_recorded_once_even_when_decoder_and_network_both_report() {
        let mut a = start();
        a.select_slot(1, 0.);
        a.play_failure("error".into());
        a.play_failure("error".into());
        assert_eq!(a.data["counts"]["failed"], 1);
        assert_eq!(a.data["history"][0]["failed"], true);
        assert_eq!(rows(&a.data["journal"]).len(), 1);
    }
}
