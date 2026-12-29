//! Generated PCM only. No account, protected media, microphone or hardware.
mod http;
use luma_engine::{AudioError, Engine, Event, Snapshot, Source, Track};
use std::time::{Duration, Instant};
mod pcm;
pub use pcm::{File, wav};

impl File {
    pub fn track(&self, serial: u64) -> Track {
        Track::new(serial, Source::File(self.0.clone()))
    }
}

pub fn until(engine: &Engine, predicate: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let start = Instant::now();
    loop {
        let s = engine.snapshot();
        if predicate(&s) {
            return s;
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "no matching snapshot, last state {s:?}, event {:?}",
            engine.poll()
        );
        std::thread::sleep(Duration::from_millis(6));
    }
}

pub fn event(engine: &Engine, predicate: impl Fn(&Event) -> bool) -> Event {
    let start = Instant::now();
    let mut seen = vec![];
    loop {
        while let Some(event) = engine.poll() {
            if predicate(&event) {
                return event;
            }
            seen.push(event);
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "no matching event, saw {seen:?}, last state {:?}",
            engine.snapshot()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn started(engine: &Engine, serial: u64) {
    event(
        engine,
        |e| matches!(e,Event::Started{serial:id} if *id==serial),
    );
}
