//! Test-only driver, excluded from production builds. Uses a fresh tagged
//! directory, a silent transport, generated PCM and deterministic offline data.
use super::{Core, Reply, window::Window};
use luma_ui::{Luma, eframe::egui};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
const DPI_SCALES: [usize; 5] = [100, 125, 150, 175, 200];
const AUDIO: &str = "ce7bde01-0123-4567-a898-e4012b9328f4";
const COVER: &str = "ce7bde01-0123-4567-a898-e4012b9328f5";
fn directory() -> PathBuf {
    PathBuf::from(std::env::var_os("LUMA_QA_ROOT").expect("Isolated profile required"))
}
pub fn init(profile: &Path) {
    let dir = directory();
    assert!(dir.join(".luma-test-only").is_file() && dir.is_absolute());
    assert_eq!(profile, dir.join("local/nosociety-music/profile/v5"));
    assert!(!profile.join("session.bin").exists());
    if media_test() {
        crate::windows_media::probe::start(&dir);
    }
    std::panic::set_hook(Box::new(move |p| {
        let _ = std::fs::write(
            dir.join("panic.log"),
            format!("{p}\n{}", std::backtrace::Backtrace::force_capture()),
        );
    }));
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(88));
        let _ = std::fs::write(directory().join("timeout"), "no exit");
        std::process::exit(76)
    });
}

fn tracks() -> Value {
    Value::Array((1..=12).map(|i|json!({
        "id":format!("local-{i}"),"file":AUDIO,"titleFromFile":false,"title":format!("Перламутр {i}"),"artist":"Луна",
        "album":"Серебро","seconds":60,"cover":format!("nm://app/files/{COVER}")
    })).collect())
}

pub async fn fixture(core: &Core, epoch: u64) -> Reply {
    if std::env::var("LUMA_QA_INTERACTIVE").as_deref() == Ok("1") {
        return Ok(Value::Null);
    }
    let dir = directory();
    let wav = dir.join("silence.wav");
    let cover = dir.join("cover.png");
    let mut doc = b"RIFF".to_vec();
    let n = 60u32 * 48000 * 2;
    doc.extend_from_slice(&(36 + n).to_le_bytes());
    doc.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    doc.extend_from_slice(&48000u32.to_le_bytes());
    doc.extend_from_slice(&96000u32.to_le_bytes());
    doc.extend_from_slice(b"\x02\0\x10\0data");
    doc.extend_from_slice(&n.to_le_bytes());
    doc.resize(44 + n as usize, 0);
    tokio::fs::write(&wav, &doc).await.unwrap();
    tokio::fs::write(&cover, include_bytes!("../../../public/icon.png"))
        .await
        .unwrap();
    let map = json!({(AUDIO):wav,(COVER):cover});
    core.db("bind", json!({"epoch":epoch,"value":map})).await?;
    core.service.request("__mount", json!([map, true])).await?;
    let data = core.db("storageRead", Value::Null).await?;
    if data["files"].as_array().is_none_or(|v| v.is_empty()) {
        let mut patch = json!({"files":tracks(),"settings":{"releaseSeen":env!("CARGO_PKG_VERSION"),"resume":true,"updates":"off"},
            "history":tracks(),"volume":0.21});
        if std::env::var("LUMA_QA_BACKGROUND").as_deref() == Ok("1") {
            tokio::fs::create_dir_all(core.profile.join("web"))
                .await
                .map_err(|e| e.to_string())?;
            patch["settings"]["materialId"] = json!(COVER);
            patch["settings"]["background"] = json!("custom");
        }
        core.db("storageWrite", json!({"epoch":epoch,"value":patch}))
            .await?;
    }
    Ok(Value::Null)
}
pub fn media_test() -> bool {
    std::env::var("LUMA_QA_SMTC").as_deref() == Ok("1")
        && std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
}

mod motion;
pub struct Probe {
    motion: Option<motion::Sweep>,
    power: bool,
    pub(super) publication: Value,
    waiting: bool,
    media_started: bool,
    begin: Instant,
    last: Instant,
    step: usize,
    pub frames: usize,
    log: std::fs::File,
    inputs: Vec<f32>,
    fast_frames: Vec<String>,
}
impl Probe {
    pub fn new() -> Self {
        Self {
            motion: motion::Sweep::enabled(),
            power: std::env::var("LUMA_QA_POWER").as_deref() == Ok("1"),
            publication: Value::Null,
            waiting: false,
            media_started: false,
            begin: Instant::now(),
            last: Instant::now(),
            step: 0,
            frames: 0,
            log: std::fs::File::create(directory().join("result.jsonl")).unwrap(),
            inputs: vec![],
            fast_frames: vec![],
        }
    }
    pub fn pointer_input(&mut self, input: &mut egui::RawInput) {
        if std::env::var("LUMA_QA_DPI").as_deref() == Ok("1")
            && let Some(scale) = DPI_SCALES.get(self.step / 2)
            && let Some(viewport) = input.viewports.get_mut(&input.viewport_id)
        {
            let requested = *scale as f32 / 100.;
            let system = viewport
                .native_pixels_per_point
                .replace(requested)
                .unwrap_or(1.);
            if let Some(rect) = input.screen_rect.as_mut() {
                *rect = egui::Rect::from_min_size(rect.min, rect.size() * (system / requested));
            }
        }
        if let Some(sweep) = self.motion.as_mut() {
            sweep.input(input);
        }
    }
    pub fn intercept(&self, name: &str, _args: &Value, _epoch: u64) -> Option<Reply> {
        match name {
            "updateStatus" if std::env::var("LUMA_QA_INTERACTIVE").as_deref() == Ok("1") => {
                Some(Ok(json!({"supported":true,"phase":"idle"})))
            }
            "versions" => Some(Ok(json!({"tracks":{}}))),
            "chart" => Some(Ok(tracks())),
            "checkVersion" | "updateStatus" | "startupStatus" | "presence" | "remote"
            | "widgetNow" | "obsStart" | "obsUpdate" | "lyrics" | "metadata" => {
                Some(Ok(Value::Null))
            }
            "account" | "login" | "change" | "logout" | "upload" | "openLink"
            | "showProfileFolder" | "updateDownload" | "updateInstall" | "startupSet" => {
                Some(Err("Disabled in offline UI test".into()))
            }
            _ => None,
        }
    }
    // Only the QA build can request these GPU screenshots. The runner supplies
    // generated tracks in an isolated profile and never touches desktop DPI.
    fn vector_frames(&mut self, app: &mut Luma, ctx: &egui::Context) {
        use egui::{Event, UserData, ViewportCommand};
        let capture = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                let Event::Screenshot {
                    image, user_data, ..
                } = e
                else {
                    return None;
                };
                Some((
                    image.clone(),
                    *user_data.data.as_ref()?.downcast_ref::<usize>()?,
                ))
            })
        });
        if let Some((img, n)) = capture {
            let bytes: Vec<_> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            image::save_buffer(
                directory().join(format!("dpi-{n}.png")),
                &bytes,
                img.width() as u32,
                img.height() as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
            self.step += 1;
            self.waiting = false;
            ctx.request_repaint();
            return;
        }
        let Some(&scale) = DPI_SCALES.get(self.step / 2) else {
            app.close();
            return;
        };
        if self.step.is_multiple_of(2) {
            if self.step == 0 {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(1760., 1220.)));
                app.play_rows(tracks(), 0, false);
                app.navigate("library");
            }
            let actual = ctx.native_pixels_per_point().unwrap_or(1.);
            assert!((actual - scale as f32 / 100.).abs() < 0.01);
            self.step += 1;
            self.last = Instant::now();
        } else if self.last.elapsed() >= Duration::from_millis(1200) && !self.waiting {
            let actual = ctx.native_pixels_per_point().unwrap_or(1.);
            let effective = ctx.pixels_per_point();
            // A resized viewport must exercise the requested scale even on 1080p.
            assert!((actual - scale as f32 / 100.).abs() < 0.01);
            assert!((effective - actual * ctx.zoom_factor()).abs() < 0.01);
            assert!(
                (effective - actual).abs() < 0.01,
                "DPI probe clamped to {effective}"
            );
            writeln!(self.log, "{scale} % · {effective:.3} pixels/point").unwrap();
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::new(scale)));
            self.waiting = true;
        }
        ctx.request_repaint_after(Duration::from_millis(15));
    }
    fn mark(&mut self, name: &str, app: &Luma, window: &Window) {
        memory(name);
        let s = app.test_state();
        let data = json!({"stage":name,"smtc":self.publication["smtc"]==true,"activeTransport":self.publication["active"]==true,"at":self.begin.elapsed().as_millis(),"frames":self.frames,"page":s["page"],
            "elapsed":s["elapsed"],"active":s["active"],"index":s["index"],"duration":s["duration"],"cpuMs":cpu_ms(),
            "underruns":s["underruns"],"bufferedMs":s["bufferedMs"],
            "playing":s["playing"],"queue":s["queue"],"error":s["error"],"storage":s["storage"],"notice":s["notice"],
            "visible":window.visible(),"hwndVisible":window.measured_visible(),"inTray":window.in_tray(),
            "zoom":window.maximized(),"bounds":window.measured_rect(),"resume":s["resume"]});
        writeln!(self.log, "{data}").unwrap();
        self.step += 1;
        self.last = Instant::now();
    }
    // Measure the real native scheduler. A fast polling loop in the test
    // itself would keep an idle player rendering and hide the regression.
    fn power_tick(&mut self, app: &mut Luma, window: &mut Window, ctx: &egui::Context) {
        const PHASES: [&str; 6] = ["idle", "playing", "library", "tray", "sleeping", "restored"];
        let Some(name) = PHASES.get(self.step / 2) else {
            return;
        };
        let settling = self.step.is_multiple_of(2);
        let delay = Duration::from_secs(if settling { 3 } else { 5 });
        if let Some(wait) = delay.checked_sub(self.last.elapsed()) {
            luma_ui::repaint_in(ctx, wait);
            return;
        }
        if settling {
            self.mark(name, app, window);
            return;
        }
        self.mark(&format!("{name}-end"), app, window);
        match *name {
            "idle" => app.play_rows(tracks(), 0, false),
            "playing" => app.navigate("library"),
            "library" => window.command(ctx, "tray", true),
            "tray" => app.control("pause"),
            "sleeping" => window.command(ctx, "show", true),
            _ => app.close(),
        }
    }
    pub fn tick(&mut self, app: &mut Luma, _: &Core, window: &mut Window, ctx: &egui::Context) {
        self.frames += 1;
        if std::env::var("LUMA_QA_INTERACTIVE").as_deref() == Ok("1") {
            return;
        }
        let ms = ctx.input(|i| i.unstable_dt * 1000.);
        self.inputs.push(ms);
        if ms < 2. && self.frames.is_multiple_of(16) && self.fast_frames.len() < 200 {
            self.fast_frames.push(format!(
                "{} {} {ms:.2} {:?}",
                self.step,
                self.frames,
                ctx.repaint_causes()
            ));
        }
        if !app.is_ready() {
            // A cold pre-SQLite upgrade starts the isolated system WebView
            // before the profile is ready. Allow its I/O timeout to surface.
            if self.begin.elapsed() > Duration::from_secs(48) {
                self.mark("no-profile", app, window);
                app.close();
            }
            return;
        }
        if self.power {
            self.power_tick(app, window, ctx);
            return;
        }
        if std::env::var("LUMA_QA_DPI").as_deref() == Ok("1") {
            self.vector_frames(app, ctx);
            return;
        }
        if media_test() {
            self.media_tick(app, window, ctx);
            return;
        }
        if let Some(sweep) = self.motion.as_mut() {
            self.last = Instant::now();
            if sweep.tick(app, ctx) {
                return;
            }
            self.motion = None;
        }
        let elapsed = self.last.elapsed().as_millis();
        if self.step == 0 && elapsed >= 1800 {
            self.mark("home", app, window);
            app.navigate("library");
        } else if elapsed >= 1250 {
            match self.step {
                1 => {
                    self.mark("library", app, window);
                    app.navigate("settings");
                }
                2 => {
                    self.mark("settings", app, window);
                    app.navigate("home");
                    app.play_rows(tracks(), 0, false);
                }
                3 => {
                    self.mark("playing", app, window);
                    app.control("next");
                    app.control("next");
                    app.control("next");
                }
                4 => {
                    self.mark("skip", app, window);
                    app.position(20.);
                    app.control("pause");
                }
                5 => {
                    self.mark("pause", app, window);
                    app.control("play");
                }
                6 => {
                    self.mark("resume", app, window);
                    window.command(ctx, "min", true);
                }
                7 => {
                    self.mark("min", app, window);
                    window.command(ctx, "show", true);
                }
                8 => {
                    self.mark("restore", app, window);
                    window.command(ctx, "tray", true);
                }
                9 => {
                    self.mark("tray", app, window);
                    window.command(ctx, "show", true);
                }
                10 => {
                    self.mark("show", app, window);
                    window.command(ctx, "toggleFullscreen", true);
                }
                11 => {
                    self.mark("full", app, window);
                    window.command(ctx, "exitFullscreen", true);
                }
                12 => {
                    self.mark("window", app, window);
                    let _ = std::fs::write(
                        directory().join("times.json"),
                        json!(self.inputs).to_string(),
                    );
                    let _ = std::fs::write(
                        directory().join("repaints.log"),
                        self.fast_frames.join("\n"),
                    );
                    app.close();
                }
                _ => {}
            }
        }
        luma_ui::repaint_in(ctx, Duration::from_millis(125));
    }
}

fn cpu_ms() -> u64 {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the pseudo-handle belongs to this QA process and Windows
    // fills four distinct FILETIME values synchronously.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut start,
            &mut end,
            &mut kernel,
            &mut user,
        )
    };
    assert_ne!(ok, 0);
    let ticks = |v: FILETIME| (u64::from(v.dwHighDateTime) << 32) | u64::from(v.dwLowDateTime);
    (ticks(kernel) + ticks(user)) / 10_000
}

pub fn memory(stage: &str) {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        Threading::GetCurrentProcess,
    };
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: this diagnostic reads only our own QA process synchronously.
    unsafe {
        K32GetProcessMemoryInfo(GetCurrentProcess(), std::ptr::from_mut(&mut m).cast(), m.cb);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(directory().join("stages.log"))
    {
        let _ = writeln!(
            f,
            "{stage} {} {} {}",
            m.PrivateWorkingSetSize, m.WorkingSetSize, m.PrivateUsage
        );
    }
}

impl Probe {
    fn media_tick(&mut self, app: &mut Luma, window: &Window, ctx: &egui::Context) {
        const NAMES: [&str; 6] = [
            "media-playing",
            "media-one",
            "media-two",
            "media-paused",
            "media-next",
            "media-private",
        ];
        ctx.request_repaint_after(Duration::from_millis(40));
        if self.last.elapsed() > Duration::from_secs(12) {
            panic!("Windows media test timed out at {}", self.step)
        }
        if self.waiting {
            let previous = NAMES[self.step - 1];
            if !directory().join(format!("{previous}.ack")).is_file() {
                return;
            }
            self.last = Instant::now();
            self.waiting = false;
            match self.step {
                1 => app.test_line("Line 1"),
                2 => app.test_line("Line 2"),
                3 => {
                    app.test_line("");
                    app.position(20.);
                    app.control("pause");
                }
                4 => app.control("next"),
                5 => app.set("privateMode", json!(true)),
                _ => app.close(),
            }
            return;
        }
        if !self.media_started {
            self.media_started = true;
            app.set("privateMode", json!(false));
            app.set("smoothLyrics", json!(true));
            app.play_rows(tracks(), 0, false);
            self.last = Instant::now();
            return;
        }
        let state = app.test_state();
        if self.step >= NAMES.len()
            || self.last.elapsed() < Duration::from_millis(650)
            || state["playing"] != (self.step != 3)
            || state["index"] != usize::from(self.step >= 4)
        {
            return;
        }
        self.mark(NAMES[self.step], app, window);
        self.waiting = true;
    }
}
