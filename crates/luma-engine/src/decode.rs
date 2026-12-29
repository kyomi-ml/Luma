//! Demux, decode and fold down one packet at a time. Album padding and
//! encoder delay are trimmed by the decoder according to packet metadata.
use std::fs::File;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use symphonia::core::{
    audio::{Channels, Position},
    codecs::{audio::AudioDecoder, registry::CodecRegistry},
    common::{Limit, Tier},
    errors::Error,
    formats::{FormatReader, SeekMode, SeekTo, TrackType, probe::Hint},
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    units::{Time, TimeBase},
};
use symphonia_opus::OpusDecoder;

use super::{AudioError, Frame, Result, Source, http::RangeSource};

pub(crate) trait Pcm {
    /// Read up to out.len() stereo frames. A zero return signals actual EOF.
    fn read(&mut self, out: &mut [Frame]) -> Result<usize>;
}

#[derive(Default, Debug, Clone, Copy)]
pub(crate) struct Info {
    pub rate: u32,
    pub channels: usize,
    pub bits: u32,
    pub codec: &'static str,
    pub duration: f64,
}

pub(crate) struct Decoder {
    pub info: Info,
    demux: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    id: u32,
    time_base: Option<TimeBase>,
    seek: Option<f64>,
    cancel: Arc<AtomicBool>,
    samples: Vec<f32>,
    matrix: Vec<Frame>,
    index: usize,
}

fn codec_error(error: Error) -> AudioError {
    match error {
        Error::IoError(err) => err
            .get_ref()
            .and_then(|e| e.downcast_ref::<AudioError>())
            .copied()
            .unwrap_or(AudioError::Corrupt),
        Error::Unsupported(_) => AudioError::Unsupported,
        _ => AudioError::Corrupt,
    }
}

fn registry() -> &'static CodecRegistry {
    static REGISTRY: OnceLock<CodecRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
        codecs
    })
}

impl Decoder {
    pub fn open(
        source: &Source,
        start: f64,
        cancel: Arc<AtomicBool>,
        speculative: Option<Arc<AtomicBool>>,
    ) -> Result<Self> {
        Self::open_inner(source, start, cancel, false, speculative)
    }

    pub fn analysis(source: &Source, cancel: Arc<AtomicBool>) -> Result<Self> {
        Self::open_inner(source, 0., cancel, true, None)
    }

    fn open_inner(
        source: &Source,
        start: f64,
        cancel: Arc<AtomicBool>,
        analysis: bool,
        speculative: Option<Arc<AtomicBool>>,
    ) -> Result<Self> {
        let mut hint = Hint::new();
        let media: Box<dyn MediaSource> = match source {
            Source::File(path) => {
                if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
                    hint.with_extension(ext);
                }
                let file = File::open(path).map_err(|_| AudioError::Missing)?;
                if !file.metadata().is_ok_and(|m| m.is_file()) {
                    return Err(AudioError::Missing);
                }
                Box::new(file)
            }
            Source::LocalUrl(url) => {
                let source = RangeSource::open(url, cancel.clone(), speculative)?;
                if analysis && source.byte_len().is_none_or(|len| len > 120_000_000) {
                    return Err(AudioError::Unsupported);
                }
                Box::new(source)
            }
        };
        Self::from_media(media, &hint, start, cancel)
    }

    pub fn from_media(
        media: Box<dyn MediaSource>,
        hint: &Hint,
        start: f64,
        cancel: Arc<AtomicBool>,
    ) -> Result<Self> {
        let seekable = media.is_seekable();
        let stream = MediaSourceStream::new(media, Default::default());
        let mut meta = MetadataOptions::default();
        meta.limit_visual_bytes = Limit::Maximum(0);
        meta.limit_tag_bytes = Limit::Maximum(64 * 1024);
        let mut demux = symphonia::default::get_probe()
            .probe(hint, stream, Default::default(), meta)
            .map_err(codec_error)?;
        let track = demux
            .default_track(TrackType::Audio)
            .ok_or(AudioError::Unsupported)?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or(AudioError::Unsupported)?;
        if params.channels.as_ref().is_some_and(|c| c.count() > 32)
            || params.max_frames_per_packet.is_some_and(|n| n > 1_048_576)
        {
            return Err(AudioError::Unsupported);
        }
        let decoder = registry()
            .make_audio_decoder(params, &Default::default())
            .map_err(codec_error)?;
        let id = track.id;
        let time_base = track.time_base;
        let duration = track
            .duration
            .and_then(|d| time_base?.calc_duration(d))
            .map(|d| d.as_secs_f64())
            .or_else(|| {
                Some(track.num_frames? as f64 / params.sample_rate.filter(|r| *r > 0)? as f64)
            })
            .filter(|s| *s > 0.)
            .or_else(|| {
                // Matroska/WebM commonly stores duration on the segment.
                let info = demux.media_info();
                Some(info.time_base?.calc_duration(info.duration?)?.as_secs_f64())
            })
            .unwrap_or(0.);
        let info = Info {
            codec: decoder.codec_info().short_name,
            bits: params.bits_per_sample.unwrap_or(0),
            duration,
            ..Info::default()
        };
        if start > 0. && seekable && time_base.is_some() && (duration == 0. || start < duration) {
            let time = Time::try_from_secs_f64(start).ok_or(AudioError::InvalidValue)?;
            match demux.seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(id),
                },
            ) {
                Ok(_) => {}
                // Some containers have no random access index. Fall back to
                // decoding until the requested timestamp without storing it.
                Err(Error::SeekError(_) | Error::Unsupported(_)) => {}
                Err(err) => return Err(codec_error(err)),
            }
        }
        let mut source = Self {
            info,
            demux,
            decoder,
            id,
            time_base,
            seek: (start > 0.).then_some(start),
            cancel,
            samples: vec![],
            matrix: vec![],
            index: 0,
        };
        // Open is not successful until at least one audio packet decodes.
        // Obtain the actual sample rate even for incomplete container headers.
        if !source.next_packet()? {
            return Err(AudioError::Corrupt);
        }
        Ok(source)
    }

    fn next_packet(&mut self) -> Result<bool> {
        let mut errors = 0;
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(AudioError::Closed);
            }
            let Some(packet) = self.demux.next_packet().map_err(codec_error)? else {
                self.samples.clear();
                self.index = 0;
                return Ok(false);
            };
            if packet.track_id != self.id {
                continue;
            }
            let audio = match self.decoder.decode(&packet) {
                Ok(audio) => audio,
                Err(Error::DecodeError(_)) if errors < 8 => {
                    errors += 1;
                    continue;
                }
                Err(error) => return Err(codec_error(error)),
            };
            let rate = audio.spec().rate();
            let channels = audio.spec().channels().count();
            if !(8000..=384_000).contains(&rate)
                || !(1..=32).contains(&channels)
                || audio.samples_interleaved() > 2 * 1024 * 1024
            {
                return Err(AudioError::Unsupported);
            }
            if self.info.rate == 0 {
                self.info.rate = rate;
                self.info.channels = channels;
                if channels > 2 {
                    self.matrix = downmix(audio.spec().channels());
                }
            } else if self.info.rate != rate || self.info.channels != channels {
                return Err(AudioError::Unsupported);
            }
            if audio.frames() == 0 {
                continue;
            }
            self.index = 0;
            if let Some(seconds) = self.seek {
                let pts = self
                    .time_base
                    .and_then(|b| b.calc_time(packet.pts))
                    .map(|t| t.as_secs_f64().max(0.));
                let before = (seconds - pts.unwrap_or(0.)).max(0.);
                let skip = (before * rate as f64).round() as usize;
                if skip >= audio.frames() {
                    if pts.is_none() {
                        self.seek = Some((skip - audio.frames()) as f64 / rate as f64);
                    }
                    continue;
                }
                self.index = skip * channels;
                self.seek = None;
            }
            self.samples.resize(audio.samples_interleaved(), 0.);
            audio.copy_to_slice_interleaved(&mut self.samples);
            return Ok(true);
        }
    }
}

impl Pcm for Decoder {
    fn read(&mut self, out: &mut [Frame]) -> Result<usize> {
        if self.index == self.samples.len() && !self.next_packet()? {
            return Ok(0);
        }
        let channels = self.info.channels;
        let n = ((self.samples.len() - self.index) / channels).min(out.len());
        let from = &self.samples[self.index..self.index + n * channels];
        for (frame, s) in out.iter_mut().zip(from.chunks_exact(channels)) {
            let pair = match s {
                [v] => [*v; 2],
                [l, r] => [*l, *r],
                _ => {
                    let mut sum = [0.; 2];
                    for (ch, weight) in s.iter().zip(&self.matrix) {
                        sum[0] += ch * weight[0];
                        sum[1] += ch * weight[1];
                    }
                    sum
                }
            };
            *frame = pair.map(|x| {
                if x.is_finite() {
                    x.clamp(-16., 16.)
                } else {
                    0.
                }
            });
        }
        self.index += n * channels;
        Ok(n)
    }
}

/// Preserve centre and surrounds for multichannel sources. LFE is deliberately
/// omitted as there is no separate low-frequency output on the stereo bus.
fn downmix(channels: &Channels) -> Vec<Frame> {
    use std::f32::consts::FRAC_1_SQRT_2 as SIDE;
    let mut weights = if let Channels::Positioned(positions) = channels {
        positions
            .iter()
            .map(|pos| match pos {
                Position::FRONT_LEFT => [1., 0.],
                Position::FRONT_RIGHT => [0., 1.],
                Position::REAR_LEFT | Position::SIDE_LEFT | Position::FRONT_LEFT_CENTER => {
                    [SIDE, 0.]
                }
                Position::REAR_RIGHT | Position::SIDE_RIGHT | Position::FRONT_RIGHT_CENTER => {
                    [0., SIDE]
                }
                Position::LFE1 | Position::LFE2 => [0., 0.],
                _ => [SIDE, SIDE],
            })
            .collect::<Vec<_>>()
    } else {
        (0..channels.count())
            .map(|i| if i % 2 == 0 { [1., 0.] } else { [0., 1.] })
            .collect::<Vec<_>>()
    };
    let peak = (0..2)
        .map(|i| weights.iter().map(|v| v[i]).sum::<f32>())
        .fold(1., f32::max);
    for w in &mut weights {
        w[0] /= peak;
        w[1] /= peak;
    }
    weights
}
