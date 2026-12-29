//! Exercise the real rail hit targets inside the isolated eframe viewport.
//! No cursor movement or messages on the user's Windows desktop.
use super::{Duration, Instant, Luma, directory, egui};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Sweep {
    group: u8,
    phase: u8,
    start: Option<Instant>,
    entered: Option<Instant>,
    settled: Option<Instant>,
    events: Vec<egui::Event>,
    samples: Vec<Value>,
    offer: Option<Instant>,
    dismiss_sent: bool,
}
impl Sweep {
    pub fn enabled() -> Option<Self> {
        (std::env::var("LUMA_QA_MOTION").as_deref() == Ok("1")).then(Self::default)
    }
    pub fn input(&mut self, raw: &mut egui::RawInput) {
        raw.events.append(&mut self.events);
    }
    fn send(&mut self, app: &Luma, index: f32, pressed: Option<bool>) {
        let pos = app.test_tab_point(index);
        self.events.push(egui::Event::PointerMoved(pos));
        if let Some(pressed) = pressed {
            self.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
    }
    pub fn tick(&mut self, app: &mut Luma, ctx: &egui::Context) -> bool {
        let now = Instant::now();
        if self.group == 0 && self.phase == 0 && app.test_dialog() == "legacy" {
            self.start = None;
            self.entered = None;
            let shown = *self.offer.get_or_insert(now);
            if now.duration_since(shown) > Duration::from_secs(6) {
                panic!("The migration dialog did not dismiss");
            }
            // The import offer is modal. Dismiss it with the same keyboard
            // path as a user and wait for confirmation of the SQLite write.
            if now.duration_since(shown) >= Duration::from_millis(220) && !self.dismiss_sent {
                self.dismiss_sent = true;
                for pressed in [true, false] {
                    self.events.push(egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: Some(egui::Key::Escape),
                        pressed,
                        repeat: false,
                        modifiers: Default::default(),
                    });
                }
            }
            luma_ui::repaint_in(ctx, Duration::from_millis(25));
            return true;
        }
        if self.start.is_none() && !app.test_dialog().is_empty() {
            panic!("Unexpected startup overlay: {}", app.test_dialog());
        }
        let start = *self.start.get_or_insert(now);
        let here = *self.entered.get_or_insert(now);
        let elapsed = now.duration_since(here).as_millis();
        let (selected, pos, drag, moving, enabled) = app.test_lens();
        if self.samples.len() < 12000 {
            self.samples.push(json!([
                self.group,
                self.phase,
                now.duration_since(start).as_secs_f64() * 1000.,
                selected,
                pos,
                drag,
                moving,
                enabled
            ]));
        }
        let far = if self.group == 0 { 4. } else { 7. };
        let end = if self.group == 0 { 3. } else { 5. };
        // A software adapter can be several frames behind the input. Wait
        // for the first settled frame, then keep checking for a full second.
        // A subsequent jump remains observable and must fail the assertion.
        let expected = match self.phase {
            6 => Some(2.),
            20 => Some(end),
            _ => None,
        };
        let observed = if let Some(row) = expected {
            assert!(
                elapsed < 10_000,
                "Navigation did not settle on row {row} (saw {selected:?} at {pos})"
            );
            if !moving && !drag && selected == Some(row as usize) && (pos - row).abs() < 0.003 {
                self.settled.get_or_insert(now);
            }
            self.settled
                .is_some_and(|t| now.duration_since(t) >= Duration::from_millis(1150))
        } else {
            false
        };
        let advance = match self.phase {
            0 if elapsed >= 560 => {
                self.send(app, far, None);
                true
            }
            1 => {
                self.send(app, far, Some(true));
                true
            }
            2 => {
                self.send(app, far, Some(false));
                true
            }
            3 if elapsed >= 115 => {
                self.send(app, 2., None);
                true
            }
            4 => {
                self.send(app, 2., Some(true));
                true
            }
            5 => {
                self.send(app, 2., Some(false));
                true
            }
            6 if observed => {
                self.send(app, 2., Some(true));
                true
            }
            7..=18 if elapsed >= 16 => {
                let t = (self.phase - 6) as f32 / 12.;
                self.send(
                    app,
                    if t <= 0.5 {
                        2. + (far - 2.) * t * 2.
                    } else {
                        far - (far - end) * (t - 0.5) * 2.
                    },
                    None,
                );
                true
            }
            19 if elapsed >= 80 => {
                self.send(app, end, Some(false));
                true
            }
            20 if observed => {
                self.events.push(egui::Event::PointerGone);
                true
            }
            21 => {
                self.group += 1;
                self.phase = 0;
                self.entered = None;
                if self.group > 1 {
                    let bytes = serde_json::to_vec(&self.samples).unwrap();
                    std::fs::write(directory().join("motion.json"), bytes).unwrap();
                    app.navigate("home");
                    return false;
                }
                app.navigate("settings");
                false
            }
            _ => false,
        };
        if advance {
            self.phase += 1;
            self.entered = Some(now);
            self.settled = None;
        }
        luma_ui::repaint_in(ctx, Duration::from_millis(6));
        true
    }
}
