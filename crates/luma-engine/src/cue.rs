//! Short interface sounds are mixed separately from music and never start
//! a media session. Only bundled, named resources can be requested.
use super::{
    Config, Frame,
    config::Shape,
    dsp::Filter,
    stream::{Pool, State, Stream},
};
use std::time::{Duration, Instant};

macro_rules! cues {
    ($($name:literal),+ $(,)?)=>{
        pub(crate) fn lookup(name:&str)->Option<&'static [u8]>{
            match name{
                $($name=>Some(include_bytes!(concat!("../../../public/sounds/",$name,".mp3"))),)+
                _=>None,
            }
        }
        #[cfg(test)]
        const NAMES:&[&str]=&[$($name),+];
    }
}

cues!(
    "app_open",
    "back",
    "copy",
    "dialog_close",
    "error",
    "export_file",
    "favorite_add",
    "favorite_remove",
    "forward",
    "fullscreen_enter",
    "fullscreen_exit",
    "glass_press",
    "glass_soft",
    "import_file",
    "login",
    "logout",
    "maximize",
    "menu_open",
    "minimize",
    "mute",
    "restore",
    "save",
    "slider_edge",
    "success",
    "tab_change",
    "toggle_off",
    "toggle_on",
    "tray_hide",
    "tray_show",
    "unmute",
    "update_ready",
    "window_pin",
    "window_unpin"
);

#[derive(Default)]
pub(crate) struct Voices {
    sources: [Option<Stream>; 2],
    reference: Option<Reference>,
    last: Option<Instant>,
    slot: usize,
}

impl Voices {
    pub fn enabled(config: &Config, volume: f32) -> bool {
        config.cues && config.cue_volume > 0. && volume > 0.
    }
    pub fn start(&mut self, bytes: &'static [u8], pool: &mut Pool, rate: u32) {
        let now = Instant::now();
        if self.reference.is_some()
            || self
                .last
                .is_some_and(|last| now.duration_since(last) < Duration::from_millis(75))
        {
            return;
        }
        self.last = Some(now);
        self.sources[self.slot] = pool.cue(bytes, rate).ok();
        self.slot ^= 1;
    }
    pub fn active(&self) -> bool {
        self.reference.is_some() || self.sources.iter().any(Option::is_some)
    }

    pub fn clear_cues(&mut self) {
        self.sources = [None, None];
    }

    pub fn calibration(&mut self, hz: Option<u32>, pool: &mut Pool, rate: u32) {
        self.reference = None;
        if let Some(hz) = hz
            && hz * 2 < rate
        {
            self.clear_cues();
            if let Some(stream) = lookup("glass_soft").and_then(|b| pool.cue(b, rate).ok()) {
                self.reference = Some(Reference::new(stream, rate, hz));
            }
        }
    }

    pub fn sample(&mut self, level: f32, volume: f32) -> Option<Frame> {
        if let Some(reference) = &mut self.reference {
            let sample = reference.sample(volume);
            if reference.frame >= reference.frames {
                self.reference = None;
            }
            return sample;
        }
        let mut frame = None;
        for slot in &mut self.sources {
            let Some(stream) = slot else {
                continue;
            };
            match stream.poll() {
                State::Ready => {
                    if let Some(sample) = stream.take() {
                        let sum = frame.get_or_insert([0.; 2]);
                        sum[0] += sample[0] * level;
                        sum[1] += sample[1] * level;
                    }
                }
                State::Waiting => {}
                _ => *slot = None,
            }
        }
        frame
    }
}

// Loop only the bundled UI click. This is separate from replayable media.
// The clock is sample-accurate once the first packet of the click is ready.
struct Reference {
    stream: Stream,
    filter: Filter,
    clip: Vec<Frame>,
    frame: usize,
    frames: usize,
}

impl Reference {
    fn new(stream: Stream, rate: u32, hz: u32) -> Self {
        Self {
            stream,
            filter: Filter::new(rate, Shape::BandPass, hz as f64, 0., 1.5),
            clip: Vec::with_capacity(rate as usize),
            frame: 0,
            frames: rate as usize,
        }
    }
    fn sample(&mut self, volume: f32) -> Option<Frame> {
        let next = match self.stream.poll() {
            State::Waiting => return None,
            State::Ready => {
                let frame = self.stream.take()?;
                self.clip.push(frame);
                frame
            }
            State::End if !self.clip.is_empty() => self.clip[self.frame % self.clip.len()],
            _ => {
                self.frame = self.frames;
                return None;
            }
        };
        let edge = (self.frames / 250).max(1);
        let ramp = self.frame.min(self.frames - self.frame - 1).min(edge) as f32 / edge as f32;
        self.frame += 1;
        // The mixer applies the master volume once, to all voices.
        let level = 0.18 * (0.6 / volume.max(0.6)) * ramp;
        Some(self.filter.sample(next).map(|s| s * level))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{Decoder, Pcm};
    use symphonia::core::formats::probe::Hint;

    #[test]
    fn reference_loops_only_a_second_with_a_bounded_level() {
        let input = (0..480)
            .map(|i| [(i as f32 * std::f32::consts::TAU / 24.).sin(); 2])
            .collect();
        let mut r = Reference::new(Stream::fixture(input, 48000), 48000, 2000);
        let mut peak = 0f32;
        for i in 0..48000 {
            let frame = r.sample(1.).unwrap();
            if i == 0 || i == 47999 {
                assert_eq!(frame, [0.; 2]);
            }
            peak = peak.max(frame[0].abs());
        }
        assert_eq!(r.frame, r.frames);
        assert_eq!(r.clip.len(), 480);
        assert!((0.106..=0.109).contains(&peak));
    }

    #[test]
    fn bundled_names_and_decode() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../public/sounds");
        let assets = std::fs::read_dir(path)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "mp3"))
            .count();
        assert_eq!(NAMES.len(), assets);
        assert!(lookup("../other").is_none());
        for &name in NAMES {
            let bytes = lookup(name).unwrap();
            let input = Box::new(std::io::Cursor::new(bytes));
            let mut decoder =
                Decoder::from_media(input, &Hint::new(), 0., Default::default()).unwrap();
            let mut n = 0;
            let mut chunk = [[0.; 2]; 1024];
            loop {
                let got = decoder.read(&mut chunk).unwrap();
                if got == 0 {
                    break;
                }
                assert!(chunk[..got].as_flattened().iter().all(|v| v.is_finite()));
                n += got;
            }
            assert!(n > 0 && n <= decoder.info.rate as usize * 6, "{name}");
        }
    }
}
