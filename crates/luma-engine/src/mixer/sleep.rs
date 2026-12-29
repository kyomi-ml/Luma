use super::Sleep;
use std::time::{Duration, Instant};

#[derive(Default)]
enum Stop {
    #[default]
    Never,
    Deadline(Instant),
    Track,
}

pub(super) struct Timer {
    stop: Stop,
    window: Option<(f64, f32)>,
    pub gain: f32,
}
impl Default for Timer {
    fn default() -> Self {
        Self {
            stop: Stop::Never,
            window: None,
            gain: 1.,
        }
    }
}

impl Timer {
    pub fn set(&mut self, sleep: Sleep, now: Instant) {
        self.stop = match sleep {
            Sleep::Off => Stop::Never,
            Sleep::After(duration) => {
                Stop::Deadline(now + duration.min(Duration::from_secs(31_536_000)))
            }
            Sleep::EndOfTrack => Stop::Track,
        };
        self.window = None;
    }

    pub fn changed_position(&mut self) {
        if self.track() {
            self.window = None;
        }
    }
    pub fn track(&self) -> bool {
        matches!(self.stop, Stop::Track)
    }
    pub fn deadline(&self) -> Option<Instant> {
        if let Stop::Deadline(deadline) = self.stop {
            Some(deadline)
        } else {
            None
        }
    }

    pub fn step(&mut self, left: Option<f64>, fade: f64, rate: u32) {
        if let Some(t) = left.filter(|t| *t <= fade && fade > 0.) {
            let (start, gain) = *self.window.get_or_insert((t.max(0.005), self.gain));
            self.gain = gain * ((t / start).clamp(0., 1.) as f32);
        } else {
            self.gain = (self.gain + 1. / (rate as f32 * 0.15)).min(1.);
            self.window = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_timers_fade_from_the_current_level_and_cancel_smoothly() {
        let mut timer = Timer::default();
        timer.set(Sleep::EndOfTrack, Instant::now());
        timer.step(Some(2.), 5., 48000);
        assert_eq!(timer.gain, 1.);
        timer.step(Some(1.), 5., 48000);
        assert_eq!(timer.gain, 0.5);
        timer.set(Sleep::Off, Instant::now());
        timer.step(None, 5., 48000);
        assert!((0.5..0.501).contains(&timer.gain));
        for _ in 0..7300 {
            timer.step(None, 5., 48000);
        }
        assert_eq!(timer.gain, 1.);
    }
}
