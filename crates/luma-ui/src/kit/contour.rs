//! A single floating-point silhouette for the fill, the two glass rims and
//! textured masks. Drawing separate rounded rectangles would snap each layer
//! independently, then blend the same partially covered edge several times.
use eframe::egui::{
    Color32, Pos2, Rect, TextureId, Vec2,
    epaint::{Mesh, Vertex, WHITE_UV},
    pos2, vec2,
};

/// Number of chords per quarter. The maximum sagitta is bounded by
/// r * pi² / (32 * n²), so n² >= 8r keeps it below 0.04 physical pixels.
fn steps(radius_px: f32) -> u32 {
    ((8. * radius_px).sqrt().ceil() as u32).clamp(4, 128)
}

/// Emit each tangent point once, including on circles and capsules. Rotating
/// the same quarter at right angles keeps the four cardinal normals exact.
fn outline(inner: Rect, count: u32, mut emit: impl FnMut(Pos2, Vec2)) {
    let turns = [
        (inner.right_bottom(), inner.width()),
        (inner.left_bottom(), inner.height()),
        (inner.left_top(), inner.width()),
        (inner.right_top(), inner.height()),
    ];
    let delta = std::f32::consts::FRAC_PI_2 / count as f32;
    for (quarter, (center, side)) in turns.into_iter().enumerate() {
        let rotate = |v: Vec2| match quarter {
            0 => v,
            1 => vec2(-v.y, v.x),
            2 => -v,
            _ => vec2(v.y, -v.x),
        };
        for i in 0..count {
            emit(center, rotate(Vec2::angled(i as f32 * delta)));
        }
        if side > 0.0005 {
            emit(center, rotate(Vec2::Y));
        }
    }
}

pub(crate) fn surface_mesh(
    r: Rect,
    radius: f32,
    fill: [Color32; 2],
    rims: &[Color32],
    scale: f32,
) -> Mesh {
    let mut mesh = Mesh::default();
    if !r.is_positive() || !r.is_finite() {
        return mesh;
    }
    let d = radius.clamp(0., r.size().min_elem() * 0.5);
    let inverse = vec2(0.21 / r.width(), 0.79 / r.height());
    let color_at = |at: Pos2| {
        if fill[0] == fill[1] {
            return fill[0];
        }
        fill[0].lerp_to_gamma(fill[1], (at - r.min).dot(inverse).clamp(0., 1.))
    };
    if d == 0. {
        for at in [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
        ] {
            mesh.colored_vertex(at, color_at(at));
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(2, 3, 0);
        return mesh;
    }

    // Each transition straddles the ideal contour by half a device pixel.
    // Omit zero-width plateaus at 100% and clamp insets on miniature tiles.
    let half = (0.5 / scale.max(0.5)).min(d);
    let width = 1_f32.max(2. * half);
    let rims = &rims[..rims.len().min(2).min(((d - half) / width) as usize)];
    let mut stops = [(0., Color32::TRANSPARENT); 6];
    let mut stride = 0;
    let mut stop = |offset: f32, tint: Color32| {
        stops[stride] = (d - offset, tint);
        stride += 1;
    };
    stop(width * rims.len() as f32 + half, Color32::TRANSPARENT);
    for (i, &tint) in rims.iter().enumerate().rev() {
        if width > 2. * half {
            stop((i + 1) as f32 * width - half, tint);
        }
        stop(i as f32 * width + half, tint);
    }
    stop(-half, Color32::TRANSPARENT);

    let steps = steps((d + half) * scale);
    let max_columns = (steps + 1) as usize * 4;
    let filled = fill != [Color32::TRANSPARENT; 2];
    mesh.vertices.reserve(1 + stride * max_columns);
    mesh.indices.reserve((6 * (stride - 1) + 3) * max_columns);
    if filled {
        mesh.colored_vertex(r.center(), color_at(r.center()));
    }
    let start = mesh.vertices.len() as u32;
    outline(r.shrink(d), steps, |center, normal| {
        for (i, &(radius, tint)) in stops[..stride].iter().enumerate() {
            let at = center + normal * radius;
            let color = if i + 1 == stride {
                Color32::TRANSPARENT
            } else {
                color_at(at).blend(tint)
            };
            mesh.vertices.push(Vertex {
                pos: at,
                uv: WHITE_UV,
                color,
            });
        }
    });
    let end = mesh.vertices.len() as u32;
    for a in (start..end).step_by(stride) {
        let next = a + stride as u32;
        let b = if next == end { start } else { next };
        if filled {
            mesh.add_triangle(0, a, b);
        }
        for i in 0..stride as u32 - 1 {
            mesh.add_triangle(a + i, a + i + 1, b + i);
            mesh.add_triangle(b + i, a + i + 1, b + i + 1);
        }
    }
    mesh
}

pub(crate) fn gradient_mesh(
    r: Rect,
    radius: f32,
    top: Color32,
    bottom: Color32,
    scale: f32,
) -> Mesh {
    surface_mesh(r, radius, [top, bottom], &[], scale)
}

/// Sample the source in its original coordinates, including along the
/// feather. Rotating the label changes only UVs, keeping the outline fixed.
pub(crate) fn image_mesh(
    id: TextureId,
    r: Rect,
    radius: f32,
    tint: Color32,
    angle: f32,
    scale: f32,
) -> Mesh {
    let mut mesh = gradient_mesh(r, radius, tint, tint, scale);
    mesh.texture_id = id;
    let x = Vec2::angled(angle);
    let y = vec2(-x.y, x.x);
    for vertex in &mut mesh.vertices {
        let v = (vertex.pos - r.center()) / r.size();
        vertex.uv = pos2(0.5 + v.dot(x), 0.5 + v.dot(y));
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_mask_and_frame_share_the_same_contour_even_when_rotated() {
        let r = Rect::from_center_size(pos2(135.2, 201.56), Vec2::splat(62.));
        let id = TextureId::User(3);
        for scale in [1., 1.25, 1.5, 1.75, 2., 3., 4.] {
            for radius in [12.5, 31.] {
                let base = image_mesh(id, r, radius, Color32::WHITE, 0., scale);
                let turn = image_mesh(id, r, radius, Color32::WHITE, 0.39, scale);
                let fill = gradient_mesh(r, radius, Color32::WHITE, Color32::WHITE, scale);
                assert!(base.is_valid() && turn.is_valid());
                assert_eq!(base.texture_id, id);
                assert_eq!(turn.indices, fill.indices);
                assert_eq!(base.indices, fill.indices);
                for ((a, b), c) in base.vertices.iter().zip(&turn.vertices).zip(&fill.vertices) {
                    assert_eq!((a.pos, a.color), (c.pos, c.color));
                    assert_eq!((b.pos, b.color), (c.pos, c.color));
                    let expected = r.min + a.uv.to_vec2() * r.size();
                    assert!(expected.distance(a.pos) < 0.001);
                    assert!(
                        (a.uv.distance(pos2(0.5, 0.5)) - b.uv.distance(pos2(0.5, 0.5))).abs()
                            < 0.001
                    );
                }
            }
        }
    }

    #[test]
    fn glass_rims_and_fill_use_one_coverage_ramp_with_no_subpixel_shift() {
        let fill = [Color32::from_gray(230); 2];
        let rim = [
            Color32::from_black_alpha(84),
            Color32::from_white_alpha(225),
        ];
        for scale in [1., 1.25, 1.5, 1.75, 2., 3., 4.] {
            for press in [0., 0.25, 0.71, 1.] {
                let r = Rect::from_center_size(pos2(132.45, 98.35), vec2(171.5, 37.))
                    .shrink(press * 1.1);
                let mesh = surface_mesh(r, 16., fill, &rim, scale);
                assert!(mesh.is_valid());
                let stride = if scale > 1. { 6 } else { 4 };
                let half = 0.5 / scale;
                let ray = &mesh.vertices[1..=stride];
                assert!(ray[0].pos.x < ray[1].pos.x);
                for (i, (depth, color)) in [
                    (-half, Color32::TRANSPARENT),
                    (half, fill[0].blend(rim[0])),
                    (1. + half, fill[0].blend(rim[1])),
                    (2. + half, fill[0]),
                ]
                .into_iter()
                .enumerate()
                {
                    let index = [stride - 1, stride - 2, (stride - 2) / 2, 0][i];
                    let v = ray[index];
                    assert!((r.right() - v.pos.x - depth).abs() < 0.001);
                    assert_eq!(v.color, color);
                }
                for triangle in mesh.indices.chunks_exact(3) {
                    let [a, b, c] = [triangle[0], triangle[1], triangle[2]]
                        .map(|i| mesh.vertices[i as usize].pos);
                    let area = (b - a).rot90().dot(c - a).abs();
                    assert!(area > 0.00001);
                }
            }
        }
    }
}
