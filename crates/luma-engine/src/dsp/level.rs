use super::{Frame, smoothing};
use crate::config::Level;
use serde_json::Value;

fn correction(mode: Level, meta: &Value) -> Option<(&'static str, f32)> {
    match mode {
        Level::Off => Some(("off", 1.)),
        Level::Adaptive => None,
        Level::Loudness(target) => {
            let info = &meta["analysis"];
            let lufs = info["lufs"].as_f64()?;
            let sample = info["samplePeak"].as_f64()?;
            let peak = info["interPeak"].as_f64()?;
            if sample <= 0. || peak < sample {
                return None;
            }
            let gain = 10_f64.powf((target - lufs).min(6.) / 20.);
            Some(("lufs", gain.min(10_f64.powf(-1. / 20.) / peak) as f32))
        }
        Level::Track | Level::Album => {
            let order: &[&str] = if mode == Level::Album {
                &["album", "track"]
            } else {
                &["track"]
            };
            order.iter().find_map(|&source| {
                let tag = &meta["replayGain"][source];
                let db = tag["db"].as_f64().filter(|v| v.abs() <= 60.)?;
                let peak = tag["peak"].as_f64().filter(|v| *v > 0.).unwrap_or(0.);
                Some((source, 10_f64.powf(db.min(6.) / 20.).min(1. / peak) as f32))
            })
        }
    }
}

/// One normalizer per deck. Track, album and measured LUFS never stack with
/// the adaptive meter. A silent interval cannot increase the measured gain.
pub(crate) struct Normalizer {
    rate: u32,
    pub source: &'static str,
    pub gain: f32,
    target: f32,
    factor: f32,
    frames: u32,
    energy: f64,
    peak: f32,
    avg: f32,
    ceiling: f32,
}
impl Normalizer {
    pub fn new(mode: Level, meta: &Value, rate: u32) -> Self {
        let (source, gain) = correction(mode, meta).unwrap_or(("adaptive", 1.));
        Self {
            rate,
            source,
            gain,
            target: gain,
            factor: 0.,
            frames: 0,
            energy: 0.,
            peak: 0.,
            avg: 0.,
            ceiling: 0.,
        }
    }
    pub fn configure(&mut self, mode: Level, meta: &Value) {
        let (source, gain) = correction(mode, meta).unwrap_or(("adaptive", 1.));
        if source == self.source && (source == "adaptive" || gain == self.target) {
            return;
        }
        let previous = self.gain;
        *self = Self::new(mode, meta, self.rate);
        self.gain = previous;
        self.factor = smoothing(self.rate, 0.1);
    }
    pub fn sample(&mut self, s: Frame) -> Frame {
        if self.source == "adaptive" {
            self.frames += 1;
            self.energy += (s[0] * s[0] + s[1] * s[1]) as f64;
            self.peak = self.peak.max(s[0].abs()).max(s[1].abs());
            if self.frames >= self.rate * 16 / 100 {
                let power = (self.energy / (2. * self.frames as f64)) as f32;
                if power >= 0.000025 {
                    self.avg = if self.avg == 0. {
                        power
                    } else {
                        self.avg * 0.96 + power * 0.04
                    };
                    self.ceiling = self.peak.max(self.ceiling * 0.985);
                    self.target = 2_f32.min(0.88 / self.ceiling).min(0.126 / self.avg.sqrt());
                    self.factor =
                        smoothing(self.rate, if self.target < self.gain { 0.09 } else { 0.65 });
                }
                self.frames = 0;
                self.energy = 0.;
                self.peak = 0.;
            }
        }
        self.gain += (self.target - self.gain) * self.factor;
        [s[0] * self.gain, s[1] * self.gain]
    }
}

#[derive(Clone, Copy)]
pub(super) struct Compressor {
    threshold: f32,
    knee: f32,
    slope: f32,
    attack: f32,
    release: f32,
    gain: f32,
    makeup: f32,
    floor: f32,
}

impl Compressor {
    pub fn new(
        rate: u32,
        threshold: f32,
        knee: f32,
        ratio: f32,
        attack: f32,
        release: f32,
        makeup: f32,
    ) -> Self {
        Self {
            threshold,
            knee,
            slope: 1. / ratio - 1.,
            attack: smoothing(rate, attack),
            release: smoothing(rate, release),
            gain: 1.,
            makeup,
            floor: 10_f32.powf((threshold - knee * 0.5) / 20.),
        }
    }
    pub fn apply(&mut self, s: Frame) -> Frame {
        let peak = s[0].abs().max(s[1].abs());
        let target = if peak <= self.floor {
            1.
        } else {
            let x = 20. * peak.log10() - self.threshold;
            let db = if x >= self.knee * 0.5 {
                x
            } else {
                (x + 0.5 * self.knee).powi(2) / (2. * self.knee)
            };
            10_f32.powf(self.slope * db / 20.)
        };
        self.gain += (target - self.gain)
            * if target < self.gain {
                self.attack
            } else {
                self.release
            };
        let factor = self.gain * self.makeup;
        [s[0] * factor, s[1] * factor]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_one_source_and_safe_fallback() {
        let meta = json!({"replayGain":{"track":{"db":6,"peak":0.8},"album":{"db":-6}},
            "analysis":{"samplePeak":0.7,"interPeak":0.9,"lufs":-22}});
        assert_eq!(correction(Level::Track, &meta), Some(("track", 1.25)));
        let (name, gain) = correction(Level::Album, &meta).unwrap();
        assert_eq!(name, "album");
        assert!((gain - 0.501187).abs() < 0.00001);
        let (name, gain) = correction(Level::Loudness(-16.), &meta).unwrap();
        assert_eq!(name, "lufs");
        assert!((gain - 0.99028).abs() < 0.0001);
        assert!(correction(Level::Track, &json!({"replayGain":{"track":{"db":62}}})).is_none());
        assert!(
            correction(
                Level::Loudness(-16.),
                &json!({"analysis":{"samplePeak":1,"interPeak":0.5,"lufs":-15}})
            )
            .is_none()
        );
        assert_eq!(
            correction(Level::Album, &json!({"replayGain":{"track":{"db":0}}})),
            Some(("track", 1.))
        );
    }
    #[test]
    fn antiphase_and_silent_gap() {
        let mut n = Normalizer::new(Level::Adaptive, &Value::Null, 48000);
        for _ in 0..48000 {
            n.sample([0.3, -0.3]);
        }
        assert!((n.gain - 0.42).abs() < 0.001);
        let target = n.target;
        for _ in 0..48000 {
            n.sample([0.; 2]);
        }
        assert!(n.target <= target + 0.01);
    }
}
