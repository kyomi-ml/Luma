//! Native turntable. The platter reflections stay fixed. Only the label,
//! stylus and hardware move, with a rigid arm linked to the playback clock.
use super::*;
use eframe::egui::epaint::{Mesh, Vertex};
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex};

pub(super) const FINISHES: [(&str, &str); 3] = [
    ("black", "Чёрный"),
    ("graphite", "Графит"),
    ("silver", "Серебро"),
];
const SURFACES: [&[u8]; 3] = [
    include_bytes!("../../../../src/vinyl/black.webp"),
    include_bytes!("../../../../src/vinyl/graphite.webp"),
    include_bytes!("../../../../src/vinyl/silver.webp"),
];

#[derive(Default)]
struct Platter {
    wanted: Option<usize>,
    texture: Option<(usize, TextureHandle)>,
    loading: bool,
}

type Cache = Arc<Mutex<Platter>>;
fn cache_key() -> Id {
    Id::new("luma-vinyl")
}

pub(super) fn release(ctx: &Context) {
    let prior = ctx.data_mut(|d| d.remove_temp::<Cache>(cache_key()));
    if let Some(cache) = prior {
        let mut state = cache.lock().unwrap_or_else(|e| e.into_inner());
        state.wanted = None;
        state.texture = None;
    }
}

fn decode(ctx: Context, cache: Cache) {
    loop {
        let requested = cache.lock().unwrap_or_else(|e| e.into_inner()).wanted;
        let Some(material) = requested else { return };
        let image = image::load_from_memory(SURFACES[material])
            .ok()
            .map(|image| {
                let rgb = image.to_rgba8();
                let size = [rgb.width() as usize, rgb.height() as usize];
                ColorImage::from_rgba_unmultiplied(size, &rgb)
            });
        let mut state = cache.lock().unwrap_or_else(|e| e.into_inner());
        if state.wanted != requested {
            continue;
        }
        if let Some(image) = image {
            let surface = ctx.load_texture("Luma vinyl", image, TextureOptions::LINEAR);
            state.texture = Some((material, surface));
        }
        state.loading = false;
        drop(state);
        ctx.request_repaint();
        return;
    }
}

/// One decode at a time and one retained texture, even with repeated changes.
fn surface(ctx: &Context, material: usize) -> Option<TextureId> {
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(cache_key()).clone());
    let mut state = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((kind, texture)) = &state.texture
        && *kind == material
    {
        let id = texture.id();
        state.wanted = Some(material);
        return Some(id);
    }
    if state.wanted == Some(material) {
        return None;
    }
    state.wanted = Some(material);
    if state.loading {
        return None;
    }
    state.loading = true;
    drop(state);
    let context = ctx.clone();
    let worker = cache.clone();
    if std::thread::Builder::new()
        .name("luma-vinyl".into())
        .spawn(move || decode(context, worker))
        .is_err()
    {
        cache.lock().unwrap_or_else(|e| e.into_inner()).loading = false;
    }
    None
}

fn arm_angle(elapsed: f64, duration: f64) -> f32 {
    let part = if elapsed.is_finite() && duration.is_finite() && duration > 0. {
        (elapsed / duration).clamp(0., 1.) as f32
    } else {
        0.
    };
    let axis = vec2(205. - 430., 200. - 66.);
    let distance = axis.length();
    let length = 196.;
    let radius = 167. - 92. * part;
    let cosine =
        (distance * distance + length * length - radius * radius) / (2. * distance * length);
    axis.angle() - cosine.clamp(-1., 1.).acos()
}

fn label_image(p: &Painter, id: TextureId, at: Pos2, radius: f32, angle: f32) {
    let mut mesh = Mesh::with_texture(id);
    let uv = pos2(0.5, 0.5);
    mesh.vertices.push(Vertex {
        pos: at,
        uv,
        color: Color32::WHITE,
    });
    for i in 0..=96 {
        let a = TAU * (i as f32 / 96.);
        mesh.vertices.push(Vertex {
            pos: at + Vec2::angled(a) * radius,
            uv: uv + Vec2::angled(a - angle) * 0.5,
            color: Color32::WHITE,
        });
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    p.add(mesh);
}

fn label_stamp(p: &Painter, c: Pos2, r: f32, angle: f32) {
    gradient(
        p,
        center(c, 2. * r, 2. * r),
        r,
        Color32::from_gray(237),
        Color32::from_gray(157),
    );
    for size in [0.92, 0.34] {
        p.circle_stroke(c, r * size, Stroke::new(0.75_f32, black(175)));
    }
    let y = Vec2::angled(angle).rot90();
    let x = Vec2::angled(angle);
    let galley = p.layout_no_wrap("Luma".into(), font((r * 0.26).max(5.), true), INK);
    let at = c + y * r * 0.46 - galley.size() / 2.;
    p.add(
        epaint::TextShape::new(at, galley, INK).with_angle_and_anchor(angle, Align2::CENTER_CENTER),
    );
    for (distance, extent) in [(0.56, 0.26), (0.64, 0.14)] {
        let origin = c - y * r * distance;
        p.line_segment(
            [origin - x * r * extent, origin + x * r * extent],
            Stroke::new(1.0_f32, INK),
        );
    }
}

fn platter(p: &Painter, c: Pos2, scale: f32, material: usize) {
    let radius = 178. * scale;
    let disc = center(c, radius * 2., radius * 2.);
    shadow(p, disc, radius, 153);
    p.circle_filled(
        c + vec2(0., 3. * scale),
        184. * scale,
        Color32::from_gray(5),
    );
    p.circle_stroke(c, 182. * scale, Stroke::new(scale, white(49)));
    p.circle_filled(c, 181. * scale, Color32::from_gray(16));
    if let Some(id) = surface(p.ctx(), material) {
        p.image(id, disc, rect(0., 0., 1., 1.), Color32::WHITE);
    } else {
        p.circle_filled(c, radius, Color32::from_gray([19, 70, 173][material]));
        for i in 0..25 {
            p.circle_stroke(
                c,
                (69. + 4. * i as f32) * scale,
                Stroke::new(0.75_f32, white(14)),
            );
        }
    }
    p.circle_stroke(c, radius, Stroke::new(1.05 * scale, white(116)));
    p.circle_stroke(c, radius - scale, Stroke::new(1.6 * scale, black(200)));
}

fn metal(p: &Painter, origin: Pos2, x: Vec2, start: f32, end: f32, half: f32) {
    let y = x.rot90();
    let colors = [(-1., 111), (-0.4, 247), (-0.1, 175), (0.6, 62), (1., 175)];
    let mut mesh = Mesh::default();
    for (i, (value, color)) in colors.iter().enumerate() {
        let base = origin + y * (value * half);
        mesh.colored_vertex(base + x * start, Color32::from_gray(*color));
        mesh.colored_vertex(base + x * end, Color32::from_gray(*color));
        if i > 0 {
            let j = 2 * i as u32;
            mesh.add_triangle(j - 2, j - 1, j);
            mesh.add_triangle(j - 1, j, j + 1);
        }
    }
    p.add(mesh);
}

fn arm(p: &Painter, pivot: Pos2, scale: f32, angle: f32) {
    let x = Vec2::angled(angle) * scale;
    let y = x.rot90();
    let tip = pivot + x * 196.;
    let ring = |r: f32| {
        let bound = center(pivot, 2. * r * scale, 2. * r * scale);
        gradient(p, bound, r * scale, WHITE, Color32::from_gray(73));
        p.circle_stroke(pivot, r * scale, Stroke::new(scale, white(146)));
    };
    shadow(p, center(pivot, 64. * scale, 64. * scale), 32. * scale, 106);
    ring(32.);
    p.circle_filled(pivot, 29. * scale, INK);
    let shadow_offset = vec2(2., 4.) * scale;
    p.line_segment(
        [pivot + shadow_offset, tip + shadow_offset],
        Stroke::new(15. * scale, black(116)),
    );
    metal(p, pivot, x, -37., 179., 6.);
    metal(p, pivot, x, -40., -17., 13.);
    for pos in [-32., -25.] {
        let at = pivot + x * pos;
        p.line_segment([at - 13. * y, at + 13. * y], Stroke::new(2. * scale, INK));
    }
    let x = Vec2::angled(angle + 19_f32.to_radians()) * scale;
    let y = -x.rot90();
    let at = |a, b| tip + x * a + y * b;
    p.add(Shape::convex_polygon(
        [
            (-25., -9.),
            (8., -9.),
            (8., 10.),
            (-25., 10.),
            (-29., 5.),
            (-29., -5.),
        ]
        .into_iter()
        .map(|(a, b)| at(a, b))
        .collect(),
        Color32::from_gray(31),
        Stroke::new(1.2 * scale, MUTED),
    ));
    metal(p, tip, x, -15., -1., 6.);
    p.add(Shape::line(
        vec![at(-8., -7.), at(-8., -27.), at(0., -27.)],
        Stroke::new(2.4 * scale, WHITE),
    ));
    p.line_segment([at(4., -7.), at(4., 7.)], Stroke::new(2. * scale, WHITE));
    ring(20.);
    p.circle_filled(pivot, 14. * scale, Color32::from_gray(34));
    ring(8.);
}

impl Luma {
    pub(super) fn turntable(&mut self, ui: &mut Ui, r: Rect, track: &Value, material: usize) {
        let s = r.width() / 500.;
        let c = r.min + vec2(205., 200.) * s;
        let label = if self.player.playing {
            "Пауза"
        } else {
            "Слушать"
        };
        let answer = hit(
            ui,
            r,
            Id::new("turntable"),
            &format!("{} · {}", tr(label), string(&track["title"])),
            Sense::click(),
        );
        if answer.clicked() {
            self.control("toggle");
        }
        let p = ui.painter();
        platter(p, c, s, material);
        let radius = 178. * 0.32 * s;
        p.circle_filled(c, radius + 8. * s, Color32::from_gray(17));
        p.circle_stroke(c, radius + 3. * s, Stroke::new(1.0_f32, white(72)));
        let angle = if motion() && self.settings()["artMotion"] != false {
            self.motion.vinyl * TAU
        } else {
            0.
        };
        let image = if self.settings()["vinylArtwork"] != false {
            self.texture(string(&track["cover"]), 2. * radius * p.pixels_per_point())
        } else {
            None
        };
        if let Some(id) = image {
            label_image(p, id, c, radius, angle);
        } else {
            label_stamp(p, c, radius, angle);
        }
        p.circle_filled(c + vec2(0., s), 7. * s, black(158));
        gradient(
            p,
            center(c, 10. * s, 10. * s),
            5. * s,
            WHITE,
            Color32::from_gray(104),
        );
        arm(
            p,
            r.min + vec2(430., 66.) * s,
            s,
            arm_angle(self.player.elapsed, self.player.duration),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn needle_stays_on_the_record_for_a_whole_track() {
        for step in 0..=1024 {
            let angle = arm_angle(step as f64, 1024.);
            let tip = pos2(430., 66.) + 196. * Vec2::angled(angle);
            let r = tip.distance(pos2(205., 200.));
            assert!((r - (167. - 92. * step as f32 / 1024.)).abs() < 0.0002);
        }
        assert_eq!(arm_angle(f64::NAN, 0.), arm_angle(0., 1.));
        assert_eq!(arm_angle(555., 10.), arm_angle(1., 1.));
    }
}
