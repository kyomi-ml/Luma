//! One clock owns deck transitions, sleep fades and gain ramps.
mod deck;
mod preview;
mod sleep;

use super::{
    AudioError, Config, Diagnostics, Event, Frame, Result, Sleep, Snapshot, Track,
    analysis::Analyzer,
    calibration::Calibration,
    dsp::{Meters, Processor, crossfade, smoothing},
    stream::{Pool, State},
};
use deck::Deck;
use preview::PreviewDeck;
use sleep::Timer;
use std::time::{Duration, Instant};

struct Fade {
    deck: Deck,
    frames: u64,
    consumed: u64,
    equal_power: bool,
}

pub(crate) struct Mixer {
    rate: u32,
    pub config: Config,
    processor: Processor,
    meters: Meters,
    current: Option<Deck>,
    prepared: Option<Deck>,
    following: Option<Deck>,
    overlap: f64,
    fading: Option<Fade>,
    reference: Calibration,
    preview: Option<PreviewDeck>,
    pub paused: bool,
    volume: f32,
    pub target_volume: f32,
    smooth: f32,
    timer: Timer,
    analyzer: Analyzer,
    reclock: Option<Instant>,
    pool: Pool,
    pub events: Vec<Event>,
}

impl Mixer {
    pub fn new(rate: u32) -> Self {
        let config = Config::default();
        Self {
            processor: Processor::new(rate, &config.eq),
            config,
            rate,
            meters: Meters::new(),
            current: None,
            prepared: None,
            following: None,
            overlap: 0.,
            fading: None,
            reference: Calibration::default(),
            preview: None,
            paused: true,
            volume: 0.7,
            target_volume: 0.7,
            smooth: smoothing(rate, 0.015),
            timer: Timer::default(),
            analyzer: Analyzer::default(),
            reclock: None,
            pool: Pool::default(),
            events: Vec::new(),
        }
    }

    pub fn serial(&self) -> u64 {
        self.current.as_ref().map_or(0, |deck| deck.track.serial)
    }
    pub fn running(&self) -> bool {
        !self.paused && self.current.is_some() && self.preview.is_none()
    }
    pub fn has_track(&self) -> bool {
        self.current.is_some()
    }
    pub fn needs_output(&self) -> bool {
        self.running() || self.preview.is_some() || self.reference.active()
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.reclock.into_iter().chain(self.timer.deadline()).min()
    }

    pub fn analysis_pending(&self) -> bool {
        self.analyzer.pending()
    }

    pub fn set_rate(&mut self, rate: u32, discarded: usize) {
        self.reference = Calibration::default();
        if rate == self.rate && discarded == 0 {
            return;
        }
        self.stop_preview();
        self.rate = rate;
        self.processor = Processor::new(rate, &self.config.eq);
        self.smooth = smoothing(rate, 0.015);
        self.restart_decks(discarded);
    }

    fn restart_decks(&mut self, discarded: usize) {
        self.reclock = None;
        self.fading = None;
        for (slot, buffered) in [
            (&mut self.current, discarded),
            (&mut self.prepared, 0),
            (&mut self.following, 0),
        ] {
            let Some(deck) = slot else { continue };
            if deck.status != State::End
                && (deck.speed != self.config.speed
                    || deck.sample_rate() != self.rate
                    || buffered > 0)
            {
                // A destroyed endpoint loses its unplayed ring. Start at the
                // last audible position, not at the decoder's read-ahead.
                deck.restart(
                    deck.position(buffered),
                    self.rate,
                    &self.config,
                    &mut self.pool,
                );
            }
        }
        self.timer.changed_position();
        self.plan();
    }

    pub fn set_spectrum_enabled(&mut self, enabled: bool) {
        self.meters.set_spectrum_enabled(enabled);
    }
    pub fn configure(&mut self, config: Config) {
        if let Some(preview) = &mut self.preview {
            preview.configure(&config);
        }
        if self.config.speed != config.speed {
            // Coalesce a slider gesture so an HTTP source isn't reopened for
            // every intermediate value. EQ and volume never reopen sources.
            self.reclock = Some(Instant::now() + Duration::from_millis(65));
        }
        self.processor.configure(&config.eq);
        if let Some(deck) = &mut self.current {
            deck.configure(&config);
        }
        for deck in [&mut self.prepared, &mut self.following]
            .into_iter()
            .flatten()
        {
            deck.configure_preload(&self.config, &config, &mut self.pool);
        }
        self.config = config;
        self.plan();
    }

    pub fn set_volume(&mut self, level: f32) {
        if !self.needs_output() {
            self.volume = level;
        }
        self.target_volume = level;
        if level <= 0. {
            self.reference = Calibration::default();
        }
    }

    /// A route change cannot fade down from the previous output's level:
    /// even the first frame must respect the new ceiling.
    pub fn protect_output(&mut self, pause: bool) {
        self.stop_preview();
        self.reference = Calibration::default();
        if pause {
            self.pause_and_end_fade();
        }
        self.target_volume = self.target_volume.min(0.25);
        self.volume = self.target_volume;
    }

    pub fn calibration(&mut self, hz: Option<u32>) {
        self.reference.start(hz, self.rate);
    }
    pub fn sleep(&mut self, duration: Sleep) {
        self.timer.set(duration, Instant::now());
    }

    pub fn play(&mut self, track: Track) -> Result<()> {
        self.stop_preview();
        self.current = None;
        self.fading = None;
        self.clear_next();
        self.analyzer.follow(None, &self.config);
        self.reclock = None;
        self.timer.changed_position();
        self.processor = Processor::new(self.rate, &self.config.eq);
        self.current = Some(Deck::new(track, &self.config, self.rate, &mut self.pool)?);
        self.paused = false;
        Ok(())
    }

    pub fn prepare(&mut self, track: Track) -> Result<()> {
        if self.current.is_none() {
            return Ok(());
        }
        if self.prepared.as_ref().is_some_and(|deck| {
            deck.track.serial == track.serial
                && deck.track.source == track.source
                && deck.track.start == track.start
        }) {
            return Ok(());
        }
        self.clear_next();
        self.prepared = Some(Deck::queued(
            track,
            &self.config,
            self.rate,
            &mut self.pool,
        )?);
        self.plan();
        Ok(())
    }
    pub fn prepare_after(&mut self, predecessor: u64, track: Track) -> Result<()> {
        // The metadata lookup can complete just after the first handoff.
        if self.serial() == predecessor && self.prepared.is_none() {
            return self.prepare(track);
        }
        if self
            .prepared
            .as_ref()
            .is_none_or(|d| d.track.serial != predecessor)
        {
            return Ok(());
        }
        self.following = None;
        self.following = Some(Deck::queued(
            track,
            &self.config,
            self.rate,
            &mut self.pool,
        )?);
        Ok(())
    }
    pub fn advance(&mut self, from: u64, to: u64) -> bool {
        if self.serial() != from
            || self.paused
            || self.preview.is_some()
            || self.timer.track()
            || !self
                .prepared
                .as_ref()
                .is_some_and(|deck| deck.track.serial == to && deck.status == State::Ready)
        {
            return false;
        }
        self.timer.changed_position();
        self.processor = Processor::new(self.rate, &self.config.eq);
        self.handover(0);
        true
    }
    pub fn clear_next(&mut self) {
        self.prepared = None;
        self.following = None;
        self.overlap = 0.;
    }
    pub fn clear_following(&mut self) {
        self.following = None;
    }
    pub fn pause(&mut self) {
        self.stop_preview();
        self.paused = true;
    }
    fn pause_and_end_fade(&mut self) {
        self.pause();
        self.fading = None;
    }
    pub fn resume(&mut self) {
        self.stop_preview();
        if self
            .current
            .as_ref()
            .is_some_and(|deck| deck.status == State::End)
        {
            let start = self
                .current
                .as_ref()
                .map_or(0., |deck| self.config.window(&deck.track).0);
            self.seek(start);
        }
        if self.current.is_some() {
            self.paused = false;
        }
    }

    pub fn stop(&mut self) {
        self.current = None;
        self.clear_next();
        self.pause_and_end_fade();
        self.timer = Timer::default();
        self.analyzer.follow(None, &self.config);
        self.reclock = None;
        self.reference = Calibration::default();
        self.processor = Processor::new(self.rate, &self.config.eq);
    }

    pub fn seek(&mut self, seconds: f64) {
        self.stop_preview();
        if let Some(deck) = &mut self.current {
            self.fading = None;
            let position = if deck.track.duration > 0. {
                seconds.min((deck.track.duration - 1. / self.rate as f64).max(0.))
            } else {
                seconds
            };
            deck.restart(position, self.rate, &self.config, &mut self.pool);
            self.timer.changed_position();
            self.processor = Processor::new(self.rate, &self.config.eq);
        }
    }

    fn plan(&mut self) {
        self.overlap = match (&self.current, &self.prepared) {
            (Some(current), Some(next)) => {
                self.config.transition_seconds(&current.track, &next.track)
            }
            _ => 0.,
        };
    }

    fn measurement(&mut self) {
        let Some((serial, measurement)) = self.analyzer.poll() else {
            return;
        };
        let Some(deck) = self.current.as_mut().filter(|d| d.track.serial == serial) else {
            return;
        };
        if !deck.track.meta.is_object() {
            deck.track.meta = serde_json::Value::Object(Default::default());
        }
        deck.track.meta["analysis"] = measurement.clone();
        deck.configure(&self.config);
        self.events.push(Event::Analysed {
            serial,
            measurement,
        });
        let start = self.config.window(&deck.track).0;
        if deck.elapsed() < start && deck.status != State::End {
            self.seek(start);
        }
        self.plan();
    }

    /// Control-rate work, outside the per-sample processing path.
    pub fn tick(&mut self, now: Instant) {
        if self.reclock.is_some_and(|t| t <= now) {
            self.restart_decks(0);
        }
        if self.timer.deadline().is_some_and(|t| t <= now) {
            self.elapsed_timer();
        }
        if self.preview.is_some() {
            return;
        }
        self.measurement();
        let analyse = self
            .current
            .as_ref()
            .filter(|d| d.started && d.status != State::End)
            .map(|d| &d.track);
        self.analyzer.follow(analyse, &self.config);
        if !self.running() {
            return;
        }
        let mut replan = false;
        for slot in [&mut self.current, &mut self.prepared, &mut self.following] {
            let Some(deck) = slot else {
                continue;
            };
            deck.retry(&self.config, &mut self.pool, now);
            let beginning = deck.info.rate == 0;
            let status = deck.poll(&self.config);
            replan |= beginning && deck.info.rate > 0;
            if let State::Failed(err) = status
                && !deck.failure(err, &mut self.events)
            {
                *slot = None;
                replan = true;
            }
        }
        if self.current.is_none() {
            self.pause_and_end_fade();
            self.clear_next();
        } else if self.prepared.is_none() {
            // A broken first entry must not silently skip a queue position.
            self.following = None;
        }
        if replan {
            self.plan();
        }
    }

    fn elapsed_timer(&mut self) {
        self.sleep(Sleep::Off);
        self.pause_and_end_fade();
        self.clear_next();
        self.events.push(Event::SleepElapsed {
            serial: self.serial(),
        });
    }

    fn handover(&mut self, frames: u64) {
        let Some(mut next) = self.prepared.take() else {
            return;
        };
        next.activate();
        let to = next.track.serial;
        if let Some(old) = self.current.replace(next) {
            self.events.push(Event::Transition {
                from: old.track.serial,
                to,
            });
            self.fading = (frames > 0).then_some(Fade {
                deck: old,
                frames,
                consumed: 0,
                equal_power: self.config.equal_power,
            });
        }
        self.prepared = self.following.take();
        self.plan();
    }

    fn music(&mut self) -> Option<Frame> {
        if let Some(preview) = &mut self.preview {
            match preview.sample(&self.config, &mut self.events) {
                Ok(frame) => return frame,
                Err(State::Failed(error)) => self.preview_failed(error),
                Err(_) => self.stop_preview(),
            }
        }
        if self.paused {
            return None;
        }
        let deck = self.current.as_mut()?;
        let state = deck.poll(&self.config);
        match state {
            State::End if self.timer.track() => {
                self.elapsed_timer();
                return None;
            }
            State::End if self.prepared.is_none() => {
                let serial = deck.track.serial;
                if deck.track.duration == 0. {
                    deck.track.duration = deck.elapsed();
                }
                self.pause_and_end_fade();
                self.events.push(Event::Ended { serial });
                return None;
            }
            State::End => {
                if self.prepared.as_mut()?.poll(&self.config) != State::Ready {
                    return None;
                }
                self.handover(0);
            }
            State::Ready => {
                if self.overlap > 0.
                    && !self.timer.track()
                    && let Some(left) = deck.remaining().filter(|s| *s <= self.overlap)
                    && self
                        .prepared
                        .as_mut()
                        .is_some_and(|d| d.poll(&self.config) == State::Ready)
                {
                    self.handover((left * self.rate as f64).round() as u64);
                }
            }
            State::Failed(_) | State::Waiting => return None,
        }
        let current = self.current.as_mut()?;
        let mut frame = current.take()?;
        if !current.started {
            current.started = true;
            self.events.push(Event::Started {
                serial: current.track.serial,
            });
        }
        if let Some(fade) = &mut self.fading {
            if fade.deck.poll(&self.config) == State::Ready
                && let Some(old) = fade.deck.take()
            {
                let at = fade.consumed as f32 / fade.frames as f32;
                frame = crossfade(old, frame, at, fade.equal_power);
                fade.consumed += 1;
            } else {
                fade.consumed = fade.frames;
            }
            if fade.consumed >= fade.frames {
                self.fading = None;
            }
        }
        let s = self.processor.sample(frame);
        self.meters.push(s);
        Some(s)
    }

    /// Produce no synthetic silence while waiting on a slow source. Absence of
    /// media must not advance elapsed time, fade position or the queue.
    pub fn render(&mut self, frames: &mut [Frame], at: Instant) -> usize {
        let deadline = self
            .timer
            .deadline()
            .map(|t| t.saturating_duration_since(at).as_secs_f64());
        for (i, pair) in frames.iter_mut().enumerate() {
            let remaining = if self.timer.track() {
                self.current.as_ref().and_then(Deck::remaining)
            } else {
                deadline.map(|s| s - i as f64 / self.rate as f64)
            };
            if self.timer.deadline().is_some() && remaining.is_some_and(|s| s <= 0.) {
                self.elapsed_timer();
                return i;
            }
            let music = self.music();
            let tone = self.reference.sample();
            if music.is_none() && tone.is_none() {
                return i;
            }
            self.timer
                .step(remaining, self.config.sleep_fade, self.rate);
            self.volume += (self.target_volume - self.volume) * self.smooth;
            if (self.volume - self.target_volume).abs() < 0.00001 {
                self.volume = self.target_volume;
            }
            let gain = self.volume * self.timer.gain;
            let song = music.unwrap_or([0.; 2]);
            let tone = tone.unwrap_or([0.; 2]);
            *pair = [song[0] + tone[0], song[1] + tone[1]].map(|v| (v * gain).clamp(-1., 1.));
        }
        frames.len()
    }

    pub fn snapshot(&mut self, buffered: usize) -> Snapshot {
        let deck = self.current.as_ref();
        let active = deck.is_some_and(|d| d.started && d.status == State::Ready) && self.running();
        let (peak, spectrum) = self.meters.read(active);
        let info = deck.map(|d| d.info).unwrap_or_default();
        let speed = deck.map_or(self.config.speed, |d| d.speed);
        let (ready, pressure) = deck.map_or((false, false), Deck::reserve);
        Snapshot {
            preview: self.preview.as_ref().map(|p| p.snapshot(buffered)),
            serial: self.serial(),
            playing: active,
            loading: self.running() && !active,
            elapsed: deck.map_or(0., |d| {
                d.position(if self.preview.is_some() { 0 } else { buffered })
            }),
            duration: deck.map_or(0., |d| d.track.duration),
            peak,
            spectrum,
            diagnostics: Diagnostics {
                rate: self.rate,
                source_rate: info.rate,
                source_channels: info.channels,
                bits: info.bits,
                codec: info.codec,
                rate_factor: speed.tempo,
                playback_end: deck.map_or(0., |d| d.end),
                level: deck.map_or("off", |d| d.normalizer.source),
                gain: deck.map_or(1., |d| d.normalizer.gain),
                preamp: self.processor.preamp(),
                filters: self.processor.filters(),
                volume: self.target_volume,
                sleep: self.timer.gain,
                pitch: speed.semitones,
                buffered_ms: (1000 * buffered).div_ceil(self.rate as usize) as u32,
                read_ahead_ms: deck.map_or(0, Deck::buffered_ms),
                preload_ready: ready && self.prepared.as_ref().is_none_or(|d| d.reserve().0),
                preload_pressure: pressure,
                prepared_count: [&self.prepared, &self.following]
                    .iter()
                    .take_while(|slot| slot.as_ref().is_some_and(|d| d.status == State::Ready))
                    .count() as u8,
                ..Diagnostics::default()
            },
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Source, stream::Stream};
    use serde_json::json;

    const RATE: u32 = 8000;
    fn deck(m: &Mixer, serial: u64, group: u64, n: usize, value: Frame) -> Deck {
        let mut track = Track::new(serial, Source::File("fixture".into()));
        track.duration = n as f64 / RATE as f64;
        track.meta = json!({"id":serial,"albumId":group});
        Deck::with_stream(
            track,
            Stream::fixture(vec![value; n], RATE),
            0.,
            &m.config,
            RATE,
        )
    }

    fn session(n1: usize, n2: usize, same: bool) -> Mixer {
        let mut mixer = Mixer::new(RATE);
        mixer.set_volume(1.);
        mixer.configure(Config::from_json(
            &json!({"fade":1.0,"gapless":true,"fadeCurve":"equalPower"}),
            &json!({"limiter":false}),
        ));
        mixer.current = Some(deck(&mixer, 1, 1, n1, [0.25, 0.]));
        mixer.prepared = Some(deck(&mixer, 2, if same { 1 } else { 2 }, n2, [0., 0.25]));
        mixer.paused = false;
        mixer.plan();
        mixer.tick(Instant::now());
        mixer
    }

    #[test]
    fn exact_album_handoff_has_no_inserted_or_lost_frame() {
        let mut mixer = session(71_003, 13_337, true);
        let mut data = vec![[0.; 2]; 100_000];
        let count = mixer.render(&mut data, Instant::now());
        assert_eq!(count, 84_340);
        assert!(data[..71_003].iter().all(|pair| pair == &[0.25, 0.]));
        assert!(data[71_003..count].iter().all(|pair| pair == &[0., 0.25]));
        assert!(matches!(
            mixer.events.as_slice(),
            [
                Event::Started { serial: 1 },
                Event::Transition { from: 1, to: 2 },
                Event::Started { serial: 2 },
                Event::Ended { serial: 2 }
            ]
        ));
    }

    #[test]
    fn zero_buffer_duration_means_the_output_ring_is_empty() {
        let mut mixer = Mixer::new(48000);
        for (samples, expected) in [(0, 0), (1, 1), (47, 1), (48, 1), (49, 2)] {
            assert_eq!(mixer.snapshot(samples).diagnostics.buffered_ms, expected);
        }
    }

    #[test]
    fn empty_preload_cannot_hold_an_ended_track_open_forever() {
        let mut mixer = session(811, 0, true);
        let mut data = [[0.; 2]; 900];
        let count = mixer.render(&mut data, Instant::now());
        assert_eq!(count, 811);
        mixer.tick(Instant::now());
        assert_eq!(mixer.render(&mut data, Instant::now()), 0);
        assert!(mixer.paused);
        assert!(mixer.prepared.is_none());
        assert_eq!(
            mixer
                .events
                .iter()
                .filter(|e| matches!(e, Event::Ended { serial: 1 }))
                .count(),
            1
        );
        assert_eq!(
            mixer
                .events
                .iter()
                .filter(|e| matches!(
                    e,
                    Event::Failed {
                        serial: 2,
                        error: AudioError::Corrupt
                    }
                ))
                .count(),
            1
        );
    }

    #[test]
    fn the_first_sample_on_a_changed_device_is_already_guarded() {
        let mut mixer = session(9000, 9000, true);
        let mut block = [[0.; 2]; 64];
        mixer.protect_output(false);
        assert_eq!(mixer.render(&mut block, Instant::now()), block.len());
        assert!(block.iter().all(|s| s[0] == 0.0625));
        mixer.set_volume(0.);
        mixer.protect_output(false);
        mixer.render(&mut block, Instant::now());
        assert!(block.iter().all(|s| s == &[0.; 2]));
        mixer.protect_output(true);
        assert_eq!(mixer.render(&mut block, Instant::now()), 0);
    }
    #[test]
    fn equal_power_fade_is_frame_synchronous() {
        let mut mixer = session(80_000, 80_000, false);
        let mut data = vec![[0.; 2]; 160_000];
        let count = mixer.render(&mut data, Instant::now());
        assert_eq!(count, 152_000);
        assert_eq!(data[71_999], [0.25, 0.]);
        assert_eq!(data[80_000], [0., 0.25]);
        for [l, r] in &data[72_000..80_000] {
            assert!((l.hypot(*r) - 0.25).abs() < 0.00001);
        }
        assert!((data[76_000][0] - data[76_000][1]).abs() < 0.00001);

        let mut interrupted = session(80_000, 80_000, false);
        let mut resumed = vec![[0.; 2]; count];
        let at = 76_000;
        assert_eq!(interrupted.render(&mut resumed[..at], Instant::now()), at);
        interrupted.pause();
        assert_eq!(interrupted.render(&mut resumed[at..], Instant::now()), 0);
        interrupted.resume();
        assert_eq!(
            interrupted.render(&mut resumed[at..], Instant::now()),
            count - at
        );
        assert_eq!(resumed[at], data[at]);
        assert_eq!(resumed, data[..count]);
    }

    #[test]
    fn changing_album_edges_reopens_only_preloads_with_a_new_start() {
        use crate::pcm::{File, wav};
        let first = File::new(wav(RATE, 1, 1024));
        let mut bytes = wav(RATE, 1, RATE as usize * 4);
        let marker = 44 + 2 * RATE as usize * 2;
        bytes[44..marker].fill(0);
        bytes[marker..marker + 2].copy_from_slice(&16384_i16.to_le_bytes());
        let second = File::new(bytes);
        let config = |keep| {
            Config::from_json(
                &json!({"gapless":true,"skipSilence":true,"keepAlbumEdges":keep}),
                &json!({"limiter":false}),
            )
        };
        let wait_ready = |m: &mut Mixer| {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                m.tick(Instant::now());
                if m.current.as_ref().unwrap().status == State::Ready
                    && m.snapshot(0).diagnostics.prepared_count == 2
                {
                    break;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        for keep in [true, false] {
            let mut mixer = Mixer::new(RATE);
            mixer.set_volume(1.);
            let edges = |enabled: bool| if enabled { json!(["id:7"]) } else { json!([]) };
            mixer.configure(config(edges(!keep)));
            let mut current = Track::new(1, Source::File(first.0.clone()));
            current.meta = json!({"albumId":7,"analysis":{}});
            mixer.play(current).unwrap();
            let mut next = Track::new(2, Source::File(second.0.clone()));
            next.duration = 4.;
            next.meta = json!({"albumId":7,"analysis":{"first":2.}});
            mixer.prepare(next).unwrap();
            mixer
                .prepare_after(2, Track::new(3, Source::File(first.0.clone())))
                .unwrap();
            wait_ready(&mut mixer);
            assert_eq!(mixer.render(&mut [[0.; 2]; 24], Instant::now()), 24);
            let position = mixer.snapshot(0).elapsed;
            mixer.configure(config(edges(keep)));
            assert_eq!(mixer.snapshot(0).elapsed, position);
            assert_eq!(mixer.current.as_ref().unwrap().status, State::Ready);
            assert_eq!(mixer.following.as_ref().unwrap().status, State::Ready);
            wait_ready(&mut mixer);
            let mut frames = [[0.; 2]; 1001];
            assert_eq!(mixer.render(&mut frames, Instant::now()), frames.len());
            assert_eq!(mixer.serial(), 2);
            assert_eq!(frames[1000], [if keep { 0. } else { 0.5 }; 2]);
        }
    }
    #[test]
    fn trimmed_handoff_keeps_independent_album_and_track_gain_during_fade() {
        let mut m = Mixer::new(RATE);
        m.set_volume(1.);
        m.configure(Config::from_json(
            &json!({"fade":1.0,"fadeCurve":"equalPower","skipSilence":true,
                "normalize":true,"replayGain":"album"}),
            &json!({"limiter":false}),
        ));
        let source = |serial, sample, meta| {
            let mut track = Track::new(serial, Source::File("fixture".into()));
            track.duration = 10.;
            track.meta = meta;
            Deck::with_stream(
                track,
                Stream::fixture(vec![sample; 80_000], RATE),
                0.,
                &m.config,
                RATE,
            )
        };
        m.current = Some(source(
            1,
            [0.25, 0.],
            json!({
                "id":1,"albumId":4,"analysis":{"last":9.0},
                "replayGain":{"album":{"db":-6.0},"track":{"db":5.0}}
            }),
        ));
        m.prepared = Some(source(
            2,
            [0., 0.25],
            json!({
                "id":2,"albumId":5,"analysis":{},"replayGain":{"track":{"db":6.0}}
            }),
        ));
        m.paused = false;
        m.tick(Instant::now());
        m.plan();
        let before = m.snapshot(0);
        assert_eq!(before.diagnostics.playback_end, 9.);
        assert_eq!(before.diagnostics.level, "album");
        let mut data = vec![[0.; 2]; 145_000];
        let count = m.render(&mut data, Instant::now());
        assert_eq!(count, 144_000);
        let a = 0.25 * 10_f32.powf(-6. / 20.);
        let b = 0.25 * 10_f32.powf(6. / 20.);
        assert!((data[63_999][0] - a).abs() < 0.00001);
        assert!((data[68_000][0] - a * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.00001);
        assert!((data[68_000][1] - b * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.00001);
        assert!((data[72_000][1] - b).abs() < 0.00001);
        assert_eq!(m.snapshot(0).diagnostics.level, "track");
    }

    #[test]
    fn cancelling_preload_before_overlap_preserves_the_original_tail_and_end() {
        let mut m = session(80_000, 80_000, false);
        let mut data = vec![[0.; 2]; 90_000];
        let at = 71_999;
        assert_eq!(m.render(&mut data[..at], Instant::now()), at);
        m.clear_next();
        assert_eq!(m.render(&mut data[at..], Instant::now()), 80_000 - at);
        assert!(data[..80_000].iter().all(|pair| pair == &[0.25, 0.]));
        assert!(matches!(
            m.events.as_slice(),
            [Event::Started { serial: 1 }, Event::Ended { serial: 1 }]
        ));
    }

    #[test]
    fn track_sleep_fades_before_prepared_entry() {
        let mut mixer = session(80_000, 80_000, false);
        mixer.sleep(Sleep::EndOfTrack);
        let mut data = vec![[0.; 2]; 100_000];
        let count = mixer.render(&mut data, Instant::now());
        assert_eq!(count, 80_000);
        assert!(data[..count].iter().all(|s| s[1] == 0.));
        assert_eq!(data[0][0], 0.25);
        assert!(data[79_999][0] < 0.0001);
        assert!(data[40_000..count].windows(2).all(|p| p[0][0] >= p[1][0]));
        assert!(matches!(
            mixer.events.last(),
            Some(Event::SleepElapsed { serial: 1 })
        ));
        assert!(mixer.paused);
    }
}
