//! An explicitly requested reference for the headphone equalizer.
//! The one-second tone does not need a file, decoder, network or media clock.
use super::Frame;

#[derive(Default)]
pub(crate) struct Calibration {
    frequency: u32,
    rate: u32,
    frame: u32,
}

impl Calibration {
    pub fn start(&mut self, hz: Option<u32>, rate: u32) {
        *self = Self::default();
        if let Some(frequency) = hz.filter(|f| *f > 0 && *f < rate / 2) {
            self.frequency = frequency;
            self.rate = rate;
        }
    }

    pub fn active(&self) -> bool {
        self.frame < self.rate
    }

    pub fn sample(&mut self) -> Option<Frame> {
        if !self.active() {
            return None;
        }
        let edge = (self.rate / 80).max(1);
        let ramp = self.frame.min(self.rate - 1 - self.frame).min(edge) as f32 / edge as f32;
        let phase = (self.frame as f64 * self.frequency as f64 / self.rate as f64).fract();
        self.frame += 1;
        Some([(phase * std::f64::consts::TAU).sin() as f32 * 0.06 * ramp; 2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_is_explicit_bounded_and_stops_after_a_second() {
        let mut signal = Calibration::default();
        assert_eq!(signal.sample(), None);
        for hz in [125, 500, 2000, 8000] {
            signal.start(Some(hz), 48000);
            let mut peak = 0f32;
            for i in 0..48000 {
                let frame = signal.sample().unwrap();
                if i == 0 || i == 47999 {
                    assert_eq!(frame, [0.; 2]);
                }
                assert_eq!(frame[0], frame[1]);
                peak = peak.max(frame[0].abs());
            }
            assert!((0.05..=0.06).contains(&peak));
            assert_eq!(signal.sample(), None);
        }
    }
    #[test]
    fn cancel_and_nyquist_are_silent() {
        let mut t = Calibration::default();
        t.start(Some(8000), 16000);
        assert!(!t.active());
        t.start(Some(2000), 44100);
        assert!(t.active());
        t.start(None, 44100);
        assert!(!t.active());
    }
}
