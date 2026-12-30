//! Native icons use one vector outline at every scale. The generator expands
//! the original SVG stroke (including round caps/joins) and triangulates its
//! union with any fills. There is no texture allocation, SVG parser or path
//! tessellation in the frame loop.
use super::center;
use eframe::{
    egui::{Color32, Painter, Pos2, Rect, Vec2, epaint::Mesh, vec2},
    emath::GuiRounding,
};

struct Icon {
    // x, y (24 × 24 view box), outward normal x, y. All in 1/1024 units.
    points: &'static [[i16; 4]],
    rings: &'static [u16],
    triangles: &'static [u16],
}
include!("../../assets/icons.rs");

fn find(name: &str) -> Option<&'static Icon> {
    let i = ICONS.binary_search_by(|(key, _)| key.cmp(&name)).ok()?;
    Some(&ICONS[i].1)
}

// Snap the origin and use one physical side length for both axes. Rounding
// opposite edges independently can distort a circle by one pixel at 125% DPI.
fn bounds(at: Pos2, d: f32, scale: f32) -> Rect {
    let side = (d * scale).round().max(1.) / scale;
    let min = center(at, side, side).min.round_to_pixels(scale);
    Rect::from_min_size(min, Vec2::splat(side))
}

fn mesh(icon: &Icon, r: Rect, scale: f32, color: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.reserve_vertices(icon.points.len() * 2);
    mesh.reserve_triangles(icon.triangles.len() / 3 + icon.points.len() * 2);
    let unit = r.width() / (24. * 1024.);
    // Use a single physical pixel for the transparent rim. Keep the two
    // inward offsets from crossing on strokes thinner than a pixel.
    let half = (0.5 / scale).min(r.width() * 0.035) / 1024.;
    for &[x, y, nx, ny] in icon.points {
        let p = r.min + vec2(x as f32, y as f32) * unit;
        let edge = vec2(nx as f32, ny as f32) * half;
        mesh.colored_vertex(p - edge, color);
        mesh.colored_vertex(p + edge, Color32::TRANSPARENT);
    }
    mesh.indices
        .extend(icon.triangles.iter().map(|&i| u32::from(i) * 2));
    let mut first = 0;
    for &length in icon.rings {
        let end = first + u32::from(length) * 2;
        let mut a = end - 2;
        for b in (first..end).step_by(2) {
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(b, a + 1, b + 1);
            a = b;
        }
        first = end;
    }
    mesh
}

pub fn icon(p: &Painter, name: &str, at: Pos2, d: f32, color: Color32) {
    if name.is_empty() || d <= 0. || !p.clip_rect().intersects(center(at, d, d)) {
        return;
    }
    if let Some(icon) = find(name).or_else(|| find("Music")) {
        let scale = p.pixels_per_point();
        p.add(mesh(icon, bounds(at, d, scale), scale, color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{epaint::WHITE_UV, pos2};

    #[test]
    fn polish_icons_use_square_physical_pixels_and_vector_edges_at_all_scales() {
        for scale in [1., 1.25, 1.5, 1.75, 2., 2.25, 3., 4.] {
            for d in [13., 15., 16., 17.5, 18., 20., 21., 38., 96.] {
                let r = bounds(pos2(101.23, 452.71), d, scale);
                assert!((r.width() - r.height()).abs() < 0.001);
                assert!((r.width() * scale - (d * scale).round()).abs() < 0.001);
                let lines = mesh(find("Minus").unwrap(), r, scale, Color32::WHITE);
                for edge in lines.vertices.chunks_exact(2) {
                    let px = edge[0].pos.distance(edge[1].pos) * scale;
                    assert!((0.89..1.1).contains(&px), "edge={px} scale={scale} d={d}");
                    assert_eq!(edge[1].color, Color32::TRANSPARENT);
                }
            }
        }
    }

    #[test]
    fn every_packaged_symbol_including_the_avatar_has_complete_untextured_geometry() {
        let mut names: Vec<_> = include_str!("../../assets/icons.txt").lines().collect();
        names.push("LumaMark");
        assert_eq!(names.len(), ICONS.len());
        for name in names {
            let item = find(name).unwrap();
            let n = item.points.len();
            assert!(
                n >= 3 && item.rings.iter().all(|&count| count >= 3),
                "{name}"
            );
            assert_eq!(item.rings.iter().map(|&i| i as usize).sum::<usize>(), n);
            let shape = mesh(item, bounds(Pos2::ZERO, 16., 1.5), 1.5, Color32::WHITE);
            assert!(shape.is_valid(), "{name}");
            assert!(
                shape
                    .vertices
                    .iter()
                    .all(|v| v.uv == WHITE_UV && v.pos.is_finite())
            );
            assert_eq!(shape.indices.len(), item.triangles.len() + n * 6);
            assert_eq!(shape.indices.len() % 3, 0);
        }
    }

    #[test]
    fn fill_variants_keep_their_centres_and_hollow_icons_keep_their_holes() {
        fn contains(name: &str, p: Pos2) -> bool {
            let icon = find(name).unwrap();
            let mesh = mesh(icon, bounds(pos2(12., 12.), 24., 1.), 1., Color32::WHITE);
            mesh.indices.chunks_exact(3).any(|triangle| {
                let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[triangle[i] as usize].pos);
                let edges = [(a, b), (b, c), (c, a)].map(|(a, b)| (b - a).rot90().dot(p - a));
                edges.iter().all(|&dot| dot >= 0.) || edges.iter().all(|&dot| dot <= 0.)
            })
        }
        for name in ["Heart", "Play", "Square", "Pause"] {
            let p = pos2(if name == "Pause" { 7. } else { 12. }, 12.);
            assert!(!contains(name, p), "{name}");
            assert!(contains(&format!("{name}Fill"), p), "{name}Fill");
        }
        assert!(!contains("PauseFill", pos2(12., 12.)));
        assert!(!contains("Search", pos2(11., 11.)));
        assert!(contains("LumaMark", pos2(12., 12.)));
    }
}
