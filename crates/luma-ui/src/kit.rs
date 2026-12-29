//! Shared paint and interaction primitives. Geometry is specified in logical
//! points so native Windows scaling applies to text, focus and hit regions alike.
use eframe::egui::{
    self,
    epaint::{Mesh, Vertex, WHITE_UV},
    *,
};
use eframe::emath::GuiRounding;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

pub const WHITE: Color32 = Color32::from_gray(247);
pub const MUTED: Color32 = Color32::from_gray(188);
pub const QUIET: Color32 = Color32::from_gray(163);
pub const INK: Color32 = Color32::from_gray(22);
pub const PANEL: f32 = 21.0;
pub const DOCK_RADIUS: f32 = 25.0;
pub fn white(a: u8) -> Color32 {
    Color32::from_white_alpha(a)
}
pub fn black(a: u8) -> Color32 {
    Color32::from_black_alpha(a)
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w.max(0.), h.max(0.)))
}
pub fn center(at: Pos2, w: f32, h: f32) -> Rect {
    Rect::from_center_size(at, vec2(w, h))
}
pub fn gray(light: u8, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(light, light, light, alpha)
}

thread_local! {
    static ENGLISH:Cell<bool>=const{Cell::new(false)};
    static ANIMATE:Cell<bool>=const{Cell::new(true)};
    static SOLID:Cell<bool>=const{Cell::new(false)};
    static ART:RefCell<Option<Atlas>>=const{RefCell::new(None)};
}
pub fn appearance(english: bool, motion: bool, solid: bool) {
    ENGLISH.set(english);
    ANIMATE.set(motion);
    SOLID.set(solid);
}
pub fn tr(s: &str) -> &str {
    crate::localization::label(s, ENGLISH.get())
}
pub fn tr_status(s: &str) -> std::borrow::Cow<'_, str> {
    crate::localization::status(s, ENGLISH.get())
}
pub fn english() -> bool {
    ENGLISH.get()
}
pub fn solid() -> bool {
    SOLID.get()
}
pub fn motion() -> bool {
    ANIMATE.get()
}

struct Atlas {
    textures: [Option<TextureHandle>; 4],
    cells: HashMap<&'static str, Rect>,
}
fn image_data(raw: &[u8]) -> ColorImage {
    let image = image::load_from_memory(raw)
        .expect("packaged PNG")
        .to_rgba8();
    ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}
const ICONS: [(u32, &[u8]); 4] = [
    (16, include_bytes!("../assets/icons-16.png")),
    (24, include_bytes!("../assets/icons-24.png")),
    (36, include_bytes!("../assets/icons-36.png")),
    (64, include_bytes!("../assets/icons-64.png")),
];

fn load_icons() -> Atlas {
    let text = include_str!("../assets/icons.txt");
    let rows = text.lines().count().div_ceil(12) as f32;
    Atlas {
        textures: Default::default(),
        cells: text
            .lines()
            .enumerate()
            .map(|(i, name)| {
                (
                    name,
                    rect(
                        (i % 12) as f32 / 12.,
                        (i / 12) as f32 / rows,
                        1. / 12.,
                        1. / rows,
                    ),
                )
            })
            .collect(),
    }
}
// Rounding opposite edges independently can distort a circle by one pixel
// when the window moves between monitors with different DPI settings.
fn icon_bounds(at: Pos2, d: f32, scale: f32) -> (Rect, usize) {
    let px = (d * scale).round().max(1.);
    let side = px / scale;
    let min = center(at, side, side).min.round_to_pixels(scale);
    let slot = ICONS
        .iter()
        .position(|(size, _)| *size as f32 >= px)
        .unwrap_or(ICONS.len() - 1);
    (Rect::from_min_size(min, Vec2::splat(side)), slot)
}

pub fn icon(p: &Painter, name: &str, at: Pos2, d: f32, color: Color32) {
    if name.is_empty() || d <= 0. || !p.clip_rect().intersects(center(at, d, d)) {
        return;
    }
    ART.with_borrow_mut(|atlas| {
        let atlas = atlas.get_or_insert_with(load_icons);
        let (dest, slot) = icon_bounds(at, d, p.pixels_per_point());
        let texture = atlas.textures[slot].get_or_insert_with(|| {
            let (size, raw) = ICONS[slot];
            p.ctx().load_texture(
                format!("Lucide {size}"),
                image_data(raw),
                TextureOptions::LINEAR,
            )
        });
        let uv = atlas.cells.get(name).unwrap_or(&atlas.cells["Music"]);
        p.image(texture.id(), dest, *uv, color);
    });
}

pub fn font(size: f32, bold: bool) -> FontId {
    let family = if bold {
        FontFamily::Name("strong".into())
    } else {
        FontFamily::Proportional
    };
    FontId::new(size, family)
}
pub fn configure(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let dir = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join("Fonts");
    let mut strong = fonts.families[&FontFamily::Proportional].clone();
    for (name, file) in [("Segoe", "segoeui.ttf"), ("Bold", "seguisb.ttf")] {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            let mut font = FontData::from_owned(bytes);
            font.tweak.scale = 1.09;
            fonts
                .font_data
                .insert(name.into(), std::sync::Arc::new(font));
            if name == "Segoe" {
                fonts
                    .families
                    .get_mut(&FontFamily::Proportional)
                    .unwrap()
                    .insert(0, name.into());
            } else {
                strong.insert(0, name.into());
            }
        }
    }
    fonts
        .families
        .insert(FontFamily::Name("strong".into()), strong);
    ctx.set_fonts(fonts);
    ART.with_borrow_mut(|v| *v = Some(load_icons()));
    let mut style = (*ctx.style()).clone();
    style.visuals = Visuals::dark();
    let visuals = &mut style.visuals;
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = Color32::from_gray(27);
    visuals.extreme_bg_color = black(66);
    visuals.faint_bg_color = white(10);
    visuals.override_text_color = Some(WHITE);
    visuals.hyperlink_color = WHITE;
    visuals.selection.bg_fill = Color32::from_gray(86);
    visuals.selection.stroke = Stroke::new(1.0_f32, WHITE);
    visuals.window_corner_radius = CornerRadius::same(18);
    visuals.menu_corner_radius = CornerRadius::same(14);
    visuals.window_stroke = Stroke::new(1.0_f32, white(38));
    visuals.window_shadow = Shadow {
        offset: [0, 12],
        blur: 26,
        spread: 0,
        color: black(120),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 9],
        blur: 18,
        spread: 0,
        color: black(110),
    };
    for (states, alpha) in [
        (&mut visuals.widgets.inactive, 13),
        (&mut visuals.widgets.active, 42),
        (&mut visuals.widgets.hovered, 28),
        (&mut visuals.widgets.open, 38),
        (&mut visuals.widgets.noninteractive, 11),
    ] {
        states.corner_radius = CornerRadius::same(16);
        states.weak_bg_fill = white(alpha);
        states.bg_fill = Color32::from_gray(34 + alpha);
        states.fg_stroke = Stroke::new(1.35_f32, WHITE);
        states.bg_stroke = Stroke::new(1.0_f32, white(27));
        states.expansion = 0.;
    }
    style.text_styles.insert(TextStyle::Body, font(14., false));
    style.text_styles.insert(TextStyle::Button, font(13., true));
    style.text_styles.insert(TextStyle::Small, font(12., false));
    style
        .text_styles
        .insert(TextStyle::Heading, font(19., true));
    style.spacing.item_spacing = vec2(10., 10.);
    style.spacing.interact_size = vec2(36., 32.);
    style.spacing.button_padding = vec2(12., 6.);
    style.spacing.slider_width = 130.;
    style.spacing.scroll.bar_width = 6.;
    style.spacing.scroll.floating = true;
    style.animation_time = 0.16;
    ctx.set_style(style);
}

pub fn width(p: &Painter, s: &str, size: f32, bold: bool) -> f32 {
    p.layout_no_wrap(s.to_owned(), font(size, bold), WHITE)
        .size()
        .x
}
pub fn text(p: &Painter, at: Pos2, align: Align2, s: &str, size: f32, bold: bool, color: Color32) {
    if s.is_empty()
        || at.y + size * 2. < p.clip_rect().top()
        || at.y - size * 2. > p.clip_rect().bottom()
    {
        return;
    }
    p.text(at, align, s, font(size, bold), color);
}
pub fn line(p: &Painter, r: Rect, s: &str, size: f32, bold: bool, color: Color32) {
    if !p.clip_rect().intersects(r) || !r.is_positive() || s.is_empty() {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        s.replace(['\r', '\n'], " "),
        font(size, bold),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width());
    let galley = p.layout_job(job);
    p.galley(
        r.left_center() - vec2(0., galley.size().y * 0.5),
        galley,
        color,
    );
}
pub fn label(p: &Painter, r: Rect, s: &str, size: f32, bold: bool, color: Color32) {
    line(p, r, tr(s), size, bold, color)
}
pub fn shadow(p: &Painter, r: Rect, radius: f32, alpha: u8) {
    p.add(
        Shadow {
            color: black(alpha),
            offset: [0, 5],
            blur: 14,
            spread: 0,
        }
        .as_shape(r, radius),
    );
}

/// The perimeter carries a one-physical-pixel coverage ramp. A bare triangle
/// fan has aliased edges even when egui's standard widgets are antialiased.
pub(crate) fn gradient_mesh(
    r: Rect,
    radius: f32,
    top: Color32,
    bottom: Color32,
    scale: f32,
) -> Mesh {
    let d = radius.clamp(0., r.width().min(r.height()) * 0.5);
    let mut mesh = Mesh::default();
    let mut point = |at: Pos2, transparent: bool| {
        let t = ((at.y - r.top()) / r.height() * 0.79 + (at.x - r.left()) / r.width() * 0.21)
            .clamp(0., 1.);
        let color = if transparent {
            Color32::TRANSPARENT
        } else {
            top.lerp_to_gamma(bottom, t)
        };
        mesh.vertices.push(Vertex {
            pos: at,
            uv: WHITE_UV,
            color,
        });
    };
    if d < 0.5 {
        for p in [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
        ] {
            point(p, false);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(2, 3, 0);
        return mesh;
    }
    let half = (0.5 / scale.max(0.5)).min(d);
    let steps = ((d * scale * 3.).sqrt().ceil() as u32).clamp(5, 32);
    let n = 4 * (steps + 1);
    let inner = r.shrink(d);
    point(r.center(), false);
    for (i, c) in [
        inner.right_bottom(),
        inner.left_bottom(),
        inner.left_top(),
        inner.right_top(),
    ]
    .into_iter()
    .enumerate()
    {
        for j in 0..=steps {
            let normal =
                Vec2::angled((i as f32 + j as f32 / steps as f32) * std::f32::consts::FRAC_PI_2);
            point(c + normal * (d - half), false);
            point(c + normal * (d + half), true);
        }
    }
    for k in 0..n {
        let a = 1 + k * 2;
        let b = 1 + ((k + 1) % n) * 2;
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + 1, b);
        mesh.add_triangle(b, a + 1, b + 1);
    }
    mesh
}
pub fn gradient(p: &Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    if r.is_positive() && p.clip_rect().intersects(r) {
        p.add(gradient_mesh(
            r,
            radius,
            top,
            bottom,
            p.ctx().pixels_per_point(),
        ));
    }
}
pub(crate) fn action_radius(r: Rect) -> f32 {
    (r.height().min(r.width()) * 0.5).min(16.)
}
pub fn border(p: &Painter, r: Rect, radius: f32, color: Color32) {
    p.rect_stroke(r, radius, Stroke::new(1.0_f32, color), StrokeKind::Inside);
}
pub fn panel(p: &Painter, r: Rect, radius: f32) {
    if !p.clip_rect().intersects(r) {
        return;
    }
    shadow(p, r, radius, 38);
    if SOLID.get() {
        p.rect_filled(r, radius, Color32::from_gray(23));
    } else {
        gradient(p, r, radius, gray(44, 121), gray(10, 98));
    }
    border(p, r, radius, white(31));
    border(p, r.shrink(1.), radius - 1., white(8));
}
pub fn glass(p: &Painter, r: Rect, radius: f32, hover: f32, primary: bool) {
    if !p.clip_rect().intersects(r) {
        return;
    }
    if primary {
        shadow(p, r, radius, 60);
        let lift = (hover * 13.) as u8;
        gradient(
            p,
            r,
            radius,
            Color32::from_gray(241 + lift),
            Color32::from_gray(209 + lift),
        );
        border(p, r, radius, black(84));
        border(p, r.shrink(1.), radius - 1., white(225));
    } else {
        shadow(p, r, radius, 35);
        if SOLID.get() {
            p.rect_filled(r, radius, Color32::from_gray(34));
        }
        gradient(
            p,
            r,
            radius,
            gray(74, 108 + (hover * 60.) as u8),
            gray(18, 92),
        );
        border(p, r, radius, white(44 + (hover * 21.) as u8));
        border(p, r.shrink(1.), radius - 1., white(9));
    }
}
pub fn lens(p: &Painter, r: Rect) {
    if !r.is_positive() {
        return;
    }
    let radius = r.height() * 0.5;
    shadow(p, r, radius, 51);
    gradient(p, r, radius, white(57), white(33));
    border(p, r, radius, white(48));
    border(p, r.shrink(1.), radius - 1., white(10));
    let highlight = p.with_clip_rect(p.clip_rect().intersect(rect(
        r.left() + 6.,
        r.top(),
        r.width() * 0.54,
        8.,
    )));
    border(&highlight, r.shrink(0.25), radius, white(22));
}
/// egui's built-in bool animator requests an immediate frame at each step.
/// A floating or occluded Windows surface may present without waiting for
/// vsync. Keep hover animation paced even on those surfaces. Bound the
/// cache to controls seen recently instead of retaining every scrolled row.
#[derive(Clone, Default)]
struct Fades {
    last_cleanup: u64,
    entries: HashMap<Id, (u64, f64, f32)>,
}
impl Fades {
    fn sample(&mut self, id: Id, frame: u64, now: f64, to: f32, seconds: f32) -> f32 {
        if self.entries.len() > 384 && frame >= self.last_cleanup + 60 {
            self.entries
                .retain(|_, (seen, ..)| frame.saturating_sub(*seen) <= 60);
            self.last_cleanup = frame;
        }
        let state = self.entries.entry(id).or_insert((frame, now, to));
        if frame.saturating_sub(state.0) > 6 || seconds <= 0. {
            state.2 = to;
        } else {
            let amount = (now - state.1).clamp(0., 0.035) as f32 / seconds;
            state.2 += (to - state.2).clamp(-amount, amount);
        }
        state.0 = frame;
        state.1 = now;
        state.2
    }
}
pub fn anim(ctx: &Context, id: Id, active: bool, seconds: f32) -> f32 {
    let target = f32::from(active);
    if !motion() || seconds <= 0. {
        return target;
    }
    let frame = ctx.cumulative_frame_nr();
    let now = ctx.input(|i| i.time);
    let fraction = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Fades>(Id::new("luma-fades"))
            .sample(id, frame, now, target, seconds)
    });
    if fraction != target {
        crate::motion::repaint_in(ctx, std::time::Duration::from_millis(6));
    }
    fraction
}

pub fn hit(ui: &mut Ui, r: Rect, id: Id, name: &str, sense: Sense) -> Response {
    let response = ui.interact(r, id, sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, response.enabled(), tr(name)));
    if response.has_focus()
        && ui.input(|i| i.key_pressed(Key::Tab) || i.pointer.hover_pos().is_none())
    {
        border(ui.painter(), r.expand(1.), action_radius(r) + 1., WHITE);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn btn(ui: &mut Ui, r: Rect, id: Id, symbol: &str, name: &str, primary: bool) -> Response {
    let response = hit(ui, r, id, name, Sense::click());
    let hover = anim(ui.ctx(), id.with("hover"), response.hovered(), 0.14);
    let press = anim(
        ui.ctx(),
        id.with("press"),
        response.is_pointer_button_down_on(),
        0.08,
    );
    let p = ui.painter();
    let r = r.shrink(press * 1.1).translate(vec2(0., press * 0.6));
    let radius = action_radius(r);
    glass(p, r, radius, hover, primary);
    let color = if primary { INK } else { WHITE };
    let size = if r.height() > 38. { 15. } else { 13. };
    let space = if symbol.is_empty() { 0. } else { 22. };
    let word = tr(name);
    let w = width(p, word, size, true).min((r.width() - space - 10.).max(0.));
    let x = r.center().x - (space + w) * 0.5;
    icon(p, symbol, pos2(x + 8., r.center().y), 16., color);
    line(
        p,
        rect(x + space, r.top(), w + 1., r.height()),
        word,
        size,
        true,
        color,
    );
    response
}
pub fn tool(ui: &mut Ui, r: Rect, id: Id, symbol: &str, tip: &str, selected: bool) -> Response {
    let response = hit(ui, r, id, tip, Sense::click());
    let over = anim(ui.ctx(), id.with("hover"), response.hovered(), 0.14);
    let pressed = anim(
        ui.ctx(),
        id.with("press"),
        response.is_pointer_button_down_on(),
        0.08,
    );
    let shade = ((if selected { 24. } else { 0. }) + 22. * over + 12. * pressed) as u8;
    let p = ui.painter();
    if shade > 0 {
        p.rect_filled(r, 11., white(shade));
    }
    icon(
        p,
        symbol,
        r.center(),
        18. + over - pressed * 2.,
        if selected {
            WHITE
        } else {
            MUTED.lerp_to_gamma(WHITE, over)
        },
    );
    response.on_hover_text(tr(tip))
}

pub fn clock(seconds: f64) -> String {
    let t = seconds.max(0.).floor() as u64;
    if t < 3600 {
        format!("{}:{:02}", t / 60, t % 60)
    } else {
        format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
    }
}
pub fn message(ui: &mut Ui, content: &str) {
    raw_message(ui, tr_status(content).as_ref());
}
pub fn raw_message(ui: &mut Ui, content: &str) {
    ui.label(RichText::new(content).color(MUTED).size(13.));
}
/// Standard action in the settings flow with keyboard and UIA semantics.
pub fn action(ui: &mut Ui, name: &str) -> bool {
    let w = (width(ui.painter(), tr(name), 13., true) + 26.).min(ui.max_rect().width());
    let (id, r) = ui.allocate_space(vec2(w.max(20.), 34.));
    btn(ui, r, id, "", name, false).clicked()
}
pub fn split(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    let full = ui.available_width();
    Frame::NONE
        .fill(white(10))
        .corner_radius(14)
        .inner_margin(Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.set_width((full - 28.).max(60.));
            ui.horizontal(|ui| {
                ui.set_min_height(34.);
                ui.label(RichText::new(tr(title)).font(font(13., true)));
                ui.with_layout(Layout::right_to_left(Align::Center), body);
            });
        });
}
pub fn check(ui: &mut Ui, name: &str, value: &mut bool) -> bool {
    let mut clicked = false;
    ui.push_id(name, |ui| {
        split(ui, name, |ui| {
            let (r, response) = ui.allocate_exact_size(vec2(43., 24.), Sense::click());
            if response.clicked() {
                *value = !*value;
                clicked = true
            }
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::Checkbox, response.enabled(), *value, tr(name))
            });
            let t = anim(ui.ctx(), response.id, *value, 0.17);
            ui.painter()
                .rect_filled(r, 12., white(32 + (t * 180.) as u8));
            border(
                ui.painter(),
                r,
                12.,
                if response.has_focus() {
                    WHITE
                } else {
                    white(38)
                },
            );
            let center = pos2(r.left() + 12. + t * 19., r.center().y);
            ui.painter()
                .circle_filled(center, 9.3, WHITE.lerp_to_gamma(INK, t));
            response.on_hover_cursor(CursorIcon::PointingHand);
        })
    });
    clicked
}
#[cfg(test)]
mod fade_tests {
    use super::*;
    #[test]
    fn polish_icons_use_square_physical_pixels_and_a_matching_source() {
        let atlas = load_icons();
        for (size, raw) in ICONS {
            let image = image_data(raw);
            assert_eq!(image.width(), size as usize * 12);
            assert_eq!(
                image.height(),
                size as usize * atlas.cells.len().div_ceil(12)
            );
        }
        for scale in [1., 1.25, 1.5, 1.75, 2., 2.25, 3.] {
            for d in [15., 16., 17.5, 18., 20., 21.] {
                let (r, index) = icon_bounds(pos2(101.23, 452.71), d, scale);
                assert!((r.width() - r.height()).abs() < 0.001);
                assert!((r.width() * scale - (d * scale).round()).abs() < 0.001);
                assert!(ICONS[index].0 as f32 >= (d * scale).round());
            }
        }
        assert!(atlas.cells.contains_key("Folder") && atlas.cells.contains_key("ChevronUp"));
    }
    #[test]
    fn polish_action_edges_keep_one_physical_pixel_at_every_scale() {
        for scale in [1., 1.25, 1.5, 2., 3.] {
            for size in [vec2(34., 34.), vec2(120., 36.), vec2(1250., 88.)] {
                let r = Rect::from_min_size(pos2(7.5, 1.), size);
                let radius = if size.y == 88. {
                    DOCK_RADIUS
                } else {
                    action_radius(r)
                };
                let mesh = gradient_mesh(r, radius, WHITE, MUTED, scale);
                assert!(mesh.is_valid());
                for pair in mesh.vertices[1..].chunks_exact(2) {
                    assert!((pair[0].pos.distance(pair[1].pos) * scale - 1.).abs() < 0.001);
                    assert_eq!(pair[0].color.a(), 255);
                    assert_eq!(pair[1].color, Color32::TRANSPARENT);
                }
            }
        }
    }
    #[test]
    fn a_hover_can_reverse_and_releases_scrolled_rows() {
        let mut f = Fades::default();
        let id = Id::new("control");
        assert_eq!(f.sample(id, 0, 0., 0., 0.15), 0.);
        let hover = f.sample(id, 1, 0.03, 1., 0.15);
        assert!((0.18..0.22).contains(&hover));
        let reversed = f.sample(id, 2, 0.04, 0., 0.15);
        assert!(reversed > 0. && reversed < hover);
        assert_eq!(f.sample(id, 3, 0.075, 0., 0.15), 0.);
        for i in 0..10_000 {
            f.sample(Id::new(i), i, i as f64 / 120., 1., 0.12);
        }
        assert!(f.entries.len() <= 385);
    }
}
