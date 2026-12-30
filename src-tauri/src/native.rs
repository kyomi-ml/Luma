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
use std::time::Duration;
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
    Artwork(u64, u64, windows_media::Thumbnail),
}

fn reserve_thumbnail(
    last: &mut Option<(u64, u64)>,
    identity: (u64, u64),
    public_art: bool,
    outcome: &Value,
) -> bool {
    // Rejected/out-of-order snapshots have no effect on the live session.
    if outcome.is_null() {
        return false;
    }
    // A restored queue or the first Loading state has no SMTC target yet.
    // Marking it now would suppress the same cover once playback starts.
    if !public_art || outcome["active"] != true {
        *last = None;
        return false;
    }
    last.replace(identity) != Some(identity)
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
    fn notifier(&self, window: std::num::NonZeroIsize) -> luma_runtime::Notify {
        let sender = self.clone();
        Arc::new(move |topic, value| {
            sender.ui(Event::Notify(topic.into(), value));
            if matches!(topic, "reveal" | "control" | "key" | "exit" | "tray-like") {
                window::wake_tray(window);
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
    last_thumb: Option<(u64, u64)>,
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
        let notify = channel.notifier(handle.hwnd);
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
        let epoch = item["epoch"].as_u64().unwrap_or(0);
        let serial = item["serial"].as_u64().unwrap_or(0);
        let art = string(&v[1]).to_owned();
        let publish = item["private"] == false && !art.is_empty();
        let outcome = windows_media::sync_native(item);
        #[cfg(feature = "qa")]
        if !outcome.is_null() {
            self.qa.publication = outcome.clone();
        }
        if reserve_thumbnail(&mut self.last_thumb, (epoch, serial), publish, &outcome) {
            let cache = self.covers.scope(epoch);
            let dispatch = self.channel.clone();
            let state = self.core.clone();
            tokio::spawn(async move {
                if let Some(data) = state.artwork(epoch, &art, 256, cache, artwork::png).await
                    && let Some(thumbnail) = windows_media::thumbnail(&data).await
                {
                    dispatch.send(Message::Artwork(epoch, serial, thumbnail));
                }
            });
        }
        Ok(outcome)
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
                Message::Artwork(epoch, serial, thumb) => {
                    if self.last_thumb == Some((epoch, serial))
                        && self.core.epoch.load(Ordering::Acquire) == epoch
                    {
                        windows_media::native_art(epoch, serial, &thumb);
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
    fn smtc_art_waits_for_activation_and_resets_after_privacy_or_transport_loss() {
        let inactive = json!({"smtc":true,"active":false});
        let playing = json!({"smtc":true,"active":true});
        let failed = json!({"smtc":false,"active":false});
        let key = (6, 12);
        let mut last = None;
        // Restored pause, first load, then Playing for the same recording.
        assert!(!reserve_thumbnail(&mut last, (6, 11), true, &inactive));
        assert!(!reserve_thumbnail(&mut last, key, true, &inactive));
        assert_eq!(last, None);
        assert!(reserve_thumbnail(&mut last, key, true, &playing));
        // Old callbacks, lyric changes and pauses must not restart that load.
        assert!(!reserve_thumbnail(&mut last, (6, 11), true, &Value::Null));
        assert!(!reserve_thumbnail(&mut last, key, true, &playing));
        assert_eq!(last, Some(key));
        assert!(!reserve_thumbnail(&mut last, key, true, &failed));
        assert_eq!(last, None);
        assert!(reserve_thumbnail(&mut last, key, true, &playing));
        assert!(!reserve_thumbnail(&mut last, key, false, &playing));
        assert_eq!(last, None);
        assert!(reserve_thumbnail(&mut last, (7, 12), true, &playing));
        assert!(reserve_thumbnail(&mut last, (7, 13), true, &playing));
        assert!(!reserve_thumbnail(&mut last, (7, 14), false, &inactive));
        assert_eq!(last, None);
    }
}
