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
    requested: u32,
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
    last_frame: Option<Instant>,
    evictions: u64,
    failures: u64,
    cancellations: u64,
}
impl Artwork {
    pub(super) fn luminance(&self, epoch: u64, path: &str) -> Option<f32> {
        if path.is_empty() {
            return Some(0.);
        }
        self.cache
            .get(&format!("{epoch}:{path}"))
            .map(|e| e.luminance)
            .or_else(|| {
                self.failed
                    .keys()
                    .any(|k| k.splitn(3, ':').nth(2) == Some(path))
                    .then_some(0.)
            })
    }
    pub(super) fn begin_frame(&mut self) {
        self.last_frame = Some(Instant::now());
    }
    pub(super) fn park(&mut self) {
        let Some(last) = self.last_frame else { return };
        if last.elapsed() < Duration::from_secs(3) {
            return;
        }
        // Preserve the last visible frame, including late arrivals. Fast
        // hide/restore cycles never invalidate textures or refetch covers.
        self.last_frame = None;
        self.cache.retain(|_, entry| {
            if entry.at >= last {
                return true;
            }
            self.pixels -= entry.pixels;
            self.evictions = self.evictions.saturating_add(1);
            false
        });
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
        let mut parts = key.splitn(3, ':');
        let (Some(epoch), Some(requested), Some(path)) = (
            parts.next(),
            parts.next().and_then(|s| s.parse::<u32>().ok()),
            parts.next(),
        ) else {
            return;
        };
        let identity = format!("{epoch}:{path}");
        if let Some(old) = self.cache.get_mut(&identity) {
            // Lower tiers can complete late. The CDN may also have supplied
            // the same fallback resolution to two different size requests.
            if old.requested >= requested || old.pixels >= pixels {
                old.requested = old.requested.max(requested);
                return;
            }
        }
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
            identity,
            Entry {
                texture,
                requested,
                at: Instant::now(),
                pixels,
                luminance,
            },
        ) {
            self.pixels = self.pixels.saturating_sub(old.pixels);
        }
        self.prune(PIXEL_LIMIT);
    }
    fn get(&mut self, key: &str) -> Option<(TextureId, u32)> {
        let entry = self.cache.get_mut(key)?;
        entry.at = Instant::now();
        Some((entry.texture.id(), entry.requested))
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
        let identity = format!("{}:{path}", self.epoch);
        let prior = self.art.get(&identity);
        if let Some((texture, requested)) = prior
            && requested >= size
        {
            return Some(texture);
        }
        let key = format!("{}:{size}:{path}", self.epoch);
        if self.art.start(&key) {
            self.fire("art", json!([key, path, size]));
        }
        // Keep the existing cover visible during an upgrade or CDN outage.
        prior.map(|(texture, _)| texture)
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
            let d = (r.width().min(r.height()) * 0.43).min(95.);
            icon(p, "Disc3", r.center(), d, white(135));
        }
        border(p, r, corner, white(26));
    }
    pub fn avatar(&mut self, p: &Painter, r: Rect) {
        let avatar = string(&self.remote["avatar"]).to_string();
        if !avatar.is_empty() {
            self.cover_path(p, r, &avatar, r.width() * 0.5);
            return;
        }
        p.add(surface_mesh(
            r,
            r.width() * 0.5,
            [gray(78, 244), gray(8, 245)],
            &[white(39)],
            p.pixels_per_point(),
        ));
        icon(p, "LumaMark", r.center(), r.width() - 2., WHITE);
    }
}

pub fn egui_image(p: &Painter, id: TextureId, r: Rect, corner: f32, tint: Color32) {
    if r.is_positive() && p.clip_rect().intersects(r) {
        p.add(image_mesh(id, r, corner, tint, 0., p.pixels_per_point()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Graphics;

    fn image(size: usize) -> Option<ColorImage> {
        Some(ColorImage::filled([size, size], Color32::WHITE))
    }

    #[test]
    fn one_texture_per_profile_and_cover_even_on_out_of_order_delivery() {
        let mut app = Luma::with_context(Context::default(), Graphics::default());
        let path = "art:local:42";
        app.epoch = 7;
        assert!(app.texture(path, 96.).is_none());
        assert!(app.texture(path, 340.).is_none());
        assert_eq!(app.requests().len(), 2);
        app.art
            .deliver(&app.context, format!("7:400:{path}"), image(400));
        let big = app.texture(path, 340.).unwrap();
        app.art
            .deliver(&app.context, format!("7:100:{path}"), image(100));
        assert_eq!(app.texture(path, 96.), Some(big));
        assert_eq!(app.texture(path, 200.), Some(big));
        assert!(app.requests().is_empty());
        assert_eq!(app.art.stats()["retainedBytes"], 400 * 400 * 4);
        assert_eq!(app.art.luminance(7, path), Some(1.));
        assert_eq!(app.texture(path, 720.), Some(big));
        app.art.deliver(&app.context, format!("7:720:{path}"), None);
        assert_eq!(app.texture(path, 720.), Some(big));
        assert_eq!(app.requests().len(), 1);
        app.epoch = 8;
        assert!(app.texture(path, 96.).is_none());
        assert_eq!(app.requests().len(), 1);
    }

    #[test]
    fn tray_cleanup_retains_the_current_view_and_late_arrivals() {
        let mut art = Artwork::default();
        let ctx = Context::default();
        let now = Instant::now();
        for name in ["recent", "old", "late"] {
            let key = format!("3:200:{name}");
            assert!(art.start(&key));
            art.deliver(&ctx, key, image(200));
        }
        let old = now - Duration::from_secs(8);
        for entry in art.cache.values_mut() {
            entry.at = old;
        }
        art.begin_frame();
        art.park();
        assert_eq!(art.cache.len(), 3);
        art.last_frame = Some(now - Duration::from_secs(4));
        assert!(art.get("3:recent").is_some());
        assert!(art.start("3:400:late"));
        art.deliver(&ctx, "3:400:late".into(), image(400));
        art.park();
        assert_eq!(art.stats()["retainedBytes"], (200 * 200 + 400 * 400) * 4);
        assert_eq!(art.cache.len(), 2);
        assert!(art.get("3:old").is_none());
        art.park();
        assert_eq!(art.evictions, 1);
    }
}
