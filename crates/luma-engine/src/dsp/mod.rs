//! Stereo signal path shared by real and virtual outputs.
mod effect;
mod filter;
mod level;
mod meter;

use super::{Frame, config::Equalizer};
use effect::Space;
pub(crate) use filter::Filter;
use filter::Tone;
use level::Compressor;
pub(crate) use level::Normalizer;
pub(crate) use meter::Meters;

pub(crate) fn smoothing(rate: u32, seconds: f32) -> f32 {
    -(-1. / (rate as f32 * seconds)).exp_m1()
}

pub(crate) fn crossfade(a: Frame, b: Frame, position: f32, equal_power: bool) -> Frame {
    let (to, from) = if equal_power {
        (position * std::f32::consts::FRAC_PI_2).sin_cos()
    } else {
        (position, 1. - position)
    };
    [a[0] * from + b[0] * to, a[1] * from + b[1] * to]
}

/// Maintain two processors only during a short, interruptible change so
/// existing delay/reverb tails survive edits to unrelated EQ and balance.
struct Stage<T> {
    current: T,
    previous: Option<T>,
    factor: f32,
    increment: f32,
}
impl<T> Stage<T> {
    fn new(rate: u32, value: T) -> Self {
        Self {
            current: value,
            previous: None,
            factor: 1.,
            increment: 1. / (0.012 * rate as f32),
        }
    }
    fn switch(&mut self, new: T) {
        self.previous = Some(std::mem::replace(&mut self.current, new));
        self.factor = 0.;
    }
    #[inline]
    fn sample(&mut self, frame: Frame, apply: fn(&mut T, Frame) -> Frame) -> Frame {
        let now = apply(&mut self.current, frame);
        let Some(old) = self.previous.as_mut() else {
            return now;
        };
        let before = apply(old, frame);
        self.factor = (self.factor + self.increment).min(1.);
        if self.factor >= 1. {
            self.previous = None;
        }
        crossfade(before, now, self.factor, false)
    }
}

pub(crate) struct Processor {
    rate: u32,
    settings: Equalizer,
    tone: Stage<Tone>,
    effect: Stage<Space>,
    matrix: [f32; 4],
    limiter: Compressor,
    limiter_mix: f32,
    smooth: f32,
}

impl Processor {
    pub fn new(rate: u32, eq: &Equalizer) -> Self {
        Self {
            rate,
            settings: eq.clone(),
            tone: Stage::new(rate, Tone::new(rate, eq)),
            effect: Stage::new(rate, Space::new(rate, eq)),
            matrix: eq.matrix,
            limiter: Compressor::new(rate, -2., 1., 20., 0.003, 0.15, 1.),
            limiter_mix: f32::from(eq.limiter),
            smooth: smoothing(rate, 0.015),
        }
    }

    pub fn configure(&mut self, eq: &Equalizer) {
        let prev = &self.settings;
        if prev == eq {
            return;
        }
        if prev.graphic != eq.graphic
            || prev.peq != eq.peq
            || prev.profile != eq.profile
            || prev.profile_db != eq.profile_db
            || prev.bass != eq.bass
            || prev.level != eq.level
            || prev.treble != eq.treble
            || prev.preamp != eq.preamp
        {
            self.tone
                .switch(self.tone.current.edit(self.rate, prev, eq));
        }
        if prev.effect != eq.effect
            || prev.orbit != eq.orbit
            || prev.room != eq.room
            || prev.treble != eq.treble
        {
            self.effect.switch(Space::new(self.rate, eq));
        }
        self.settings = eq.clone();
    }

    pub fn preamp(&self) -> f32 {
        self.tone.current.preamp
    }
    pub fn filters(&self) -> usize {
        self.tone.current.filters
    }

    #[inline]
    pub fn sample(&mut self, input: Frame) -> Frame {
        let s = self.tone.sample(input, Tone::sample);
        let fx = &mut self.effect.current;
        fx.wet += (self.settings.wet - fx.wet) * self.smooth;
        fx.lofi += (self.settings.lofi - fx.lofi) * self.smooth;
        let s = self.effect.sample(s, Space::sample);
        for (v, target) in self.matrix.iter_mut().zip(self.settings.matrix) {
            *v += (target - *v) * self.smooth;
        }
        let [a, b, c, d] = self.matrix;
        let s = [a * s[0] + b * s[1], c * s[0] + d * s[1]];
        self.limiter_mix += (f32::from(self.settings.limiter) - self.limiter_mix) * self.smooth;
        let out = if self.limiter_mix > 0.00001 {
            let compressed = self.limiter.apply(s);
            crossfade(s, compressed, self.limiter_mix, false)
        } else {
            s
        };
        out.map(|v| if v.is_finite() { v } else { 0. })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use serde_json::{Value, json};
    fn processor(rate: u32, eq: Value) -> Processor {
        Processor::new(rate, &Config::from_json(&Value::Null, &eq).eq)
    }
    #[test]
    fn stereo_safety_and_output_matrix() {
        let mut plain = processor(48000, json!({"limiter":false}));
        let mut wide = processor(48000, json!({"width":2,"limiter":false}));
        let mut mono = processor(48000, json!({"mono":true,"limiter":false}));
        let mut right = processor(48000, json!({"balance":1,"limiter":false}));
        assert_eq!(plain.sample([0.25, -0.5]), [0.25, -0.5]);
        assert_eq!(wide.sample([1., -1.]), [1., -1.]);
        assert_eq!(mono.sample([1., -1.]), [0., 0.]);
        assert_eq!(right.sample([0.5, 0.3]), [0., 0.3]);
    }
    #[test]
    fn peak_filter_matches_its_predicted_centre_response() {
        let mut eq = processor(
            48000,
            json!({"auto":false,"preamp":0,"limiter":false,
            "peq":[{"hz":1000,"db":6,"q":1}]}),
        );
        let mut peak = 0_f32;
        for i in 0..8000 {
            let input = (std::f32::consts::TAU * i as f32 / 48.).sin() * 0.1;
            let sample = eq.sample([input, input]);
            if i >= 4000 {
                peak = peak.max(sample[0]);
            }
        }
        assert!((peak - 0.199526).abs() < 0.0001);
    }
    #[test]
    fn effect_tail_survives_equalizer_edits_and_stops_when_disabled() {
        let mut p = processor(48000, json!({"effect":"Эхо","limiter":false}));
        assert_eq!(p.sample([0.25, 0.]), [0.25, 0.]);
        for _ in 1..9000 {
            p.sample([0.; 2]);
        }
        let mut eq = Config::from_json(
            &Value::Null,
            &json!({"effect":"Эхо","bass":4,"limiter":false}),
        )
        .eq;
        p.configure(&eq);
        for _ in 9000..15360 {
            p.sample([0.; 2]);
        }
        assert!((p.sample([0.; 2])[0] - 0.08).abs() < 0.001);
        eq.effect = crate::config::Effect::Flat;
        p.configure(&eq);
        for _ in 0..1200 {
            p.sample([0.; 2]);
        }
        assert_eq!(p.sample([0.; 2]), [0.; 2]);
    }
    #[test]
    fn response_matches_lowpass_resonance_and_near_nyquist_peq() {
        let rms = |mut p: Processor, rate: u32, hz: f64| {
            let mut energy = 0.;
            // Leave two seconds for the exceptionally narrow top bell to
            // settle, then measure one full second. At 15,980 Hz / 32 kHz
            // the effective bandwidth is only about two hertz.
            for i in 0..3 * rate {
                let x = (std::f64::consts::TAU * hz * f64::from(i) / f64::from(rate)).sin() as f32
                    * 0.1;
                let y = p.sample([x, x])[0];
                if i >= 2 * rate {
                    energy += f64::from(y).powi(2);
                }
            }
            10. * (energy / (0.005 * f64::from(rate))).log10()
        };
        let submerged = processor(48_000, json!({"effect":"Под водой","limiter":false}));
        assert!((rms(submerged, 48_000, 520.) - 1.1).abs() < 0.001);
        let high = processor(
            32_000,
            json!({"auto":false,"preamp":0,"limiter":false,
             "peq":[{"hz":15980,"db":6,"q":10}]}),
        );
        assert!((rms(high, 32_000, 15_980.) - 6.).abs() < 0.001);
    }

    #[test]
    fn peq_edits_cannot_release_an_active_compressor() {
        let mut p = processor(48_000, json!({"level":true,"limiter":false}));
        for _ in 0..48_000 {
            p.sample([0.8; 2]);
        }
        let settled = p.sample([0.8; 2])[0];
        let edit = Config::from_json(
            &Value::Null,
            &json!({"level":true,"limiter":false,
            "peq":[{"hz":2000,"db":-1,"q":2}]}),
        );
        p.configure(&edit.eq);
        for _ in 0..1600 {
            let y = p.sample([0.8; 2])[0];
            assert!(y <= settled * 1.03, "{y} > {settled}");
        }
    }
    #[test]
    fn all_effects_profiles_and_extreme_grids_remain_finite() {
        for rate in [8000, 48000, 192000] {
            let mut p = processor(rate, Value::Null);
            for name in [
                "Без эффекта",
                "Под водой",
                "Волны",
                "Lo-Fi",
                "Телефон",
                "Эхо",
                "Хорус",
                "Реверберация",
                "Высокие частоты",
            ] {
                let config = Config::from_json(
                    &Value::Null,
                    &json!({"effect":name,
                    "profile":"Sennheiser HD 600","orbit":true,"limiter":true,"bass":6,"level":true,
                    "activeGrid":31,"grids":{"31":vec![5.;31]},"room":2.6,"lofi":0.7,
                    "peq":[{"hz":20,"db":12,"q":12},{"hz":20000,"db":-12,"q":0.1}]}),
                );
                p.configure(&config.eq);
                let mut max = 0_f32;
                for i in 0..5000 {
                    let x = (std::f32::consts::TAU * 723. * i as f32 / rate as f32).sin() * 0.6;
                    let pair = p.sample([x, -x * 0.25]);
                    assert!(
                        pair.iter().all(|v| v.is_finite() && v.abs() < 2.),
                        "{name} {rate}"
                    );
                    max = max.max(pair[0].abs()).max(pair[1].abs());
                }
                assert!(max > 0.000001, "{name} {rate}");
            }
        }
    }
}
