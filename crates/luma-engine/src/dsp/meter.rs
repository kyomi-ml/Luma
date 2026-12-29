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
}

impl Meters {
    pub fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N);
        Self {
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
    pub fn push(&mut self, frame: Frame) {
        self.ring[self.index] = frame;
        self.index = (self.index + 1) % N;
        self.peak[0] = self.peak[0].max(frame[0].abs());
        self.peak[1] = self.peak[1].max(frame[1].abs());
    }
    pub fn read(&mut self, running: bool) -> (Frame, [f32; 64]) {
        let peak = self.peak.map(|v| v.min(1.));
        self.peak = [0.; 2];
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
        let edge =
            |i: usize| ((N as f32 / 2. + 1.).powf(i as f32 / 64.) as usize).clamp(1, N / 2 + 1);
        for (i, v) in self.spectrum.iter_mut().enumerate() {
            let lo = edge(i).min(N / 2);
            let hi = edge(i + 1).max(lo + 1);
            let value = power[lo..hi].iter().copied().fold(0., f32::max);
            let db = 10. * (value / (N as f32 * 0.25).powi(2)).max(1e-10).log10();
            let level = ((db + 80.) / 72.).clamp(0., 1.);
            *v = level.max(*v * 0.84);
        }
        (peak, self.spectrum)
    }
}
