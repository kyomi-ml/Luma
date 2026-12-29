//! Bounded analysis compatible with Luma's pcm1 cache. PCM is never retained
//! beyond the small decoder packet and a single decimated spectral window.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use crossbeam_channel::{Receiver, Sender, bounded};
use serde_json::{Value, json};

use super::{
    AudioError, Config, Frame, Result, Source, Track,
    decode::{Decoder, Pcm},
};

struct Request {
    cancel: Arc<AtomicBool>,
    source: Source,
    result: Sender<Value>,
}
struct Active {
    serial: u64,
    cancel: Arc<AtomicBool>,
    result: Receiver<Value>,
    finished: bool,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct Worker {
    send: Sender<Request>,
    pending: Receiver<Request>,
}
impl Worker {
    fn new() -> Result<Self> {
        let (send, pending) = bounded::<Request>(1);
        let jobs = pending.clone();
        thread::Builder::new()
            .name("luma-meter".into())
            .spawn(move || {
                for request in jobs {
                    if request.cancel.load(Ordering::Acquire) {
                        continue;
                    }
                    let done = std::panic::catch_unwind(|| {
                        measure(&request.source, request.cancel.clone())
                    });
                    if let Ok(Ok(value)) = done
                        && !request.cancel.load(Ordering::Acquire)
                    {
                        let _ = request.result.try_send(value);
                    }
                }
            })
            .map_err(|_| AudioError::Busy)?;
        Ok(Self { send, pending })
    }
}

#[derive(Default)]
pub(crate) struct Analyzer {
    worker: Option<Worker>,
    current: Option<Active>,
}

impl Analyzer {
    /// Cancellation disconnects the old result even if the next track uses
    /// the same file or serial. At most one job is waiting behind a stale read.
    pub fn follow(&mut self, track: Option<&Track>, config: &Config) {
        let Some(track) = track.filter(|t| !t.meta["analysis"].is_object() && config.analyse(t))
        else {
            self.current = None;
            return;
        };
        if self
            .current
            .as_ref()
            .is_some_and(|job| job.serial == track.serial)
        {
            return;
        }
        self.current = None;
        if self.worker.is_none() {
            self.worker = Worker::new().ok();
        }
        let Some(worker) = &self.worker else {
            return;
        };
        let _ = worker.pending.try_recv();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, result) = bounded(1);
        let job = Request {
            cancel: cancel.clone(),
            source: track.source.clone(),
            result: tx,
        };
        if worker.send.try_send(job).is_ok() {
            self.current = Some(Active {
                serial: track.serial,
                cancel,
                result,
                finished: false,
            });
        }
    }

    pub fn pending(&self) -> bool {
        self.current.as_ref().is_some_and(|job| !job.finished)
    }

    pub fn poll(&mut self) -> Option<(u64, Value)> {
        let current = self.current.as_mut().filter(|job| !job.finished)?;
        let result = current.result.try_recv();
        if matches!(result, Err(crossbeam_channel::TryRecvError::Empty)) {
            return None;
        }
        current.finished = true;
        Some((current.serial, result.ok()?))
    }
}

fn measure(source: &Source, cancel: Arc<AtomicBool>) -> Result<Value> {
    let mut decoder = Decoder::analysis(source, cancel.clone())?;
    let info = decoder.info;
    let limit = if matches!(source, Source::File(_)) {
        86_400.
    } else {
        720.1
    };
    if info.rate > 192000 || info.duration > limit {
        return Err(AudioError::Unsupported);
    }
    let mut meter = Meter::new(info.rate, info.channels.min(2), info.duration);
    let mut block = [[0.; 2]; 1024];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(AudioError::Closed);
        }
        let n = decoder.read(&mut block)?;
        if n == 0 {
            break;
        }
        if meter.samples + n as u64 > (limit * info.rate as f64) as u64 {
            return Err(AudioError::Unsupported);
        }
        meter.push(&block[..n]);
    }
    meter.finish()
}

#[derive(Clone, Copy)]
struct Channel {
    b: [f64; 3],
    a: [f64; 2],
    c: [f64; 2],
    z: [f64; 4],
    prev: [f64; 3],
    peak: f64,
    inter: f64,
}

impl Channel {
    fn new(rate: u32) -> Self {
        use std::f64::consts::PI;
        let rate = rate as f64;
        let k = (PI * 1681.9744509555 / rate).tan();
        let q = 0.70717523695542;
        let high = 10_f64.powf(3.99984385397 / 20.);
        let mid = high.powf(0.499666774155);
        let scale = 1. + k / q + k * k;
        let b = [
            high + mid * k / q + k * k,
            2. * (k * k - high),
            high - mid * k / q + k * k,
        ]
        .map(|v| v / scale);
        let a = [2. * (k * k - 1.), 1. - k / q + k * k].map(|v| v / scale);
        let bass = (PI * 38.135470876 / rate).tan();
        let damping = bass / 0.500327037324;
        let div = 1. + damping + bass * bass;
        let c = [
            2. * (bass * bass - 1.) / div,
            (1. - damping + bass * bass) / div,
        ];
        Self {
            b,
            a,
            c,
            z: [0.; 4],
            prev: [0.; 3],
            peak: 0.,
            inter: 0.,
        }
    }
    #[inline]
    fn filter(&mut self, x: f64) -> f64 {
        let high = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x + self.z[1] - self.a[0] * high;
        self.z[1] = self.b[2] * x - self.a[1] * high;
        let y = high + self.z[2];
        self.z[2] = -2. * high + self.z[3] - self.c[0] * y;
        self.z[3] = high - self.c[1] * y;
        self.peak = self.peak.max(x.abs());
        // Cubic inter-sample estimate at quarters, not a certified true peak.
        let [a, b, c] = self.prev;
        if a.abs().max(b.abs()).max(c.abs()).max(x.abs()) > self.inter * 0.8 {
            self.inter = self
                .inter
                .max(self.peak)
                .max((-9. * a + 111. * b + 29. * c - 3. * x).abs() / 128.)
                .max((-a + 9. * b + 9. * c - x).abs() / 16.)
                .max((-3. * a + 29. * b + 111. * c - 9. * x).abs() / 128.);
        }
        self.prev = [b, c, x];
        y * y
    }
}

const EDGES: usize = 18000;
struct Meter {
    rate: u32,
    samples: u64,
    last_boundary: u64,
    next: u64,
    channels: usize,
    filters: [Channel; 2],
    segment: f64,
    weighted: f64,
    ring: [f64; 40],
    rolling: f64,
    rms_sum: f64,
    frame: usize,
    front: Vec<f32>,
    back: Vec<f32>,
    first: Option<usize>,
    last: Option<usize>,
    absolute: f64,
    windows: Vec<f32>,
    energy_sum: f64,
    excerpt: Excerpt,
}
impl Meter {
    fn new(rate: u32, channels: usize, duration: f64) -> Self {
        Self {
            rate,
            channels,
            samples: 0,
            last_boundary: 0,
            next: (rate as u64 + 50) / 100,
            filters: [Channel::new(rate); 2],
            segment: 0.,
            weighted: 0.,
            ring: [0.; 40],
            rolling: 0.,
            rms_sum: 0.,
            frame: 0,
            front: Vec::new(),
            back: Vec::new(),
            first: None,
            last: None,
            absolute: 10_f64.powf((-70. + 0.691) / 10.),
            windows: Vec::new(),
            energy_sum: 0.,
            excerpt: Excerpt::new(rate, duration),
        }
    }
    fn push(&mut self, frames: &[Frame]) {
        for frame in frames {
            for (ch, &sample) in self.filters.iter_mut().zip(frame).take(self.channels) {
                self.segment += (sample as f64).powi(2);
                self.weighted += ch.filter(sample as f64);
            }
            if self.first.is_some() || self.segment > 0. {
                self.excerpt.push(*frame);
            }
            self.samples += 1;
            if self.samples == self.next {
                self.boundary(true);
            }
        }
    }
    fn boundary(&mut self, full: bool) {
        let length = self.samples - self.last_boundary;
        let rms = (self.segment / (length * self.channels as u64) as f64).sqrt();
        self.rms_sum += rms;
        if self.frame < EDGES {
            self.front.push(rms as f32);
            self.back.push(rms as f32);
        } else {
            self.back[self.frame % EDGES] = rms as f32;
        }
        if rms > 0.003 {
            self.first.get_or_insert(self.frame);
            self.last = Some(self.frame);
        }
        let index = self.frame % 40;
        self.rolling -= self.ring[index];
        self.ring[index] = self.weighted;
        self.rolling += self.weighted;
        self.frame += 1;
        if full && self.frame >= 40 && self.frame.is_multiple_of(10) {
            let start = ((self.frame - 40) as u64 * self.rate as u64 + 50) / 100;
            let power = self.rolling / (self.samples - start) as f64;
            if power > self.absolute {
                self.energy_sum += power;
                self.windows.push(power as f32);
            }
        }
        self.last_boundary = self.samples;
        self.next = ((self.frame + 1) as u64 * self.rate as u64 + 50) / 100;
        if self.segment == 0. {
            for filter in &mut self.filters {
                if filter.z.iter().all(|n| n.abs() < 1e-25) {
                    filter.z.fill(0.);
                }
            }
        }
        self.segment = 0.;
        self.weighted = 0.;
    }
    fn loudness(&self) -> Option<f64> {
        if self.windows.is_empty() {
            return None;
        }
        let gate = self
            .absolute
            .max(self.energy_sum / self.windows.len() as f64 / 10.);
        let mut sum = 0.;
        let mut n = 0;
        for &power in &self.windows {
            if power as f64 > gate {
                sum += power as f64;
                n += 1;
            }
        }
        (n > 0).then(|| -0.691 + 10. * (sum / n as f64).log10())
    }

    fn finish(mut self) -> Result<Value> {
        if self.samples == 0 {
            return Err(AudioError::Corrupt);
        }
        if self.samples > self.last_boundary {
            self.boundary(false);
        }
        let duration = self.samples as f64 / self.rate as f64;
        let first = self.first.map_or(0., |i| (i as f64 / 100. - 0.1).max(0.));
        let last = self
            .last
            .map_or(duration, |i| ((i + 1) as f64 / 100. + 0.12).min(duration));
        let gate = 0.012_f64.max(self.rms_sum / self.frame as f64 * 0.58);
        let intro = self
            .front
            .iter()
            .position(|v| *v as f64 > gate)
            .map(|i| i as f64 / 100.)
            .filter(|t| *t - first > 6. && *t < duration * 0.32)
            .unwrap_or(first);
        let outro = (self.frame.saturating_sub(EDGES)..self.frame)
            .rev()
            .find(|&i| self.back[i % EDGES] as f64 > gate)
            .map(|i| (i + 1) as f64 / 100.)
            .filter(|t| last - *t > 6. && *t > duration * 0.68)
            .unwrap_or(last);
        let peak = self.filters[0].peak.max(self.filters[1].peak);
        let inter = self.filters[0].inter.max(self.filters[1].inter).max(peak);
        let (bpm, key) = self.excerpt.finish();
        Ok(
            json!({"duration":duration,"first":first,"last":last,"intro":intro,"outro":outro,
            "bpm":bpm,"key":key,"lufs":self.loudness(),"samplePeak":peak,"interPeak":inter,"rate":self.rate}),
        )
    }
}

const N: usize = 2048;

// Keep only onset energies and 12 chroma bins for each channel. Reusing the
// 2048-frame window avoids retaining the former 90-second stereo excerpt.
struct Excerpt {
    stride: usize,
    sr: f64,
    capacity: usize,
    hop: usize,
    sum: [f64; 2],
    count: usize,
    seen: usize,
    energies: [f64; 2],
    recent: [f64; 2],
    rms: Vec<[f64; 2]>,
    buffer: Vec<Frame>,
    limit: usize,
    windows: usize,
    done: usize,
    chroma: [[f64; 12]; 2],
}
impl Excerpt {
    fn new(rate: u32, duration: f64) -> Self {
        let stride = (rate as f64 / 11025.).round().max(1.) as usize;
        let sr = rate as f64 / stride as f64;
        let capacity = (90. * sr).ceil() as usize;
        let limit = if duration > 0. {
            capacity.min((duration * sr) as usize)
        } else {
            capacity
        };
        let windows = (limit / N).clamp(1, 96);
        Self {
            stride,
            sr,
            capacity,
            hop: (sr / 100.).round() as usize,
            sum: [0.; 2],
            count: 0,
            seen: 0,
            energies: [0.; 2],
            recent: [0.; 2],
            rms: vec![],
            buffer: Vec::with_capacity(N),
            limit,
            windows,
            done: 0,
            chroma: [[0.; 12]; 2],
        }
    }
    fn push(&mut self, frame: Frame) {
        if self.seen >= self.capacity {
            return;
        }
        self.sum[0] += frame[0] as f64;
        self.sum[1] += frame[1] as f64;
        self.count += 1;
        if self.count != self.stride {
            return;
        }
        let pair = self.sum.map(|s| (s / self.stride as f64) as f32);
        self.sum = [0.; 2];
        self.count = 0;
        for (i, s) in pair.iter().enumerate() {
            let v = (*s as f64).powi(2);
            self.energies[i] += v;
            self.recent[i] += v;
        }
        if self.done < self.windows {
            let offset = self.limit.saturating_sub(N) * (2 * self.done + 1) / (2 * self.windows);
            if self.seen >= offset {
                self.buffer.push(pair);
                if self.buffer.len() == N {
                    self.add_chroma();
                    self.buffer.clear();
                    self.done += 1;
                }
            }
        }
        self.seen += 1;
        if self.seen.is_multiple_of(self.hop) {
            self.rms
                .push(self.recent.map(|v| (v / self.hop as f64).sqrt()));
            self.recent = [0.; 2];
        }
    }
    fn add_chroma(&mut self) {
        for midi in 40..85 {
            let c = 2.
                * (std::f64::consts::TAU * 440. * 2_f64.powf((midi as f64 - 69.) / 12.) / self.sr)
                    .cos();
            for ch in 0..2 {
                let (mut a, mut b) = (0., 0.);
                for pair in &self.buffer {
                    let v = pair[ch] as f64 + c * a - b;
                    b = a;
                    a = v;
                }
                self.chroma[ch][midi % 12] += (a * a + b * b - c * a * b).max(0.).sqrt();
            }
        }
    }
    fn finish(&self) -> (u32, Option<usize>) {
        let ch = usize::from(self.energies[1] > self.energies[0]);
        let mut last = 0.;
        let onsets: Vec<_> = self
            .rms
            .iter()
            .map(|r| {
                let diff = (r[ch] - last).max(0.);
                last = r[ch];
                diff
            })
            .collect();
        let mut bpm = 0;
        let mut best = 0.;
        for lag in 32..=96 {
            let score = onsets
                .iter()
                .skip(lag)
                .zip(&onsets)
                .map(|(a, b)| a * b)
                .sum::<f64>();
            if score > best {
                best = score;
                bpm = (60. * self.sr / self.hop as f64 / lag as f64).round() as u32;
            }
        }
        let profiles = [
            [
                6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
            ],
            [
                6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
            ],
        ];
        let mut key = None;
        best = 0.;
        for (mode, profile) in profiles.iter().enumerate() {
            let mean = profile.iter().sum::<f64>() / 12.;
            let norm = profile
                .iter()
                .map(|v| (v - mean).powi(2))
                .sum::<f64>()
                .sqrt();
            for tonic in 0..12 {
                let fit = profile
                    .iter()
                    .enumerate()
                    .map(|(i, v)| (v - mean) * self.chroma[ch][(i + tonic) % 12])
                    .sum::<f64>()
                    / norm;
                if fit > best {
                    best = fit;
                    key = Some(tonic + 12 * mode);
                }
            }
        }
        (bpm, key)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_loudness_edges_and_peak_on_uneven_packets() {
        // Reference values from src/audioMeasure.mjs for the same synthetic PCM.
        for (rate, channels, expected) in [(44100, 1, -16.1815206581), (48000, 2, -13.1739787746)] {
            let mut meter = Meter::new(rate, channels, 3.);
            let mut block = [[0.; 2]; 777];
            let mut i = 0;
            while i < 3 * rate {
                let length = block.len().min((3 * rate - i) as usize);
                for s in &mut block[..length] {
                    let v = if (rate..2 * rate).contains(&i) {
                        (0.25 * (std::f64::consts::TAU * 1000. * i as f64 / rate as f64).sin())
                            as f32
                    } else {
                        0.
                    };
                    *s = [v, -v];
                    i += 1;
                }
                meter.push(&block[..length]);
            }
            let m = meter.finish().unwrap();
            assert!((m["lufs"].as_f64().unwrap() - expected).abs() < 0.0001);
            assert_eq!(m["first"], 0.9);
            assert_eq!(m["last"], 2.12);
            assert!((m["samplePeak"].as_f64().unwrap() - 0.25).abs() < 0.00001);
            assert!(m["interPeak"].as_f64().unwrap() >= m["samplePeak"].as_f64().unwrap());
        }
    }

    #[test]
    fn silent_clip_has_no_spurious_bpm_loudness_or_trim() {
        let mut m = Meter::new(48000, 2, 1.);
        m.push(&vec![[0.; 2]; 48000]);
        let result = m.finish().unwrap();
        assert_eq!(result["duration"], 1.);
        assert_eq!(result["first"], 0.);
        assert_eq!(result["last"], 1.);
        assert_eq!(result["bpm"], 0);
        assert!(result["key"].is_null() && result["lufs"].is_null());
    }
}
