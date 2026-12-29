use super::{Frame, filter::Filter};
use crate::config::{Effect, Equalizer, Shape};

struct Delay {
    line: Vec<Frame>,
    at: usize,
}
impl Delay {
    fn new(rate: u32, seconds: f32) -> Self {
        Self {
            line: vec![[0.; 2]; (seconds * rate as f32).ceil() as usize + 2],
            at: 0,
        }
    }
    fn sample(&mut self, frame: Frame, delay: f32) -> Frame {
        let n = self.line.len();
        let whole = delay as usize;
        let frac = delay.fract();
        let i = (self.at + n - whole) % n;
        let a = self.line[i];
        let b = self.line[(i + n - 1) % n];
        self.line[self.at] = frame;
        self.at = (self.at + 1) % n;
        [a[0] + (b[0] - a[0]) * frac, a[1] + (b[1] - a[1]) * frac]
    }
}

// A stereo feedback delay network replaces the browser's randomly generated
// impulse response. Its memory is proportional to a fraction of a second,
// independent of the decay, and the same room sounds consistent after reload.
struct Path {
    delay: Vec<f32>,
    at: usize,
    decay: f32,
    low: f32,
}

impl Path {
    fn new(rate: u32, ms: f32, seconds: f32) -> Self {
        let size = (ms * 0.001 * rate as f32).round() as usize;
        let decay = 10_f32.powf(-3. * size as f32 / (rate as f32 * seconds));
        Self {
            delay: vec![0.; size],
            at: 0,
            decay,
            low: 0.,
        }
    }
    fn write(&mut self, x: f32) {
        self.delay[self.at] = if x.abs() > 1e-20 { x } else { 0. };
        self.at += 1;
        if self.at == self.delay.len() {
            self.at = 0;
        }
    }
    fn comb(&mut self, x: f32) -> f32 {
        let late = self.delay[self.at];
        self.low += 0.76 * (late - self.low);
        self.write(x + self.low * self.decay);
        late
    }
    fn diffuse(&mut self, x: f32) -> f32 {
        let late = self.delay[self.at];
        let out = late - 0.5 * x;
        self.write(x + 0.5 * out);
        out
    }
}

struct Room {
    paths: [Vec<Path>; 2],
}
impl Room {
    fn new(rate: u32, seconds: f32) -> Self {
        let paths = std::array::from_fn(|ch| {
            [
                25.31, 26.93, 29.73, 30.77, 32.27, 33.83, 35.41, 36.73, 11.63, 9.97, 7.63, 5.27,
            ]
            .into_iter()
            .map(|ms| Path::new(rate, ms + ch as f32 * 0.53, seconds))
            .collect()
        });
        Self { paths }
    }
    fn sample(&mut self, input: Frame, wet: f32) -> Frame {
        let mut out = input;
        for (i, lines) in self.paths.iter_mut().enumerate() {
            let signal = (0.8 * input[i] + 0.2 * input[1 - i]) * 0.15;
            let (comb, diffuse) = lines.split_at_mut(8);
            let mut reflection = 0.;
            for path in comb {
                reflection += path.comb(signal);
            }
            for path in diffuse {
                reflection = path.diffuse(reflection);
            }
            out[i] += reflection * wet;
        }
        out
    }
}

enum Kind {
    Dry,
    Filter(Filter),
    Phone(Filter, Filter),
    Waves(Filter),
    LoFi(Filter),
    Echo(Delay),
    Chorus(Delay),
    Reverb(Room),
}

// Luma 3.4 used a 512-entry WaveShaper curve. The browser linearly
// interpolated adjacent cells. Building the table once also removes two
// transcendental calls per stereo frame.
fn lo_fi(value: f32) -> f32 {
    static TABLE: std::sync::OnceLock<[f32; 512]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            ((((i as f64 - 256.) / 165.).tanh() * 32. + 0.5).floor() / 32.) as f32
        })
    });
    let u = (value.clamp(-1., 1.) + 1.) * 255.5;
    let i = u as usize;
    table[i] + (table[(i + 1).min(511)] - table[i]) * u.fract()
}

pub(super) struct Space {
    rate: u32,
    kind: Kind,
    step: u64,
    orbit: bool,
    pub wet: f32,
    pub lofi: f32,
}

impl Space {
    pub fn new(rate: u32, eq: &Equalizer) -> Self {
        let low = |hz| Filter::new(rate, Shape::LowPass, hz, 0., 1.1);
        let kind = match eq.effect {
            Effect::Flat => Kind::Dry,
            Effect::Underwater => Kind::Filter(low(520.)),
            Effect::Waves => Kind::Waves(low(1250.)),
            Effect::LoFi => Kind::LoFi(low(5900.)),
            Effect::Phone => Kind::Phone(
                Filter::new(rate, Shape::HighPass, 450., 0., 1.1),
                low(3050.),
            ),
            Effect::Echo => Kind::Echo(Delay::new(rate, 0.32)),
            Effect::Chorus => Kind::Chorus(Delay::new(rate, 0.033)),
            Effect::Reverb => Kind::Reverb(Room::new(rate, eq.room)),
            Effect::Treble => {
                Kind::Filter(Filter::new(rate, Shape::HighShelf, 6500., eq.treble, 1.))
            }
        };
        Self {
            rate,
            kind,
            step: 0,
            orbit: eq.orbit,
            wet: eq.wet,
            lofi: eq.lofi,
        }
    }

    pub fn sample(&mut self, mut s: Frame) -> Frame {
        let time = self.step as f64 / self.rate as f64;
        let lfo = |rate: f64| (std::f64::consts::TAU * rate * time).sin() as f32;
        if self.orbit {
            let pan = 0.92 * lfo(0.085);
            let (sin, cos) = (pan.abs() * std::f32::consts::FRAC_PI_2).sin_cos();
            s = if pan <= 0. {
                [s[0] + s[1] * sin, s[1] * cos]
            } else {
                [s[0] * cos, s[1] + s[0] * sin]
            };
        }
        self.step += 1;
        match &mut self.kind {
            Kind::Dry => s,
            Kind::Filter(filter) => filter.sample(s),
            Kind::Phone(high, low) => low.sample(high.sample(s)),
            Kind::Waves(filter) => {
                if self.step % 16 == 1 {
                    let cutoff = 1250. + 970. * lfo(0.27) as f64;
                    filter.retune(Filter::new(self.rate, Shape::LowPass, cutoff, 0., 1.1));
                }
                filter.sample(s)
            }
            Kind::LoFi(filter) => {
                let shaped = filter.sample(s).map(lo_fi);
                [
                    s[0] + (shaped[0] - s[0]) * self.lofi,
                    s[1] + (shaped[1] - s[1]) * self.lofi,
                ]
            }
            Kind::Echo(line) => {
                let echo = line.sample(s, self.rate as f32 * 0.32);
                [s[0] + 0.32 * echo[0], s[1] + 0.32 * echo[1]]
            }
            Kind::Chorus(line) => {
                let delay = (0.024 + 0.008 * lfo(0.6)) * self.rate as f32;
                let chorus = line.sample(s, delay);
                [s[0] + 0.32 * chorus[0], s[1] + 0.32 * chorus[1]]
            }
            Kind::Reverb(room) => room.sample(s, self.wet),
        }
    }
}
