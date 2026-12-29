//! One lazily started worker per active profile for large collection sorts and
//! releasing replaced JSON snapshots. The bounded mailbox prevents a burst of
//! refreshes from retaining an unlimited number of old libraries.
use std::sync::mpsc::{self, SyncSender, TrySendError};

pub(super) type Task = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub(super) struct Worker {
    sender: Option<SyncSender<Task>>,
}

impl Worker {
    pub fn run(&mut self, task: Task) {
        if let Err(task) = self.try_run(task) {
            // Avoid retaining a fourth large library under memory pressure.
            task();
        }
    }

    /// Delay time-sensitive work under pressure instead of blocking the user.
    pub fn try_run(&mut self, mut task: Task) -> Result<(), Task> {
        if let Some(sender) = &self.sender {
            match sender.try_send(task) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Disconnected(job)) => task = job,
                Err(TrySendError::Full(job)) => return Err(job),
            }
        }
        let (sender, receiver) = mpsc::sync_channel::<Task>(2);
        let spawn = std::thread::Builder::new()
            .name("catalog-library".into())
            .spawn(move || {
                for job in receiver {
                    job();
                }
            });
        if spawn.is_err() {
            task();
            return Ok(());
        }
        if let Err(e) = sender.send(task) {
            (e.0)();
        }
        self.sender = Some(sender);
        Ok(())
    }

    pub fn retire<T: Send + 'static>(&mut self, records: usize, old: T) {
        if records >= 4096 {
            self.run(Box::new(move || drop(old)));
        }
    }
}
