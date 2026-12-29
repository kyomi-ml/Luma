//! Every track decoder is isolated from the mixer by a bounded queue. Dropping a stream invalidates its job.
use super::{
    AudioError, Frame, Result, Source,
    config::Speed,
    decode::{Decoder, Info},
    rate,
};
use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded};
use std::collections::VecDeque;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

const BLOCK: usize = 1024;
const MAX_WORKERS: usize = 6;

// Keep only decoded stereo frames in the owning deck. Network reads get
// about two seconds of headroom at 48 kHz, without growing the output ring
// or adding seek latency. No compressed track, URL or sample goes to disk.
fn capacity(source: &Source, rate: u32) -> usize {
    match source {
        Source::File(_) => (rate as usize / 3 / BLOCK).clamp(6, 32),
        Source::LocalUrl(_) => (rate as usize * 2 / BLOCK).clamp(8, 128),
    }
}

struct Job {
    source: Source,
    position: f64,
    speed: Speed,
    rate: u32,
    cancel: Arc<AtomicBool>,
    speculative: Option<Arc<AtomicBool>>,
    send: Sender<Message>,
    recycle: Receiver<Vec<Frame>>,
}

enum Message {
    Samples(Info, Vec<Frame>),
    Failed(AudioError),
    End,
}

impl Job {
    fn run(&self) -> Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Ok(());
        }
        let decoder = Decoder::open(
            &self.source,
            self.position,
            self.cancel.clone(),
            self.speculative.clone(),
        )?;
        let speed = self.speed;
        let info = decoder.info;
        let mut pcm = rate::convert(Box::new(decoder), info.rate, self.rate, speed)?;
        while !self.cancel.load(Ordering::Acquire) {
            let mut chunk = self
                .recycle
                .try_recv()
                .unwrap_or_else(|_| vec![[0.; 2]; BLOCK]);
            chunk.resize(BLOCK, [0.; 2]);
            let mut samples = 0;
            while samples < BLOCK {
                let n = pcm.read(&mut chunk[samples..])?;
                if n == 0 {
                    break;
                }
                samples += n;
            }
            chunk.truncate(samples);
            if samples > 0 && self.send.send(Message::Samples(info, chunk)).is_err() {
                return Ok(());
            }
            if samples < BLOCK {
                let _ = self.send.send(Message::End);
                break;
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    active: usize,
    stop: bool,
}

#[derive(Default)]
struct Dispatch {
    queue: Mutex<Queue>,
    wakeup: Condvar,
}

#[derive(Default)]
pub(crate) struct Pool {
    dispatch: Arc<Dispatch>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl Pool {
    pub fn track(
        &mut self,
        source: &Source,
        position: f64,
        speed: Speed,
        rate: u32,
        speculative: Option<Arc<AtomicBool>>,
    ) -> Result<Stream> {
        let (send, recv) = bounded(capacity(source, rate));
        let (recycle_tx, recycle) = bounded(4);
        let cancel = Arc::new(AtomicBool::new(false));
        let job = Job {
            source: source.clone(),
            position,
            speed,
            rate,
            cancel: cancel.clone(),
            speculative,
            send,
            recycle,
        };
        let mut q = self
            .dispatch
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        q.jobs.retain(|j| !j.cancel.load(Ordering::Acquire));
        self.workers.retain(|w| !w.is_finished());
        if self.workers.len() <= q.active + q.jobs.len() && self.workers.len() < MAX_WORKERS {
            let dispatch = self.dispatch.clone();
            let worker = thread::Builder::new()
                .name("luma-decoder".into())
                .spawn(move || worker(dispatch))
                .map_err(|_| AudioError::Busy)?;
            self.workers.push(worker);
        }
        if q.jobs.len() >= MAX_WORKERS {
            return Err(AudioError::Busy);
        }
        if job.speculative.is_some() {
            q.jobs.push_back(job);
        } else {
            q.jobs.push_front(job);
        }
        self.dispatch.wakeup.notify_one();
        Ok(Stream {
            cancel,
            recv,
            recycle: recycle_tx,
            info: Info::default(),
            block: vec![],
            offset: 0,
            state: State::Waiting,
        })
    }
}

fn worker(dispatch: Arc<Dispatch>) {
    loop {
        let job = {
            let q = dispatch.queue.lock().unwrap_or_else(|e| e.into_inner());
            let mut q = dispatch
                .wakeup
                .wait_while(q, |q| q.jobs.is_empty() && !q.stop)
                .unwrap_or_else(|e| e.into_inner());
            if q.stop {
                return;
            }
            let Some(job) = q.jobs.pop_front() else {
                continue;
            };
            q.active += 1;
            job
        };
        // Isolate an unexpected decoder panic to that queue entry.
        match std::panic::catch_unwind(|| job.run()) {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                let _ = job.send.send(Message::Failed(err));
            }
            Err(_) => {
                let _ = job.send.send(Message::Failed(AudioError::Corrupt));
            }
        }
        dispatch
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active -= 1;
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        {
            let mut q = self
                .dispatch
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            q.stop = true;
            q.jobs.clear();
            self.dispatch.wakeup.notify_all();
        }
        // Dropped streams disconnect blocked sends. A local HTTP server may
        // still be responding, and the UI must not wait on its timeout.
        for worker in self.workers.drain(..) {
            if worker.is_finished() {
                let _ = worker.join();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Waiting,
    Ready,
    End,
    Failed(AudioError),
}

pub(crate) struct Stream {
    cancel: Arc<AtomicBool>,
    recv: Receiver<Message>,
    recycle: Sender<Vec<Frame>>,
    pub info: Info,
    block: Vec<Frame>,
    offset: usize,
    state: State,
}

impl Stream {
    pub fn buffered_frames(&self) -> usize {
        // The last two messages can be a short block and EOF. Count only
        // guaranteed samples, not terminal markers or decoder work in flight.
        self.block.len().saturating_sub(self.offset) + self.recv.len().saturating_sub(2) * BLOCK
    }
    pub fn poll(&mut self) -> State {
        if self.offset < self.block.len() {
            return State::Ready;
        }
        if let State::Failed(_) | State::End = self.state {
            return self.state;
        }
        self.state = match self.recv.try_recv() {
            Ok(Message::Samples(info, block)) => {
                self.info = info;
                let old = std::mem::replace(&mut self.block, block);
                if old.capacity() >= BLOCK {
                    let _ = self.recycle.try_send(old);
                }
                self.offset = 0;
                State::Ready
            }
            Ok(Message::End) => State::End,
            Ok(Message::Failed(e)) => State::Failed(e),
            Err(TryRecvError::Empty) => State::Waiting,
            Err(TryRecvError::Disconnected) => State::Failed(AudioError::Closed),
        };
        self.state
    }

    pub fn take(&mut self) -> Option<Frame> {
        let sample = self.block.get(self.offset).copied()?;
        self.offset += 1;
        Some(sample)
    }

    #[cfg(test)]
    pub(crate) fn fixture(samples: Vec<Frame>, rate: u32) -> Self {
        let (send, recv) = bounded(1);
        send.send(Message::End).unwrap();
        let info = Info {
            rate,
            channels: 2,
            duration: samples.len() as f64 / rate as f64,
            ..Info::default()
        };
        Self {
            cancel: Arc::default(),
            recv,
            recycle: bounded(1).0,
            info,
            block: samples,
            offset: 0,
            state: State::Ready,
        }
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_ahead_is_bounded_even_at_high_sample_rates() {
        let local = Source::File("fixture".into());
        let stream = Source::LocalUrl("fixture".into());
        for rate in [8000, 44100, 48000, 96000, 192000] {
            let bytes = |s| capacity(s, rate) * BLOCK * size_of::<Frame>();
            assert!(bytes(&local) <= 256 * 1024);
            assert!(bytes(&stream) <= 1024 * 1024);
        }
        assert!(capacity(&stream, 48000) * BLOCK >= 91_200);
    }
}
