//! Native visual regression harness. No application profile, network access,
//! audio hardware, Discord or system input. Input is injected into egui only.
use eframe::{self, egui};
use luma_ui::{Event, Luma};
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf, time::Instant};

fn sample() -> Value {
    let artists = [
        "Линия света",
        "Полюс 17",
        "Студия льда",
        "Горизонт 04",
        "Шум планет",
        "Северный свет",
    ];
    let art = std::env::var_os("QA_ART").is_some();
    let tracks:Vec<_>=["Затмение","Спираль","Прилив","Тихий перевал","Гравитация","Эхо","Линия света","Студия льда"].into_iter().enumerate()
        .map(|(i,title)|json!({"id":format!("local-{i}"),"file":format!("key-{i}"),"title":title,"artist":artists[i%artists.len()],"cover":if art{format!("nm://app/files/art{i}")}else{String::new()},"seconds":223,"titleFromFile":false})).collect();
    let lists:Vec<_>=["Ночной маршрут","Тихая электроника","Первый снег","Сила притяжения","За городом"].into_iter().enumerate()
        .map(|(i,title)|json!({"id":format!("list-{i}"),"title":title,"cover":if art{format!("nm://app/files/art{}",(i+7)%12)}else{String::new()},"tracks":tracks})).collect();
    json!({"profile":{"name":"Луна","epoch":1,"owner":1,"people":[{"name":"Луна","id":1}]},"data":{
        "history":tracks,"queue":tracks,"position":0,"files":tracks,"lists":lists,"volume":0.27,"likes":tracks[..3],
        "homeLayout":{"hidden":["resume","sense","replay"]},
        "settings":{"releaseSeen":if std::env::var_os("QA_NEWS").is_some(){"3.4.0"}else{env!("CARGO_PKG_VERSION")},"language":if std::env::var_os("QA_EN").is_some(){"en"}else{"ru"}}
    }})
}

struct Test {
    app: Luma,
    dir: PathBuf,
    images: Vec<std::thread::JoinHandle<()>>,
    finished: bool,
    frame: usize,
    last: Instant,
    started: Instant,
    times: Vec<f32>,
    stage: usize,
    waiting: bool,
    mark: usize,
}
const PAGES: &[(&str, &str)] = &[
    ("home", "home"),
    ("library", "library"),
    ("files", "files"),
    ("settings", "settings"),
    ("eq", "settings"),
    ("look", "settings"),
    ("audio", "settings"),
    ("fx", "settings"),
    ("play", "settings"),
    ("eco", "settings"),
    ("connect", "settings"),
    ("data", "settings"),
    ("home-end", "home"),
    ("editor", "home"),
    ("queue", "queue"),
    ("drawer", "home"),
    ("focus", "home"),
    ("detail", "list"),
    ("statistics", "history"),
    ("transfer", "transfer"),
];
impl Test {
    fn new(cc: &eframe::CreationContext<'_>, dir: PathBuf) -> Self {
        let app = Luma::new(cc);
        if let Some(gpu) = &cc.wgpu_render_state {
            let info = gpu.adapter.get_info();
            let _ = std::fs::write(
                dir.join("adapter.log"),
                format!("{} {:?} {:?}", info.name, info.backend, gpu.target_format),
            );
        }
        Self {
            app,
            dir,
            finished: false,
            images: vec![],
            frame: 0,
            last: Instant::now(),
            started: Instant::now(),
            times: vec![],
            stage: 0,
            waiting: false,
            mark: 0,
        }
    }
    fn save(&mut self, frame: &egui::ColorImage) {
        let Some((name, _)) = PAGES.get(self.stage) else {
            return;
        };
        let rgba: Vec<u8> = frame.pixels.iter().flat_map(|p| p.to_array()).collect();
        let dest = self.dir.join(format!("{name}.png"));
        let size = frame.size;
        self.images.push(std::thread::spawn(move || {
            image::save_buffer(
                dest,
                &rgba,
                size[0] as u32,
                size[1] as u32,
                image::ColorType::Rgba8,
            )
            .unwrap()
        }));
        self.stage += 1;
        self.mark = self.frame;
        self.waiting = false;
        self.started = Instant::now();
        if let Some(&(scene, page)) = PAGES.get(self.stage) {
            if page == "list" {
                self.app.go("list", "list-0")
            } else {
                self.app.navigate(page);
            }
            match scene {
                "drawer" => self.app.drawer("queue"),
                "focus" => {
                    self.app.drawer("queue");
                    self.app.toggle_stage();
                }
                "statistics" => self.app.navigate("stats"),
                _ => {}
            }
        }
    }
}
impl eframe::App for Test {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.finished {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let now = Instant::now();
        if self.frame > 4 && !self.waiting {
            self.times.push((now - self.last).as_secs_f32() * 1000.);
        }
        self.last = now;
        if let Some(image) = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let egui::Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        }) {
            self.save(&image);
        }
        for r in self.app.requests() {
            let val = match r.name.as_str() {
                "open" => sample(),
                "chart" => sample()["data"]["files"].clone(),
                "profileInfo" => sample()["profile"].clone(),
                "art" => {
                    let source = r.args[1]
                        .as_str()
                        .and_then(|path| path.strip_prefix("nm://app/files/art"))
                        .and_then(|n| n.parse::<u8>().ok())
                        .filter(|n| *n < 12);
                    let image = std::env::var_os("QA_ART").zip(source).map(|(dir, n)| {
                        let raw = image::open(PathBuf::from(dir).join(format!("art{n}.png")))
                            .unwrap()
                            .to_rgba8();
                        egui::ColorImage::from_rgba_unmultiplied(
                            [raw.width() as usize, raw.height() as usize],
                            raw.as_raw(),
                        )
                    });
                    self.app
                        .receive(Event::Artwork(r.args[0].as_str().unwrap().into(), image));
                    continue;
                }
                _ => Value::Null,
            };
            self.app.receive(Event::Result(r.id, Ok(val)));
        }
        if self.frame == 2 && std::env::var_os("QA_PLAY").is_some() {
            self.app.control("play");
            self.app.receive(Event::Notify(
                "playback".into(),
                json!({"event":"started","serial":1}),
            ));
            self.app.status(luma_ui::Status {
                serial: 1,
                playing: true,
                loading: false,
                elapsed: 52.,
                duration: 223.,
                peak: [0.17, 0.18],
                spectrum: [0.; 64],
                details: json!({"format":"FLAC"}),
            });
        }
        self.app.render(ctx);
        self.frame += 1;
        let secs = self.started.elapsed().as_secs_f32();
        if self.stage == PAGES.len() {
            self.finished = true;
            for thread in self.images.drain(..) {
                thread.join().unwrap();
            }
            let mut out = std::fs::File::create(self.dir.join("frames.csv")).unwrap();
            for dt in &self.times {
                writeln!(out, "{dt:.3}").unwrap();
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if !self.waiting && secs > 1.45 && self.frame - self.mark > 6 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            self.waiting = true;
        }
        ctx.request_repaint();
    }
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        let i = self.frame.saturating_sub(self.mark);
        let Some(&(name, _)) = PAGES.get(self.stage) else {
            return;
        };
        let small = std::env::var_os("QA_SMALL").is_some();
        let target = match name {
            "audio" => Some(1),
            "eq" => Some(2),
            "fx" => Some(3),
            "play" => Some(4),
            "look" => Some(5),
            "eco" => Some(6),
            "connect" => Some(7),
            "data" => Some(8),
            _ => None,
        };
        let pos = if name == "editor" {
            Some(egui::pos2(if small { 785. } else { 1250. }, 95.))
        } else {
            target.map(|n| {
                egui::pos2(
                    105.,
                    if small {
                        156. + n as f32 * 34.
                    } else {
                        190. + n as f32 * 41.
                    },
                )
            })
        };
        if let Some(pos) = pos
            && (2..=4).contains(&i)
        {
            input.events.push(egui::Event::PointerMoved(pos));
            if i >= 3 {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: i == 3,
                    modifiers: Default::default(),
                });
            }
        }
    }
}

fn main() -> eframe::Result {
    let dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .expect("path to an empty capture folder"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("failure.log");
    std::panic::set_hook(Box::new(move |p| {
        let _ = std::fs::write(&report, p.to_string());
    }));
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size(if std::env::var_os("QA_SMALL").is_some() {
            [870., 600.]
        } else {
            [1330., 875.]
        })
        .with_decorations(false)
        .with_active(false);
    let config = eframe::NativeOptions {
        viewport,
        wgpu_options: luma_ui::scene::renderer(),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Luma QA",
        config,
        Box::new(|cc| Ok(Box::new(Test::new(cc, dir.clone())))),
    );
    if let Err(e) = &result {
        let _ = std::fs::write(dir.join("init.log"), e.to_string());
    }
    result
}
