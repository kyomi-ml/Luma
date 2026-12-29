//! An expanding lens for both short and virtualized selectors. The underlying
//! layout never scales, so glyphs stay sharp and keyboard focus stays put.
use super::*;
use eframe::egui::layers::ShapeIdx;

fn surface(from: Rect, to: Rect, t: f32) -> Rect {
    if t <= 0. {
        return from;
    }
    if t >= 1. {
        return to;
    }
    let ease = 1. - (1. - t).powi(3);
    let lift = t * t * (3. - 2. * t);
    let mut r = Rect::from_min_max(from.min.lerp(to.min, ease), from.max.lerp(to.max, ease));
    // The edge nearest the button releases last, in either opening direction.
    let height = lerp(from.height()..=to.height(), ease);
    if to.center().y < from.center().y {
        r.max.y = lerp(from.bottom()..=to.bottom(), lift);
        r.min.y = r.max.y - height;
    } else {
        r.min.y = lerp(from.top()..=to.top(), lift);
        r.max.y = r.min.y + height;
    }
    let flare = 2.5 * (std::f32::consts::PI * lift).sin();
    r.expand2(vec2(flare, 0.))
}

pub(super) fn arrow(p: &Painter, c: Pos2, amount: f32) {
    let a = std::f32::consts::PI * amount * amount * (3. - 2. * amount);
    let x = Vec2::angled(a);
    let y = vec2(-x.y, x.x) * 1.75;
    p.add(Shape::line(
        vec![c - x * 3.5 - y, c + y, c + x * 3.5 - y],
        Stroke::new(1.45_f32, MUTED),
    ));
}

pub(super) fn revealed(ctx: &Context, id: Id, from: Rect, t: f32) -> Rect {
    if t >= 1. {
        return ctx.content_rect();
    }
    ctx.data(|d| d.get_temp::<Rect>(id.with("bounds")))
        .map(|to| surface(from, to, t).shrink(6.))
        .unwrap_or(Rect::NOTHING)
}

// Keep a single list of visible draw commands, never a second interactive
// popup. This lets text follow the closing lens after Escape or a selection.
#[derive(Clone)]
struct Rows {
    id: Id,
    shapes: std::sync::Arc<[epaint::ClippedShape]>,
}

pub(super) fn paint(
    ctx: &Context,
    id: Id,
    from: Rect,
    t: f32,
    shown: Option<InnerResponse<Option<ShapeIdx>>>,
) {
    let key = id.with("bounds");
    let rows = Id::new("closing-menu");
    let (to, layer, idx) = if let Some(window) = shown {
        let Some(idx) = window.inner else {
            return;
        };
        let rect = window.response.rect;
        let layer = window.response.layer_id;
        if motion()
            && (t < 1. || ctx.input(|i| !i.events.is_empty()) || !Popup::is_id_open(ctx, id))
            && let Some(shapes) = ctx.graphics(|g| {
                g.get(layer).map(|list| {
                    list.all_entries()
                        .skip(idx.0 + 1)
                        .cloned()
                        .collect::<std::sync::Arc<[_]>>()
                })
            })
        {
            ctx.data_mut(|d| d.insert_temp(rows, Rows { id, shapes }));
        }
        ctx.data_mut(|d| d.insert_temp(key, rect));
        (rect, window.response.layer_id, Some(idx))
    } else {
        if t <= 0. || Popup::is_any_open(ctx) {
            return;
        }
        let Some(to) = ctx.data(|d| d.get_temp::<Rect>(key)) else {
            return;
        };
        (to, LayerId::new(Order::Foreground, id), None)
    };
    let r = surface(from, to, t);
    let radius = (r.height() * 0.5).min(20.);
    let p = ctx.layer_painter(layer);
    let gleam = (t * (1. - t) * 4. * 36.) as u8;
    let (top, bottom) = if solid() {
        (Color32::from_gray(46), Color32::from_gray(22))
    } else {
        crate::scene::present_menu(ctx, r);
        (gray(51 + gleam / 3, 218), gray(14, 236))
    };
    let surface = Shape::Vec(vec![
        Shadow {
            offset: [0, 7],
            blur: 23,
            spread: 0,
            color: black(114),
        }
        .as_shape(r, radius)
        .into(),
        Shape::mesh(gradient_mesh(
            r,
            radius,
            top,
            bottom,
            ctx.pixels_per_point(),
        )),
        Shape::rect_stroke(
            r,
            radius,
            Stroke::new(1.0_f32, white(61 + gleam)),
            StrokeKind::Inside,
        ),
        Shape::rect_stroke(
            r.shrink(1.),
            radius - 1.,
            Stroke::new(1.0_f32, white(12 + gleam / 3)),
            StrokeKind::Inside,
        ),
    ]);
    if let Some(idx) = idx {
        p.set(idx, surface);
        if t < 1. {
            // Clip only this popup's list, leaving tooltips in their own layer.
            let clip = r.shrink(6.);
            ctx.graphics_mut(|g| {
                let items = g.entry(layer);
                for i in idx.0 + 1..items.next_idx().0 {
                    items.mutate_shape(ShapeIdx(i), |s| s.clip_rect = s.clip_rect.intersect(clip));
                }
            });
        }
    } else {
        let mut p = p;
        p.set_opacity((t * 3.).min(1.));
        p.add(surface);
        if let Some(items) = ctx.data(|d| d.get_temp::<Rows>(rows))
            && items.id == id
        {
            p.set_opacity((t * 1.6).min(1.));
            for item in items.shapes.iter() {
                p.with_clip_rect(item.clip_rect.intersect(r.shrink(6.)))
                    .add(item.shape.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn polish_liquid_expands_in_both_directions_and_settles() {
        let trigger = rect(140., 305., 160., 36.);
        for target in [rect(30., 346., 270., 248.), rect(30., 52., 270., 248.)] {
            let mut last = trigger;
            for step in 0..=120 {
                let t = step as f32 / 120.;
                let r = surface(trigger, target, t);
                assert!(r.is_finite() && r.is_positive());
                assert!(r.height() + 0.001 >= last.height());
                if step == 0 {
                    assert_eq!(r, trigger);
                }
                last = r;
            }
            assert_eq!(last, target);
            assert_eq!(surface(trigger, target, 2.), target);
        }
    }
}
