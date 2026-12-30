use super::*;

/// A decoded background frame. The host retains at most one frame per slot
/// and will only signal the window again once this frame has been consumed.
pub struct Wallpaper {
    pub epoch: u64,
    pub id: String,
    pub preview: bool,
    pub video: bool,
    pub image: ColorImage,
}

struct Layer {
    id: String,
    video: bool,
    texture: TextureHandle,
    light: f32,
}
impl Layer {
    fn assign(slot: &mut Option<Self>, frame: Wallpaper, ctx: &Context) {
        if let Some(layer) = slot
            && layer.id == frame.id
        {
            layer.texture.set(frame.image, TextureOptions::LINEAR);
            return;
        }
        let light = brightness(&frame.image);
        *slot = Some(Self {
            id: frame.id,
            video: frame.video,
            texture: ctx.load_texture("Local background", frame.image, TextureOptions::LINEAR),
            light,
        });
    }
    fn paint(&self, p: &Painter, r: Rect, round: f32, alpha: f32) {
        let size = self.texture.size_vec2();
        if !r.is_positive() || size.x <= 0. || size.y <= 0. {
            return;
        }
        let uv = cover_uv(size, r.size());
        let shade = Color32::from_white_alpha((alpha.clamp(0., 1.) * 255.).round() as u8);
        p.add(epaint::RectShape::filled(r, round, shade).with_texture(self.texture.id(), uv));
    }
}
pub(super) fn cover_uv(image: Vec2, screen: Vec2) -> Rect {
    let zoom = (screen.x / image.x).max(screen.y / image.y);
    Rect::from_center_size(pos2(0.5, 0.5), screen / (image * zoom))
}
fn brightness(image: &ColorImage) -> f32 {
    let [w, h] = image.size;
    if w == 0 || h == 0 {
        return 0.;
    }
    let mut total = 0.;
    for y in 0..16 {
        for x in 0..16 {
            let c = image.pixels[(2 * y + 1) * h / 32 * w + (2 * x + 1) * w / 32];
            // Color32 channels are premultiplied by alpha.
            total += 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
        }
    }
    total / (256. * 255.)
}
pub(super) fn tone(light: f32, frost: f32) -> (Color32, Color32) {
    let shade = (255. * light.clamp(0., 1.) * (1. - 0.004 * frost.clamp(0., 100.))).round();
    let value = shade / 255.;
    let luminance = if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    };
    let ink = if (luminance + 0.05) / 0.05 >= 1.05 / (luminance + 0.05) {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    (Color32::from_gray(shade as u8), ink)
}

#[derive(Default)]
pub(super) struct Material {
    active: Option<Layer>,
    preview: Option<Layer>,
    waiting: String,
    playing: String,
    motion_serial: u64,
    started: Option<Instant>,
    pending: bool,
    removing: bool,
    missing: bool,
    error: String,
    safe: bool,
    testing: Option<Instant>,
    light: f32,
    last_light: f32,
    last_update: Option<Instant>,
}
impl Material {
    pub fn bytes(&self) -> usize {
        [self.active.as_ref(), self.preview.as_ref()]
            .into_iter()
            .flatten()
            .map(|m| m.texture.byte_size())
            .sum()
    }
    fn cancel(&mut self) {
        self.waiting.clear();
        self.preview = None;
        self.removing = false;
        self.started = None;
    }
}

impl Luma {
    pub fn wallpaper(&mut self, frame: Wallpaper) {
        let [w, h] = frame.image.size;
        if !self.ready
            || frame.epoch != self.epoch
            || frame.id.is_empty()
            || w == 0
            || h == 0
            || w > 3840
            || h > 3840
            || frame.image.pixels.len() != w * h
        {
            return;
        }
        let mat = &mut self.appearance.material;
        if frame.preview {
            // The first pixels may arrive in the same frame as the RPC reply.
            if mat.waiting == frame.id || (mat.pending && mat.waiting.is_empty()) {
                mat.started = None;
                Layer::assign(&mut mat.preview, frame, &self.context);
            }
        } else if self.data["settings"]["materialId"] == frame.id {
            mat.missing = false;
            mat.started = None;
            Layer::assign(&mut mat.active, frame, &self.context);
        }
    }
    pub(super) fn init_material(&mut self) {
        self.probe_background();
        self.load_material();
    }
    fn load_material(&mut self) {
        let id = string(&self.settings()["materialId"]).to_owned();
        if id.is_empty() {
            return;
        }
        let m = &mut self.appearance.material;
        m.started = Some(Instant::now());
        m.missing = false;
        self.call("appearance.load", json!([id]), move |app, res| {
            if app.settings()["materialId"] != id {
                return;
            }
            if res.is_err() {
                let m = &mut app.appearance.material;
                m.missing = true;
                m.started = None;
            }
        });
    }
    fn probe_background(&mut self) {
        let enabled = self.animations()
            && !self.graphics.software()
            && self.settings()["backgroundMotion"] != false
            && self.settings()["solid"] != true
            && !self.nav.reduced_transparency
            && self.settings()["materialId"]
                .as_str()
                .is_none_or(str::is_empty);
        if !enabled {
            return;
        }
        self.call("appearance.probe", json!(["begin"]), |app, answer| {
            let mat = &mut app.appearance.material;
            match answer {
                Ok(Value::Bool(true)) => {
                    mat.safe = true;
                    mat.testing = None;
                }
                Ok(_) => mat.testing = Some(Instant::now()),
                Err(_) => {}
            }
        });
    }
    pub(crate) fn safe_background(&self) -> bool {
        self.appearance.material.safe
    }
    pub(super) fn retry_background(&mut self, again: bool) {
        self.appearance.material.safe = false;
        self.call("appearance.probe", json!(["clear"]), move |app, _| {
            if again {
                app.probe_background();
            }
        });
    }

    pub(super) fn tick_material(&mut self, ctx: &Context) {
        let now = Instant::now();
        if let Some(first) = self.appearance.material.testing
            && self.nav.visible
        {
            if self.graphics.ready() {
                self.appearance.material.testing = None;
                self.fire("appearance.probe", json!(["clear"]));
            } else if now.duration_since(first) > Duration::from_secs(8) {
                self.appearance.material.testing = None;
                self.call("appearance.probe", json!(["failed"]), |app, answer| {
                    app.appearance.material.safe = answer == Ok(json!(true))
                });
            } else {
                crate::motion::repaint_in(ctx, Duration::from_millis(250));
            }
        }
        if let Some(started) = self.appearance.material.started {
            let limit = Duration::from_secs(15);
            if now.duration_since(started) > limit {
                let m = &mut self.appearance.material;
                m.started = None;
                if m.waiting.is_empty() {
                    m.missing = true;
                } else if m.preview.is_none() {
                    self.cancel_material();
                    self.appearance.material.error = say(
                        "Не удалось открыть выбранный фон.",
                        "Could not open the selected background.",
                    )
                    .into();
                }
            } else {
                crate::motion::repaint_in(ctx, limit.saturating_sub(now.duration_since(started)));
            }
        }
        let enabled = self.nav.visible
            && self.animations()
            && self.settings()["backgroundMotion"] != false
            && !self.eco_mode()
            && self.settings()["solid"] != true
            && !self.nav.reduced_transparency;
        let look_open = self.nav.page == "settings" && self.nav.prefs == "look";
        let m = &mut self.appearance.material;
        let layer = if look_open && m.preview.is_some() {
            m.preview.as_ref()
        } else {
            m.active.as_ref()
        };
        let target = layer
            .filter(|v| v.video && enabled)
            .map_or("", |v| v.id.as_str());
        let cancel = !look_open && !m.pending && (!m.waiting.is_empty() || m.removing);
        if target != m.playing {
            m.playing = target.into();
            m.motion_serial = m.motion_serial.saturating_add(1);
            let args = json!([target, m.motion_serial]);
            self.fire("appearance.motion", args);
        }
        if cancel {
            self.cancel_material();
        }
        if self.nav.visible {
            self.adapt_brightness(now, ctx);
        }
    }

    pub(crate) fn paint_material(&self, p: &Painter, r: Rect) -> bool {
        if self.nav.reduced_transparency || self.settings()["solid"] == true {
            return false;
        }
        let Some(layer) = &self.appearance.material.active else {
            return false;
        };
        if layer.id != self.settings()["materialId"] {
            return false;
        }
        let visual = self.effective_look();
        let base = match string(&visual["silver"]) {
            "black" => 0.15,
            "silver" => 0.46,
            _ => 0.33,
        };
        let alpha = (num(&visual["glass"], 100.) * base / 50.).clamp(0., 0.29);
        p.rect_filled(r, 0., Color32::from_gray(10));
        layer.paint(p, r, 0., alpha as f32);
        true
    }

    fn adapt_brightness(&mut self, now: Instant, ctx: &Context) {
        let enabled = self.settings()["tint"] != false
            && self.settings()["solid"] != true
            && !self.nav.reduced_transparency;
        let target = if enabled {
            self.art
                .luminance(self.epoch, string(&self.player.active["cover"]))
        } else {
            Some(0.)
        };
        let movement = self.animations();
        let m = &mut self.appearance.material;
        let dt = m.last_update.replace(now).map_or(0.016, |last| {
            now.saturating_duration_since(last).as_secs_f32().min(0.05)
        });
        m.last_light = target.unwrap_or(m.last_light);
        if !movement || !enabled || (m.last_light - m.light).abs() < 0.0039 {
            m.light = m.last_light;
        } else {
            m.light += (m.last_light - m.light) * (1. - (-dt * 7.).exp());
            crate::motion::repaint_in(ctx, Duration::from_millis(16));
        }
    }
    pub(crate) fn paint_ambience(&self, p: &Painter, r: Rect) {
        let light = self.appearance.material.light;
        if light < 0.01 || self.settings()["solid"] == true || self.nav.reduced_transparency {
            return;
        }
        let mut mesh = Mesh::default();
        let center = r.min + r.size() * vec2(0.68, 0.28);
        mesh.colored_vertex(center, white((19.125 * light).round() as u8));
        let scale = r.size() * vec2(0.68, 0.72) * std::f32::consts::SQRT_2 * 0.72;
        for i in 0..32_u32 {
            let offset = Vec2::angled(std::f32::consts::TAU * i as f32 / 32.) * scale;
            mesh.colored_vertex(center + offset, Color32::TRANSPARENT);
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 32);
        }
        p.add(mesh);
    }
    pub(super) fn material_controls(&mut self, ui: &mut Ui) {
        body(
            ui,
            "local-background",
            say("Свой фон", "Custom background"),
            |ui| {
                let m = &self.appearance.material;
                let pending = !m.waiting.is_empty();
                let saved = self.settings()["materialId"].is_string();
                caption(
                    ui,
                    say(
                        "PNG, JPEG или WebP до 16 МиБ. MP4 или WebM до 64 МиБ. Видео воспроизводится без звука. Копия хранится только в этом профиле.",
                        "PNG, JPEG or WebP up to 16 MiB. MP4 or WebM up to 64 MiB. Video plays silently. A local copy stays in this profile.",
                    ),
                );
                if self.settings()["solid"] == true || self.nav.reduced_transparency {
                    caption(
                        ui,
                        say(
                            "При сниженной прозрачности фон виден только здесь.",
                            "When transparency is reduced, the background appears only here.",
                        ),
                    );
                }
                if let Some(layer) = m.preview.as_ref().or(m.active.as_ref()) {
                    let w = ui.available_width();
                    let (r, _) = ui
                        .allocate_exact_size(vec2(w, (w * 0.36).clamp(127., 220.)), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(r, 16., Color32::from_gray(14));
                    layer.paint(p, r, 16., 1.);
                    let (shade, ink) =
                        tone(layer.light, num(&self.settings()["frost"], 50.) as f32);
                    let text = if pending {
                        say("Предпросмотр", "Preview")
                    } else {
                        say("Текущий фон", "Current background")
                    };
                    let chip = rect(
                        r.left() + 14.,
                        r.bottom() - 47.,
                        width(p, text, 13., true) + 26.,
                        33.,
                    );
                    p.rect_filled(chip, 13., shade);
                    line(p, chip.shrink2(vec2(13., 0.)), text, 13., true, ink);
                    border(p, r, 16., white(30));
                }
                if m.pending || m.started.is_some() {
                    caption(ui, say("Подготавливаю фон…", "Preparing background…"));
                }
                if m.missing {
                    caption(
                        ui,
                        say(
                            "Не удалось открыть фон. Если он остался в Luma 3.4, закройте плеер и один раз запустите noctlume.exe --classic. Дождитесь появления фона и снова откройте Luma обычным способом. Можно также выбрать исходный файл.",
                            "Could not open this background. If it was saved in Luma 3.4, quit the player and run noctlume.exe --classic once. Wait for the background to appear, then restart Luma normally. You can also pick the original file.",
                        ),
                    );
                }
                if !m.error.is_empty() {
                    caption(ui, &m.error);
                }
                if self.remote["wallpaperError"] == self.settings()["materialId"] && saved {
                    caption(
                        ui,
                        say(
                            "Видео приостановлено. Отображается последний доступный кадр.",
                            "Video paused. The last available frame is shown.",
                        ),
                    );
                }
                let confirm = m.removing;
                let ready = m.preview.is_some() && pending;
                let missing = m.missing;
                ui.add_enabled_ui(!m.pending && m.started.is_none(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if !pending && !confirm && action(ui, say("Выбрать файл", "Choose file"))
                        {
                            self.pick_material();
                        }
                        if !pending && !confirm && missing && action(ui, say("Повторить", "Retry"))
                        {
                            self.load_material();
                        }
                        if ready && action(ui, say("Применить", "Apply")) {
                            self.commit_material();
                        }
                        if saved
                            && !pending
                            && action(
                                ui,
                                if confirm {
                                    say("Удалить фон", "Remove background")
                                } else {
                                    say("Вернуть стандартный фон", "Restore default")
                                },
                            )
                        {
                            if confirm {
                                self.remove_material();
                            } else {
                                self.appearance.material.removing = true;
                            }
                        }
                        if (pending || confirm) && action(ui, say("Отмена", "Cancel")) {
                            self.cancel_material();
                        }
                    });
                });
            },
        );
    }
    fn pick_material(&mut self) {
        if self.appearance.material.pending {
            return;
        }
        self.appearance.material.pending = true;
        self.appearance.material.error.clear();
        self.call("appearance.pick", json!([]), |app, res| {
            let m = &mut app.appearance.material;
            m.pending = false;
            match res {
                Ok(id) if id.is_string() => {
                    m.waiting = string(&id).to_owned();
                    if m.preview.as_ref().is_none_or(|v| v.id != m.waiting) {
                        m.preview = None;
                        m.started = Some(Instant::now());
                    }
                }
                Ok(_) => m.cancel(),
                Err(e) => {
                    m.cancel();
                    m.error = if english() {
                        "Could not open this background. Check its size and media format.".into()
                    } else {
                        e
                    };
                }
            }
        });
    }
    fn cancel_material(&mut self) {
        let m = &mut self.appearance.material;
        if m.pending {
            return;
        }
        let id = std::mem::take(&mut m.waiting);
        m.cancel();
        if !id.is_empty() {
            self.fire("appearance.discard", json!([id]));
        }
    }
    fn commit_material(&mut self) {
        let m = &mut self.appearance.material;
        if m.pending || m.waiting.is_empty() || m.preview.as_ref().is_none_or(|v| v.id != m.waiting)
        {
            return;
        }
        let id = m.waiting.clone();
        m.pending = true;
        self.call("appearance.apply", json!([id]), move |app, res| {
            let old = app.settings()["materialId"].clone();
            let m = &mut app.appearance.material;
            m.pending = false;
            if let Err(e) = res {
                m.error = if english() {
                    "Could not update the background. The previous one is unchanged.".into()
                } else {
                    e
                };
                return;
            }
            if m.waiting != id {
                return;
            }
            m.active = m.preview.take();
            m.cancel();
            m.error.clear();
            m.missing = false;
            app.remote["wallpaperError"] = Value::Null;
            app.set("materialId", json!(id));
            app.forget_after_save(old);
        });
    }
    fn remove_material(&mut self) {
        let old = self.settings()["materialId"].clone();
        let m = &mut self.appearance.material;
        m.active = None;
        m.missing = false;
        m.error.clear();
        m.cancel();
        self.set("materialId", Value::Null);
        self.forget_after_save(old);
    }
    fn forget_after_save(&mut self, old: Value) {
        if old.is_string() {
            self.after_save(move |app| {
                if app.settings()["materialId"] != old {
                    app.action("appearance.forget", json!([old]));
                }
            });
        }
    }
}
