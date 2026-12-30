//! Serialise transport edits on the UI thread, resolve sources in the background.
//! A late HTTP reply can never revive a stopped or superseded deck.
use super::Core;
use crate::Reply;
use luma_engine::{AudioError, Config, Engine, Event, OutputDevice, Sleep, Source, Track};
use luma_runtime::StreamLease;
use luma_ui::{Status, num, string};
use serde_json::{Value, json};
use std::{
    future::Future,
    sync::{Mutex, atomic::Ordering},
    time::Duration,
};
use tokio::sync::watch;

const SOURCE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy)]
pub enum Deck {
    Current,
    Next,
    Preview,
    Following,
}
struct FormatHint {
    serial: u64,
    preferred: bool,
    original: bool,
    _lease: Option<StreamLease>,
}
#[derive(Default)]
struct Generation {
    versions: [u64; 4],
    formats: [Option<FormatHint>; 4],
}
impl Generation {
    fn change(&mut self, deck: Deck) -> u64 {
        self.formats[deck as usize] = None;
        if matches!(deck, Deck::Current) {
            self.change(Deck::Next);
            self.change(Deck::Preview);
        } else if matches!(deck, Deck::Next) {
            self.change(Deck::Following);
        }
        let v = &mut self.versions[deck as usize];
        *v = v.wrapping_add(1);
        *v
    }
    fn active(&self, ticket: Ticket) -> bool {
        self.versions[ticket.0 as usize] == ticket.1
    }
    // Keep only format flags, never tokens or URLs. A decoder error can
    // arrive on the UI thread one frame ahead of the metadata reply.
    fn remember(&mut self, deck: Deck, serial: u64, label: &Value, lease: Option<StreamLease>) {
        self.formats[deck as usize] = Some(FormatHint {
            serial,
            preferred: label["preferred"] == true,
            original: label["tag"] == "Оригинал",
            _lease: lease,
        });
    }
    fn retire(&mut self, deck: Deck, serial: u64) {
        let current = &mut self.formats[deck as usize];
        if current.as_ref().is_some_and(|h| h.serial == serial) {
            *current = None;
        }
    }
    fn transition(&mut self, to: u64) {
        if self.formats[1].as_ref().is_some_and(|h| h.serial == to) {
            self.formats[0] = self.formats[1].take();
            self.formats[1] = self.formats[Deck::Following as usize].take();
        }
    }
    // The first preload may have become current while we were waiting for
    // metadata. Never attach a late reply to an unrelated predecessor.
    fn following_slot(&self, predecessor: u64) -> Option<Deck> {
        let is_predecessor = |hint: &FormatHint| hint.serial == predecessor;
        if self.formats[1].as_ref().is_some_and(is_predecessor) {
            Some(Deck::Following)
        } else if self.formats[1].is_none() && self.formats[0].as_ref().is_some_and(is_predecessor)
        {
            Some(Deck::Next)
        } else {
            None
        }
    }
}
#[derive(Clone, Copy)]
pub struct Ticket(Deck, u64);
pub struct Audio {
    engine: Engine,
    edits: Mutex<Generation>,
    changes: watch::Sender<[u64; 4]>,
}
fn device(d: OutputDevice) -> Value {
    json!({"id":d.id,"name":d.name,"is_default":d.is_default})
}

impl Audio {
    pub fn new() -> std::io::Result<Self> {
        #[cfg(any(test, feature = "qa"))]
        let engine = Engine::silent(48000);
        #[cfg(not(any(test, feature = "qa")))]
        let engine = Engine::new();
        Ok(Self {
            engine: engine.map_err(std::io::Error::other)?,
            edits: Mutex::default(),
            changes: watch::channel([0; 4]).0,
        })
    }
    pub fn ticket(&self, op: &str) -> Option<Ticket> {
        let deck = match op {
            "playTrack" => Deck::Current,
            "prepareTrack" => Deck::Next,
            "prepareFollowing" => Deck::Following,
            "previewTrack" => Deck::Preview,
            _ => return None,
        };
        let mut edits = self.edits.lock().unwrap_or_else(|e| e.into_inner());
        let ticket = Ticket(deck, edits.change(deck));
        self.changes.send_replace(edits.versions);
        match deck {
            Deck::Current => {
                let _ = self.engine.stop();
            }
            Deck::Preview => {
                let _ = self.engine.stop_preview();
            }
            Deck::Next => {
                let _ = self.engine.clear_next();
            }
            Deck::Following => {}
        }
        Some(ticket)
    }
    // wait_for also checks the latest generation on first poll. A task that
    // starts late therefore cannot issue even the initial catalog request.
    async fn while_current<T>(&self, ticket: Ticket, work: impl Future<Output = T>) -> Option<T> {
        let mut changes = self.changes.subscribe();
        tokio::select! {
            biased;
            _=changes.wait_for(|version|version[ticket.0 as usize]!=ticket.1)=>None,
            result=work=>Some(result),
        }
    }
    pub fn command(&self, op: &str, args: &Value) -> Option<Reply> {
        let first = &args[0];
        let engine = &self.engine;
        let result = match op {
            "pause" => engine.pause(),
            "resume" => engine.resume(),
            "configure" => engine.configure(Config::from_json(first, &args[1])),
            "seek" => engine.seek(num(first, 0.)),
            "advanceTrack" => {
                let from = first.as_u64().unwrap_or_default();
                let to = args[1].as_u64().unwrap_or_default();
                let mut edits = self.edits.lock().unwrap_or_else(|e| e.into_inner());
                if !edits.formats[0]
                    .as_ref()
                    .is_some_and(|h| h.serial == from || h.serial == to)
                {
                    return Some(Err(AudioError::Unavailable.to_string()));
                }
                engine.advance(from, to).map(|()| edits.transition(to))
            }
            "volume" => engine.volume(num(first, 0.7) as f32),
            "output" => {
                let id = first.as_str().filter(|s| !s.is_empty()).map(String::from);
                if args[1] == "select" {
                    engine.set_device(id)
                } else {
                    engine.restore_device(id)
                }
            }
            "refreshDevices" => engine.refresh_devices(),
            "devices" => {
                return Some(Ok(Value::Array(
                    engine.devices().into_iter().map(device).collect(),
                )));
            }
            "calibration" => engine.calibration(first.as_u64().and_then(|v| u32::try_from(v).ok())),
            "sleep" => engine.sleep(if first == "track" {
                Sleep::EndOfTrack
            } else if let Some(s) = first.as_f64().filter(|s| (0.1..=86400.).contains(s)) {
                Sleep::After(Duration::from_secs_f64(s))
            } else {
                Sleep::Off
            }),
            "stop" | "stopPreview" | "clearNext" | "clearFollowing" => {
                let mut edits = self.edits.lock().unwrap_or_else(|e| e.into_inner());
                let result = match op {
                    "stop" => {
                        edits.change(Deck::Current);
                        engine.stop()
                    }
                    "stopPreview" => {
                        edits.change(Deck::Preview);
                        engine.stop_preview()
                    }
                    "clearFollowing" => {
                        edits.change(Deck::Following);
                        engine.clear_following()
                    }
                    _ => {
                        edits.change(Deck::Next);
                        engine.clear_next()
                    }
                };
                self.changes.send_replace(edits.versions);
                result
            }
            _ => return None,
        };
        Some(result.map(|_| Value::Null).map_err(|e| e.to_string()))
    }

    pub fn set_spectrum_enabled(&self, enabled: bool) -> bool {
        self.engine.set_spectrum_enabled(enabled).is_ok()
    }
    pub fn snapshot(&self) -> Option<Status> {
        let s = self.engine.poll_snapshot()?;
        if s.serial == 0 {
            return None;
        }
        let d = s.diagnostics;
        Some(Status {
            serial: s.serial,
            playing: s.playing,
            loading: s.loading,
            elapsed: s.elapsed,
            duration: s.duration,
            peak: s.peak,
            spectrum: s.spectrum,
            details: json!({"rate":d.rate,"source_rate":d.source_rate,
            "source_channels":d.source_channels,"bits":d.bits,"codec":d.codec,"rate_factor":d.rate_factor,
            "serial":s.serial,"playback_end":d.playback_end,
            "level":d.level,"gain":d.gain,"preamp":d.preamp,"filters":d.filters,"volume":d.volume,
            "sleep":d.sleep,"pitch":d.pitch,"device":d.device.map(device),"underruns":d.underruns,
            "read_ahead_ms":d.read_ahead_ms,"prepared_count":d.prepared_count,
            "preload_ready":d.preload_ready,"preload_pressure":d.preload_pressure,
            "buffered_ms":d.buffered_ms,"preview":s.preview.map(|p|json!({"serial":p.serial,
            "elapsed":p.elapsed,"duration":p.duration,"playing":p.playing,"loading":p.loading}))}),
        })
    }
    pub fn poll(&self) -> Option<luma_ui::Event> {
        let send = |name: &str, value| luma_ui::Event::Notify(name.into(), value);
        let event = match self.engine.poll()? {
            Event::PreviewStarted { serial } => {
                return Some(send("preview", json!({"serial":serial,"status":"playing"})));
            }
            Event::PreviewEnded { serial } => {
                self.edits
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .retire(Deck::Preview, serial);
                return Some(send("preview", json!({"serial":serial,"status":"ended"})));
            }
            Event::PreviewFailed { serial, error } => {
                self.edits
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .retire(Deck::Preview, serial);
                return Some(send(
                    "preview",
                    json!({"serial":serial,"status":"error","message":error.to_string()}),
                ));
            }
            Event::DeviceChanged {
                device: output,
                paused,
            } => {
                return Some(send(
                    "deviceChanged",
                    json!({"device":output.map(device),"paused":paused}),
                ));
            }
            Event::OutputSelected { id } => {
                return Some(send("audioOutput", json!({"kind":"accepted","id":id})));
            }
            Event::OutputFailed { error } => {
                let _ = self.engine.refresh_devices();
                return Some(send(
                    "audioOutput",
                    json!({"kind":"rejected","message":error.to_string()}),
                ));
            }
            Event::DevicesUpdated => return Some(send("devicesUpdated", Value::Null)),
            Event::DevicesFailed { error } => {
                return Some(send(
                    "audioOutput",
                    json!({"kind":"scan-failed","message":error.to_string()}),
                ));
            }
            Event::Started { serial } => json!({"event":"started","serial":serial}),
            Event::AdvanceMissed { to } => json!({"event":"advanceMissed","serial":to}),
            Event::Ended { serial } => {
                self.edits
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .retire(Deck::Current, serial);
                json!({"event":"ended","serial":serial})
            }
            Event::Transition { from, to } => {
                self.edits
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .transition(to);
                json!({"event":"transition","serial":from,"to":to})
            }
            Event::Failed {
                serial,
                error: AudioError::Device,
            } => {
                let _ = self.engine.refresh_devices();
                return Some(send(
                    "audioOutput",
                    json!({"kind":"missing","serial":serial,"message":AudioError::Device.to_string()}),
                ));
            }
            Event::Failed { serial, error } => {
                let mut edits = self.edits.lock().unwrap_or_else(|e| e.into_inner());
                let hint = [Deck::Current, Deck::Next, Deck::Following]
                    .into_iter()
                    .find_map(|deck| edits.formats[deck as usize].take_if(|h| h.serial == serial));
                let reason = match error {
                    AudioError::Missing => "missing",
                    AudioError::Login => "login",
                    AudioError::Offline => "offline",
                    AudioError::Timeout => "timeout",
                    AudioError::Unsupported | AudioError::Corrupt => "decode",
                    _ => "unavailable",
                };
                json!({"event":"failed","serial":serial,"message":error.to_string(),"reason":reason,
                    "preferred":hint.as_ref().is_some_and(|h|h.preferred),"original":hint.as_ref().is_some_and(|h|h.original),
                    "refreshStream":hint.as_ref().is_some_and(|h|h._lease.is_some()) && matches!(error,AudioError::Login|AudioError::Expired),
                    "canRetryStream":matches!(error,AudioError::Unavailable|AudioError::Corrupt|AudioError::Unsupported)})
            }
            Event::Retrying {
                serial, attempt, ..
            } => json!({"event":"retrying","serial":serial,"attempt":attempt}),
            Event::SleepElapsed { serial } => json!({"event":"sleep","serial":serial}),
            Event::Analysed {
                serial,
                measurement,
            } => json!({"event":"analysis","serial":serial,"measurement":measurement}),
        };
        Some(send("playback", event))
    }
}
// Retry only a read-only metadata request, never a playback side effect.
// The outer generation watch interrupts both the request and its backoff.
async fn stream_retry<W: Future<Output = Reply>>(
    mut fetch: impl FnMut() -> W,
    mut notify: impl FnMut(usize),
    limit: Duration,
    delays: &[u32],
) -> Reply {
    let mut attempt = 0;
    loop {
        let error = match tokio::time::timeout(limit, fetch()).await {
            Ok(Ok(reply)) => return Ok(reply),
            Ok(Err(message)) => message,
            Err(_) => AudioError::Timeout.to_string(),
        };
        let kind = luma_queue::playback_failure(&json!(error), &Value::Null, &Value::Null);
        let Some(delay) = delays
            .get(attempt)
            .filter(|_| matches!(kind, "offline" | "timeout"))
        else {
            return Err(error);
        };
        attempt += 1;
        notify(attempt);
        tokio::time::sleep(Duration::from_millis(u64::from(*delay))).await;
    }
}
impl Core {
    async fn resolve_source(
        &self,
        deck: Deck,
        item: &Value,
        quality: &Value,
        serial: u64,
        once: bool,
    ) -> Result<(Source, Value), String> {
        if let Some(key) = item["file"].as_str() {
            let file = tokio::time::timeout(SOURCE_TIMEOUT, self.service.file(key))
                .await
                .map_err(|_| AudioError::Timeout.to_string())?
                .ok_or("Нет доступа к файлу в этом профиле")?;
            let label = file
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("Файл")
                .to_uppercase();
            Ok((Source::File(file), json!({"tag":label})))
        } else {
            let original = item["audio"] == true || !string(&item["audio"]).is_empty();
            let delays: &[u32] = match deck {
                Deck::Current if once => &[],
                Deck::Current => &luma_queue::RETRY_DELAYS,
                Deck::Next | Deck::Following => &[350],
                Deck::Preview => &[],
            };
            let response = stream_retry(
                || {
                    self.service
                        .request("stream", json!([item["id"], original, quality, "native"]))
                },
                |attempt| {
                    (self.notify)(
                        "playback",
                        json!({"event":"retrying","serial":serial,"attempt":attempt}),
                    )
                },
                SOURCE_TIMEOUT,
                delays,
            )
            .await?;
            let url = response["url"].as_str().ok_or("Трек недоступен")?;
            Ok((Source::LocalUrl(url.into()), response))
        }
    }
    pub async fn prepare(&self, ticket: Ticket, epoch: u64, mut args: Value) -> Reply {
        if epoch == 0 || epoch != self.epoch.load(Ordering::Acquire) {
            return Ok(Value::Null);
        }
        let serial = args[0].as_u64().ok_or("Пропущен номер трека")?;
        let item = args[1].take();
        let pos = num(&args[2], 0.);
        let quality = if item["quality"].is_null() {
            &args[if matches!(ticket.0, Deck::Preview) {
                4
            } else {
                3
            }]
        } else {
            &item["quality"]
        };
        let lookup = self.resolve_source(ticket.0, &item, quality, serial, args[4] == "once");
        let Some(result) = self.audio.while_current(ticket, lookup).await else {
            return Ok(Value::Null);
        };
        let mut edits = self.audio.edits.lock().unwrap_or_else(|e| e.into_inner());
        if !edits.active(ticket) || epoch != self.epoch.load(Ordering::Acquire) {
            return Ok(Value::Null);
        }
        let (source, label) = result?;
        let predecessor = args[4].as_u64().unwrap_or_default();
        let slot = if matches!(ticket.0, Deck::Following) {
            let Some(slot) = edits.following_slot(predecessor) else {
                return Ok(Value::Null);
            };
            slot
        } else {
            ticket.0
        };
        let lease = match &source {
            Source::File(_) => None,
            Source::LocalUrl(url) => Some(self.service.retain_stream(url)?),
        };
        let mut track = Track::new(serial, source);
        track.start = pos;
        track.meta = item;
        let e = &self.audio.engine;
        match ticket.0 {
            Deck::Current => e.play(track),
            Deck::Preview => e.preview(track, num(&args[3], 12.)),
            Deck::Next => e.prepare(track),
            Deck::Following => e.prepare_after(predecessor, track),
        }
        .map_err(|e| e.to_string())?;
        edits.remember(slot, serial, &label, lease);
        Ok(label)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_preloads_move_forward_once_and_late_replies_require_a_match() {
        let mut edits = Generation::default();
        edits.remember(Deck::Current, 1, &Value::Null, None);
        edits.remember(Deck::Next, 2, &Value::Null, None);
        assert!(matches!(edits.following_slot(2), Some(Deck::Following)));
        assert!(edits.following_slot(1).is_none());
        edits.remember(Deck::Following, 3, &json!({"preferred":true}), None);
        edits.transition(2);
        edits.transition(2);
        assert!(
            edits.formats[1]
                .as_ref()
                .is_some_and(|h| h.serial == 3 && h.preferred)
        );
        edits.transition(3);
        assert!(matches!(edits.following_slot(3), Some(Deck::Next)));
        assert!(edits.following_slot(2).is_none());
        edits.change(Deck::Current);
        assert!(edits.following_slot(3).is_none());
    }
    #[tokio::test]
    async fn cancelling_first_preload_also_drops_second_but_not_current_or_preview() {
        let a = Audio::new().unwrap();
        let current = a.ticket("playTrack").unwrap();
        let preview = a.ticket("previewTrack").unwrap();
        let next = a.ticket("prepareTrack").unwrap();
        let following = a.ticket("prepareFollowing").unwrap();
        a.command("clearNext", &Value::Null).unwrap().unwrap();
        assert!(
            a.while_current(next, async { panic!("cancelled") })
                .await
                .is_none()
        );
        assert!(
            a.while_current(following, async { panic!("cancelled") })
                .await
                .is_none()
        );
        assert_eq!(a.while_current(current, async { 1 }).await, Some(1));
        assert_eq!(a.while_current(preview, async { 2 }).await, Some(2));
    }
    #[test]
    fn ordered_hints_survive_preview_and_preload_replacement() {
        let mut edits = Generation::default();
        edits.remember(Deck::Current, 1, &json!({"tag":"Оригинал"}), None);
        edits.remember(Deck::Next, 2, &json!({"preferred":true}), None);
        edits.remember(Deck::Preview, 3, &json!({"tag":"MP3"}), None);
        assert!(
            edits.formats[0]
                .as_ref()
                .is_some_and(|h| h.original && h.serial == 1)
        );
        edits.retire(Deck::Preview, 1);
        assert!(edits.formats[2].is_some());
        edits.retire(Deck::Preview, 3);
        assert!(edits.formats[2].is_none());
        edits.transition(2);
        edits.remember(Deck::Next, 4, &json!({"tag":"Оригинал"}), None);
        assert!(
            edits.formats[0]
                .as_ref()
                .is_some_and(|h| !h.original && h.preferred && h.serial == 2)
        );
        edits.change(Deck::Current);
        assert!(edits.formats.iter().all(Option::is_none));
    }
    #[test]
    fn replacement_invalidates_every_deck_but_preview_does_not_replace_main() {
        let a = Audio::new().unwrap();
        let first = a.ticket("playTrack").unwrap();
        let next = a.ticket("prepareTrack").unwrap();
        let preview = a.ticket("previewTrack").unwrap();
        a.command("stopPreview", &json!([])).unwrap().unwrap();
        {
            let g = a.edits.lock().unwrap();
            assert!(g.active(first) && g.active(next) && !g.active(preview));
        }
        let replacement = a.ticket("playTrack").unwrap();
        {
            let g = a.edits.lock().unwrap();
            assert!(!g.active(first) && !g.active(next) && g.active(replacement));
        }
        a.command("stop", &json!([])).unwrap().unwrap();
        assert!(!a.edits.lock().unwrap().active(replacement));
    }
    #[tokio::test]
    async fn stale_tickets_never_start_requests_and_stops_interrupt_pending_lookups() {
        let a = Audio::new().unwrap();
        let stale = a.ticket("playTrack").unwrap();
        let current = a.ticket("playTrack").unwrap();
        assert!(
            a.while_current(stale, async { panic!("stale lookup was polled") })
                .await
                .is_none()
        );
        let next = a.ticket("prepareTrack").unwrap();
        let preview = a.ticket("previewTrack").unwrap();
        a.command("stopPreview", &Value::Null).unwrap().unwrap();
        assert_eq!(a.while_current(current, async { 1 }).await, Some(1));
        assert_eq!(a.while_current(next, async { 2 }).await, Some(2));
        assert_eq!(a.while_current(preview, async { 3 }).await, None);
        let started = tokio::sync::Notify::new();
        let pending = a.while_current(current, async {
            started.notify_one();
            std::future::pending::<()>().await
        });
        let cancel = async {
            started.notified().await;
            a.command("stop", &Value::Null).unwrap().unwrap();
        };
        let (reply, ()) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(pending, cancel)
        })
        .await
        .expect("stop did not release a pending lookup");
        assert_eq!(reply, None);
        assert_eq!(a.while_current(next, async { 4 }).await, None);
    }
    #[tokio::test]
    async fn temporary_failures_retry_with_bounds_and_login_stops_immediately() {
        let mut replies = [
            Err("HTTP 503".into()),
            Err("Нет сети".into()),
            Ok(json!("ok")),
        ]
        .into_iter();
        let mut attempts = vec![];
        let result = stream_retry(
            || std::future::ready(replies.next().unwrap()),
            |n| attempts.push(n),
            SOURCE_TIMEOUT,
            &[1, 1],
        )
        .await;
        assert_eq!(result, Ok(json!("ok")));
        assert_eq!(attempts, vec![1, 2]);
        let login = stream_retry(
            || async { Err("HTTP 401".into()) },
            |_| panic!("login must not retry"),
            SOURCE_TIMEOUT,
            &[1],
        )
        .await;
        assert_eq!(login, Err("HTTP 401".into()));
        let mut count = 0;
        let timeout = stream_retry(
            std::future::pending,
            |_| count += 1,
            Duration::from_millis(1),
            &[1],
        )
        .await;
        assert_eq!(timeout, Err(AudioError::Timeout.to_string()));
        assert_eq!(count, 1);
    }
    #[tokio::test]
    async fn replacing_current_drops_retry_before_next_attempt() {
        let a = Audio::new().unwrap();
        let old = a.ticket("playTrack").unwrap();
        let started = tokio::sync::Notify::new();
        let mut count = 0;
        let work = stream_retry(
            || {
                count += 1;
                async { Err("HTTP 503".into()) }
            },
            |_| started.notify_one(),
            SOURCE_TIMEOUT,
            &[60000],
        );
        let new = async {
            started.notified().await;
            a.ticket("playTrack").unwrap()
        };
        let (reply, active) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(a.while_current(old, work), new)
        })
        .await
        .expect("track change did not cancel a retry");
        assert_eq!(reply, None);
        assert_eq!(count, 1);
        assert_eq!(a.while_current(active, async { 42 }).await, Some(42));
    }
}
