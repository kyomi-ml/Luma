use super::Track;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

fn number(value: &Value, bounds: std::ops::RangeInclusive<f64>, fallback: f64) -> f64 {
    value
        .as_f64()
        .filter(|n| bounds.contains(n))
        .unwrap_or(fallback)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Effect {
    Flat,
    Underwater,
    Waves,
    LoFi,
    Phone,
    Echo,
    Chorus,
    Reverb,
    Treble,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    Bell,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
    BandPass,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Band {
    pub shape: Shape,
    pub hz: f64,
    pub db: f64,
    pub q: f64,
}

impl Band {
    pub fn valid(self, sr: u32) -> bool {
        self.hz * 2. < sr as f64
    }
    pub fn response(self, sr: u32, hz: f64) -> f64 {
        let w = std::f64::consts::TAU / sr as f64;
        let (s, c) = (w * hz).sin_cos();
        let (s0, c0) = (w * self.hz).sin_cos();
        let a = 10_f64.powf(self.db / 40.);
        let b = s * s0 / (2. * self.q);
        let d = (c - c0).powi(2);
        10. * ((d + (b * a).powi(2)) / (d + (b / a).powi(2))).log10()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Equalizer {
    pub graphic: Vec<Band>,
    // Disabled PEQ bands reserve the same headroom as enabled ones for A/B.
    pub peq: Vec<(Band, bool)>,
    pub profile: Vec<Band>,
    pub profile_db: f64,
    pub preamp: Option<f64>,
    pub bass: f64,
    pub treble: f64,
    pub limiter: bool,
    pub level: bool,
    pub orbit: bool,
    pub effect: Effect,
    pub matrix: [f32; 4],
    pub wet: f32,
    pub room: f32,
    pub lofi: f32,
}

fn corrections() -> &'static Value {
    static PROFILES: OnceLock<Value> = OnceLock::new();
    PROFILES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../src/profiles.json")).unwrap_or_default()
    })
}

/// Names in the bundled AutoEQ profile set. No I/O or output device required.
pub fn headphone_profiles() -> impl Iterator<Item = &'static str> {
    corrections()
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
        .map(String::as_str)
}

impl Equalizer {
    fn new(eq: &Value, slowed: bool) -> Self {
        let effect = if slowed {
            Effect::Reverb
        } else {
            match eq["effect"].as_str().unwrap_or_default() {
                "Под водой" => Effect::Underwater,
                "Волны" => Effect::Waves,
                "Lo-Fi" => Effect::LoFi,
                "Телефон" => Effect::Phone,
                "Эхо" => Effect::Echo,
                "Хорус" => Effect::Chorus,
                "Реверберация" => Effect::Reverb,
                "Высокие частоты" => Effect::Treble,
                _ => Effect::Flat,
            }
        };
        let width = if eq["mono"] == true {
            0.
        } else {
            number(&eq["width"], 0.0..=2.0, 1.)
        };
        let balance = number(&eq["balance"], -1.0..=1.0, 0.);
        let factor = 0.5 / width.max(1.);
        let l = factor * (1. - balance).min(1.);
        let r = factor * (1. + balance).min(1.);
        let matrix = [
            l * (1. + width),
            l * (1. - width),
            r * (1. - width),
            r * (1. + width),
        ]
        .map(|v| v as f32);
        let peq = eq["peq"]
            .as_array()
            .into_iter()
            .flatten()
            .take(6)
            .filter_map(|row| {
                let (hz, db, q) = (row["hz"].as_f64()?, row["db"].as_f64()?, row["q"].as_f64()?);
                if !(20.0..=20000.0).contains(&hz) || db.abs() > 12. || !(0.1..=12.0).contains(&q) {
                    return None;
                }
                Some((
                    Band {
                        shape: Shape::Bell,
                        hz,
                        db,
                        q,
                    },
                    row["enabled"] != false && eq["peqBypass"] != true,
                ))
            })
            .collect();
        let profile = &corrections()[eq["profile"].as_str().unwrap_or_default()];
        let profile_db = profile["preamp"].as_f64().unwrap_or(0.);
        let profile = profile["filters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|filter| {
                let shape = match filter[0].as_str()? {
                    "PK" => Shape::Bell,
                    "LSC" => Shape::LowShelf,
                    "HSC" => Shape::HighShelf,
                    _ => return None,
                };
                Some(Band {
                    shape,
                    hz: filter[1].as_f64()?,
                    db: filter[2].as_f64()?,
                    q: filter[3].as_f64()?,
                })
            })
            .collect();
        Self {
            graphic: graphic(eq),
            peq,
            profile,
            profile_db,
            preamp: if eq["auto"] == false {
                eq["preamp"].as_f64().filter(|x| x.abs() <= 12.)
            } else {
                None
            },
            bass: eq["bass"].as_f64().unwrap_or(0.).clamp(0., 12.),
            treble: if effect == Effect::Treble {
                number(&eq["treble"], 0.0..=12.0, 3.)
            } else {
                0.
            },
            limiter: eq["limiter"] != false,
            level: eq["level"] == true,
            orbit: eq["orbit"] == true,
            effect,
            matrix,
            wet: number(&eq["wet"], 0.0..=1.0, 0.32) as f32,
            room: match eq["room"].as_f64() {
                Some(0.65) => 0.65,
                Some(2.6) => 2.6,
                _ => 1.6,
            },
            lofi: number(&eq["lofi"], 0.0..=1.0, 1.) as f32,
        }
    }

    pub fn recommended(&self, sr: u32) -> f32 {
        let boosts: Vec<_> = self
            .graphic
            .iter()
            .filter(|b| b.valid(sr) && b.db > 0.)
            .collect();
        let graphic = if boosts.len() < 2 {
            boosts.first().map_or(0., |b| b.db)
        } else {
            let response = |hz: f64| boosts.iter().map(|b| b.response(sr, hz)).sum::<f64>();
            let centers = boosts.iter().map(|b| response(b.hz));
            let midpoints = boosts
                .windows(2)
                .map(|p| response((p[0].hz * p[1].hz).sqrt()));
            (centers.chain(midpoints).fold(0., f64::max) * 10.).ceil() / 10.
        };
        let peq: f64 = self
            .peq
            .iter()
            .filter(|(b, _)| b.valid(sr))
            .map(|(b, _)| b.db.max(0.))
            .sum();
        -(graphic + peq + self.bass + self.treble) as f32
    }
}

/// Centre frequencies of the selected graphic grid, in Hz. The six-band
/// layout uses the even-index values of the original twelve-band preset.
pub fn frequencies(size: usize) -> &'static [f64] {
    const STANDARD: &[f64] = &[
        32., 56., 100., 180., 320., 560., 1000., 1800., 3200., 5600., 10000., 16000.,
    ];
    const TEN: &[f64] = &[
        31.5, 63., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
    ];
    const FIFTEEN: &[f64] = &[
        25., 40., 63., 100., 160., 250., 400., 630., 1000., 1600., 2500., 4000., 6300., 10000.,
        16000.,
    ];
    const THIRTY_ONE: &[f64] = &[
        20., 25., 31.5, 40., 50., 63., 80., 100., 125., 160., 200., 250., 315., 400., 500., 630.,
        800., 1000., 1250., 1600., 2000., 2500., 3150., 4000., 5000., 6300., 8000., 10000., 12500.,
        16000., 20000.,
    ];
    match size {
        6 => &[32., 100., 320., 1000., 3200., 10000.],
        10 => TEN,
        15 => FIFTEEN,
        31 => THIRTY_ONE,
        _ => STANDARD,
    }
}

fn graphic(eq: &Value) -> Vec<Band> {
    let advanced = match eq["activeGrid"].as_u64() {
        Some(10) => Some((frequencies(10), 1414. / 1000.)),
        Some(15) => Some((frequencies(15), 2.145)),
        Some(31) => Some((frequencies(31), 4.318)),
        _ => None,
    };
    let (centers, q, values, step) = advanced
        .and_then(|(hz, q)| {
            let data = &eq["grids"][hz.len().to_string()];
            let rows = data.as_array()?;
            (rows.len() == hz.len()
                && rows
                    .iter()
                    .all(|v| v.as_f64().is_some_and(|db| db.abs() <= 12.)))
            .then_some((hz, q, data, 1))
        })
        .unwrap_or((
            frequencies(12),
            1.1,
            &eq["gains"],
            if eq["bands"] == 6 { 2 } else { 1 },
        ));
    centers
        .iter()
        .enumerate()
        .step_by(step)
        .map(|(i, &hz)| Band {
            shape: Shape::Bell,
            hz,
            q,
            db: number(&values[i], -12.0..=12.0, 0.),
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Level {
    Off,
    Track,
    Album,
    Loudness(f64),
    Adaptive,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Speed {
    pub tempo: f64,
    pub semitones: f32,
    pub slowed: bool,
}

impl Speed {
    pub fn pitch_ratio(self) -> f64 {
        2_f64.powf(self.semitones as f64 / 12.) * if self.slowed { self.tempo } else { 1. }
    }
    pub fn unchanged(self) -> bool {
        self.tempo == 1. && self.semitones == 0.
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub(crate) eq: Equalizer,
    pub(crate) speed: Speed,
    pub(crate) level: Level,
    pub(crate) sleep_fade: f64,
    pub(crate) pause_disconnect: bool,
    pub(crate) cues: bool,
    pub(crate) cue_volume: f32,
    pub(crate) equal_power: bool,
    fade: f64,
    gapless: bool,
    adaptive: bool,
    skip_silence: bool,
    trim_long: bool,
    keep: HashSet<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self::from_json(&Value::Null, &Value::Null)
    }
}

impl Config {
    /// Read the existing Luma settings and the effective EQ profile.
    /// Volume and output selection are separate operations.
    pub fn from_json(s: &Value, eq: &Value) -> Self {
        let level = if s["normalize"] != true {
            Level::Off
        } else {
            match s["replayGain"].as_str() {
                Some("track") => Level::Track,
                Some("album") => Level::Album,
                Some("lufs") => Level::Loudness(number(&s["lufsTarget"], -23.0..=-10.0, -16.)),
                _ => Level::Adaptive,
            }
        };
        let slowed = s["slowed"] == true;
        let speed = Speed {
            tempo: if slowed {
                0.8
            } else {
                s["rate"]
                    .as_f64()
                    .filter(|n| *n > 0.)
                    .unwrap_or(1.)
                    .clamp(0.5, 2.)
            },
            semitones: number(&eq["pitch"], -12.0..=12.0, 0.) as f32,
            slowed,
        };
        let adaptive = s["adaptiveTransition"] == true;
        Self {
            eq: Equalizer::new(eq, slowed),
            speed,
            level,
            sleep_fade: number(&s["sleepFade"], 0.0..=12.0, 5.),
            pause_disconnect: s["pauseDisconnect"] == true,
            cues: s["sounds"] == true,
            cue_volume: number(&s["soundVolume"], 0.0..=1.0, 0.23) as f32,
            equal_power: adaptive || s["fadeCurve"] == "equalPower",
            fade: s["fade"].as_f64().unwrap_or(0.).clamp(0., 8.),
            gapless: s["gapless"] == true,
            adaptive,
            skip_silence: s["skipSilence"] == true,
            trim_long: s["trimLong"] == true,
            keep: s["keepAlbumEdges"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
        }
    }

    pub fn recommended_preamp(&self, sample_rate: u32) -> f32 {
        self.eq.recommended(sample_rate)
    }

    /// Combined PEQ response before gain, in dB. During a drag, pass the
    /// moved band as `except` to discount the contribution of its neighbours.
    pub fn peq_response(&self, sample_rate: u32, hz: f64, except: Option<usize>) -> f64 {
        if !hz.is_finite() || hz <= 0. || hz >= sample_rate as f64 / 2. {
            return 0.;
        }
        self.eq
            .peq
            .iter()
            .enumerate()
            .filter(|(index, (band, enabled))| {
                Some(*index) != except && *enabled && band.valid(sample_rate)
            })
            .map(|(_, (band, _))| band.response(sample_rate, hz))
            .sum()
    }

    pub(crate) fn analyse(&self, track: &Track) -> bool {
        let local = matches!(track.source, crate::Source::File(_));
        if !local && track.duration > 720. {
            return false;
        }
        ((self.skip_silence || self.trim_long) && !self.keep_edges(&track.meta))
            || local && (self.adaptive || matches!(self.level, Level::Loudness(_)))
    }

    /// The original source interval in seconds. Zero end means duration unknown.
    pub fn window(&self, t: &Track) -> (f64, f64) {
        let duration = t.duration;
        if !(self.trim_long || self.skip_silence) || self.keep_edges(&t.meta) {
            return (0., duration);
        }
        let info = &t.meta["analysis"];
        let from = info[if self.trim_long { "intro" } else { "first" }]
            .as_f64()
            .unwrap_or(0.);
        let to = info[if self.trim_long { "outro" } else { "last" }]
            .as_f64()
            .unwrap_or(0.);
        let start = if from > 0.5 && from < duration {
            from
        } else {
            0.
        };
        let end = if duration > 8. && to > start && to < duration {
            to
        } else {
            duration
        };
        (start, end)
    }

    fn keep_edges(&self, t: &Value) -> bool {
        if self.keep.is_empty() {
            return false;
        }
        if let Some(id) = album_id(t) {
            return self.keep.contains(&format!("id:{id}"));
        }
        if let (Some(artist), Some(album)) = (nonempty(t, "artist"), nonempty(t, "album")) {
            self.keep
                .contains(&serde_json::json!([artist, album]).to_string())
        } else {
            false
        }
    }

    /// Planned overlap on the output clock, independent of source sample rates.
    pub fn transition_seconds(&self, left: &Track, right: &Track) -> f64 {
        if (left.duration > 0. && left.duration <= 8.)
            || (self.gapless || self.adaptive) && same_album(&left.meta, &right.meta)
        {
            return 0.;
        }
        let mut seconds = if self.gapless {
            self.fade.max(0.38)
        } else {
            self.fade
        };
        if self.adaptive {
            let a = bpm(&left.meta);
            let b = bpm(&right.meta);
            let beats = if a > 0. && b > 0. && (a - b).abs() > a.min(b) * 0.15 {
                2.
            } else {
                8.
            };
            let tempo = if a > 0. { a } else { b };
            if tempo > 0. {
                seconds = beats * 60. / (tempo * self.speed.tempo);
            } else if seconds == 0. {
                seconds = 2.;
            }
        }
        for track in [left, right] {
            let (start, end) = self.window(track);
            if end > start {
                seconds = seconds.min((end - start) / (3. * self.speed.tempo));
            }
        }
        seconds.min(8.)
    }
}

fn nonempty<'a>(t: &'a Value, key: &str) -> Option<&'a str> {
    t[key].as_str().filter(|s| !s.is_empty())
}
fn album_id(t: &Value) -> Option<String> {
    nonempty(t, "albumId").map(str::to_owned).or_else(|| {
        t["albumId"]
            .as_u64()
            .filter(|n| *n > 0)
            .map(|n| n.to_string())
    })
}
fn same_album(a: &Value, b: &Value) -> bool {
    if !a["id"].is_null() && a["id"] == b["id"] {
        return false;
    }
    if let (Some(l), Some(r)) = (album_id(a), album_id(b)) {
        return l == r;
    }
    nonempty(a, "album").is_some()
        && nonempty(a, "artist").is_some()
        && a["album"] == b["album"]
        && a["artist"] == b["artist"]
}
fn bpm(t: &Value) -> f64 {
    t["bpm"]
        .as_f64()
        .or_else(|| t["bpm"].as_str()?.parse().ok())
        .filter(|n| *n > 0.)
        .or_else(|| t["analysis"]["bpm"].as_f64())
        .filter(|n| (30.0..=300.0).contains(n))
        .unwrap_or(0.)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Source;
    use serde_json::json;

    #[test]
    fn graphic_headroom_matches_legacy_js_for_every_grid() {
        // Values evaluated against src/dsp.mjs::eqPlan for this exact input.
        for (size, headroom) in [
            (6, -12.2),
            (10, -13.7),
            (12, -12.9),
            (15, -13.8),
            (31, -13.9),
        ] {
            let gains: Vec<_> = (0..12).map(|i| i % 5 - 1).collect();
            let extended: Vec<_> = (0..size).map(|i| i % 6 - 1).collect();
            let mut eq = json!({
                "bands":size,"gains":gains,"activeGrid":size,"auto":true,"bass":2,
                "peq":[{"hz":200,"db":4,"q":2,"enabled":false},{"hz":880,"db":-2,"q":1},{"hz":18500,"db":2,"q":1}],
                "effect":"Высокие частоты","treble":1
            });
            eq["grids"][size.to_string()] = json!(extended);
            let config = Config::from_json(&Value::Null, &eq);
            assert_eq!(config.eq.graphic.len(), size as usize);
            assert_eq!(config.recommended_preamp(44100), headroom);
            assert_eq!(config.recommended_preamp(48000), headroom);
            assert!((config.recommended_preamp(22050) - headroom - 2.).abs() < 0.0001);
            eq["peqBypass"] = json!(true);
            let bypass = Config::from_json(&Value::Null, &eq);
            assert_eq!(bypass.recommended_preamp(44100), headroom);
        }
    }

    fn track(id: u64, album: &str, duration: f64) -> Track {
        let mut t = Track::new(id, Source::File("test".into()));
        t.duration = duration;
        t.meta = json!({"id":id,"albumId":album,"bpm":120,"analysis":{"intro":12,"outro":100,"first":1,"last":110}});
        t
    }
    #[test]
    fn trim_and_automatic_transitions_respect_album_edges_and_rate() {
        let left = track(1, "a", 120.);
        let mut right = track(2, "b", 30.);
        let config = Config::from_json(
            &json!({"fade":2,"gapless":true,"skipSilence":true}),
            &Value::Null,
        );
        assert_eq!(config.window(&left), (1., 110.));
        assert_eq!(config.transition_seconds(&left, &right), 2.);
        let adaptive = Config::from_json(
            &json!({"adaptiveTransition":true,"trimLong":true,"rate":2,"keepAlbumEdges":["id:b"]}),
            &Value::Null,
        );
        assert_eq!(adaptive.window(&left), (12., 100.));
        assert_eq!(adaptive.window(&right), (0., 30.));
        assert_eq!(adaptive.transition_seconds(&left, &right), 2.);
        right.meta["bpm"] = json!(90);
        assert_eq!(adaptive.transition_seconds(&left, &right), 0.5);
        right.meta["albumId"] = json!("a");
        assert_eq!(adaptive.transition_seconds(&left, &right), 0.);
        assert_eq!(config.transition_seconds(&left, &right), 0.);
        assert_eq!(adaptive.transition_seconds(&track(3, "c", 8.), &right), 0.);
    }
    #[test]
    fn invalid_fields_use_conservative_defaults() {
        let config = Config::from_json(
            &json!({"rate":99,"normalize":true,"replayGain":"lufs","lufsTarget":-50}),
            &json!({"width":9,"balance":-2,"pitch":99,"auto":false,"preamp":40,"profile":"Sony WH-1000XM5",
                "activeGrid":31,"grids":{"31":[90]},"peq":[{"hz":1,"db":100,"q":0}]}),
        );
        assert_eq!(config.eq.matrix, [1., 0., 0., 1.]);
        assert_eq!(config.eq.graphic.len(), 12);
        assert_eq!(config.eq.profile.len(), 10);
        assert!(config.eq.peq.is_empty());
        assert_eq!(config.eq.preamp, None);
        assert_eq!(config.speed.tempo, 2.);
        assert_eq!(config.level, Level::Loudness(-16.));
        assert!(!config.cues);
    }
}
