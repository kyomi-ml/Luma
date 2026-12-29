use super::{Compressor, Frame};
use crate::config::{Band, Equalizer, Shape};

/// Transposed direct form II with f64 state. This keeps 20 Hz, high-Q bands
/// stable even on high-rate devices. Zero gain bells are omitted entirely.
#[derive(Clone, Copy)]
pub(crate) struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}
impl Filter {
    pub fn from_band(rate: u32, band: Band) -> Self {
        Self::new(rate, band.shape, band.hz, band.db, band.q)
    }

    pub fn new(rate: u32, shape: Shape, hz: f64, db: f64, q: f64) -> Self {
        // A PEQ control may sit just below Nyquist. Keep the actual centre
        // identical to the interactive response plot even on a 32 kHz sink.
        let w = std::f64::consts::TAU * (hz / rate as f64).min(0.5 - 1e-8);
        let (s, c) = w.sin_cos();
        let k = 10_f64.powf(db / 40.);
        // Web Audio expressed Q in dB only for lowpass and highpass. Peaking
        // and bandpass shapes take the linear quality factor directly.
        let q = match shape {
            Shape::LowPass | Shape::HighPass => 10_f64.powf(q / 20.),
            _ => q,
        };
        let alpha = s / (2. * q);
        let (b, a) = match shape {
            Shape::Bell => (
                [1. + alpha * k, -2. * c, 1. - alpha * k],
                [1. + alpha / k, -2. * c, 1. - alpha / k],
            ),
            Shape::LowPass => (
                [(1. - c) * 0.5, 1. - c, (1. - c) * 0.5],
                [1. + alpha, -2. * c, 1. - alpha],
            ),
            Shape::HighPass => (
                [(1. + c) * 0.5, -1. - c, (1. + c) * 0.5],
                [1. + alpha, -2. * c, 1. - alpha],
            ),
            Shape::BandPass => ([alpha, 0., -alpha], [1. + alpha, -2. * c, 1. - alpha]),
            Shape::LowShelf | Shape::HighShelf => {
                // The Web Audio shelves use a slope of one.
                let a = k + 1.;
                let b = k - 1.;
                let r = (2. * k).sqrt() * s;
                if shape == Shape::LowShelf {
                    (
                        [
                            k * (a - b * c + r),
                            2. * k * (b - a * c),
                            k * (a - b * c - r),
                        ],
                        [a + b * c + r, -2. * (b + a * c), a + b * c - r],
                    )
                } else {
                    (
                        [
                            k * (a + b * c + r),
                            -2. * k * (b + a * c),
                            k * (a + b * c - r),
                        ],
                        [a - b * c + r, 2. * (b - a * c), a - b * c - r],
                    )
                }
            }
        };
        Self {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            z: [[0.; 2]; 2],
        }
    }

    pub fn retune(&mut self, mut other: Self) {
        other.z = self.z;
        *self = other;
    }

    #[inline]
    pub fn sample(&mut self, s: Frame) -> Frame {
        let mut out = [0.; 2];
        for i in 0..2 {
            let x = s[i] as f64;
            let y = x * self.b[0] + self.z[i][0];
            self.z[i][0] = x * self.b[1] + self.z[i][1] - y * self.a[0];
            self.z[i][1] = x * self.b[2] - y * self.a[1];
            if y.abs() < 1e-30 && self.z[i][0].abs() < 1e-30 && self.z[i][1].abs() < 1e-30 {
                self.z[i] = [0.; 2];
            }
            out[i] = y as f32;
        }
        out
    }
}

pub(super) struct Tone {
    profile_gain: f32,
    profile: Vec<Filter>,
    bass: Option<(Filter, Compressor)>,
    level: Option<Compressor>,
    eq: Vec<Filter>,
    pub preamp: f32,
    gain: f32,
    pub filters: usize,
}

impl Tone {
    /// Unchanged input stages see the exact same signal on both sides of
    /// a live edit. Preserve their filter histories and compressor envelopes
    /// so moving a PEQ handle cannot momentarily release compression.
    pub fn edit(&self, rate: u32, old: &Equalizer, new: &Equalizer) -> Self {
        let mut next = Self::new(rate, new);
        if old.profile == new.profile && old.profile_db == new.profile_db {
            next.profile.clone_from(&self.profile);
            if old.bass == new.bass {
                next.bass = self.bass;
            }
        }
        if old.level && new.level {
            next.level = self.level;
        }
        for (incoming, existing) in next.eq.iter_mut().zip(&self.eq) {
            if incoming.a == existing.a && incoming.b == existing.b {
                incoming.z = existing.z;
            }
        }
        next
    }

    pub fn new(rate: u32, eq: &Equalizer) -> Self {
        let profile_gain = 10_f64.powf(eq.profile_db / 20.) as f32;
        let active = |b: &&Band| b.valid(rate) && b.db != 0.;
        let map = |b: &Band| Filter::from_band(rate, *b);
        let profile = eq.profile.iter().filter(active).map(map).collect();
        let bass = (eq.bass > 0.).then(|| {
            (
                Filter::new(rate, Shape::LowShelf, 105., eq.bass, 1.1),
                Compressor::new(rate, -14., 9., 3., 0.012, 0.16, 1.),
            )
        });
        let level = eq
            .level
            .then(|| Compressor::new(rate, -24., 16., 4., 0.03, 0.5, 1.8));
        let peq = eq
            .peq
            .iter()
            .filter(|(b, enabled)| *enabled && b.valid(rate))
            .map(|(b, _)| b);
        let filters = peq.clone().count();
        let preamp = eq
            .preamp
            .map(|p| p as f32)
            .unwrap_or_else(|| eq.recommended(rate));
        let gain = 10_f32.powf(preamp / 20.);
        let eq = eq
            .graphic
            .iter()
            .chain(peq)
            .filter(active)
            .map(map)
            .collect();
        Self {
            profile_gain,
            profile,
            bass,
            level,
            eq,
            preamp,
            gain,
            filters,
        }
    }
    pub fn sample(&mut self, input: Frame) -> Frame {
        let mut s = [input[0] * self.profile_gain, input[1] * self.profile_gain];
        for filter in &mut self.profile {
            s = filter.sample(s);
        }
        if let Some((filter, comp)) = &mut self.bass {
            s = comp.apply(filter.sample(s));
        }
        if let Some(level) = &mut self.level {
            s = level.apply(s);
        }
        s = [s[0] * self.gain, s[1] * self.gain];
        for filter in &mut self.eq {
            s = filter.sample(s);
        }
        s
    }
}
