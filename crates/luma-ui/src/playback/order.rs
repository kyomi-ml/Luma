use super::edits::{Edit, Inverse, Radio, take_removed};
use crate::{Luma, millis, num, rows, string};
use luma_discovery::fingerprint;
use luma_queue::{QueueOrder, continuation_source, continue_queue, insert_owned_batch, move_queue};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Offer {
    id: u64,
    epoch: u64,
    serial: u64,
    occurrence: u32,
    automatic: bool,
    hidden: bool,
    source: &'static str,
    deadline: Instant,
}

impl Luma {
    pub(super) fn restore_order(&mut self, slot: usize) {
        self.player.order = QueueOrder::new(
            rows(&self.data["queue"]),
            slot,
            self.data["shuffle"] == true,
            &self.data["queueOrder"],
        );
        self.player.wave = self.player.order.wave();
    }
    pub(super) fn save_order(&mut self) {
        if self.player.private || self.settings()["privateMode"] == true {
            // Recompute on the next public play, even if it starts at the
            // same slot and QueueOrder's revision has not changed.
            self.player.order_saved = u64::MAX;
            return;
        }
        if self.player.order.revision() != self.player.order_saved
            || self.player.order.heard() != (self.data["queueOrder"]["heard"] == true)
            || self.player.wave != (self.data["queueOrder"]["wave"] == true)
        {
            self.player.order_saved = self.player.order.revision();
            self.put("queueOrder", self.player.order.snapshot(self.player.wave));
        }
    }
    pub(crate) fn update_queue(&mut self) {
        self.player
            .order
            .rebase(rows(&self.data["queue"]), self.player.index, None);
        self.cancel_next();
        self.save_order();
    }
    pub(super) fn detach_mix(&mut self) {
        self.temp["finiteMix"] = Value::Null;
        self.temp["mixGoal"] = Value::Null;
        self.temp["filterKey"] = Value::Null;
    }
    fn original_rows(&self, tracks: &mut [Value]) {
        if ["trackAppearance", "edits"]
            .iter()
            .any(|key| self.data[*key].as_object().is_some_and(|m| !m.is_empty()))
        {
            for track in tracks {
                Self::strip_track_appearance(track);
            }
        }
    }
    pub fn play_rows(&mut self, mut tracks: Value, index: usize, wave: bool) {
        if let Some(rows) = tracks.as_array_mut() {
            self.original_rows(rows);
        }
        self.play_snapshot(std::sync::Arc::new(tracks), index, wave, None);
    }
    pub(crate) fn play_snapshot(
        &mut self,
        tracks: std::sync::Arc<Value>,
        index: usize,
        wave: bool,
        prepared: Option<QueueOrder>,
    ) {
        if rows(&tracks).get(index).is_none() {
            self.notice("В списке нет треков");
            return;
        }
        self.end_listening();
        self.detach_mix();
        self.player.radio = None;
        self.player.undo = None;
        self.temp["failedOccurrence"] = Value::Null;
        self.player.order = prepared.unwrap_or_else(|| {
            QueueOrder::new(
                rows(&tracks),
                index,
                self.data["shuffle"] == true,
                &Value::Null,
            )
        });
        self.player.order_saved = u64::MAX;
        self.player.order.set_heard(false);
        self.data.share("queue", tracks);
        self.changed("queue");
        self.player.wave = wave;
        self.player.consecutive = 0;
        self.play_slot(index, 0., "select");
    }
    pub fn enqueue(&mut self, tracks: Vec<Value>, next: bool) {
        self.insert_owned_tracks(tracks, next, false);
    }
    pub fn insert_tracks(&mut self, tracks: &[Value], next: bool, radio: bool) {
        self.insert_owned_tracks(tracks.to_vec(), next, radio);
    }
    fn insert_owned_tracks(&mut self, mut tracks: Vec<Value>, next: bool, radio: bool) {
        self.original_rows(&mut tracks);
        let mut before = Edit::new(self, Inverse::Batch(0..0));
        let Some(queue) = self.data["queue"].as_array_mut() else {
            return;
        };
        let empty = queue.is_empty();
        let Some(edit) = insert_owned_batch(queue, self.player.index, tracks, radio, !next) else {
            return;
        };
        edit.rebase(&mut self.player.order, queue);
        before.change = Inverse::Batch(edit.start..edit.end);
        if radio
            && !empty
            && let Some(anchor) = self.player.order.occurrence()
        {
            let pending = self.player.radio;
            let ids = self.player.order.ids();
            self.player.radio = Some(Radio {
                anchor: pending.map_or(anchor, |a| a.anchor),
                time: pending.map_or(self.player.elapsed, |a| a.time),
                first: pending.map_or(ids[edit.start], |a| a.first),
                last: ids[edit.end - 1],
            });
        }
        if next {
            for i in self.player.index + 1..edit.end {
                self.player.order.prioritize(i, true);
            }
        }
        if empty {
            self.player.index = 0;
            self.player.active = self.resolve(&self.data["queue"][0]);
            self.player.duration = num(&self.player.active["seconds"], 0.);
        }
        self.edited_queue();
        self.save_undo(before);
        self.notice("Добавлено в очередь");
    }
    pub(super) fn edited_queue(&mut self) {
        if let Some(end) = self.temp["mixGoal"]["end"].as_u64() {
            // Keep the deadline for the forecast, but discard the planning pool.
            self.temp["mixGoal"] = json!({"end":end,"manual":true});
        }
        self.temp["filterKey"] = Value::Null;
        self.cancel_next();
        self.changed("queue");
        self.save_order();
        self.checkpoint();
    }
    pub fn reorder(&mut self, from: usize, to: Option<usize>) {
        let before = Edit::new(
            self,
            Inverse::Move {
                from,
                to,
                original: self.data["queue"][from].clone(),
            },
        );
        let Some(queue) = self.data["queue"].as_array_mut() else {
            return;
        };
        let Some(edit) = move_queue(queue, self.player.index, from, to) else {
            return;
        };
        edit.rebase(&mut self.player.order, queue);
        if let Some(i) = to {
            self.player.order.prioritize(i, i == edit.index + 1);
        }
        self.player.index = edit.index;
        self.edited_queue();
        self.save_undo(before);
    }
    pub fn clear_upcoming(&mut self, suggestions: bool) {
        let mut before = Edit::new(self, Inverse::Filter(Vec::new()));
        let Some(queue) = self.data["queue"].as_array_mut() else {
            return;
        };
        let kept = self.player.order.clear(suggestions);
        if kept.len() == queue.len() {
            return;
        }
        before.change = Inverse::Filter(take_removed(queue, &kept));
        self.player.radio = None;
        self.player.index = self.player.order.slot().unwrap_or_default();
        self.edited_queue();
        self.save_undo(before);
    }
    pub(super) fn next_slot(&mut self, automatic: bool) -> Option<usize> {
        let repeat = self.data["repeat"].as_u64().unwrap_or(0).min(2) as u8;
        self.next_with_repeat(repeat, automatic)
    }
    pub(super) fn next_with_repeat(&mut self, repeat: u8, automatic: bool) -> Option<usize> {
        self.upcoming(repeat, automatic, None)
    }
    pub(super) fn upcoming(
        &mut self,
        repeat: u8,
        automatic: bool,
        after: Option<usize>,
    ) -> Option<usize> {
        let queue = rows(&self.data["queue"]);
        if self.temp["finiteMix"] == true {
            let index = after.unwrap_or(self.player.index) + 1;
            return (index < queue.len()).then_some(index);
        }
        let days = num(&self.settings()["noRepeat"], 0.);
        if !self.player.wave || days <= 0. || self.player.private {
            return match after {
                Some(i) => self.player.order.after_next(i, repeat, |_| true),
                None => self.player.order.next(repeat, automatic, |_| true),
            };
        }
        let cutoff = millis() as f64 - days * 86400000.;
        let mut recent = rows(&self.data["journal"])
            .iter()
            .filter(|v| num(&v["at"], 0.) > cutoff)
            .map(fingerprint)
            .collect::<std::collections::HashSet<_>>();
        if let Some(i) = after
            && let Some(item) = queue.get(i)
        {
            recent.insert(fingerprint(item));
        }
        let eligible = |i| {
            queue
                .get(i)
                .is_some_and(|t| !recent.contains(&fingerprint(t)))
        };
        match after {
            Some(i) => self.player.order.after_next(i, repeat, eligible),
            None => self.player.order.next(repeat, automatic, eligible),
        }
    }
    pub(super) fn step(&mut self, delta: i32, automatic: bool) {
        if delta < 0 && !self.player.order.is_shuffle() && self.player.elapsed > 4. {
            self.position(0.);
            return;
        }
        let next = if delta < 0 {
            if self.temp["finiteMix"] == true {
                self.player.index.checked_sub(1)
            } else {
                self.player.order.previous()
            }
        } else {
            self.next_slot(automatic)
        };
        if let Some(i) = next {
            if !automatic && delta > 0 {
                self.mark_skipped();
                if self.advance_preloaded(i) {
                    return;
                }
            }
            if i != self.player.index {
                self.player.at_end = false;
            }
            self.play_slot(i, 0., if delta < 0 { "back" } else { "next" });
        } else if delta < 0 {
            self.position(0.);
        } else if self.temp["finiteMix"] == true {
            self.notice(if automatic {
                "Микс завершён"
            } else {
                "Конец микса"
            });
        } else {
            self.continue_playback(automatic);
        }
    }
    fn continue_playback(&mut self, automatic: bool) {
        self.check_continuation();
        if self.player.continuation.is_some() || !self.interactive() || self.storage.pending_close {
            return;
        }
        let Some(occurrence) = self.player.order.occurrence() else {
            return;
        };
        let source = continuation_source(&self.player.active, self.settings(), self.player.wave);
        if source == "stop" {
            if !automatic {
                self.notice("Конец очереди");
            }
            return;
        }
        let timeout = Duration::from_secs(15);
        let offer = Offer {
            id: self.channel.next + 1,
            epoch: self.epoch,
            serial: self.player.serial,
            occurrence,
            automatic,
            hidden: self.player.private || self.settings()["privateMode"] == true,
            source,
            deadline: Instant::now() + timeout,
        };
        self.player.continuation = Some(offer);
        crate::motion::repaint_in(&self.context, timeout);
        match source {
            "similar" | "wave" => self.call(
                source,
                json!([self.player.active["id"]]),
                move |app, result| {
                    if app.accept_offer(offer) {
                        app.recommend(offer, result.unwrap_or_default());
                    }
                },
            ),
            _ => self.recommend(offer, Value::Null),
        }
    }
    pub(super) fn check_continuation(&mut self) {
        let Some(offer) = self.player.continuation else {
            return;
        };
        if !self.interactive()
            || self.storage.pending_close
            || self.epoch != offer.epoch
            || self.player.serial != offer.serial
            || self.player.order.occurrence() != Some(offer.occurrence)
            || self.temp["finiteMix"] == true
            || (self.player.private || self.settings()["privateMode"] == true) != offer.hidden
            || continuation_source(&self.player.active, self.settings(), self.player.wave)
                != offer.source
        {
            self.player.continuation = None;
        } else if Instant::now() >= offer.deadline {
            self.player.continuation = None;
            self.notice("Не удалось получить следующую запись. Попробуйте ещё раз.");
        }
    }
    fn accept_offer(&mut self, offer: Offer) -> bool {
        self.check_continuation();
        if self.player.continuation != Some(offer) {
            return false;
        }
        // A manual insertion during either network lookup takes precedence.
        if let Some(i) = self.next_slot(offer.automatic) {
            if !offer.automatic && self.player.started {
                self.mark_skipped();
            }
            self.play_slot(i, 0., "next");
            return false;
        }
        true
    }
    fn recommend(&mut self, offer: Offer, results: Value) {
        let mut input = json!({"source":offer.source,"active":self.player.active,"now":millis()});
        let mut fields = crate::SharedFields::new();
        let attach = |key: &str, input: &mut Value, fields: &mut crate::SharedFields| {
            if let Some(snapshot) = self.data.snapshot(key) {
                fields.insert(key.into(), snapshot);
            } else {
                input[key] = self.data[key].clone();
            }
        };
        if !offer.hidden {
            input["days"] = self.settings()["noRepeat"].clone();
            if num(&input["days"], 0.) > 0. {
                attach("journal", &mut input, &mut fields);
            }
        }
        if offer.source == "library" {
            attach("files", &mut input, &mut fields);
            attach("queue", &mut input, &mut fields);
        } else {
            input["chart"] = self.remote["chart"].clone();
            input["recommended"] = results;
        }
        self.call(
            "continuation",
            Value::Array(vec![input]),
            move |app, result| {
                if !app.accept_offer(offer) {
                    return;
                }
                app.player.continuation = None;
                let plan = result.unwrap_or_default();
                if let Some(queue) = app.data["queue"].as_array_mut()
                    && let Some(edit) = continue_queue(
                        queue,
                        app.player.index,
                        rows(&plan["rows"]),
                        string(&plan["reason"]),
                        false,
                    )
                {
                    edit.rebase(&mut app.player.order, queue);
                    if !offer.automatic && app.player.started {
                        app.mark_skipped();
                    }
                    app.changed("queue");
                    app.play_slot(edit.index, 0., "next");
                } else if !offer.automatic {
                    app.notice("Конец очереди");
                }
            },
        );
        if let Some(request) = self.channel.outgoing.last_mut() {
            debug_assert_eq!(request.name, "continuation");
            request.fields = fields;
        }
    }
}
