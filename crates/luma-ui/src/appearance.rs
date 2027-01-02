//! Profile-local appearance, muted backgrounds and opt-in diagnostics.
//!
//! The native host sends decoded pixels on a bounded channel. Only a random
//! material marker and validated theme fields can reach the profile database.
use crate::{
    Luma,
    home::{BLOCKS, layout},
    kit::*,
    merge, num, rows,
    sound::widgets::{Scale, body, caption, heading, number},
    string,
};
use eframe::egui::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

mod material;
mod performance;
mod preferences;
mod recorder;
#[cfg(test)]
mod tests;
mod theme;
mod wizard;

pub use material::Wallpaper;

#[derive(Default)]
pub struct State {
    theme: theme::Themes,
    material: material::Material,
    performance: performance::Performance,
}

fn say<'a>(ru: &'a str, en: &'a str) -> &'a str {
    if english() { en } else { ru }
}

impl Luma {
    pub(crate) fn appearance_init(&mut self) {
        self.appearance = State::default();
        self.appearance.theme.offer = self.nav.welcome;
        self.init_performance();
        self.init_material();
    }

    pub(crate) fn appearance_tick(&mut self, ctx: &Context) {
        if !self.ready {
            return;
        }
        self.tick_performance(ctx);
        self.tick_material(ctx);
    }

    pub(crate) fn spacing_ratio(&self) -> f32 {
        match string(&self.effective_look()["density"]) {
            "compact" => 0.8,
            "relaxed" => 1.24,
            _ => 1.,
        }
    }

    pub(crate) fn effective_look(&self) -> &Value {
        self.appearance
            .theme
            .preview
            .as_ref()
            .map_or_else(|| self.settings(), |v| &v.value["look"])
    }

    pub fn tray_palette(&self) -> &str {
        match string(&self.effective_look()["silver"]) {
            palette @ ("black" | "silver") => palette,
            _ => "graphite",
        }
    }

    pub(crate) fn appearance_view(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 9.;
        self.sound_choice(
            ui,
            "language",
            say("Язык интерфейса", "Interface language"),
            &[("Русский", json!("ru")), ("English", json!("en"))],
        );
        self.preference(
            ui,
            "solid",
            say("Снизить прозрачность", "Reduce transparency"),
            false,
        );
        self.preference(
            ui,
            "motion",
            say("Анимации интерфейса", "Interface animations"),
            true,
        );
        self.preference(
            ui,
            "backgroundMotion",
            say("Движение фона", "Background motion"),
            true,
        );
        if self.nav.no_motion {
            caption(
                ui,
                say(
                    "Windows ограничивает анимации. Ваши настройки сохранены.",
                    "Windows is reducing motion. Your preferences are saved.",
                ),
            );
        } else if self.settings()["motion"] == false {
            caption(
                ui,
                say(
                    "Чтобы фон двигался, включите анимации интерфейса.",
                    "Enable interface animations to animate the background.",
                ),
            );
        }
        if self.nav.reduced_transparency {
            caption(
                ui,
                say(
                    "Windows ограничивает прозрачность. Настройки стекла сохранены.",
                    "Windows is reducing transparency. Your glass settings are saved.",
                ),
            );
        }
        self.look_controls(ui);
        self.theme_controls(ui);
        self.material_controls(ui);
        self.preference(
            ui,
            "tint",
            say("Яркость фона по обложке", "Adapt brightness to cover art"),
            true,
        );
        self.preference(
            ui,
            "artMotion",
            say("Живые обложки", "Animated artwork"),
            true,
        );
    }

    fn look_controls(&mut self, ui: &mut Ui) {
        heading(ui, say("Оформление", "Appearance"));
        self.sound_choice(
            ui,
            "silver",
            say("Оттенок", "Palette"),
            &[
                (say("Графит", "Graphite"), json!("graphite")),
                (say("Чёрный", "Black"), json!("black")),
                (say("Серебро", "Silver"), json!("silver")),
            ],
        );
        self.sound_choice(
            ui,
            "density",
            say("Плотность", "Spacing"),
            &[
                (say("Обычная", "Regular"), json!("regular")),
                (say("Компактная", "Compact"), json!("compact")),
                (say("Свободная", "Relaxed"), json!("relaxed")),
            ],
        );
        self.sound_choice(
            ui,
            "uiScale",
            say("Масштаб интерфейса", "Interface scale"),
            &[
                ("100 %", json!(100)),
                ("115 %", json!(115)),
                ("130 %", json!(130)),
                ("150 %", json!(150)),
            ],
        );
        if self.settings()["solid"] != true {
            self.optical(
                ui,
                "glass",
                say("Прозрачность стекла", "Glass transparency"),
                100.,
            );
            body(
                ui,
                "optical",
                say("Блики и матовость", "Highlights and frost"),
                |ui| {
                    self.optical(ui, "shimmer", say("Блики", "Highlights"), 50.);
                    self.optical(ui, "grain", say("Зерно", "Grain"), 0.);
                    self.optical(ui, "frost", say("Матовость", "Frost"), 50.);
                },
            );
        }
    }
    fn optical(&mut self, ui: &mut Ui, key: &str, name: &str, reset: f64) {
        let scale = Scale::new(0., 100., 1., reset, |v| format!("{} %", number(v)));
        if let Some(n) = scale.edit(ui, key, name, &self.settings()[key]) {
            self.set(key, json!(n.round() as u8));
        }
    }
}

#[test]
fn tray_palette_follows_preview_and_restores_the_saved_color_on_cancel() {
    let mut app = Luma::with_context(Context::default(), Default::default());
    app.data["settings"]["silver"] = json!("invalid");
    assert_eq!(app.tray_palette(), "graphite");
    app.data["settings"]["silver"] = json!("silver");
    let mut preview = app.theme_snapshot();
    preview["look"]["silver"] = json!("black");
    app.preview_theme(Some(preview));
    assert_eq!(app.tray_palette(), "black");
    app.appearance.theme.preview = None;
    assert_eq!(app.tray_palette(), "silver");
}
