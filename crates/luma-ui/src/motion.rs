use eframe::egui::{Pos2, Rect, Vec2, vec2};
use std::time::{Duration, Instant};

/// Request a frame after a wall-clock interval, including short transitions.
/// egui subtracts predicted_dt (usually 16.67 ms) from the supplied duration.
/// A 16 ms interval would otherwise turn into a tight repaint loop on systems
/// where swapchain presentation does not block, e.g. a covered window.
#[track_caller]
pub fn repaint_in(ctx: &eframe::egui::Context, delay: Duration) {
    let anticipated =
        ctx.input(|i| Duration::try_from_secs_f32(i.predicted_dt).unwrap_or_default());
    ctx.request_repaint_after(delay.saturating_add(anticipated));
}

/// Exact response of a damped spring, independent of frame rate. Keep
/// position *and* velocity on interruption. Never restart at the old tab.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spring {
    pub x: f32,
    v: f32,
    ready: bool,
}
impl Spring {
    pub fn reset(&mut self, x: f32) {
        *self = Self {
            x,
            v: 0.,
            ready: true,
        }
    }
    pub fn update(&mut self, to: f32, dt: f32, speed: f32, motion: bool) -> f32 {
        if !self.ready || !motion || dt > 0.4 {
            self.reset(to);
            return to;
        }
        let k = (self.x - to) * speed + self.v;
        let decay = (-speed * dt).exp();
        self.x = to + ((self.x - to) + k * dt) * decay;
        self.v = (self.v - speed * k * dt) * decay;
        if (to - self.x).abs() < 0.015 && self.v.abs() < 0.08 {
            self.reset(to);
        }
        self.x
    }
    pub fn active(&self) -> bool {
        self.v.abs() > 0.
    }
}
#[derive(Default)]
pub struct Navigation {
    y: Spring,
    scale: Spring,
    pub group: Option<bool>,
    pub dragging: bool,
    pub drag: Option<(f32, usize)>,
}
impl Navigation {
    #[cfg(feature = "qa")]
    pub fn center_y(&self) -> f32 {
        self.y.x
    }
    pub fn position(&mut self, target: Rect, prefs: bool, dt: f32, motion: bool) -> Rect {
        if !target.is_positive() {
            self.group = None;
            self.dragging = false;
            self.drag = None;
            return Rect::NOTHING;
        }
        let y = target.center().y;
        if self.group != Some(prefs) {
            self.group = Some(prefs);
            self.y.reset(y);
            self.scale.reset(0.);
        }
        let current = if self.dragging {
            self.y.reset(y);
            y
        } else {
            self.y.update(y, dt, 27., motion)
        };
        let speed = (self.y.v.abs() / 1420.).min(1.0);
        let stretch = self
            .scale
            .update(if self.dragging { 0.87 } else { speed }, dt, 36., motion);
        Rect::from_center_size(
            Pos2::new(target.center().x, current),
            target.size() + vec2(-7. * stretch, 12. * stretch),
        )
    }
    pub fn active(&self) -> bool {
        self.group.is_some() && (self.y.active() || self.scale.active() || self.dragging)
    }
}

pub struct Motion {
    pub nav: Navigation,
    pub time: f32,
    pub ribbon: f32,
    pub seek: f32,
    pub vinyl: f32,
    pub cursor: Vec2,
    pub bass: f32,
    pub presence: f32,
    pub dt: f32,
    pub transition: f32,
    enabled: bool,
    page_from: f32,
    pub dir: f32,
    last: Instant,
    pub last_input: Instant,
    speed: f32,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            nav: Default::default(),
            time: 0.,
            ribbon: 0.,
            seek: 0.,
            vinyl: 0.,
            cursor: vec2(0.4, 0.4),
            bass: 0.,
            presence: 0.75,
            dt: 0.,
            transition: 1.,
            enabled: true,
            dir: 1.,
            page_from: 1.,
            last: Instant::now(),
            last_input: Instant::now(),
            speed: 0.18,
        }
    }
}
impl Motion {
    pub fn change_page(&mut self, direction: f32) {
        self.page_from = (1. - self.transition) * self.dir;
        // Navigation can run between tick() and painting the body in the same frame.
        self.transition = if self.enabled { 0. } else { 1. };
        self.dir = direction;
        self.last_input = Instant::now();
    }
    pub fn offset(&self) -> f32 {
        let t = self.transition;
        (self.dir + self.page_from * 0.25).clamp(-1., 1.) * 16. * (1. - t).powi(3)
    }
    pub fn tick(&mut self, input: MotionInput) {
        self.enabled = input.enabled;
        let now = Instant::now();
        self.dt = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        if input.active {
            self.last_input = now
        }
        let dt = self.dt.min(0.08);
        self.transition = if input.enabled {
            (self.transition + self.dt / 0.255).min(1.)
        } else {
            1.
        };
        if !input.enabled {
            return;
        }
        if input.fabric {
            if let Some(target) = input.pointer {
                self.cursor += (target - self.cursor) * (1. - (-dt * 6.8).exp());
            }
            self.time += dt;
        }
        self.bass += (input.level - self.bass) * (1. - (-dt * 8.).exp());
        self.speed +=
            ((if input.playing { 0.52 } else { 0.18 }) - self.speed) * (1. - (-dt * 4.).exp());
        self.ribbon += (self.speed + 0.19 * self.bass) * dt;
        if input.playing {
            self.seek = (self.seek + dt / 1.65).fract();
            self.vinyl = (self.vinyl + dt / 1.8).fract();
        }
    }
    /// Interactive motion has its own cadence. After the last gesture the
    /// moving cloth and progress wave are the only continuous animations.
    pub fn delay(
        &self,
        eco: bool,
        playing: bool,
        animate: bool,
        focused: bool,
    ) -> Option<Duration> {
        let idle = self.last_input.elapsed();
        if self.nav.active() || self.transition < 1. {
            return Some(Duration::from_millis(6));
        }
        if !animate {
            return None;
        }
        if idle < Duration::from_millis(350) {
            return Some(Duration::from_millis(6));
        }
        let interval = match (eco, playing, focused) {
            (true, false, _) if idle >= Duration::from_secs(4) => return None,
            (true, false, _) => 74,
            (true, true, _) => 48,
            (false, true, true) => 24,
            (false, true, false) => 36,
            (false, false, true) => 44,
            (false, false, false) => 66,
        };
        Some(Duration::from_millis(interval))
    }
}

pub struct MotionInput {
    pub active: bool,
    pub playing: bool,
    pub enabled: bool,
    pub fabric: bool,
    pub pointer: Option<Vec2>,
    pub level: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_short_transition_must_yield_between_frames() {
        use eframe::egui::{Context, RawInput, ViewportId};
        let ctx = Context::default();
        for hz in [30., 60., 120., 165.] {
            for delay in [1, 6, 12, 16, 125] {
                let expected = Duration::from_millis(delay);
                // Discard the mandatory initial layout passes.
                for _ in 0..3 {
                    let _ = ctx.run(RawInput::default(), |_| {});
                }
                let input = RawInput {
                    predicted_dt: 1. / hz,
                    ..Default::default()
                };
                let out = ctx.run(input, |ctx| repaint_in(ctx, expected));
                assert_eq!(
                    out.viewport_output[&ViewportId::ROOT].repaint_delay,
                    expected
                );
            }
        }
    }
    #[test]
    fn settled_surfaces_yield_to_input_and_stop_when_disabled() {
        let mut m = Motion {
            last_input: Instant::now() - Duration::from_secs(5),
            ..Default::default()
        };
        assert_eq!(m.delay(false, false, false, true), None);
        assert_eq!(m.delay(true, false, true, true), None);
        let pause = m.delay(false, false, true, true).unwrap();
        let wave = m.delay(false, true, true, true).unwrap();
        assert!(pause >= Duration::from_millis(40) && wave >= Duration::from_millis(20));
        assert!(m.delay(false, true, true, false).unwrap() > wave);
        assert!(m.delay(false, false, true, false).unwrap() > pause);
        m.change_page(1.);
        assert_eq!(
            m.delay(true, false, true, false),
            Some(Duration::from_millis(6))
        );
    }
    #[test]
    fn leaving_a_moving_lens_does_not_schedule_forever() {
        let mut n = Navigation::default();
        let start = Rect::from_min_size(Pos2::ZERO, vec2(120., 32.));
        n.position(start, false, 0.01, true);
        n.position(start.translate(vec2(0., 280.)), false, 0.01, true);
        assert!(n.active());
        n.position(Rect::NOTHING, false, 0.01, true);
        assert!(!n.active());
    }
    #[test]
    fn continuity_reversal_and_one_second_at_rest() {
        for hz in [30., 60., 120., 144.] {
            let mut s = Spring::default();
            let dt = 1. / hz;
            s.reset(90.);
            for _ in 0..(hz * 0.09) as usize {
                s.update(310., dt, 27., true);
            }
            let last = s.x;
            let reverse = s.update(133., dt, 27., true);
            assert!((last - reverse).abs() < 38.);
            for _ in 0..hz as usize {
                s.update(133., dt, 27., true);
            }
            for _ in 0..hz as usize {
                assert_eq!(s.update(133., dt, 27., true), 133.);
            }
            assert_eq!(s.update(422., dt, 27., false), 422.);
            assert!(!s.active());
        }
    }
}
