//! Image requests are limited to visible rows and a short batch of up to
//! eight decodes. Keep a GPU cache budget in pixels, never in song count.
use crate::{Luma, kit::*, string};
use eframe::egui::*;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const PIXEL_LIMIT: usize = 4_000_000;

struct Entry {
    texture: TextureHandle,
    at: Instant,
    pixels: usize,
    luminance: f32,
}
#[derive(Default)]
pub(super) struct Artwork {
    cache: HashMap<String, Entry>,
    pending: HashSet<String>,
    failed: HashMap<String, Instant>,
    pixels: usize,
    logo: Option<TextureHandle>,
    evictions: u64,
    failures: u64,
    cancellations: u64,
}
impl Artwork {
    pub(super) fn luminance(&self, path: &str) -> Option<f32> {
        if path.is_empty() {
            return Some(0.);
        }
        let matches = |key: &str| key.splitn(3, ':').nth(2) == Some(path);
        self.cache
            .iter()
            .find(|(k, _)| matches(k))
            .map(|(_, e)| e.luminance)
            .or_else(|| self.failed.keys().any(|k| matches(k)).then_some(0.))
    }
    pub(super) fn stats(&self) -> Value {
        json!({"retainedBytes":self.pixels*4,"retainedCount":self.cache.len(),
            "limitBytes":PIXEL_LIMIT*4,"pending":self.pending.len(),
            "evictions":self.evictions,"failures":self.failures,"cancellations":self.cancellations})
    }
    fn prune(&mut self, limit: usize) {
        while self.pixels > limit {
            let Some(key) = self
                .cache
                .iter()
                .min_by_key(|(_, entry)| entry.at)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            // A burst of visible tiles at high DPI can briefly exceed the
            // soft cap. Avoid an evict/decode loop on the next frame.
            if self.pixels <= limit + limit / 2
                && self.cache[&key].at.elapsed() < Duration::from_millis(100)
            {
                break;
            }
            let evicted = self.cache.remove(&key).unwrap();
            self.pixels -= evicted.pixels;
            self.evictions = self.evictions.saturating_add(1);
        }
    }
    pub fn deliver(&mut self, ctx: &Context, key: String, image: Option<ColorImage>) {
        if !self.pending.remove(&key) {
            self.cancellations = self.cancellations.saturating_add(1);
            return;
        }
        let Some(image) = image else {
            self.failures = self.failures.saturating_add(1);
            self.failed
                .retain(|_, when| when.elapsed() < Duration::from_secs(60));
            if self.failed.len() >= 512 {
                self.failed.clear()
            }
            self.failed.insert(key, Instant::now());
            return;
        };
        let [w, h] = image.size;
        if w == 0 || h == 0 || w > 1024 || h > 1024 || image.pixels.len() != w * h {
            return;
        }
        let pixels = w * h;
        // Cover luminance controls a neutral 0–7.5% highlight. Compute at
        // upload time, while CPU pixels are still available.
        let mut luminance = 0.;
        for y in 0..12 {
            for x in 0..12 {
                let c = image.pixels[((2 * y + 1) * h / 24) * w + (2 * x + 1) * w / 24];
                luminance += 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
            }
        }
        let luminance = (luminance / 144.).round() / 255.;
        self.pixels += pixels;
        let texture = ctx.load_texture("Cover", image, TextureOptions::LINEAR);
        if let Some(old) = self.cache.insert(
            key,
            Entry {
                texture,
                at: Instant::now(),
                pixels,
                luminance,
            },
        ) {
            self.pixels = self.pixels.saturating_sub(old.pixels);
        }
        self.prune(PIXEL_LIMIT);
    }
    fn get(&mut self, key: &str) -> Option<TextureId> {
        let entry = self.cache.get_mut(key)?;
        entry.at = Instant::now();
        Some(entry.texture.id())
    }
    fn start(&mut self, key: &str) -> bool {
        if self.pending.len() >= 8
            || self.pending.contains(key)
            || self
                .failed
                .get(key)
                .is_some_and(|v| v.elapsed() < Duration::from_secs(60))
        {
            return false;
        }
        self.pending.insert(key.to_owned())
    }
}
impl Luma {
    /// Only signed-in, public playback may create persistent CDN thumbnails.
    /// Local / custom artwork remains under its existing file permissions.
    pub fn artwork_identity(&self) -> Option<(u64, &Value, bool)> {
        let account = &self.remote["account"];
        (self.interactive()
            && self.epoch != 0
            && !self.updates_private()
            && !account["uid"].is_null())
        .then_some((self.epoch, &account["uid"], account["offline"] == true))
    }

    pub(super) fn artwork_reconnected(&mut self) {
        self.art.failed.clear();
    }
    pub fn texture(&mut self, path: &str, pixels: f32) -> Option<TextureId> {
        if path.is_empty() {
            return None;
        }
        let size = if pixels <= 106. {
            100
        } else if pixels <= 228. {
            200
        } else if pixels <= 416. {
            400
        } else {
            720
        };
        let key = format!("{}:{size}:{path}", self.epoch);
        if let Some(texture) = self.art.get(&key) {
            return Some(texture);
        }
        if self.art.start(&key) {
            self.fire("art", json!([key, path, size]));
        }
        None
    }
    pub fn cover(&mut self, p: &Painter, r: Rect, track: &Value, corner: f32) {
        self.cover_path(p, r, string(&track["cover"]), corner)
    }
    pub fn cover_path(&mut self, p: &Painter, r: Rect, path: &str, corner: f32) {
        if !p.clip_rect().intersects(r) {
            return;
        }
        let texture = self.texture(path, r.width() * p.pixels_per_point());
        if let Some(id) = texture {
            egui_image(p, id, r, corner, Color32::WHITE);
        } else {
            gradient(p, r, corner, Color32::from_gray(68), Color32::from_gray(14));
            // The common empty-art tile is also used for full-screen sleeves.
            // Draw the mark at its final scale instead of stretching a 36px atlas.
            let d = (r.width().min(r.height()) * 0.43).min(95.);
            if d >= 20. {
                let c = r.center();
                let stroke = Stroke::new((d * 0.052).clamp(1.35, 3.8), white(149));
                p.circle_stroke(c, d * 0.41, stroke);
                p.circle_stroke(c, d * 0.078, stroke);
                for a in [0.19_f32, std::f32::consts::PI + 0.19] {
                    let arc = (0..=17)
                        .map(|i| c + Vec2::angled(a + i as f32 * 0.068) * d * 0.255)
                        .collect();
                    p.add(Shape::line(arc, stroke));
                }
            } else {
                icon(p, "Disc3", r.center(), d, white(135));
            }
        }
        border(p, r, corner, white(26));
    }
    pub fn avatar(&mut self, p: &Painter, r: Rect) {
        let avatar = string(&self.remote["avatar"]).to_string();
        if !avatar.is_empty() {
            self.cover_path(p, r, &avatar, r.width() * 0.5);
            return;
        }
        let logo = self.art.logo.get_or_insert_with(|| {
            let image = image::load_from_memory(include_bytes!("../../../public/icon.png"))
                .unwrap()
                .thumbnail(128, 128)
                .to_rgba8();
            p.ctx().load_texture(
                "Luma",
                ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                ),
                TextureOptions::LINEAR,
            )
        });
        gradient(p, r, r.width() * 0.5, gray(117, 150), gray(8, 184));
        egui_image(p, logo.id(), r.shrink(1.), r.width() * 0.5, WHITE);
        border(p, r, r.width() * 0.5, white(39));
    }
}

pub fn egui_image(p: &Painter, id: TextureId, r: Rect, corner: f32, tint: Color32) {
    let shape = epaint::RectShape::filled(r, corner, tint).with_texture(id, rect(0., 0., 1., 1.));
    p.add(shape);
}
