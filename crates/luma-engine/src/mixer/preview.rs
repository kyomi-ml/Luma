//! A temporary deck uses the existing output stream. The ordinary deck,
//! prepared successor and the user's pause flag are left intact.
use super::{AudioError, Config, Deck, Event, Frame, Mixer, Processor, Result, State, Track};
use crate::Preview;

pub(super) struct PreviewDeck {
    deck: Deck,
    processor: Processor,
    start: f64,
    length: f64,
}
impl PreviewDeck {
    pub fn configure(&mut self, config: &Config) {
        self.deck.configure(config);
        self.processor.configure(&config.eq);
    }
    fn duration(&self) -> f64 {
        if self.deck.end > self.start {
            self.length.min(self.deck.end - self.start)
        } else {
            self.length
        }
    }
    pub fn snapshot(&self, buffered: usize) -> Preview {
        let playing = self.deck.started && self.deck.status == State::Ready;
        Preview {
            serial: self.deck.track.serial,
            duration: self.duration(),
            elapsed: (self.deck.position(buffered) - self.start).max(0.),
            playing,
            loading: !playing,
        }
    }
    pub fn sample(
        &mut self,
        config: &Config,
        events: &mut Vec<Event>,
    ) -> std::result::Result<Option<Frame>, State> {
        match self.deck.poll(config) {
            State::Waiting => return Ok(None),
            State::Ready => {}
            other => return Err(other),
        }
        let at = self.deck.elapsed() - self.start;
        let left = self.duration() - at;
        if left <= 0.5 * self.deck.speed.tempo / self.deck.sample_rate() as f64 {
            return Err(State::End);
        }
        if !self.deck.started {
            self.deck.started = true;
            events.push(Event::PreviewStarted {
                serial: self.deck.track.serial,
            });
        }
        let gain = (at / 0.008).min(left / 0.07).clamp(0., 1.) as f32;
        Ok(self
            .deck
            .take()
            .map(|sample| self.processor.sample(sample).map(|v| v * gain)))
    }
}

impl Mixer {
    pub fn preview(&mut self, track: Track, seconds: f64) -> Result<()> {
        self.stop_preview();
        let deck = Deck::new(track, &self.config, self.rate, &mut self.pool)?;
        self.preview = Some(PreviewDeck {
            start: deck.elapsed(),
            deck,
            length: seconds,
            processor: Processor::new(self.rate, &self.config.eq),
        });
        Ok(())
    }
    pub fn stop_preview(&mut self) {
        if let Some(preview) = self.preview.take() {
            self.events.push(Event::PreviewEnded {
                serial: preview.deck.track.serial,
            });
        }
    }
    pub fn preview_failed(&mut self, error: AudioError) {
        if let Some(preview) = self.preview.take() {
            self.events.push(Event::PreviewFailed {
                serial: preview.deck.track.serial,
                error,
            });
        }
    }
}
