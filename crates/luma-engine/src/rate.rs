//! Sample-rate and time/pitch processing run on decoder workers. The common
//! case at matching rates goes directly from decoded PCM to the deck.
use super::{AudioError, Frame, Result, config::Speed, decode::Pcm};
use timestretch::{
    Parameters, PitchRatio, PreparedSession, ProcessStatus, RatioConstraint, SessionConfig,
    StreamSession, TempoRate,
};

pub(crate) fn convert(
    mut pcm: Box<dyn Pcm>,
    input: u32,
    output: u32,
    speed: Speed,
) -> Result<Box<dyn Pcm>> {
    if speed.unchanged() {
        return Ok(resample(pcm, input, output));
    }
    if speed.slowed && speed.semitones == 0. {
        // The slowed preset links pitch and tempo. A single rational 4/5
        // sample-rate conversion preserves that relationship exactly.
        return Ok(resample(pcm, input * 4, output * 5));
    }
    let native = match input {
        44100 | 48000 | 96000 => input,
        _ => 48000,
    };
    pcm = resample(pcm, input, native);
    let stretched = Stretch::new(pcm, native, speed)?;
    Ok(resample(Box::new(stretched), native, output))
}

struct Stretch {
    input: Box<dyn Pcm>,
    session: StreamSession,
    source: Vec<Frame>,
}

impl Stretch {
    fn new(input: Box<dyn Pcm>, rate: u32, speed: Speed) -> Result<Self> {
        let parameters = Parameters {
            tempo: TempoRate::new(speed.tempo).map_err(|_| AudioError::InvalidValue)?,
            pitch: PitchRatio::new(speed.pitch_ratio()).map_err(|_| AudioError::InvalidValue)?,
            constraint: RatioConstraint::PreserveDuration,
        };
        let session = PreparedSession::new(SessionConfig {
            source_sample_rate: rate,
            output_sample_rate: rate,
            channels: 2,
            parameters,
            max_inflight_frames: 65536,
            max_commands: 4,
            ..Default::default()
        })
        .map_err(|_| AudioError::Unsupported)?
        .activate();
        Ok(Self {
            input,
            session,
            source: Vec::new(),
        })
    }
}

impl Pcm for Stretch {
    fn read(&mut self, out: &mut [Frame]) -> Result<usize> {
        while !self.session.finished() {
            if self.session.output_ready() == 0 {
                match self.session.advance(16).status {
                    ProcessStatus::NeedSource => {
                        let req = self.session.source_request().ok_or(AudioError::Corrupt)?;
                        self.source.resize(req.frames, [0.; 2]);
                        let n = self.input.read(&mut self.source)?;
                        if n == 0 {
                            self.session
                                .finish_input()
                                .map_err(|_| AudioError::Corrupt)?;
                        } else {
                            self.session
                                .supply(req, self.source[..n].as_flattened())
                                .map_err(|_| AudioError::Corrupt)?;
                        }
                    }
                    ProcessStatus::Fault => return Err(AudioError::Corrupt),
                    _ => {}
                }
            }
            let stamp = self
                .session
                .read_output(out.as_flattened_mut())
                .map_err(|_| AudioError::Corrupt)?;
            if stamp.frames > 0 {
                // The deck queue takes ownership here. The stream's internal
                // position is deliberately not used as the UI playback clock.
                let receipt = stamp
                    .consumed(stamp.frames)
                    .map_err(|_| AudioError::Corrupt)?;
                self.session
                    .acknowledge(receipt)
                    .map_err(|_| AudioError::Corrupt)?;
                return Ok(stamp.frames);
            }
        }
        Ok(0)
    }
}

pub(crate) fn resample(input: Box<dyn Pcm>, from: u32, to: u32) -> Box<dyn Pcm> {
    if from == to {
        return input;
    }
    Box::new(Converter::new(input, from, to))
}

// Blackman-windowed polyphase FIR. The integer clock never accumulates
// floating-point phase drift, including when a file spans several hours.
struct Converter {
    input: Box<dyn Pcm>,
    samples: Vec<Frame>,
    taps: usize,
    phases: usize,
    kernels: Vec<f32>,
    step: u64,
    tick: u64,
    position: u64,
    consumed: u64,
    end: Option<u64>,
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Converter {
    fn new(input: Box<dyn Pcm>, from: u32, to: u32) -> Self {
        use std::f64::consts::PI;
        let divisor = gcd(from, to);
        let step = (from / divisor) as u64;
        let tick = (to / divisor) as u64;
        let phases = tick.min(512) as usize;
        let ratio = (to as f64 / from as f64).min(1.);
        let half = ((32. / ratio).ceil() as usize).min(512);
        let taps = half * 2;
        let cutoff = ratio * 0.945;
        let mut kernels = vec![0.; (phases + 1) * taps];
        for (phase, row) in kernels.chunks_exact_mut(taps).enumerate() {
            let frac = phase as f64 / phases as f64;
            let mut norm = 0.;
            for (i, tap) in row.iter_mut().enumerate() {
                let x = (i + 1) as f64 - half as f64 - frac;
                let angle = PI * x / half as f64;
                let window = 0.42 + 0.5 * angle.cos() + 0.08 * (2. * angle).cos();
                let sinc = if x.abs() < 1e-10 {
                    cutoff
                } else {
                    (PI * cutoff * x).sin() / (PI * x)
                };
                let weight = window * sinc;
                norm += weight;
                *tap = weight as f32;
            }
            for tap in row {
                *tap /= norm as f32;
            }
        }
        let mut samples = Vec::with_capacity(taps + 1024);
        samples.resize(half - 1, [0.; 2]);
        Self {
            input,
            samples,
            taps,
            phases,
            kernels,
            step,
            tick,
            position: 0,
            consumed: 0,
            end: None,
        }
    }

    fn fill(&mut self, mut index: usize) -> Result<usize> {
        while self.samples.len() < index + self.taps && self.end.is_none() {
            if index > 0 {
                let discard = index.min(self.samples.len());
                self.samples.drain(..discard);
                self.consumed += discard as u64;
                index -= discard;
            }
            let base = self.samples.len();
            self.samples.resize(base + 1024, [0.; 2]);
            let n = self.input.read(&mut self.samples[base..])?;
            self.samples.truncate(base + n);
            if n == 0 {
                self.end =
                    Some((self.consumed + base as u64 + 1 - self.taps as u64 / 2) * self.tick);
                self.samples.resize(base + self.taps / 2, [0.; 2]);
            }
        }
        Ok(index)
    }
}

impl Pcm for Converter {
    fn read(&mut self, out: &mut [Frame]) -> Result<usize> {
        for (n, frame) in out.iter_mut().enumerate() {
            let mut index = (self.position / self.tick - self.consumed) as usize;
            if index + self.taps > self.samples.len() {
                index = self.fill(index)?;
            }
            if self.end.is_some_and(|end| self.position >= end) {
                return Ok(n);
            }
            let phase = (self.position % self.tick) * self.phases as u64;
            let first = (phase / self.tick) as usize * self.taps;
            let blend = (phase % self.tick) as f32 / self.tick as f32;
            let row = &self.kernels[first..first + self.taps];
            let source = &self.samples[index..index + self.taps];
            let mut sum = [0.; 2];
            if blend == 0. {
                for (in_frame, &w) in source.iter().zip(row) {
                    sum[0] += in_frame[0] * w;
                    sum[1] += in_frame[1] * w;
                }
            } else {
                let next = &self.kernels[first + self.taps..];
                for ((in_frame, &a), &b) in source.iter().zip(row).zip(next) {
                    let w = a + (b - a) * blend;
                    sum[0] += in_frame[0] * w;
                    sum[1] += in_frame[1] * w;
                }
            }
            *frame = sum;
            self.position += self.step;
        }
        Ok(out.len())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Tone {
        frames: usize,
        rate: u32,
        at: usize,
        hz: f64,
    }
    impl Pcm for Tone {
        fn read(&mut self, out: &mut [Frame]) -> Result<usize> {
            // Uneven packet sizes exercise FIR and session block boundaries.
            let n = out.len().min(397).min(self.frames - self.at);
            for s in &mut out[..n] {
                let phase = std::f64::consts::TAU * self.hz * self.at as f64 / self.rate as f64;
                let v = phase.sin() as f32 * 0.25;
                *s = [v, -v];
                self.at += 1;
            }
            Ok(n)
        }
    }
    fn run(src: u32, dst: u32, hz: f64, speed: Speed, frames: usize) -> Vec<Frame> {
        let input = Box::new(Tone {
            frames,
            rate: src,
            at: 0,
            hz,
        });
        let mut output = convert(input, src, dst, speed).unwrap();
        let mut frames = vec![];
        let mut block = [[0.; 2]; 777];
        loop {
            let n = output.read(&mut block).unwrap();
            frames.extend_from_slice(&block[..n]);
            if n == 0 {
                break;
            }
            assert!(frames.len() < 3 * dst as usize, "unexpected output overrun");
        }
        assert!(frames.as_flattened().iter().all(|x| x.is_finite()));
        frames
    }

    fn frequency(frames: &[Frame], rate: u32) -> f64 {
        let center = &frames[frames.len() / 4..frames.len() * 3 / 4];
        let count = center
            .windows(2)
            .filter(|pair| pair[0][0] < 0. && pair[1][0] >= 0.)
            .count();
        count as f64 * rate as f64 / center.len() as f64
    }

    #[test]
    fn rational_clock_has_no_drift_and_suppresses_aliases() {
        let speed = Speed {
            tempo: 1.,
            semitones: 0.,
            slowed: false,
        };
        for (src, dst) in [
            (44100, 48000),
            (48000, 44100),
            (96000, 44100),
            (8000, 48000),
            (352800, 8000),
            (44101, 48000),
        ] {
            let frames = src as usize + 33;
            let out = run(src, dst, 777., speed, frames);
            assert_eq!(out.len(), (frames * dst as usize).div_ceil(src as usize));
            assert!((frequency(&out, dst) - 777.).abs() < 3.);
            assert!(out.iter().all(|x| (x[0] + x[1]).abs() < 0.00001));
        }
        let stopped = run(96000, 44100, 31000., speed, 24000);
        let body = &stopped[80..stopped.len() - 80];
        assert!(body.iter().all(|p| p[0].abs() < 0.0001));
    }

    #[test]
    fn tempo_preserves_pitch_and_pitch_preserves_tempo() {
        for (tempo, semitones, slowed, pitch) in [
            (1.5, 0., false, 440.),
            (0.75, 0., false, 440.),
            (1., 12., false, 880.),
            (1., -12., false, 220.),
            (0.8, 0., true, 352.),
            (2., -12., false, 220.),
        ] {
            let speed = Speed {
                tempo,
                semitones,
                slowed,
            };
            let out = run(48000, 48000, 440., speed, 48000);
            let actual = frequency(&out, 48000);
            assert!(
                (out.len() as f64 - 48000. / tempo).abs() < 4.,
                "{speed:?} length {}",
                out.len()
            );
            assert!((actual - pitch).abs() < 12., "{speed:?} pitch {actual}");
        }
    }
}
