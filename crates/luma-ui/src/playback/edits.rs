//! Single-level undo stores the inverse, not another copy of a large queue.
//! An edit can only be reverted until selection or playback order changes.
use crate::{Luma, num, rows};
use luma_queue::QueueOrder;
use serde_json::{Value, json};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) struct Radio {
    pub anchor: u32,
    pub time: f64,
    pub first: u32,
    pub last: u32,
}
pub(super) enum Inverse {
    Batch(Range<usize>),
    Move {
        from: usize,
        to: Option<usize>,
        original: Value,
    },
    Filter(Vec<(usize, Value)>),
}
pub(super) struct Edit {
    prior: QueueOrder,
    radio: Option<Radio>,
    wave: bool,
    pub(super) change: Inverse,
    revision: u64,
    list: Value,
}
impl Edit {
    pub fn new(app: &Luma, change: Inverse) -> Self {
        Self {
            prior: app.player.order.clone(),
            radio: app.player.radio,
            wave: app.player.wave,
            change,
            revision: 0,
            list: Value::Null,
        }
    }
    fn valid(&self, app: &Luma) -> bool {
        self.revision == app.player.order.revision() && self.list == app.temp["queueRevision"]
    }
}
/// Move rather than clone removed tracks. Retained indices are sorted.
pub(super) fn take_removed(queue: &mut Vec<Value>, kept: &[usize]) -> Vec<(usize, Value)> {
    let mut i = 0;
    let mut keep = kept.iter().copied().peekable();
    let mut removed = Vec::with_capacity(queue.len().saturating_sub(kept.len()));
    queue.retain_mut(|item| {
        let yes = keep.next_if_eq(&i).is_some();
        if !yes {
            removed.push((i, item.take()));
        }
        i += 1;
        yes
    });
    removed
}

impl Luma {
    pub(super) fn save_undo(&mut self, mut edit: Edit) {
        edit.revision = self.player.order.revision();
        edit.list = self.temp["queueRevision"].clone();
        self.player.undo = Some(edit);
    }
    pub(crate) fn undo_available(&self) -> bool {
        self.player.undo.as_ref().is_some_and(|p| p.valid(self))
    }
    pub(crate) fn undo_queue(&mut self) {
        let Some(mut before) = self.player.undo.take() else {
            return;
        };
        if !before.valid(self) {
            return;
        }
        let Some(queue) = self.data["queue"].as_array_mut() else {
            return;
        };
        match before.change {
            Inverse::Batch(range) => {
                queue.drain(range);
            }
            Inverse::Move { from, to, original } => {
                if let Some(to) = to {
                    queue.remove(to);
                }
                queue.insert(from, original);
            }
            Inverse::Filter(removed) => {
                let mut retained = std::mem::take(queue).into_iter();
                queue.reserve(retained.len() + removed.len());
                for (i, row) in removed {
                    queue.extend(retained.by_ref().take(i.saturating_sub(queue.len())));
                    queue.push(row);
                }
                queue.extend(retained);
            }
        }
        let same = before.prior.occurrence() == self.player.order.occurrence();
        before.prior.set_heard(same && self.player.order.heard());
        self.player.order = before.prior;
        self.player.order_saved = u64::MAX;
        self.player.index = self.player.order.slot().unwrap_or_default();
        self.player.radio = before.radio;
        self.player.wave = before.wave;
        if queue.is_empty() {
            self.player.active = Value::Null;
            self.player.elapsed = 0.;
            self.player.duration = 0.;
        }
        self.edited_queue();
    }
    pub(crate) fn keep_current(&mut self) {
        let i = self.player.index;
        if rows(&self.data["queue"]).len() <= 1 {
            return;
        }
        let mut edit = Edit::new(self, Inverse::Filter(Vec::new()));
        let Some(queue) = self.data["queue"].as_array_mut() else {
            return;
        };
        if i >= queue.len() {
            return;
        }
        edit.change = Inverse::Filter(take_removed(queue, &[i]));
        self.player.order.rebase(queue, 0, Some(&[Some(i)]));
        self.player.index = 0;
        self.player.radio = None;
        self.edited_queue();
        self.save_undo(edit);
    }
    pub(crate) fn has_radio(&self) -> bool {
        self.player.radio.is_some()
    }
    pub(crate) fn return_from_radio(&mut self) {
        let Some(radio) = self.player.radio.take() else {
            return;
        };
        let Some(queue) = self.data["queue"].as_array_mut() else {
            return;
        };
        let ids = self.player.order.ids();
        if queue.len() != ids.len() {
            return;
        }
        let kept = ids
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                (!(radio.first..=radio.last).contains(id) || queue[i]["queuedByHand"] == true)
                    .then_some(i)
            })
            .collect::<Vec<_>>();
        if kept.is_empty() || kept.len() == queue.len() {
            return;
        }
        let current = kept.iter().position(|&i| i == self.player.index);
        let anchor = kept.iter().position(|&i| ids[i] == radio.anchor);
        let slot = current.or(anchor).unwrap_or_default();
        take_removed(queue, &kept);
        let source = kept.into_iter().map(Some).collect::<Vec<_>>();
        self.player.order.rebase(queue, slot, Some(&source));
        self.player.index = slot;
        self.player.undo = None;
        if current.is_some() {
            self.edited_queue();
            return;
        }
        let at = if anchor.is_some() { radio.time } else { 0. };
        self.changed("queue");
        self.cancel_next();
        if self.player.playing || self.player.loading {
            self.select_slot(slot, at);
        } else {
            self.end_listening();
            self.fire("stop", json!([]));
            self.player.active = self.resolve(&self.data["queue"][slot]);
            self.player.duration = num(&self.player.active["seconds"], 0.);
            self.player.elapsed = at;
            self.player.started = false;
            self.player.serial = 0;
            self.player.label.clear();
            self.temp["lyricDoc"] = Value::Null;
            self.edited_queue();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn queue() -> Luma {
        let mut a = Luma::with_context(Default::default(), Default::default());
        a.epoch = 7;
        a.ready = true;
        a.data["queue"] = json!([{"id":"a"},{"id":"b"},{"id":"a"},{"id":"c","suggestion":"chart"},{"id":"d","queuedByHand":true}]);
        a.data["position"] = json!(2);
        a.restore_player();
        a.player.elapsed = 9.;
        a.requests();
        a
    }
    #[test]
    fn moving_a_duplicate_preserves_selection_and_does_not_restart_the_decoder() {
        let mut a = queue();
        let before = a.data["queue"].clone();
        let slot = a.player.order.occurrence();
        a.reorder(0, Some(3));
        assert_eq!(a.player.index, 1);
        assert_eq!(a.player.order.occurrence(), slot);
        assert_eq!(a.player.elapsed, 9.);
        assert_eq!(a.data["resume"], json!({"id":"a","time":9.}));
        a.undo_queue();
        assert_eq!(a.player.index, 2);
        assert_eq!(a.data["queue"], before);
        a.reorder(2, None);
        assert!(!a.undo_available());
        a.reorder(2, Some(4));
        assert_eq!(a.player.index, 4);
        assert_eq!(a.player.order.occurrence(), slot);
        a.undo_queue();
        assert_eq!(a.data["queue"], before);
        assert!(
            !a.requests()
                .iter()
                .any(|r| matches!(r.name.as_str(), "stop" | "playTrack"))
        );
    }
    #[test]
    fn remove_and_restore_preserve_automatic_and_manual_sources() {
        let mut a = queue();
        let before = a.data["queue"].clone();
        a.clear_upcoming(true);
        assert_eq!(a.data["queue"][3]["id"], "d");
        a.undo_queue();
        assert_eq!(a.data["queue"], before);
        a.keep_current();
        assert_eq!(rows(&a.data["queue"]).len(), 1);
        assert_eq!(a.player.index, 0);
        a.undo_queue();
        assert_eq!(a.data["queue"], before);
        a.clear_upcoming(false);
        assert_eq!(rows(&a.data["queue"]).len(), 3);
        a.undo_queue();
        assert_eq!(a.data["queue"], before);
        a.reorder(3, None);
        a.undo_queue();
        assert_eq!(a.data["queue"], before);
    }
    #[test]
    fn return_from_radio_and_undo_follow_occurrences() {
        let mut a = queue();
        let before = a.data["queue"].clone();
        a.insert_tracks(&[json!({"id":"f"}), json!({"id":"a"})], true, true);
        assert!(a.has_radio() && a.undo_available());
        a.undo_queue();
        assert_eq!(a.data["queue"], before);
        assert!(!a.has_radio());
        a.insert_tracks(&[json!({"id":"f"}), json!({"id":"a"})], true, true);
        a.select_slot(4, 0.);
        assert!(!a.undo_available());
        a.player.loading = false;
        a.player.playing = false;
        a.return_from_radio();
        assert_eq!(a.data["queue"], before);
        assert_eq!(a.player.index, 2);
        assert_eq!(a.player.elapsed, 9.);
        assert_eq!(a.player.serial, 0);
        a.insert_tracks(&[json!({"id":"f"})], true, false);
        a.control("shuffle");
        assert!(!a.undo_available());
    }
    #[test]
    fn stale_undo_never_applies_after_external_queue_change() {
        let mut a = queue();
        a.keep_current();
        a.put("queue", json!([{"id":"t"}]));
        a.undo_queue();
        assert_eq!(a.data["queue"], json!([{"id":"t"}]));
    }
}
