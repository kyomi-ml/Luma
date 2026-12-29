//! Materialize long collections in small batches. A playlist copy is local,
//! editable, and independent of later refreshes of its source.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Copy,
    Next,
    Shuffle,
}

pub(super) struct Batch {
    action: Action,
    epoch: u64,
    page: String,
    target: String,
    owner: String,
    serial: u64,
    revision: u64,
    playback: u64,
    queue: u64,
    count: usize,
    tracks: Vec<Value>,
}
impl Batch {
    fn current(&self, app: &Luma) -> bool {
        app.interactive()
            && self.page == app.nav.page
            && self.target == app.nav.target
            && self.owner == key(&app.remote["account"]["uid"])
            && self.epoch == app.epoch
            && self.serial == app.catalog_state.serial
            && self.revision == app.temp["catalogRevision"].as_u64().unwrap_or_default()
            && self.count == rows(&app.remote["collection"]["tracks"]).len()
            && app.nav.modal.is_empty()
            && (self.action == Action::Copy
                || (self.playback == app.player.serial
                    && self.queue == app.temp["queueRevision"].as_u64().unwrap_or_default()))
    }
}

impl Luma {
    pub(super) fn cancel_catalog_action(&mut self, playback_only: bool) -> bool {
        if playback_only
            && self
                .catalog_state
                .batch
                .as_ref()
                .is_some_and(|job| job.action == Action::Copy)
        {
            return false;
        }
        let Some(job) = self.catalog_state.batch.take() else {
            return false;
        };
        self.catalog_state.worker.retire(job.tracks.len(), job);
        true
    }

    pub(super) fn begin_catalog_action(&mut self, action: Action) {
        let count = rows(&self.remote["collection"]["tracks"]).len();
        if count == 0 || !self.interactive() {
            return;
        }
        self.cancel_catalog_action(false);
        if action != Action::Copy {
            self.cancel_catalog_queue();
        }
        self.catalog_state.batch = Some(Batch {
            action,
            epoch: self.epoch,
            page: self.nav.page.clone(),
            target: self.nav.target.clone(),
            owner: key(&self.remote["account"]["uid"]),
            serial: self.catalog_state.serial,
            revision: self.temp["catalogRevision"].as_u64().unwrap_or_default(),
            playback: self.player.serial,
            queue: self.temp["queueRevision"].as_u64().unwrap_or_default(),
            count,
            tracks: Vec::with_capacity(count),
        });
        self.tick_catalog_action();
    }
    pub(super) fn tick_catalog_action(&mut self) {
        let Some(mut job) = self.catalog_state.batch.take() else {
            return;
        };
        if !job.current(self) {
            self.catalog_state.worker.retire(job.tracks.len(), job);
            return;
        }
        let now = Instant::now();
        let source = rows(&self.remote["collection"]["tracks"]);
        while job.tracks.len() < source.len() {
            let i = job.tracks.len();
            job.tracks.push(source[i].clone());
            if job.tracks.len().is_multiple_of(32) && now.elapsed() >= Duration::from_micros(1400) {
                break;
            }
        }
        if job.tracks.len() < job.count {
            self.catalog_state.batch = Some(job);
            self.context.request_repaint();
            return;
        }
        match job.action {
            Action::Copy => {
                self.new_playlist();
                self.temp["listName"] = self.remote["collection"]["title"].clone();
                self.temp["copyTracks"] = Value::Array(job.tracks);
            }
            Action::Next => self.enqueue(job.tracks, true),
            Action::Shuffle => {
                let tracks = view::shuffled(job.tracks, uuid::Uuid::new_v4().as_u128() as u64);
                self.start_catalog_queue(Value::Array(tracks).into(), 0, Some(false), false);
            }
        }
    }

    pub(super) fn action_progress(&mut self, ui: &mut Ui) -> bool {
        let Some(job) = self.catalog_state.batch.as_ref() else {
            return false;
        };
        let done = job.tracks.len();
        let total = job.count;
        let label = match job.action {
            Action::Copy => say("Копирую в плейлист", "Copying to a playlist"),
            Action::Next => say("Готовлю очередь", "Preparing queue"),
            Action::Shuffle => say("Перемешиваю", "Shuffling"),
        };
        let cancel = ui
            .horizontal_wrapped(|ui| {
                ui.spinner();
                message(ui, &format!("{label} · {done} / {total}"));
                pill(ui, "X", say("Отменить", "Cancel"), false)
            })
            .inner;
        if cancel {
            self.cancel_catalog_action(false);
        }
        true
    }

    pub(super) fn release_catalog_source(&mut self) {
        self.cancel_catalog_action(false);
        let source = self.remote["collection"].take();
        let original = self.catalog_state.source_album.take();
        self.catalog_state.album_edits = None;
        let count = rows(&source["tracks"]).len()
            + original.as_ref().map_or(0, |v| rows(&v["tracks"]).len());
        self.catalog_state.worker.retire(count, (source, original));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, take};
    use super::*;
    use crate::Event as HostEvent;
    fn album() -> Luma {
        let mut app = fixture();
        app.ready = true;
        app.epoch = 42;
        app.remote["account"] = json!({"uid":"8"});
        app.open_catalog_card(&json!({"kind":"playlist","uid":"8","id":"52"}));
        let load = take(&mut app, "playlist");
        ok(
            &mut app,
            load.id,
            json!({"uid":"8","id":"52","title":"External","tracks":[
                {"id":"3","title":"One"},{"id":"9","title":"Unavailable","unavailable":true},{"id":"3","title":"Again"}
            ]}),
        );
        app
    }
    fn modal(app: &mut Luma, enter: bool) {
        let ctx = app.context.clone();
        let events = if enter {
            vec![eframe::egui::Event::Key {
                key: Key::Enter,
                physical_key: Some(Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]
        } else {
            vec![]
        };
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(rect(0., 0., 640., 480.)),
                events,
                ..Default::default()
            },
            |ctx| {
                if !app.nav.modal.is_empty() {
                    app.dialog(ctx);
                }
            },
        );
    }
    #[test]
    fn copied_provider_playlist_survives_local_save_and_navigates_only_after_ack() {
        let mut app = album();
        app.nav.filter = "One".into();
        app.begin_catalog_action(Action::Copy);
        assert_eq!(app.nav.modal, "create");
        assert_eq!(app.temp["listName"], "External");
        assert_eq!(app.temp["copyTracks"], app.remote["collection"]["tracks"]);
        modal(&mut app, false);
        modal(&mut app, false);
        modal(&mut app, true);
        assert!(app.nav.modal.is_empty());
        let save = take(&mut app, "storageWrite");
        assert_eq!(app.nav.page, "playlist");
        let list = &save.args[0]["lists"][0];
        let id = id_of(list);
        assert_eq!(list["title"], "External");
        assert_eq!(list["tracks"], app.remote["collection"]["tracks"]);
        assert_eq!(list["shared"], false);
        assert_ne!(id, "52");
        assert!(list["uid"].is_null());
        app.receive(HostEvent::Result(save.id, Ok(Value::Bool(true))));
        assert_eq!(app.nav.page, "list");
        assert_eq!(app.nav.target, id);
        assert_eq!(app.track_at(2)["title"], "Again");
        app.catalog_tick();
        assert!(app.remote["collection"].is_null());
        app.history_go(false);
        assert_eq!(app.nav.target, "8:52");
        assert_eq!(app.nav.filter, "One");
        assert_eq!(take(&mut app, "playlist").args, json!(["52", "8"]));
    }

    #[test]
    fn large_collection_copy_is_interruptible_and_never_uses_another_albums_rows() {
        let mut app = album();
        let count = 100_000;
        app.remote["collection"]["tracks"] = Value::Array(
            (0..count)
                .map(|i| json!({"id":i.to_string(),"title":"Synthetic fixture"}))
                .collect(),
        );
        app.begin_catalog_action(Action::Copy);
        assert!(app.catalog_state.batch.is_some());
        assert!(app.cancel_catalog_action(false));
        app.begin_catalog_action(Action::Copy);
        app.navigate("home");
        app.catalog_tick();
        assert!(app.catalog_state.batch.is_none());
        assert!(app.nav.modal.is_empty());
        assert!(app.temp["copyTracks"].is_null());
        assert!(app.requests().iter().all(|r| r.name != "storageWrite"));
    }

    #[test]
    fn shuffle_keeps_all_entries_and_play_next_skips_unavailable_without_deduplication() {
        let mut app = album();
        app.begin_catalog_action(Action::Shuffle);
        let mut ids = rows(&app.data["queue"])
            .iter()
            .map(id_of)
            .collect::<Vec<_>>();
        ids.sort();
        assert_eq!(ids, ["3", "3", "9"]);
        app.begin_catalog_action(Action::Next);
        let queue = rows(&app.data["queue"]);
        // queuePlan.mjs/insertBatch keeps original slots and appends only
        // playable candidates. Both occurrences of "3" must survive.
        assert_eq!(queue.len(), 5);
        assert_eq!(queue[1]["title"], "One");
        assert_eq!(queue[2]["title"], "Again");
        assert_eq!(queue.iter().filter(|v| v["unavailable"] == true).count(), 1);
        assert_eq!(queue.iter().filter(|v| v["id"] == "3").count(), 4);
        assert!(queue[1]["queuedByHand"] == true && queue[2]["queuedByHand"] == true);
    }
}
