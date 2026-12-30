#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
mod analysis;
mod calibration;
mod config;
mod decode;
mod dsp;
mod http;
mod mixer;
mod output;
#[cfg(test)]
#[path = "../tests/common/pcm.rs"]
mod pcm;
mod rate;
mod runtime;
mod stream;

pub use config::{Config, frequencies, headphone_profiles};

use std::collections::VecDeque;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Sender, TrySendError, bounded};
use serde_json::Value;

type Frame = [f32; 2];
type Result<T> = std::result::Result<T, AudioError>;

/// A file handle resolved by the library, or the application's authenticated
/// loopback endpoint. URLs and paths intentionally have no `Debug` output.
#[derive(Clone, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    LocalUrl(String),
}

/// Give every queue entry its own serial, including repeats of one recording.
#[derive(Clone)]
pub struct Track {
    pub serial: u64,
    pub source: Source,
    /// Position in the original recording, in seconds.
    pub start: f64,
    /// Duration hint until the decoder has inspected the media.
    pub duration: f64,
    /// Existing Luma metadata, including replayGain and optional analysis.
    pub meta: Value,
}

impl Track {
    pub fn new(serial: u64, source: Source) -> Self {
        Self {
            serial,
            source,
            start: 0.,
            duration: 0.,
            meta: Value::Null,
        }
    }

    fn validate(mut self) -> Result<Self> {
        match &self.source {
            Source::File(path) if path.as_os_str().is_empty() => {
                return Err(AudioError::InvalidSource);
            }
            Source::LocalUrl(url) => http::validate_url(url)?,
            _ => {}
        }
        if !(0.0..=604_800.0).contains(&self.start) {
            return Err(AudioError::InvalidValue);
        }
        if !(0.0 < self.duration && self.duration.is_finite()) {
            self.duration = self.meta["seconds"]
                .as_f64()
                .filter(|s| *s > 0.)
                .unwrap_or(0.);
        }
        Ok(self)
    }
}

/// No transport or decoder errors containing the original URL escape this API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioError {
    InvalidSource,
    InvalidValue,
    Unavailable,
    Missing,
    Login,
    Expired,
    Offline,
    Timeout,
    Unsupported,
    Corrupt,
    Device,
    Busy,
    Closed,
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSource => "Нужен файл или адрес локального сервиса Luma",
            Self::InvalidValue => "Проверьте параметры воспроизведения",
            Self::Unavailable => "Запись недоступна",
            Self::Missing => "Файл не найден или нет доступа на чтение",
            Self::Login => "Войдите в Яндекс Музыку ещё раз",
            Self::Expired => "Ссылка на запись устарела",
            Self::Offline => "Проверьте подключение к сети",
            Self::Timeout => "Сервис не ответил вовремя. Повторите попытку",
            Self::Unsupported => "Аудиоформат пока не поддерживается",
            Self::Corrupt => "Не удалось прочитать аудиоданные",
            Self::Device => "Проверьте устройство вывода звука",
            Self::Busy => "Аудиодвижок занят. Повторите попытку",
            Self::Closed => "Аудиодвижок остановлен",
        })
    }
}
impl std::error::Error for AudioError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sleep {
    #[default]
    Off,
    EndOfTrack,
    After(Duration),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    PreviewStarted {
        serial: u64,
    },
    PreviewEnded {
        serial: u64,
    },
    PreviewFailed {
        serial: u64,
        error: AudioError,
    },
    Started {
        serial: u64,
    },
    Ended {
        serial: u64,
    },
    /// The prepared entry has started. Advance the queue without a second play.
    Transition {
        from: u64,
        to: u64,
    },
    /// The prepared slot was invalidated before a manual skip reached the
    /// mixer. The caller can resolve the selected occurrence normally.
    AdvanceMissed {
        to: u64,
    },
    Failed {
        serial: u64,
        error: AudioError,
    },
    Retrying {
        serial: u64,
        attempt: u8,
        error: AudioError,
    },
    SleepElapsed {
        serial: u64,
    },
    DeviceChanged {
        device: Option<OutputDevice>,
        paused: bool,
    },
    /// The requested selector was validated, including a change between the
    /// system-default route and a fixed ID for the same physical endpoint.
    OutputSelected {
        id: Option<String>,
    },
    /// Selection failed without changing the existing stream or queue.
    OutputFailed {
        error: AudioError,
    },
    DevicesUpdated,
    DevicesFailed {
        error: AudioError,
    },
    Analysed {
        serial: u64,
        measurement: Value,
    },
}

#[derive(Clone, Debug)]
pub struct Diagnostics {
    /// Output rate in Hz. Zero before the first output has opened.
    pub rate: u32,
    pub source_rate: u32,
    pub source_channels: usize,
    pub bits: u32,
    pub codec: &'static str,
    pub rate_factor: f64,
    /// End of the current playable interval after silence trimming, in source seconds.
    pub playback_end: f64,
    pub level: &'static str,
    /// Current linear gain applied by the selected normalizer.
    pub gain: f32,
    /// EQ preamplifier in dB.
    pub preamp: f32,
    pub filters: usize,
    pub volume: f32,
    pub sleep: f32,
    /// Pitch adjustment in semitones.
    pub pitch: f32,
    pub device: Option<OutputDevice>,
    pub underruns: u64,
    /// Rounded up. A zero value means there are no frames awaiting output.
    pub buffered_ms: u32,
    /// Conservative duration of decoded music in RAM before the mixer.
    pub read_ahead_ms: u32,
    /// Number of sequential future decks with real playable samples (0–2).
    pub prepared_count: u8,
    /// There is enough decoded audio to allow another background request.
    pub preload_ready: bool,
    /// The playing network stream is running short of data.
    pub preload_pressure: bool,
}

impl Default for Diagnostics {
    fn default() -> Self {
        Self {
            rate: 0,
            source_rate: 0,
            source_channels: 0,
            bits: 0,
            codec: "",
            rate_factor: 1.,
            playback_end: 0.,
            level: "off",
            gain: 1.,
            preamp: 0.,
            filters: 0,
            volume: 0.7,
            sleep: 1.,
            pitch: 0.,
            device: None,
            underruns: 0,
            buffered_ms: 0,
            read_ahead_ms: 0,
            prepared_count: 0,
            preload_ready: false,
            preload_pressure: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Preview {
    pub serial: u64,
    pub elapsed: f64,
    pub duration: f64,
    pub playing: bool,
    pub loading: bool,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub preview: Option<Preview>,
    pub serial: u64,
    pub playing: bool,
    pub loading: bool,
    pub elapsed: f64,
    pub duration: f64,
    pub peak: Frame,
    /// Logarithmically grouped FFT bins, normalized to 0..1.
    pub spectrum: [f32; 64],
    pub diagnostics: Diagnostics,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            preview: None,
            serial: 0,
            playing: false,
            loading: false,
            elapsed: 0.,
            duration: 0.,
            peak: [0.; 2],
            spectrum: [0.; 64],
            diagnostics: Diagnostics::default(),
        }
    }
}

enum Command {
    Play(Track),
    Preview(Track, f64),
    StopPreview,
    Prepare(Track),
    PrepareAfter(u64, Track),
    Advance(u64, u64),
    ClearNext,
    ClearFollowing,
    Pause,
    Resume,
    Seek(f64),
    Stop,
    Volume(f32),
    Spectrum(bool),
    Configure(Config),
    Sleep(Sleep),
    SetDevice(Option<String>),
    RestoreDevice(Option<String>),
    RefreshDevices,
    Calibration(Option<u32>),
}

#[derive(Default)]
struct Shared {
    snapshot: Snapshot,
    snapshot_ready: bool,
    devices: Vec<OutputDevice>,
    events: VecDeque<Event>,
}

impl Shared {
    fn push(&mut self, event: Event) {
        if self.events.len() == 128 {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }
}

type SharedState = Arc<Mutex<Shared>>;

/// A handle to one playback session. Commands enqueue work without opening
/// devices, reading files, making HTTP requests or allocating DSPs on the UI.
pub struct Engine {
    tx: Sender<Command>,
    shared: SharedState,
    shutdown: Sender<()>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Engine {
    /// Route to the Windows shared mixer on first play.
    pub fn new() -> Result<Self> {
        Self::spawn(None)
    }

    /// Use a real-time clock and discard output. Never accesses a hardware device.
    pub fn silent(sample_rate: u32) -> Result<Self> {
        if !(8_000..=192_000).contains(&sample_rate) {
            return Err(AudioError::InvalidValue);
        }
        Self::spawn(Some(sample_rate))
    }

    fn spawn(silent_rate: Option<u32>) -> Result<Self> {
        let shared = SharedState::default();
        let state = shared.clone();
        let (tx, rx) = bounded(128);
        let (shutdown, quit) = bounded(1);
        let thread = thread::Builder::new()
            .name("luma-audio".into())
            .spawn(move || runtime::run(state, rx, quit, silent_rate))
            .map_err(|_| AudioError::Closed)?;
        Ok(Self {
            tx,
            shared,
            shutdown,
            thread: Some(thread),
        })
    }

    fn send(&self, cmd: Command) -> Result<()> {
        self.tx.try_send(cmd).map_err(|err| match err {
            TrySendError::Full(_) => AudioError::Busy,
            TrySendError::Disconnected(_) => AudioError::Closed,
        })
    }

    pub fn play(&self, track: Track) -> Result<()> {
        self.send(Command::Play(track.validate()?))
    }
    /// Temporarily play a segment from track.start, without advancing the main queue.
    pub fn preview(&self, track: Track, seconds: f64) -> Result<()> {
        if !(0.01..=86_400.0).contains(&seconds) {
            return Err(AudioError::InvalidValue);
        }
        self.send(Command::Preview(track.validate()?, seconds))
    }
    pub fn stop_preview(&self) -> Result<()> {
        self.send(Command::StopPreview)
    }
    pub fn prepare(&self, track: Track) -> Result<()> {
        self.send(Command::Prepare(track.validate()?))
    }
    /// Stage one more deck behind an already prepared entry. The predecessor
    /// serial prevents a slow answer from attaching to an unrelated queue.
    pub fn prepare_after(&self, predecessor: u64, track: Track) -> Result<()> {
        if predecessor == 0 || predecessor == track.serial {
            return Err(AudioError::InvalidValue);
        }
        self.send(Command::PrepareAfter(predecessor, track.validate()?))
    }
    /// Hand off immediately to an already decoded track without reopening it.
    pub fn advance(&self, from: u64, to: u64) -> Result<()> {
        if from == 0 || to == 0 || from == to {
            return Err(AudioError::InvalidValue);
        }
        self.send(Command::Advance(from, to))
    }
    pub fn clear_next(&self) -> Result<()> {
        self.send(Command::ClearNext)
    }
    pub fn clear_following(&self) -> Result<()> {
        self.send(Command::ClearFollowing)
    }
    pub fn pause(&self) -> Result<()> {
        self.send(Command::Pause)
    }
    pub fn resume(&self) -> Result<()> {
        self.send(Command::Resume)
    }
    pub fn stop(&self) -> Result<()> {
        self.send(Command::Stop)
    }
    pub fn seek(&self, seconds: f64) -> Result<()> {
        if !(0.0..=604_800.0).contains(&seconds) {
            return Err(AudioError::InvalidValue);
        }
        self.send(Command::Seek(seconds))
    }
    pub fn volume(&self, value: f32) -> Result<()> {
        if !(0.0..=1.0).contains(&value) {
            return Err(AudioError::InvalidValue);
        }
        self.send(Command::Volume(value))
    }
    /// Enable frequency analysis only while a spectrum is on screen. The
    /// level meter and audio signal are independent. Enabled by default.
    pub fn set_spectrum_enabled(&self, enabled: bool) -> Result<()> {
        self.send(Command::Spectrum(enabled))
    }
    pub fn configure(&self, config: Config) -> Result<()> {
        self.send(Command::Configure(config))
    }
    pub fn sleep(&self, sleep: Sleep) -> Result<()> {
        self.send(Command::Sleep(sleep))
    }
    pub fn set_device(&self, id: Option<String>) -> Result<()> {
        self.send(Command::SetDevice(id))
    }
    /// Restore a profile while stopped. An unavailable fixed output must not
    /// silently fall through to the system speakers. No stream is activated.
    pub fn restore_device(&self, id: Option<String>) -> Result<()> {
        self.send(Command::RestoreDevice(id))
    }
    pub fn refresh_devices(&self) -> Result<()> {
        self.send(Command::RefreshDevices)
    }
    /// Play a one-second reference only after an explicit "Listen" gesture.
    /// This does not start a media session. None cancels the reference.
    pub fn calibration(&self, hz: Option<u32>) -> Result<()> {
        if hz.is_some_and(|f| !matches!(f, 125 | 500 | 2000 | 8000)) {
            return Err(AudioError::InvalidValue);
        }
        self.send(Command::Calibration(hz))
    }
    pub fn devices(&self) -> Vec<OutputDevice> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .devices
            .clone()
    }
    pub fn snapshot(&self) -> Snapshot {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot
            .clone()
    }
    /// Return the latest publication once, coalescing any unread meters.
    /// Intended for one UI observer. This leaves the event queue untouched.
    pub fn poll_snapshot(&self) -> Option<Snapshot> {
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut state.snapshot_ready).then(|| state.snapshot.clone())
    }
    pub fn poll(&self) -> Option<Event> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .events
            .pop_front()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.shutdown.try_send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
