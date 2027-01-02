//! Native Luma. The renderer is disposable; the database, deck generations
//! and profile-bound RPC permissions all live in the host.
mod core;
pub(crate) use core::Core;
mod artwork;
mod audio;
mod event_loop;
mod instance;
pub(crate) mod legacy;
pub(crate) use instance::Instance;
pub(crate) mod appearance;
#[cfg(feature = "qa")]
pub(crate) mod qa;
mod shell;
mod statistics;
mod window;

use crate::{Reply, desktop::WindowId, startup, updater, windows_media};
use luma_ui::{
    Event, Luma, Request,
    eframe::{
        self,
        egui::{self, Context, ViewportCommand},
    },
    string,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, atomic::Ordering, mpsc};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

#[cfg(not(feature = "qa"))]
fn media_enabled() -> bool {
    true
}
#[cfg(feature = "qa")]
fn media_enabled() -> bool {
    qa::media_test()
}

enum Message {
    Ui(Event),
    Artwork(CoverTicket, Option<windows_media::Thumbnail>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CoverTicket {
    epoch: u64,
    serial: u64,
    revision: u64,
}

enum CoverPhase {
    Scheduled(Instant),
    Pending,
    Published,
}

struct CoverJob {
    ticket: CoverTicket,
    source: String,
    phase: CoverPhase,
    delay: Duration,
}

impl CoverJob {
    fn claim(&mut self, now: Instant) -> Option<(CoverTicket, String)> {
        if matches!(self.phase, CoverPhase::Scheduled(due) if now >= due) {
            self.phase = CoverPhase::Pending;
            Some((self.ticket, self.source.clone()))
        } else {
            None
        }
    }

    fn finish(&mut self, ticket: CoverTicket, now: Instant, publish: impl FnOnce() -> bool) {
        if self.ticket != ticket || !matches!(self.phase, CoverPhase::Pending) {
            return;
        }
        if publish() {
            self.phase = CoverPhase::Published;
            self.source.clear();
        } else {
            self.phase = CoverPhase::Scheduled(now + self.delay);
            self.delay = (self.delay * 2).min(Duration::from_secs(120));
        }
    }
}

fn reserve_thumbnail(
    last: &mut Option<CoverJob>,
    ticket: CoverTicket,
    source: &str,
    outcome: &Value,
) {
    // Rejected/out-of-order snapshots have no effect on the live session.
    if outcome.is_null() {
        return;
    }
    // A restored queue or the first Loading state has no SMTC target yet.
    // Marking it now would suppress the same cover once playback starts.
    if source.is_empty() || outcome["active"] != true {
        *last = None;
        return;
    }
    if last
        .as_ref()
        .is_some_and(|job| job.ticket.epoch == ticket.epoch && job.ticket.serial == ticket.serial)
    {
        return;
    }
    *last = Some(CoverJob {
        ticket,
        source: source.to_owned(),
        phase: CoverPhase::Scheduled(Instant::now()),
        delay: Duration::from_secs(5),
    });
}

#[derive(Clone)]
struct Dispatch(mpsc::Sender<Message>, Context);
impl Dispatch {
    fn send(&self, event: Message) {
        if self.0.send(event).is_ok() {
            self.1.request_repaint();
        }
    }
    fn ui(&self, event: Event) {
        self.send(Message::Ui(event))
    }
    fn done(&self, id: u64, answer: Reply) {
        if id != 0 {
            self.ui(Event::Result(id, answer))
        }
    }
    fn notifier(&self, wake: impl Fn() + Send + Sync + 'static) -> luma_runtime::Notify {
        let sender = self.clone();
        Arc::new(move |topic, value| {
            sender.ui(Event::Notify(topic.into(), value));
            if matches!(
                topic,
                "reveal" | "control" | "key" | "exit" | "tray-like" | "media-control"
            ) {
                wake();
            }
        })
    }
}
struct Host {
    app: Luma,
    core: Arc<Core>,
    channel: Dispatch,
    events: mpsc::Receiver<Message>,
    ordered: tokio::sync::mpsc::UnboundedSender<Request>,
    window: window::Window,
    surface: event_loop::Surface,
    shell: shell::Shell,
    last_thumb: Option<CoverJob>,
    covers: artwork::Disk,
    exiting: bool,
    spectrum_enabled: bool,
    #[cfg(feature = "qa")]
    qa: qa::Probe,
}
impl Host {
    fn new(
        cc: &eframe::CreationContext<'_>,
        surface: event_loop::Surface,
        profile: PathBuf,
        instance: Arc<std::sync::Mutex<Instance>>,
    ) -> std::io::Result<Self> {
        let Ok(RawWindowHandle::Win32(handle)) = cc.window_handle().map(|h| h.as_raw()) else {
            return Err(std::io::Error::other("Нет окна Windows"));
        };
        #[cfg(feature = "qa")]
        qa::memory("adapter");
        let hwnd = handle.hwnd.get() as *mut std::ffi::c_void;
        let (sender, events) = mpsc::channel();
        let channel = Dispatch(sender, cc.egui_ctx.clone());
        let notify = channel.notifier(move || window::wake_tray(handle.hwnd));
        let shell = shell::Shell::new(notify.clone());
        let hidden = shell.ready() && startup::hidden();
        let window = window::Window::new(hwnd, &profile, hidden);
        if media_enabled() {
            windows_media::install_native(windows::Win32::Foundation::HWND(hwnd), notify.clone());
        }
        #[cfg(feature = "qa")]
        qa::memory("window");
        let core = Arc::new(Handle::current().block_on(Core::new(
            WindowId(handle.hwnd),
            notify.clone(),
            profile,
            shell.ready(),
        ))?);
        if let Ok(mut guard) = instance.lock() {
            guard.listen(move || notify("reveal", Value::Null));
        }
        let (ordered, mut requests) = tokio::sync::mpsc::unbounded_channel::<Request>();
        let state = core.clone();
        let dispatch = channel.clone();
        tokio::spawn(async move {
            while let Some(Request {
                id,
                name,
                epoch,
                args,
                ..
            }) = requests.recv().await
            {
                let logout = (name == "logout").then(|| state.service.account());
                let answer = state.request(epoch, &name, args).await;
                if answer.is_ok()
                    && let Some(account) = logout
                {
                    artwork::forget(&state.profile, &account["uid"]).await;
                }
                dispatch.done(id, answer);
            }
        });
        cc.egui_ctx
            .send_viewport_cmd(ViewportCommand::Visible(!window.in_tray()));
        #[cfg(feature = "qa")]
        qa::memory("services");
        let app = Luma::new(cc);
        #[cfg(feature = "qa")]
        qa::memory("view");
        Ok(Self {
            app,
            core,
            channel,
            events,
            ordered,
            window,
            shell,
            surface,
            last_thumb: None,
            covers: artwork::Disk::default(),
            exiting: false,
            spectrum_enabled: true,
            #[cfg(feature = "qa")]
            qa: qa::Probe::new(),
        })
    }

    fn media(&mut self, v: &mut Value) -> Reply {
        let item = v[0].take();
        self.shell.update(&item);
        if !media_enabled() {
            return Ok(Value::Null);
        }
        let ticket = CoverTicket {
            epoch: item["epoch"].as_u64().unwrap_or(0),
            serial: item["serial"].as_u64().unwrap_or(0),
            revision: item["revision"].as_u64().unwrap_or(0),
        };
        let art = if item["private"] == false {
            string(&v[1])
        } else {
            ""
        };
        let outcome = windows_media::sync_native(item);
        #[cfg(feature = "qa")]
        if !outcome.is_null() {
            self.qa.publication = outcome.clone();
        }
        reserve_thumbnail(&mut self.last_thumb, ticket, art, &outcome);
        Ok(outcome)
    }
    fn load_thumbnail(&mut self) {
        // Use the existing window heartbeat even while paused. A privacy or
        // profile change retires pending work before any retry is dispatched.
        let Some(job) = &mut self.last_thumb else {
            return;
        };
        if job.ticket.epoch != self.core.epoch.load(Ordering::Acquire) {
            self.last_thumb = None;
            return;
        }
        let Some((ticket, art)) = job.claim(Instant::now()) else {
            return;
        };
        let cache = self.covers.scope(ticket.epoch);
        let dispatch = self.channel.clone();
        let state = self.core.clone();
        tokio::spawn(async move {
            let thumbnail = match state
                .artwork(ticket.epoch, &art, 256, cache, artwork::png)
                .await
            {
                Some(data) => windows_media::thumbnail(&data).await,
                None => None,
            };
            dispatch.send(Message::Artwork(ticket, thumbnail));
        });
    }
    fn handle(&mut self, req: Request, ctx: &Context) {
        let Request {
            id,
            epoch,
            name,
            mut args,
            fields,
        } = req;
        let op = name.as_str();
        let first = string(&args[0]);
        #[cfg(feature = "qa")]
        if let Some(answer) = self.qa.intercept(op, &args, epoch) {
            self.channel.done(id, answer);
            return;
        }
        let answer = match op {
            "exitAfterSave" => {
                self.exiting = true;
                self.window.tick(ctx, true);
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            "showSaveError" => {
                self.window.command(ctx, "show", false);
                return;
            }
            "window" => {
                self.window.command(ctx, first, args[1] != false);
                Ok(Value::Null)
            }
            "hotkeys" => self.shell.bind(&args[0]),
            "tray" => Ok(json!(self.shell.ready())),
            "mediaSync" => self.media(&mut args),
            "storageWrite" | "transfer" | "replayStats" | "continuation" if !fields.is_empty() => {
                let state = self.core.clone();
                let dispatch = self.channel.clone();
                tokio::spawn(async move {
                    let result = if matches!(name.as_str(), "transfer" | "continuation") {
                        state.task(epoch, &name, args, fields).await
                    } else if name == "replayStats" {
                        state.statistics(epoch, &name, args, fields).await
                    } else {
                        state.write_snapshot(epoch, args[0].take(), fields).await
                    };
                    dispatch.done(id, result);
                });
                return;
            }
            "open" | "chooseLocal" | "logout" | "revoke" | "presence" | "obsStart" | "remote"
            | "obsUpdate" | "obsStop" | "widgetNow" => {
                if matches!(op, "open" | "chooseLocal" | "logout") {
                    self.covers.reset();
                }
                if self
                    .ordered
                    .send(Request {
                        id,
                        epoch,
                        name,
                        args,
                        fields,
                    })
                    .is_err()
                {
                    self.channel.done(id, Err("Плеер завершает работу".into()));
                }
                return;
            }
            "art" => {
                let key = first.to_owned();
                let path = string(&args[1]).to_owned();
                let size = args[2].as_u64().unwrap_or(100) as u32;
                let state = self.core.clone();
                let dispatch = self.channel.clone();
                let cache = self.covers.scope(epoch);
                tokio::spawn(async move {
                    let image = state
                        .artwork(epoch, &path, size, cache, artwork::pixels)
                        .await;
                    dispatch.ui(Event::Artwork(key, image));
                });
                return;
            }
            "cacheReport" | "clearCache" => {
                let cache = self.covers.scope(epoch);
                let token = (op == "clearCache").then(|| first.to_owned());
                let state = self.core.clone();
                let dispatch = self.channel.clone();
                tokio::spawn(async move {
                    let mut answer = state.request(epoch, &name, args).await;
                    if let Ok(report) = &mut answer
                        && let Some(cache) = cache
                        && state.epoch.load(Ordering::Acquire) == epoch
                        && cache.matches(&state.service.account()["uid"])
                    {
                        cache.report(report, token).await;
                    }
                    dispatch.done(id, answer);
                });
                return;
            }
            _ => {
                if let Some(answer) = self.core.audio.command(op, &args) {
                    answer
                } else {
                    let ticket = self.core.audio.ticket(op);
                    let state = self.core.clone();
                    let dispatch = self.channel.clone();
                    tokio::spawn(async move {
                        let answer = if let Some(ticket) = ticket {
                            state.prepare(ticket, epoch, args).await
                        } else {
                            state.request(epoch, &name, args).await
                        };
                        dispatch.done(id, answer);
                    });
                    return;
                }
            }
        };
        if id != 0 {
            self.app.receive(Event::Result(id, answer));
        }
    }
    fn poll(&mut self, ctx: &Context) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Message::Artwork(ticket, thumb) => {
                    if let Some(job) = &mut self.last_thumb
                        && self.core.epoch.load(Ordering::Acquire) == ticket.epoch
                    {
                        job.finish(ticket, Instant::now(), || {
                            thumb.as_ref().is_some_and(|image| {
                                windows_media::native_art(ticket.epoch, ticket.serial, image)
                            })
                        });
                    }
                }
                Message::Ui(Event::Notify(topic, _)) if topic == "reveal" => {
                    self.window.command(ctx, "show", self.app.animations())
                }
                Message::Ui(Event::Notify(topic, data)) if topic == "key" => {
                    if let Some(key) = self.shell.hotkey(data.as_u64().unwrap_or_default() as u32) {
                        self.app
                            .receive(Event::Notify("control".into(), json!(key)));
                    }
                }
                Message::Ui(event) => self.app.receive(event),
            }
        }
        while let Some(event) = self.core.audio.poll() {
            self.app.receive(event);
        }
        if let Some(status) = self.core.audio.snapshot() {
            self.app.status(status);
        }
    }
}

impl eframe::App for Host {
    #[cfg(feature = "qa")]
    fn raw_input_hook(&mut self, _: &Context, input: &mut egui::RawInput) {
        self.qa.pointer_input(input);
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0., 0., 0., 0.]
    }
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let frame_start = std::time::Instant::now();
        if self.exiting {
            return;
        }
        #[cfg(feature = "qa")]
        if self.qa.frames <= 3 {
            qa::memory("pre-frame");
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.app.tray() {
                self.window.command(ctx, "tray", self.app.animations())
            } else {
                self.app.close()
            }
        }
        self.poll(ctx);
        appearance::input_delays(&mut self.app);
        if let Some(frame) = self.core.appearance.take_frame() {
            self.app.wallpaper(frame);
        }
        self.window.tick(ctx, false);
        let visible = self.window.visible();
        self.app
            .controls(visible, self.window.maximized(), self.window.fullscreen);
        #[cfg(feature = "qa")]
        self.qa
            .tick(&mut self.app, &self.core, &mut self.window, ctx);
        if visible {
            self.app.render(ctx);
        } else {
            self.app.background_tick(ctx);
        }
        self.shell.set_palette(self.app.tray_palette());
        if self.app.overlay_visible() {
            let id = egui::ViewportId::from_hash_of("luma-lyrics");
            let options = egui::ViewportBuilder::default()
                .with_title("Luma · Текст песни")
                .with_inner_size([530., 92.])
                .with_transparent(true)
                .with_taskbar(false)
                .with_always_on_top()
                .with_resizable(false)
                .with_active(false)
                .with_decorations(false);
            ctx.show_viewport_immediate(id, options, |overlay, _| {
                if overlay.input(|i| i.viewport().close_requested()) {
                    self.app.set_overlay_visible(false);
                    return;
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(overlay, |ui| {
                        self.app.lyrics_overlay(ui, overlay.content_rect());
                    });
            });
        }
        self.covers
            .update(&self.core.profile, self.app.artwork_identity());
        for request in self.app.requests() {
            self.handle(request, ctx);
        }
        self.load_thumbnail();
        #[cfg(feature = "qa")]
        if self.qa.frames <= 3 {
            qa::memory("post-frame");
        }
        self.surface.painted(frame_start, self.window.in_tray());
        let spectrum = self.app.spectrum_visible() && !self.window.in_tray();
        if self.spectrum_enabled != spectrum && self.core.audio.set_spectrum_enabled(spectrum) {
            self.spectrum_enabled = spectrum;
        }
        let playing = self.app.playback_active();
        if !self.exiting {
            // Background playback only needs transport updates. Keep the
            // lyrics overlay and imminent transitions on their faster clock.
            let interval = self.app.heartbeat();
            if !self.window.background_timer(interval) {
                // Visible animation frames are scheduled by the view alone.
                let ms = if visible && playing {
                    100
                } else if visible {
                    600
                } else {
                    interval
                };
                luma_ui::repaint_in(ctx, Duration::from_millis(ms.into()));
            }
        }
    }
    fn on_exit(&mut self) {
        self.covers.reset();
        let _ = self.core.audio.command("stop", &Value::Null);
        Handle::current().block_on(async {
            self.window.placement.finish().await;
            self.core.service.shutdown().await;
        });
        if self.exiting {
            updater::after_save();
        }
    }
}
pub fn run(
    profile: PathBuf,
    instance: Arc<std::sync::Mutex<Instance>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(10)
        .thread_name("luma-worker")
        .enable_all()
        .build()?;
    let guard = rt.enter();
    let icon = image::load_from_memory(include_bytes!("../../public/icon.png"))?
        .thumbnail(256, 256)
        .into_rgba8();
    let (width, height) = icon.dimensions();
    let hidden = !cfg!(feature = "qa") && startup::hidden();
    let viewport = egui::ViewportBuilder::default()
        .with_title("Luma")
        .with_inner_size([1330., 875.])
        .with_min_inner_size([870., 600.])
        .with_icon(egui::IconData {
            rgba: icon.into_raw(),
            width,
            height,
        })
        .with_decorations(false)
        .with_active(!cfg!(feature = "qa") && !hidden)
        .with_visible(true)
        .with_resizable(true);
    #[cfg(feature = "qa")]
    qa::memory("start");
    let options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        vsync: true,
        wgpu_options: luma_ui::scene::renderer(),
        ..Default::default()
    };
    let surface = event_loop::Surface::default();
    let result = event_loop::run(
        options,
        surface.clone(),
        Box::new(move |cc| Ok(Box::new(Host::new(cc, surface, profile, instance)?))),
    );
    drop(guard);
    rt.shutdown_timeout(Duration::from_secs(2));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_transport_wakes_the_tray_without_waiting_for_a_timer() {
        let (sender, events) = mpsc::channel();
        let (wake, wakes) = mpsc::channel();
        let notify = Dispatch(sender, Context::default()).notifier(move || wake.send(()).unwrap());
        notify("media-control", json!({"action":"play","serial":5}));
        assert!(wakes.try_recv().is_ok());
        assert!(matches!(
            events.try_recv(),
            Ok(Message::Ui(Event::Notify(name, data))) if name == "media-control" && data["serial"] == 5
        ));
        notify("playback", json!({}));
        assert!(wakes.try_recv().is_err());
    }

    fn ticket(epoch: u64, serial: u64, revision: u64) -> CoverTicket {
        CoverTicket {
            epoch,
            serial,
            revision,
        }
    }

    #[test]
    fn smtc_art_waits_for_activation_and_resets_after_privacy_or_transport_loss() {
        let inactive = json!({"smtc":true,"active":false});
        let playing = json!({"smtc":true,"active":true});
        let failed = json!({"smtc":false,"active":false});
        let key = ticket(6, 12, 3);
        let mut last = None;
        // Restored pause, first load, then Playing for the same recording.
        reserve_thumbnail(&mut last, ticket(6, 11, 1), "cover", &inactive);
        assert!(last.is_none());
        reserve_thumbnail(&mut last, ticket(6, 12, 2), "cover", &inactive);
        assert!(last.is_none());
        reserve_thumbnail(&mut last, key, "cover", &playing);
        assert!(last.as_mut().unwrap().claim(Instant::now()).is_some());
        // Old callbacks, lyric changes and pauses must not restart that load.
        reserve_thumbnail(&mut last, ticket(6, 11, 1), "cover", &Value::Null);
        reserve_thumbnail(&mut last, ticket(6, 12, 4), "cover", &playing);
        assert!(last.as_mut().unwrap().claim(Instant::now()).is_none());
        assert!(last.as_ref().unwrap().ticket == key);
        reserve_thumbnail(&mut last, ticket(6, 12, 5), "cover", &failed);
        assert!(last.is_none());
        reserve_thumbnail(&mut last, ticket(6, 12, 6), "cover", &playing);
        assert!(last.as_mut().unwrap().claim(Instant::now()).is_some());
        reserve_thumbnail(&mut last, ticket(6, 12, 7), "", &playing);
        assert!(last.is_none());
        reserve_thumbnail(&mut last, ticket(7, 12, 1), "cover", &playing);
        assert!(last.as_mut().unwrap().claim(Instant::now()).is_some());
        reserve_thumbnail(&mut last, ticket(7, 13, 2), "cover", &playing);
        assert!(last.as_mut().unwrap().claim(Instant::now()).is_some());
        reserve_thumbnail(&mut last, ticket(7, 14, 3), "", &inactive);
        assert!(last.is_none());
    }

    #[test]
    fn smtc_art_retries_transient_failures_and_ignores_late_results() {
        let playing = json!({"active":true});
        let key = ticket(6, 12, 2);
        let mut last = None;
        reserve_thumbnail(&mut last, key, "cover", &playing);
        let now = Instant::now();
        let job = last.as_mut().unwrap();
        assert_eq!(job.claim(now).unwrap().1, "cover");
        job.finish(key, now, || false);
        reserve_thumbnail(&mut last, ticket(6, 12, 3), "cover", &playing);
        let job = last.as_mut().unwrap();
        assert!(job.claim(now + Duration::from_secs(4)).is_none());
        let later = now + Duration::from_secs(5);
        assert!(job.claim(later).is_some());
        job.finish(key, later, || true);
        assert!(job.claim(later + Duration::from_secs(600)).is_none());

        let next = ticket(6, 13, 4);
        reserve_thumbnail(&mut last, next, "next", &playing);
        let job = last.as_mut().unwrap();
        assert_eq!(job.claim(Instant::now()).unwrap().1, "next");
        job.finish(key, later, || panic!("stale thumbnail reached Windows"));
        assert!(matches!(job.phase, CoverPhase::Pending));
        job.finish(next, later, || true);
        assert!(matches!(job.phase, CoverPhase::Published));
    }
}
