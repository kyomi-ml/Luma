//! Command and event ownership. Only this worker mutates playback state.
use super::{
    AudioError, Command, Event, OutputDevice, Result, SharedState,
    mixer::Mixer,
    output::{self, Output},
};
use crossbeam_channel::{Receiver, bounded, select_biased};
use std::thread;
use std::time::{Duration, Instant};

const METER_INTERVAL: Duration = Duration::from_millis(28);
const RELEASE_AFTER: Duration = Duration::from_millis(350);

pub(crate) fn run(
    shared: SharedState,
    commands: Receiver<Command>,
    quit: Receiver<()>,
    silent: Option<u32>,
) {
    let mut runtime = Runtime::new(shared, silent);
    let mut pending = None;
    loop {
        if quit.try_recv().is_ok() {
            return;
        }
        let mut changed = false;
        for _ in 0..64 {
            let Some(cmd) = pending.take().or_else(|| commands.try_recv().ok()) else {
                break;
            };
            runtime.command(cmd);
            changed = true;
        }
        let wait = runtime.process(changed);
        select_biased! {
            recv(quit)->_=>return,
            recv(commands)->cmd=>{
                let Ok(cmd)=cmd else{return;};
                pending=Some(cmd);
            },
            default(wait)=>{},
        }
    }
}

struct Runtime {
    shared: SharedState,
    silent: Option<u32>,
    selected: Option<String>,
    device: Option<OutputDevice>,
    tracking_route: bool,
    opened: bool,
    output: Option<Output>,
    scan: Option<Receiver<Result<Vec<OutputDevice>>>>,
    recovered: Option<Instant>,
    mixer: Mixer,
    last_update: Instant,
    last_output: Instant,
    delayed: Option<(Instant, Event)>,
}

impl Runtime {
    fn new(shared: SharedState, silent: Option<u32>) -> Self {
        Self {
            shared,
            silent,
            selected: None,
            device: None,
            tracking_route: false,
            opened: false,
            output: None,
            scan: None,
            recovered: None,
            mixer: Mixer::new(silent.unwrap_or(48000)),
            last_update: Instant::now(),
            last_output: Instant::now(),
            delayed: None,
        }
    }

    fn failure(&mut self, serial: u64, error: AudioError) {
        self.mixer.events.push(Event::Failed { serial, error });
    }

    fn scan_devices(&mut self) {
        if self.scan.is_some() {
            return;
        }
        let silent = self.silent;
        let (tx, rx) = bounded(1);
        let spawn = thread::Builder::new()
            .name("luma-devices".into())
            .spawn(move || {
                let _ = tx.send(output::devices(silent));
            });
        if spawn.is_ok() {
            self.scan = Some(rx);
        } else {
            self.mixer.events.push(Event::DevicesFailed {
                error: AudioError::Device,
            });
        }
    }

    fn receive_devices(&mut self) {
        let Some(rx) = &self.scan else {
            return;
        };
        let devices = match rx.try_recv() {
            Ok(Ok(list)) => list,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
            _ => {
                self.scan = None;
                self.mixer.events.push(Event::DevicesFailed {
                    error: AudioError::Device,
                });
                return;
            }
        };
        self.scan = None;
        if self.output.is_none() && self.tracking_route {
            self.idle_route(&devices);
        }
        self.store_devices(devices);
    }

    fn store_devices(&mut self, devices: Vec<OutputDevice>) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .devices = devices;
        self.mixer.events.push(Event::DevicesUpdated);
    }

    fn idle_route(&mut self, devices: &[OutputDevice]) {
        let wanted = self.selected.as_deref();
        if let Some(device) = devices
            .iter()
            .find(|d| wanted.map_or(d.is_default, |id| id == d.id))
        {
            self.identify(device.clone());
        } else if !self.tracking_route || self.device.is_some() {
            self.lost_device();
        }
    }

    fn lost_device(&mut self) {
        self.tracking_route = true;
        self.mixer.preview_failed(AudioError::Device);
        self.mixer.protect_output(true);
        self.device = None;
        self.opened = false;
        self.mixer.events.push(Event::DeviceChanged {
            device: None,
            paused: true,
        });
    }

    fn identify(&mut self, device: OutputDevice) {
        self.tracking_route = true;
        let changed = self.device.as_ref().is_some_and(|d| d.id != device.id);
        let announce = self.device.as_ref() != Some(&device);
        if changed {
            self.opened = false;
            // A disconnected headset must never send a loud signal to new
            // speakers. Preserve mute. Per-output profiles are UI-owned.
            self.mixer
                .protect_output(self.mixer.config.pause_disconnect);
        }
        self.device = Some(device);
        if announce {
            self.mixer.events.push(Event::DeviceChanged {
                device: self.device.clone(),
                paused: self.mixer.paused,
            });
        }
    }

    fn unheard(&self) -> usize {
        if self.mixer.running() {
            self.output.as_ref().map_or(0, Output::pending)
        } else {
            0
        }
    }
    fn replace(&mut self, next: Output, discarded: usize) {
        self.identify(next.device.clone());
        self.mixer.set_rate(next.rate, discarded);
        self.output = Some(next);
        self.opened = true;
    }

    fn open(&mut self) -> Result<()> {
        if self.output.is_none() {
            let output = Output::open(self.silent, self.selected.as_deref())?;
            self.replace(output, 0);
        }
        self.last_output = Instant::now();
        Ok(())
    }

    fn recover(&mut self) {
        let discarded = self.unheard();
        self.output = None;
        let now = Instant::now();
        if self
            .recovered
            .is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(2))
        {
            self.recovered = Some(now);
            if let Ok(output) = Output::open(self.silent, self.selected.as_deref()) {
                self.replace(output, discarded);
                self.scan_devices();
                return;
            }
        }
        self.lost_device();
        self.failure(self.mixer.serial(), AudioError::Device);
    }

    fn restore_device(&mut self, id: Option<String>) {
        if self.mixer.has_track() || self.mixer.needs_output() {
            self.select_device(id);
            return;
        }
        self.scan = None;
        self.output = None;
        self.device = None;
        self.tracking_route = false;
        self.opened = false;
        self.selected = id;
        self.mixer.protect_output(true);
        // Reading names here does not activate the device. Keep an unavailable
        // saved selector to prevent a later play reaching other speakers.
        match output::devices(self.silent) {
            Ok(devices) => {
                self.idle_route(&devices);
                self.store_devices(devices);
            }
            Err(error) => {
                self.lost_device();
                self.mixer.events.push(Event::DevicesFailed { error });
            }
        }
    }
    fn select_device(&mut self, id: Option<String>) {
        let result = self.try_select_device(id.clone());
        self.mixer.events.push(match result {
            Ok(()) => Event::OutputSelected { id },
            Err(error) => Event::OutputFailed { error },
        });
    }
    fn try_select_device(&mut self, id: Option<String>) -> Result<()> {
        if id == self.selected && self.device.is_some() {
            return Ok(());
        }
        if self.output.is_none() {
            let devices = output::devices(self.silent)?;
            let selected = devices
                .iter()
                .find(|d| id.as_ref().map_or(d.is_default, |id| id == &d.id))
                .cloned();
            self.store_devices(devices);
            let device = selected.ok_or(AudioError::Device)?;
            self.selected = id;
            self.identify(device);
            return Ok(());
        }
        // Validate the new endpoint before relinquishing a working stream.
        // No samples are submitted to a device merely on selection.
        let output = Output::open(self.silent, id.as_deref())?;
        self.selected = id;
        self.replace(output, self.unheard());
        Ok(())
    }

    fn invalidate(&mut self) {
        self.delayed = None;
        if let Some(output) = &mut self.output {
            output.invalidate();
        }
    }

    fn command(&mut self, cmd: Command) {
        match cmd {
            Command::Preview(track, seconds) => {
                let serial = track.serial;
                if let Err(error) = self.open().and_then(|_| self.mixer.preview(track, seconds)) {
                    self.mixer
                        .events
                        .push(Event::PreviewFailed { serial, error });
                }
            }
            Command::StopPreview => self.mixer.stop_preview(),
            Command::Play(track) => {
                let serial = track.serial;
                self.invalidate();
                if let Err(error) = self.open().and_then(|_| self.mixer.play(track)) {
                    self.mixer.stop();
                    self.failure(serial, error);
                }
            }
            Command::Prepare(track) => {
                let serial = track.serial;
                if let Err(error) = self.mixer.prepare(track) {
                    self.failure(serial, error);
                }
            }
            Command::PrepareAfter(predecessor, track) => {
                let serial = track.serial;
                if let Err(error) = self.mixer.prepare_after(predecessor, track) {
                    self.failure(serial, error);
                }
            }
            Command::Advance(from, to) => {
                if self.mixer.serial() != to {
                    if self.mixer.advance(from, to) {
                        self.invalidate();
                    } else {
                        self.mixer.events.push(Event::AdvanceMissed { to });
                    }
                }
            }
            Command::ClearNext => self.mixer.clear_next(),
            Command::ClearFollowing => self.mixer.clear_following(),
            Command::Pause => self.mixer.pause(),
            Command::Resume if !self.mixer.has_track() => {}
            Command::Resume => {
                if self.open().is_ok() {
                    self.delayed = None;
                    self.mixer.resume();
                } else {
                    self.failure(self.mixer.serial(), AudioError::Device);
                }
            }
            Command::Stop => {
                self.invalidate();
                self.mixer.stop();
            }
            Command::Seek(seconds) => {
                self.invalidate();
                self.mixer.seek(seconds);
            }
            Command::Configure(config) => self.mixer.configure(config),
            Command::Volume(level) => self.mixer.set_volume(level),
            Command::Spectrum(enabled) => self.mixer.set_spectrum_enabled(enabled),
            Command::Sleep(value) => self.mixer.sleep(value),
            Command::SetDevice(id) => self.select_device(id),
            Command::RestoreDevice(id) => self.restore_device(id),
            Command::RefreshDevices => self.scan_devices(),
            Command::Calibration(hz) => {
                if hz.is_none() || self.mixer.target_volume > 0. && self.open().is_ok() {
                    self.mixer.calibration(hz);
                }
            }
        }
    }

    fn fill(&mut self, now: Instant) {
        let Some(output) = &mut self.output else {
            return;
        };
        output.advance();
        if output.failed() {
            self.recover();
            return;
        }
        if !self.mixer.needs_output() {
            output.active(false);
            if output.pending() == 0 && now.duration_since(self.last_output) >= RELEASE_AFTER {
                self.output = None;
            }
            return;
        }
        self.last_output = now;
        let mut block = [[0.; 2]; 1024];
        let mut available = output.refill(now);
        while available > 0 {
            let at = now + Duration::from_secs_f64(output.pending() as f64 / output.rate as f64);
            let request = available.min(block.len());
            let made = self.mixer.render(&mut block[..request], at);
            if output.write(&block[..made]).is_err() {
                self.recover();
                return;
            }
            if made < request {
                break;
            }
            available -= made;
        }
        output.active(self.mixer.running() && output.pending() > 0);
    }

    fn publish(&mut self, now: Instant, force: bool) {
        let pending = self.output.as_ref().map_or(0, Output::pending);
        if pending > 0
            && let Some(output) = &self.output
            && let Some(index) =
                self.mixer.events.iter().position(|event| {
                    matches!(event, Event::Ended { .. } | Event::SleepElapsed { .. })
                })
        {
            // Let the final block leave the output ring before the UI can
            // launch another track and invalidate those last few samples.
            let due = now + Duration::from_secs_f64(pending as f64 / output.rate as f64);
            self.delayed = Some((due, self.mixer.events.remove(index)));
        }
        let due = self
            .delayed
            .as_ref()
            .is_some_and(|(at, _)| pending == 0 || *at <= now);
        if !force
            && !due
            && self.mixer.events.is_empty()
            && now.duration_since(self.last_update) < METER_INTERVAL
        {
            return;
        }
        let mut snapshot = self.mixer.snapshot(pending);
        if !self.opened {
            snapshot.diagnostics.rate = 0;
        }
        snapshot.diagnostics.device = self.device.clone();
        snapshot.diagnostics.underruns = self.output.as_ref().map_or(0, Output::underruns);
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        state.snapshot = snapshot;
        state.snapshot_ready = true;
        for event in self.mixer.events.drain(..) {
            state.push(event);
        }
        if due && let Some((_, event)) = self.delayed.take() {
            state.push(event);
        }
        self.last_update = now;
    }

    fn process(&mut self, changed: bool) -> Duration {
        let now = Instant::now();
        self.receive_devices();
        self.mixer.tick(now);
        self.fill(now);
        self.publish(now, changed);
        let wait = if self.scan.is_some() {
            Duration::from_millis(6)
        } else if let Some(output) = &self.output {
            if self.mixer.needs_output() || output.pending() > 0 {
                Duration::from_millis(6)
            } else {
                RELEASE_AFTER.saturating_sub(now.duration_since(self.last_output))
            }
        } else if self.mixer.analysis_pending() {
            Duration::from_millis(300)
        } else {
            Duration::from_secs(3600)
        };
        self.mixer
            .deadline()
            .map_or(wait, |time| wait.min(time.saturating_duration_since(now)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Config, Sleep, Source, Track,
        pcm::{File, wav},
    };
    use serde_json::json;
    fn endpoint(id: &str) -> OutputDevice {
        OutputDevice {
            id: id.into(),
            name: "duplicate label".into(),
            is_default: false,
        }
    }
    #[test]
    fn changed_endpoint_id_preserves_mute_or_caps_the_new_level() {
        for (previous, want) in [(0., 0.), (0.1, 0.1), (0.85, 0.25)] {
            let mut r = Runtime::new(Default::default(), Some(48000));
            r.identify(endpoint("one"));
            r.mixer.set_volume(previous);
            r.identify(endpoint("two"));
            assert_eq!(r.mixer.target_volume, want);
        }
    }
    #[test]
    fn idle_selection_and_resume_without_media_do_not_open_a_device() {
        let mut r = Runtime::new(Default::default(), Some(48000));
        r.command(Command::SetDevice(Some("luma.silent".into())));
        r.command(Command::Resume);
        assert!(r.output.is_none());
        assert!(!r.opened);
    }

    #[test]
    fn a_reconnected_saved_output_is_identified_without_starting_or_unmuting() {
        let mut r = Runtime::new(Default::default(), Some(48000));
        r.command(Command::Volume(0.));
        r.command(Command::RestoreDevice(Some("headset".into())));
        assert!(r.device.is_none() && r.tracking_route);
        r.mixer.events.clear();
        let (tx, rx) = bounded(1);
        r.scan = Some(rx);
        tx.send(Ok(vec![endpoint("speakers"), endpoint("headset")]))
            .unwrap();
        r.receive_devices();
        assert_eq!(r.device, Some(endpoint("headset")));
        assert_eq!(r.mixer.target_volume, 0.);
        assert!(r.output.is_none() && r.mixer.paused);
        assert!(matches!(
            r.mixer.events.as_slice(),
            [
                Event::DeviceChanged {
                    device: Some(_),
                    paused: true
                },
                Event::DevicesUpdated
            ]
        ));
    }

    fn run_until(r: &mut Runtime, predicate: impl Fn(&crate::Snapshot) -> bool) -> crate::Snapshot {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let _ = r.process(true);
            let view = r.shared.lock().unwrap().snapshot.clone();
            if predicate(&view) {
                return view;
            }
            assert!(Instant::now() < deadline, "{view:?}");
            thread::sleep(Duration::from_millis(4));
        }
    }

    #[test]
    fn rate_changes_rewind_only_the_unplayed_ring_and_keep_one_start_event() {
        let file = File::new(wav(44100, 2, 44100 * 4));
        let mut r = Runtime::new(Default::default(), Some(44100));
        r.command(Command::Volume(0.9));
        r.command(Command::Play(Track::new(413, Source::File(file.0.clone()))));
        let mut view = run_until(&mut r, |s| {
            s.playing && s.elapsed > 0.08 && s.diagnostics.buffered_ms > 20
        });
        for (rate, id) in [(96000, "second"), (32000, "third"), (32000, "fourth")] {
            let mut next = Output::open(Some(rate), None).unwrap();
            next.device = endpoint(id);
            let before = view.elapsed;
            assert!(r.unheard() > 0);
            r.replace(next, r.unheard());
            let switched = r.mixer.snapshot(0);
            assert!(
                (switched.elapsed - before).abs() < 0.0001,
                "{before} -> {:?}",
                switched.elapsed
            );
            assert_eq!(switched.diagnostics.volume, 0.25);
            view = run_until(&mut r, |s| {
                s.playing && s.elapsed > before + 0.03 && s.diagnostics.buffered_ms > 20
            });
            assert_eq!(view.serial, 413);
            assert_eq!(view.diagnostics.rate, rate);
            assert_eq!(view.diagnostics.source_rate, 44100);
        }
        r.command(Command::Configure(Config::from_json(
            &json!({"pauseDisconnect":true}),
            &json!({}),
        )));
        r.command(Command::Volume(0.));
        let mut next = Output::open(Some(48000), None).unwrap();
        next.device = endpoint("fifth");
        r.replace(next, r.unheard());
        assert!(r.mixer.paused);
        assert_eq!(r.mixer.target_volume, 0.);
        assert_eq!(
            r.shared
                .lock()
                .unwrap()
                .events
                .iter()
                .filter(|e| matches!(e, Event::Started { serial: 413 }))
                .count(),
            1
        );
    }

    #[test]
    fn paused_engine_goes_idle_until_a_command_or_sleep_deadline() {
        let file = File::new(wav(48000, 1, 96000));
        let mut r = Runtime::new(Default::default(), Some(48000));
        r.command(Command::Play(Track::new(2, Source::File(file.0.clone()))));
        run_until(&mut r, |s| s.playing && s.elapsed > 0.);
        r.command(Command::Pause);
        run_until(&mut r, |s| !s.playing && s.diagnostics.buffered_ms == 0);
        r.last_output = Instant::now() - RELEASE_AFTER;
        assert_eq!(r.process(false), Duration::from_secs(3600));
        assert!(r.output.is_none() && r.mixer.has_track());
        r.command(Command::Sleep(Sleep::After(Duration::from_secs(5))));
        let wait = r.process(true);
        assert!(wait > Duration::from_secs(3) && wait <= Duration::from_secs(5));
        r.command(Command::Sleep(Sleep::Off));
        r.command(Command::Resume);
        run_until(&mut r, |s| s.playing);
        r.command(Command::Stop);
        r.idle_route(&[]);
        assert!(r.device.is_none() && r.mixer.paused);
    }
}
