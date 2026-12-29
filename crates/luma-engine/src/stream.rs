//! At most three decks, one temporary preview and two optional UI voices.
//! Every decoder is isolated
//! from the mixer by a bounded queue. Dropping a stream invalidates its job.
use super::{
    AudioError, Frame, Result, Source,
    config::Speed,
    decode::{Decoder, Info},
    rate,
};
use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded};
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use symphonia::core::formats::probe::Hint;

const BLOCK: usize = 1024;
const MAX_WORKERS: usize = 6;

enum Input {
    Track(Source, f64, Speed),
    Cue(&'static [u8]),
}

struct Job {
    input: Input,
    rate: u32,
    cancel: Arc<AtomicBool>,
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
        let (decoder, speed) = match &self.input {
            Input::Track(source, position, speed) => (
                Decoder::open(source, *position, self.cancel.clone())?,
                *speed,
            ),
            Input::Cue(bytes) => {
                let mut hint = Hint::new();
                hint.with_extension("mp3");
                let cue = Decoder::from_media(
                    Box::new(Cursor::new(*bytes)),
                    &hint,
                    0.,
                    self.cancel.clone(),
                )?;
                (
                    cue,
                    Speed {
                        tempo: 1.,
                        semitones: 0.,
                        slowed: false,
                    },
                )
            }
        };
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
    ) -> Result<Stream> {
        self.start(Input::Track(source.clone(), position, speed), rate)
    }

    pub fn cue(&mut self, bytes: &'static [u8], rate: u32) -> Result<Stream> {
        self.start(Input::Cue(bytes), rate)
    }

    fn start(&mut self, input: Input, rate: u32) -> Result<Stream> {
        let cue = matches!(input, Input::Cue(_));
        // About 340 ms at 48 kHz, capped at 256 KiB for 192 kHz sources.
        let capacity = if cue {
            4
        } else {
            (rate as usize / 3 / BLOCK).clamp(6, 32)
        };
        let (send, recv) = bounded(capacity);
        let (recycle_tx, recycle) = bounded(capacity);
        let cancel = Arc::new(AtomicBool::new(false));
        let job = Job {
            input,
            rate,
            cancel: cancel.clone(),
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
        if cue {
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
