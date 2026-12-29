//! Native settings pages for Luma's shared playback engine.
use crate::{Luma, id_of, kit::*, merge, num, rows, string};
use eframe::egui::*;
use serde_json::{Value, json};

mod apo;
mod compare;
mod graphic;
mod liquid;
mod options;
mod output;
mod parametric;
mod profiles;
pub(crate) use profiles::portable_eq;
pub(crate) use state::neutral as neutral_eq;
mod room;
mod state;
#[cfg(test)]
mod tests;
mod vinyl;
pub(crate) mod widgets;
use widgets::*;

fn say<'a>(ru: &'a str, en: &'a str) -> &'a str {
    if english() { en } else { ru }
}

impl Luma {
    pub(crate) fn preload_enabled(&self) -> bool {
        let s = self.settings();
        !self.player.at_end
            && !self.player.private
            && s["privateMode"] != true
            && (s["gapless"] != false
                || s["adaptiveTransition"] == true
                || self.data["shuffle"] == true
                || num(&s["fade"], 0.) > 0.)
    }

    /// The decoder knows the actual trimmed endpoint and live playback speed.
    /// Keep a head start of 12 wall-clock seconds before a possible overlap.
    pub(crate) fn preload_due(&self) -> bool {
        if !self.preload_enabled() {
            return false;
        }
        let s = self.settings();
        let d = &self.player.details;
        let live = d["serial"] == self.player.serial;
        let end = if live {
            num(&d["playback_end"], self.player.duration)
        } else {
            self.player.duration
        };
        let speed = if live {
            num(&d["rate_factor"], 1.).clamp(0.5, 2.)
        } else {
            luma_discovery::play_rate(s)
        };
        let overlap = if s["adaptiveTransition"] == true {
            8.
        } else {
            num(&s["fade"], 0.).clamp(0., 8.)
        };
        end > 0. && (end - self.player.elapsed) / speed <= 12. + overlap
    }

    /// playTrack retires the previous source immediately. Carry the absolute
    /// sleep deadline across this handoff rather than starting a fresh timer.
    pub(crate) fn restore_sleep(&mut self) {
        if self.player.at_end {
            self.fire("sleep", json!(["track"]));
        } else if let Some(deadline) = self.player.sleep {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                self.expire_pending_sleep();
            } else {
                self.fire("sleep", json!([left.as_secs_f64().clamp(0.1, 86400.)]));
            }
        }
    }

    fn expire_pending_sleep(&mut self) {
        self.player.sleep = None;
        self.player.at_end = false;
        self.control("pause");
        self.fire("stopPreview", json!([]));
        self.notice("Таймер сна завершён");
    }

    pub(crate) fn tick_sound(&mut self) {
        if self.player.prepared.is_some()
            && (!self.preload_enabled()
                || self.temp["preloadQuality"] != self.settings()["quality"])
        {
            self.cancel_next();
        }
        self.inform_fallback();
        // No decoder serial exists while resolving a URL. An engine timeout
        // at that moment cannot target the forthcoming queue entry.
        if !self.player.started
            && self
                .player
                .sleep
                .is_some_and(|end| end <= std::time::Instant::now())
        {
            self.expire_pending_sleep();
        }
        self.tick_comparison();
        if !self.nav.stage && self.temp["roomVisible"].is_number() {
            self.temp["roomVisible"] = Value::Null;
            vinyl::release(&self.context);
        }
    }

    pub(crate) fn sound_view(&mut self, ui: &mut Ui, page: &str) {
        ui.push_id(("sound", page), |ui| {
            let available = ui.available_width();
            ui.set_width(available);
            ui.spacing_mut().item_spacing.y = 9.;
            match page {
                "audio" => self.audio_page(ui),
                "eq" | "mini" => self.equalizer_page(ui, page == "mini"),
                "fx" => self.fx_page(ui),
                "play" => self.playback_page(ui),
                "signal" => self.signal_page(ui),
                "compare" => {
                    let row = &self.data["queue"][self.player.index];
                    let source = if self.temp["compareTarget"].is_object() {
                        &self.temp["compareTarget"]
                    } else if row.is_object() && row["id"] == self.player.active["id"] {
                        row
                    } else {
                        &self.player.active
                    };
                    self.compare_sound(ui, &source.clone());
                }
                _ => {}
            }
        });
    }

    fn equalizer_page(&mut self, ui: &mut Ui, mini: bool) {
        self.graphic_page(ui, mini);
        self.effect_picker(ui);
        let eq = self.sound_eq();
        let count = parametric::bands(&eq["peq"]).len();
        let header = format!(
            "{} · {count} / 6",
            say("Параметрический эквалайзер", "Parametric EQ")
        );
        body(ui, "peq", &header, |ui| self.parametric_page(ui));
        self.eq_switch(ui, "auto", "Автоматическое предусиление", true);
        if self.sound_eq()["auto"] == false {
            self.eq_level(ui, "preamp", "Усиление", Scale::GAIN);
        }
        self.headroom(ui, true);
        self.eq_switch(ui, "limiter", "Лимитер", true);
        let count = rows(&self.data["soundProfiles"]).len().min(32);
        let header = if count > 0 {
            format!("{} · {count}", say("Профили звука", "Sound profiles"))
        } else {
            say("Профили звука", "Sound profiles").to_owned()
        };
        body(ui, "profiles", &header, |ui| self.profile_page(ui));
        body(
            ui,
            "stereo",
            say("Баланс и стерео", "Balance and stereo"),
            |ui| self.stereo_page(ui),
        );
        body(
            ui,
            "apo",
            say("Импорт Equalizer APO", "Import Equalizer APO"),
            |ui| self.apo_page(ui),
        );
        if !mini {
            body(
                ui,
                "calibration",
                "Персональная коррекция",
                |ui| self.calibration_page(ui),
            );
        }
    }
}
