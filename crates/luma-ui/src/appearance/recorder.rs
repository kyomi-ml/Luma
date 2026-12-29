//! Only timings and whitelisted numeric counters may enter an exported report.
//! In particular we never retain text input, raw pointers or a track URI.
use super::*;

const CAPACITY: usize = 20_000;
pub(super) const PERIOD: Duration = Duration::from_secs(60);
pub(super) const ACTIONS: [&str; 7] = [
    "navigation",
    "window",
    "menu",
    "scroll",
    "keyboard",
    "seek",
    "other",
];

#[derive(Default)]
pub(super) struct Readings {
    values: Vec<f64>,
    next: usize,
}
fn rounded(v: f64) -> f64 {
    (v.max(0.) * 10.).round() / 10.
}
impl Readings {
    pub fn push(&mut self, ms: f64) {
        if !ms.is_finite() || !(0.0..=60_000.0).contains(&ms) {
            return;
        }
        if self.values.len() < CAPACITY {
            self.values.push(ms);
        } else {
            self.values[self.next] = ms;
            self.next = (self.next + 1) % CAPACITY;
        }
    }
    pub fn snapshot(&mut self) -> Value {
        self.values.sort_unstable_by(f64::total_cmp);
        let count = self.values.len();
        let at = |p: usize| {
            (count * p)
                .div_ceil(100)
                .checked_sub(1)
                .map(|i| rounded(self.values[i]))
        };
        json!({"count":count,"p50":at(50),"p95":at(95),"p99":at(99),"max":at(100)})
    }
}
pub(super) fn startup(raw: &Value) -> Value {
    let mut result = json!({});
    for key in ["profile", "library", "storage", "interactive", "firstFrame"] {
        let Some(n) = raw[key]
            .as_f64()
            .filter(|v| (0.0..86_400_000.0).contains(v))
        else {
            return Value::Null;
        };
        result[key] = json!(rounded(n));
    }
    result
}
pub(super) fn memory(raw: &Value) -> Value {
    let mut result = json!({});
    // Version 1 included three WebView working sets. Keep these nullable on
    // the native path, rather than mislabeling the application's working set.
    for key in [
        "browserBytes",
        "rendererBytes",
        "gpuProcessBytes",
        "workingSetBytes",
        "privateWorkingSetBytes",
        "privateBytes",
        "peakWorkingSetBytes",
        "textureBytes",
        "backgroundBytes",
    ] {
        result[key] = json!(raw[key].as_u64().filter(|n| *n <= 9_007_199_254_740_991));
    }
    result
}

pub(super) struct Recorder {
    pub started: Instant,
    before: Value,
    reference: Value,
    frames: Readings,
    input: Readings,
    worst: [f64; 7],
    prev: Option<Instant>,
    recent: usize,
    until: Instant,
    last_frame: Option<u64>,
}
impl Recorder {
    pub fn new(started: Instant, covers: Value, reference: &Value) -> Self {
        Self {
            started,
            before: covers,
            reference: startup(reference),
            frames: Readings::default(),
            input: Readings::default(),
            worst: [0.; 7],
            prev: None,
            recent: 6,
            until: started,
            last_frame: None,
        }
    }
    pub fn input(&mut self, ms: f64) {
        self.input.push(ms);
    }
    pub fn suspend(&mut self) {
        self.prev = None;
        self.until = self.started;
    }

    /// The frame preceding an input was already in flight. Attribute the
    /// following second to the newest action. A layout re-pass isn't a frame.
    pub fn frame(&mut self, now: Instant, frame: u64, action: Option<&str>) {
        if self.last_frame == Some(frame) {
            return;
        }
        self.last_frame = Some(frame);
        if let Some(prev) = self.prev.filter(|v| now > *v) {
            let interval = (now - prev).as_secs_f64() * 1000.;
            self.frames.push(interval);
            let slot = if prev < self.until { self.recent } else { 6 };
            self.worst[slot] = self.worst[slot].max(interval);
        }
        self.prev = Some(now);
        if let Some(kind) = action {
            self.recent = ACTIONS.iter().position(|k| *k == kind).unwrap_or(6);
            self.until = now + Duration::from_secs(1);
        }
    }
    pub fn finish(mut self, now: Instant, current: &Value, start: &Value) -> Value {
        let mut worst = json!({});
        for (kind, ms) in ACTIONS.into_iter().zip(self.worst) {
            if ms > 0. {
                worst[kind] = json!(rounded(ms));
            }
        }
        let mut covers = json!({});
        for key in [
            "retainedCount",
            "retainedBytes",
            "limitBytes",
            "pending",
            "cancellations",
            "evictions",
            "failures",
        ] {
            let before = if matches!(key, "cancellations" | "evictions" | "failures") {
                self.before[key].as_u64().unwrap_or(0)
            } else {
                0
            };
            covers[key] = json!(current[key].as_u64().map(|n| n.saturating_sub(before)));
        }
        json!({"version":1,"durationMs":now.saturating_duration_since(self.started).as_millis(),
            "framesMs":self.frames.snapshot(),"inputMs":self.input.snapshot(),"worstMs":worst,
            "covers":covers,"startupMs":startup(start),"referenceMs":self.reference,"memory":memory(&Value::Null)})
    }
}
pub(super) fn kind(ctx: &Context, menu: bool) -> Option<&'static str> {
    let screen = ctx.content_rect();
    ctx.input(|i| {
        i.events.iter().rev().find_map(|event| match event {
            Event::MouseWheel { .. } => Some("scroll"),
            Event::Key { pressed: true, .. } => Some("keyboard"),
            Event::PointerButton {
                pressed: true, pos, ..
            } => Some(if menu {
                "menu"
            } else if pos.y < 62. {
                "window"
            } else if pos.y > screen.bottom() - 100. {
                "seek"
            } else if pos.x < 247. {
                "navigation"
            } else {
                "other"
            }),
            _ => None,
        })
    })
}
pub(super) fn reason(settings: &Value, hint: &Value, preview: bool) -> &'static str {
    if settings["eco"] == true {
        "manual"
    } else if settings["fullscreenSaver"] == true && hint["fullscreen"] == true {
        "fullscreen"
    } else if settings["batterySaver"] == true && hint["battery"] == true {
        "battery"
    } else if preview {
        "preview"
    } else {
        ""
    }
}
