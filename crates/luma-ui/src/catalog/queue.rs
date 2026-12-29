//! Build the deterministic order off the UI thread for large playback tables.
//! Source rows and their order are committed together after checking that the
//! chosen list, profile, player and filter have not changed in the meantime.
use super::*;
use luma_queue::QueueOrder;
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};

const ASYNC_QUEUE: usize = 8192;

struct Table {
    page: String,
    target: String,
    key: String,
    local: bool,
}
struct Prepared {
    source: Arc<Value>,
    order: QueueOrder,
}
pub(super) struct Pending {
    epoch: u64,
    playing: u64,
    generation: u64,
    shuffle: bool,
    selection: usize,
    size: usize,
    table: Option<Table>,
    files: Option<Weak<Value>>,
    stop: Arc<AtomicBool>,
    result: Receiver<Prepared>,
    waiting: Option<worker::Task>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Pending {
    fn current(&self, app: &Luma) -> bool {
        self.epoch == app.epoch
            && self.playing == app.player.serial
            && app.interactive()
            && self.generation == app.temp["queueRevision"].as_u64().unwrap_or_default()
            && self.shuffle == (app.data["shuffle"] == true)
            && self.table.as_ref().is_none_or(|t| {
                t.page == app.nav.page
                    && t.target == app.nav.target
                    && t.key == app.playback_table_key(t.local)
            })
            && self
                .files
                .as_ref()
                .is_none_or(|old| app.data.guard("files").is_some_and(|new| old.ptr_eq(&new)))
    }
}
impl Luma {
    /// Returns true if there was a pending selection. A subsequent Play/Pause
    /// command may use this to stop a pending auto-start immediately.
    pub(crate) fn cancel_catalog_queue(&mut self) -> bool {
        let building = self.cancel_table_playback();
        let waiting = self.catalog_state.queue.take().is_some();
        let assembling = self.cancel_catalog_action(true);
        building || waiting || assembling
    }
    pub(super) fn queue_size_pending(&self) -> Option<usize> {
        self.catalog_state.queue.as_ref().map(|job| job.size)
    }
    pub(super) fn start_catalog_queue(
        &mut self,
        source: Arc<Value>,
        selected: usize,
        table: Option<bool>,
        raw_files: bool,
    ) {
        self.cancel_catalog_queue();
        let size = rows(&source).len();
        if size < ASYNC_QUEUE || selected >= size {
            self.play_snapshot(source, selected, false, None);
            return;
        }
        let table = table.map(|local| Table {
            page: self.nav.page.clone(),
            target: self.nav.target.clone(),
            key: self.playback_table_key(local),
            local,
        });
        let (tx, result) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let ctx = self.context.clone();
        let shuffle = self.data["shuffle"] == true;
        let pending = Pending {
            epoch: self.epoch,
            playing: self.player.serial,
            generation: self.temp["queueRevision"].as_u64().unwrap_or_default(),
            shuffle,
            selection: selected,
            size,
            table,
            files: raw_files.then(|| Arc::downgrade(&source)),
            stop,
            result,
            waiting: Some(Box::new(move || {
                let active = || !flag.load(Ordering::Relaxed);
                if let Some(order) = QueueOrder::new_cancellable(
                    rows(&source),
                    selected,
                    shuffle,
                    &Value::Null,
                    active,
                ) && active()
                    && tx.send(Prepared { source, order }).is_ok()
                {
                    ctx.request_repaint();
                }
            })),
        };
        self.catalog_state.queue = Some(pending);
        self.tick_catalog_queue();
    }
    pub(super) fn tick_catalog_queue(&mut self) {
        let Some(mut pending) = self.catalog_state.queue.take() else {
            return;
        };
        if !pending.current(self) {
            return;
        }
        if let Some(job) = pending.waiting.take()
            && let Err(job) = self.catalog_state.worker.try_run(job)
        {
            pending.waiting = Some(job);
            crate::motion::repaint_in(&self.context, Duration::from_millis(8));
        }
        match pending.result.try_recv() {
            Ok(Prepared { source, order }) => {
                self.play_snapshot(source, pending.selection, false, Some(order))
            }
            Err(TryRecvError::Empty) => self.catalog_state.queue = Some(pending),
            Err(TryRecvError::Disconnected) => self.notice(say(
                "Не удалось подготовить очередь. Выберите трек ещё раз.",
                "Could not prepare the queue. Select the track again.",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    fn library() -> Luma {
        let mut app = fixture();
        app.ready = true;
        app.nav.page = "files".into();
        app.data["files"] = Value::Array(
            (0..ASYNC_QUEUE)
                .map(|id| {
                    json!({
            "id":id.to_string(),"file":format!("synthetic-{id}"),"title":"Fixture"})
                })
                .collect(),
        );
        app
    }
    fn hold(app: &mut Luma) -> mpsc::Sender<()> {
        let (tx, rx) = mpsc::channel();
        app.catalog_state.worker.run(Box::new(move || {
            let _ = rx.recv_timeout(Duration::from_secs(6));
        }));
        tx
    }
    fn settle(app: &mut Luma) {
        let start = Instant::now();
        while app.queue_size_pending().is_some() {
            std::thread::sleep(Duration::from_millis(1));
            app.tick_catalog_queue();
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }
    #[test]
    fn play_without_a_selection_shares_the_file_snapshot_and_preserves_shuffle() {
        let mut app = library();
        app.data["shuffle"] = json!(true);
        app.control("play");
        settle(&mut app);
        assert!(Arc::ptr_eq(
            &app.data.snapshot("files").unwrap(),
            &app.data.snapshot("queue").unwrap()
        ));
        assert_eq!(app.data["queueOrder"]["length"], ASYNC_QUEUE);
        assert_eq!(app.data["queueOrder"]["slot"], 0);
        assert_eq!(app.data["queueOrder"]["shuffle"], true);
        assert_eq!(app.player.active["id"], "0");
        assert_eq!(
            app.requests()
                .iter()
                .filter(|r| r.name == "playTrack")
                .count(),
            1
        );
    }
    #[test]
    fn stop_profile_change_or_new_order_abandons_a_queued_start() {
        for action in [
            "pause", "stop", "toggle", "profile", "queue", "shuffle", "files", "page",
        ] {
            let mut app = library();
            let block = hold(&mut app);
            app.table_playback(ASYNC_QUEUE, Some(300), false);
            assert!(app.queue_size_pending().is_some());
            match action {
                "profile" => app.epoch += 1,
                "queue" => app.changed("queue"),
                "shuffle" => app.data["shuffle"] = Value::Bool(true),
                "files" => app.data.replace("files", json!([])),
                "page" => app.nav.page = "home".into(),
                _ => app.control(action),
            }
            block.send(()).unwrap();
            settle(&mut app);
            assert!(
                app.requests().iter().all(|r| r.name != "playTrack"),
                "{action}"
            );
            assert!(rows(&app.data["queue"]).is_empty(), "{action}");
        }
    }
    #[test]
    fn only_latest_rapid_selection_can_start_or_replace_a_track() {
        let mut app = library();
        let block = hold(&mut app);
        for id in 0..15 {
            app.table_playback(ASYNC_QUEUE, Some(id), false);
        }
        assert!(app.queue_size_pending().is_some());
        assert!(rows(&app.data["queue"]).is_empty());
        block.send(()).unwrap();
        settle(&mut app);
        assert_eq!(app.player.active["id"], "14");
        assert_eq!(app.data["queueOrder"]["slot"], 14);
        assert_eq!(
            app.requests()
                .iter()
                .filter(|r| r.name == "playTrack")
                .count(),
            1
        );
        let block = hold(&mut app);
        app.table_playback(ASYNC_QUEUE, Some(28), false);
        app.play_rows(json!([{"id":"replacement","file":"offline"}]), 0, false);
        assert!(app.queue_size_pending().is_none());
        block.send(()).unwrap();
        settle(&mut app);
        assert_eq!(app.player.active["id"], "replacement");
        assert_eq!(
            app.requests()
                .iter()
                .filter(|r| r.name == "playTrack")
                .count(),
            1
        );
    }
}
