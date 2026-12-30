use super::Frame;
use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex32};
use std::sync::Arc;

const N: usize = 512;

pub(crate) struct Meters {
    fft: Arc<dyn RealToComplex<f32>>,
    window: [f32; N],
    ring: [Frame; N],
    index: usize,
    peak: Frame,
    input: Vec<f32>,
    freq: Vec<Complex32>,
    scratch: Vec<Complex32>,
    spectrum: [f32; 64],
    enabled: bool,
    bands: [(usize, usize); 64],
}

impl Meters {
    pub fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N);
        let edge =
            |i: usize| ((N as f32 / 2. + 1.).powf(i as f32 / 64.) as usize).clamp(1, N / 2 + 1);
        Self {
            enabled: true,
            bands: std::array::from_fn(|i| {
                let lo = edge(i).min(N / 2);
                (lo, edge(i + 1).max(lo + 1))
            }),
            window: std::array::from_fn(|i| {
                0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()
            }),
            ring: [[0.; 2]; N],
            index: 0,
            peak: [0.; 2],
            spectrum: [0.; 64],
            input: fft.make_input_vec(),
            freq: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
        }
    }
    pub fn set_spectrum_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.index = 0;
            self.ring.fill([0.; 2]);
            self.spectrum.fill(0.);
        }
    }
    pub fn push(&mut self, frame: Frame) {
        if self.enabled {
            self.ring[self.index] = frame;
            self.index = (self.index + 1) % N;
        }
        self.peak[0] = self.peak[0].max(frame[0].abs());
        self.peak[1] = self.peak[1].max(frame[1].abs());
    }
    pub fn read(&mut self, running: bool) -> (Frame, [f32; 64]) {
        let peak = self.peak.map(|v| v.min(1.));
        self.peak = [0.; 2];
        if !self.enabled {
            return (if running { peak } else { [0.; 2] }, [0.; 64]);
        }
        if !running {
            self.ring.fill([0.; 2]);
            self.spectrum.fill(0.);
            return ([0.; 2], [0.; 64]);
        }
        // Analyse each channel separately to keep opposite-phase content.
        let mut power = [0_f32; N / 2 + 1];
        for ch in 0..2 {
            for (i, x) in self.input.iter_mut().enumerate() {
                *x = self.window[i] * self.ring[(self.index + i) % N][ch];
            }
            if self
                .fft
                .process_with_scratch(&mut self.input, &mut self.freq, &mut self.scratch)
                .is_ok()
            {
                for (p, s) in power.iter_mut().zip(&self.freq) {
                    *p = p.max(s.norm_sqr());
                }
            }
        }
        for (v, &(lo, hi)) in self.spectrum.iter_mut().zip(&self.bands) {
            let value = power[lo..hi].iter().copied().fold(0., f32::max);
            let db = 10. * (value / (N as f32 * 0.25).powi(2)).max(1e-10).log10();
            let level = ((db + 80.) / 72.).clamp(0., 1.);
            *v = level.max(*v * 0.84);
        }
        (peak, self.spectrum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_spectrum_keeps_peaks_and_resumes_without_stale_bins() {
        let mut m = Meters::new();
        let tone = |m: &mut Meters| {
            for i in 0..N {
                let x = 0.5 * (std::f32::consts::TAU * i as f32 / 16.).sin();
                m.push([x, -x]);
            }
        };
        tone(&mut m);
        let (expected, bands) = m.read(true);
        assert!(bands.iter().any(|&v| v > 0.5));
        m.set_spectrum_enabled(false);
        tone(&mut m);
        assert_eq!(m.read(true), (expected, [0.; 64]));
        assert_eq!(m.ring, [[0.; 2]; N]);
        m.set_spectrum_enabled(true);
        assert_eq!(m.read(true), ([0.; 2], [0.; 64]));
        tone(&mut m);
        assert_eq!(m.read(true), (expected, bands));
        assert_eq!(m.read(false), ([0.; 2], [0.; 64]));
    }
}
