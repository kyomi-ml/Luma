use super::{AudioError, Config, Event, Frame, Pool, Result, State, Track};
use crate::{config::Speed, decode::Info, dsp::Normalizer, stream::Stream};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

pub(super) struct Deck {
    pub track: Track,
    stream: Option<Stream>,
    pub info: Info,
    pub status: State,
    pub normalizer: Normalizer,
    pub started: bool,
    pub speed: Speed,
    rate: u32,
    origin: f64,
    frames: u64,
    pub end: f64,
    trim: bool,
    attempt: u8,
    retry: Option<Instant>,
    speculative: Option<Arc<AtomicBool>>,
}

impl Deck {
    pub fn new(track: Track, config: &Config, rate: u32, pool: &mut Pool) -> Result<Self> {
        Self::open(track, config, rate, pool, None)
    }

    pub fn queued(track: Track, config: &Config, rate: u32, pool: &mut Pool) -> Result<Self> {
        Self::open(
            track,
            config,
            rate,
            pool,
            Some(Arc::new(AtomicBool::new(true))),
        )
    }
    fn initial_position(track: &Track, config: &Config) -> f64 {
        let (start, _) = config.window(track);
        let resume = if track.duration > 0. && track.start >= track.duration {
            0.
        } else {
            track.start
        };
        start.max(resume)
    }

    fn open(
        track: Track,
        config: &Config,
        rate: u32,
        pool: &mut Pool,
        speculative: Option<Arc<AtomicBool>>,
    ) -> Result<Self> {
        let position = Self::initial_position(&track, config);
        let stream = pool.track(
            &track.source,
            position,
            config.speed,
            rate,
            speculative.clone(),
        )?;
        let mut deck = Self::with_stream(track, stream, position, config, rate);
        deck.speculative = speculative;
        Ok(deck)
    }
    pub fn activate(&mut self) {
        if let Some(flag) = self.speculative.take() {
            flag.store(false, Ordering::Release);
        }
    }

    pub fn with_stream(
        track: Track,
        stream: Stream,
        position: f64,
        config: &Config,
        rate: u32,
    ) -> Self {
        let mut deck = Self {
            info: Info::default(),
            normalizer: Normalizer::new(config.level, &track.meta, rate),
            track,
            stream: Some(stream),
            status: State::Waiting,
            started: false,
            speed: config.speed,
            rate,
            origin: position,
            frames: 0,
            end: 0.,
            trim: false,
            attempt: 0,
            retry: None,
            speculative: None,
        };
        deck.configure(config);
        deck
    }

    pub fn configure(&mut self, config: &Config) {
        self.normalizer.configure(config.level, &self.track.meta);
        self.end = config.window(&self.track).1;
        // Container duration can be an estimate (especially for VBR MP3).
        // Only a measured end trim may terminate before real decoder EOF.
        self.trim = self.end > 0. && self.end < self.track.duration;
    }

    pub fn configure_preload(&mut self, previous: &Config, config: &Config, pool: &mut Pool) {
        self.configure(config);
        // A queued decoder may already have buffered frames at the old edge.
        let start = Self::initial_position(&self.track, config);
        if self.origin != start && Self::initial_position(&self.track, previous) != start {
            self.restart(start, self.rate, config, pool);
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
    pub fn buffered_ms(&self) -> u32 {
        self.stream.as_ref().map_or(0, |s| {
            (s.buffered_frames() * 1000 / self.rate as usize) as u32
        })
    }
    /// Use separate high and low water marks. For very high sample rates,
    /// scale both to the fixed 128-block limit. A nearly complete stream
    /// with all remaining samples buffered never needs network priority.
    pub fn reserve(&self) -> (bool, bool) {
        if matches!(self.track.source, crate::Source::File(_)) {
            return (self.status == State::Ready, false);
        }
        let ms = self.buffered_ms();
        let high = (80 * 1024 * 1000 / self.rate).min(1000);
        let slack = 2 * 1024 * 1000 / self.rate + 5;
        let done = self
            .remaining()
            .is_some_and(|t| t * 1000. <= f64::from(ms + slack));
        let ready = self.status == State::Ready && (ms >= high || done);
        (ready, self.started && !done && ms < high / 3)
    }
    pub fn elapsed(&self) -> f64 {
        self.origin + self.frames as f64 * self.speed.tempo / self.rate as f64
    }

    pub fn position(&self, buffered: usize) -> f64 {
        let elapsed = self.origin
            + self.frames.saturating_sub(buffered as u64) as f64 * self.speed.tempo
                / self.rate as f64;
        if self.track.duration > 0. {
            elapsed.min(self.track.duration)
        } else {
            elapsed
        }
    }

    pub fn remaining(&self) -> Option<f64> {
        (self.end > 0.).then(|| ((self.end - self.elapsed()) / self.speed.tempo).max(0.))
    }

    pub fn restart(&mut self, seconds: f64, rate: u32, config: &Config, pool: &mut Pool) {
        self.stream = None;
        self.origin = seconds;
        self.frames = 0;
        self.speed = config.speed;
        if self.rate != rate {
            self.rate = rate;
            self.normalizer = Normalizer::new(config.level, &self.track.meta, rate);
        }
        self.info = Info::default();
        self.retry = None;
        self.status = match pool.track(
            &self.track.source,
            seconds,
            self.speed,
            rate,
            self.speculative.clone(),
        ) {
            Ok(stream) => {
                self.stream = Some(stream);
                State::Waiting
            }
            Err(err) => State::Failed(err),
        };
    }

    pub fn poll(&mut self, config: &Config) -> State {
        if self.trim && self.elapsed() + 0.5 * self.speed.tempo / self.rate as f64 >= self.end {
            self.status = State::End;
        }
        if self.status != State::End
            && let Some(stream) = &mut self.stream
        {
            self.status = stream.poll();
            if self.info.rate == 0 && stream.info.rate > 0 {
                self.info = stream.info;
                if self.info.duration > 0. {
                    self.track.duration = self.info.duration;
                }
                self.configure(config);
            }
        }
        // A preload with no playable sample can never be handed over. Treat
        // its empty EOF like a decode failure so it is retired by tick().
        if self.status == State::End && !self.started && self.frames == 0 {
            self.status = State::Failed(AudioError::Corrupt);
        }
        self.status
    }

    pub fn take(&mut self) -> Option<Frame> {
        let frame = self.stream.as_mut()?.take()?;
        self.frames += 1;
        Some(self.normalizer.sample(frame))
    }

    pub fn failure(&mut self, err: AudioError, events: &mut Vec<Event>) -> bool {
        self.stream = None;
        let serial = self.track.serial;
        // A later interruption after sustained playback gets its own recovery
        // budget. Restart resets frames, so rapid failures are still bounded.
        if self.frames as f64 * self.speed.tempo > 12. * self.rate as f64 {
            self.attempt = 0;
        }
        if matches!(err, AudioError::Timeout | AudioError::Offline) && self.attempt < 3 {
            let delay = Duration::from_secs(1 << self.attempt);
            self.attempt += 1;
            self.retry = Some(Instant::now() + delay);
            self.status = State::Waiting;
            events.push(Event::Retrying {
                serial,
                attempt: self.attempt,
                error: err,
            });
            true
        } else {
            events.push(Event::Failed { serial, error: err });
            false
        }
    }

    pub fn retry(&mut self, config: &Config, pool: &mut Pool, now: Instant) {
        if self.retry.is_some_and(|at| now >= at) {
            self.restart(self.elapsed(), self.rate, config, pool);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Source;
    #[test]
    fn separate_outages_recover_independently_while_short_restarts_stay_bounded() {
        let config = Config::default();
        for tempo in [0.5, 1., 2.] {
            let mut deck = Deck::with_stream(
                Track::new(4, Source::File("fixture".into())),
                Stream::fixture(vec![[0.1; 2]; 8], 8000),
                0.,
                &config,
                8000,
            );
            deck.speed.tempo = tempo;
            let mut events = vec![];
            deck.attempt = 3;
            deck.frames = (12. * 8000. / tempo) as u64 + 1;
            for expected in [1, 2, 3] {
                assert!(deck.failure(AudioError::Offline, &mut events));
                assert!(
                    matches!(events.pop(),Some(Event::Retrying{serial:4,attempt,..}) if attempt==expected)
                );
                // A restart is a new decoder and the frame count starts at zero.
                deck.frames = (12. * 8000. / tempo) as u64;
            }
            assert!(!deck.failure(AudioError::Timeout, &mut events));
            assert!(matches!(
                events.pop(),
                Some(Event::Failed {
                    serial: 4,
                    error: AudioError::Timeout
                })
            ));
            deck.frames += 1;
            assert!(deck.failure(AudioError::Timeout, &mut events));
            assert!(matches!(
                events.pop(),
                Some(Event::Retrying {
                    serial: 4,
                    attempt: 1,
                    ..
                })
            ));
            assert!(!deck.failure(AudioError::Corrupt, &mut events));
        }
    }
}
