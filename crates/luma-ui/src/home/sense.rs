use super::*;
use crate::{
    num,
    transfer::widgets::{button, note},
};

impl Luma {
    pub(crate) fn forget_last_mix(&mut self) {
        if !self.settings()["senseLast"].is_null() {
            self.data["settings"]["senseLast"] = Value::Null;
            self.changed("settings");
        }
        self.temp["homeSense"] = Value::Null;
        self.temp["homeMixOpen"] = false.into();
    }

    /// Resolve only identifiers remembered by this profile. Store the order
    /// and totals, not a second copy of lyrics, artwork or the local library.
    pub(super) fn home_sense_snapshot(&mut self) {
        let s = self.settings();
        if self.updates_private() || !(1..=300).contains(&rows(&s["senseLast"]).len()) {
            self.temp["homeSense"] = Value::Null;
            return;
        }
        let key = json!([
            self.temp["discoveryRevision"],
            self.temp["catalogRevision"],
            s["senseLast"],
            s["rate"],
            s["slowed"],
            s["fade"],
            s["gapless"],
            s["skipSilence"],
            s["trimLong"],
            s["adaptiveTransition"]
        ]);
        if key == self.temp["homeSense"]["key"] {
            return;
        }
        let mut files = json!({});
        for id in rows(&s["senseLast"]).iter().filter_map(Value::as_str) {
            let Some(i) = self.temp["filesIndex"][id].as_u64() else {
                continue;
            };
            let t = &self.data["files"][i as usize];
            if t["id"] != id {
                continue;
            }
            let mut item = json!({});
            for field in [
                "id",
                "file",
                "seconds",
                "digest",
                "album",
                "artist",
                "albumId",
                "format",
                "changed",
                "audio",
                "bpm",
                "unavailable",
            ] {
                if !t[field].is_null() {
                    item[field] = t[field].clone();
                }
            }
            files[id] = item;
        }
        let plan = luma_discovery::restore_sense(s, &files, &self.data["soundAnalysis"]);
        let indices: Vec<_> = rows(&plan["rows"])
            .iter()
            .filter_map(|t| self.temp["filesIndex"][string(&t["id"])].as_u64())
            .collect();
        self.temp["homeSense"] = json!({"key":key,"valid":plan.is_object(),"indices":indices,"seconds":plan["seconds"],"missing":plan["missing"]});
    }

    fn home_mix_tracks(&mut self, ui: &mut Ui, indices: &[usize]) {
        if indices.is_empty() {
            note(
                ui,
                local(
                    "Добавьте записи в медиатеку или соберите новый микс.",
                    "Add tracks to the library or create a new mix.",
                ),
            );
        } else {
            ScrollArea::vertical()
                .id_salt("last-mix-tracks")
                .max_height(182.)
                .show_rows(ui, 27., indices.len(), |ui, range| {
                    for n in range {
                        let t = self.resolve(&self.data["files"][indices[n]]);
                        let r = section(ui, 27.);
                        let title = format!("{} · {}", string(&t["title"]), string(&t["artist"]));
                        line(
                            ui.painter(),
                            r.with_max_x(r.right() - 71.),
                            &title,
                            13.,
                            false,
                            WHITE,
                        );
                        text(
                            ui.painter(),
                            r.right_center() - vec2(12., 0.),
                            Align2::RIGHT_CENTER,
                            &clock(num(&t["seconds"], 0.).round()),
                            12.,
                            false,
                            MUTED,
                        );
                    }
                });
        }
        ui.horizontal_wrapped(|ui| {
            if !indices.is_empty()
                && button(
                    ui,
                    "PlayFill",
                    local("Слушать снова", "Listen again"),
                    false,
                    true,
                )
            {
                self.restore_last_sense();
            }
            if button(
                ui,
                "X",
                local("Убрать последний микс", "Remove last mix"),
                false,
                true,
            ) {
                self.forget_last_mix();
                ui.memory_mut(|m| m.request_focus(Id::new("sense-home")));
            }
        });
    }

    fn home_last_mix(&mut self, ui: &mut Ui) {
        let snapshot = &self.temp["homeSense"];
        if snapshot["valid"] != true {
            return;
        }
        let indices: Vec<_> = rows(&snapshot["indices"])
            .iter()
            .filter_map(|i| i.as_u64().map(|n| n as usize))
            .collect();
        let unavailable = snapshot["missing"].as_u64().unwrap_or_default();
        let count = indices.len();
        let mut details = if count > 0 {
            format!(
                "{} · {count} · {}",
                local("Треков", "Tracks"),
                clock(num(&snapshot["seconds"], 0.).round())
            )
        } else {
            String::new()
        };
        if unavailable > 0 {
            if count != 0 {
                details.push_str(" / ");
            }
            details.push_str(&format!(
                "{} · {unavailable}",
                local("Недоступно", "Unavailable")
            ));
        }
        let open = self.temp["homeMixOpen"] == true;
        let r = section(ui, 57.);
        let p = ui.painter().clone();
        let title = local("Последний микс", "Last mix");
        let control = hit(ui, r, Id::new("last-sense"), title, Sense::click());
        let hover = anim(ui.ctx(), control.id.with("over"), control.hovered(), 0.15);
        p.rect_filled(r, 14., white((9. + hover * 10.) as u8));
        let mut x = r.left() + 15.;
        if r.width() > 360. && count > 0 {
            for &i in indices.iter().take(3) {
                self.cover(
                    &p,
                    center(pos2(x + 18., r.center().y), 37., 37.),
                    &self.data["files"][i].clone(),
                    8.,
                );
                x += 21.;
            }
            x += 24.;
        }
        let width = (r.right() - x - 36.).max(20.);
        line(
            &p,
            rect(x, r.top() + 7., width, 22.),
            title,
            13.,
            true,
            WHITE,
        );
        line(
            &p,
            rect(x, r.top() + 29., width, 20.),
            &details,
            12.,
            false,
            MUTED,
        );
        icon(
            &p,
            if open { "ChevronUp" } else { "ChevronDown" },
            r.right_center() - vec2(20., 0.),
            16.,
            WHITE,
        );
        if control.clicked() {
            self.temp["homeMixOpen"] = json!(!open);
        }
        let fraction = anim(
            ui.ctx(),
            control.id.with("open"),
            self.temp["homeMixOpen"] == true,
            0.15,
        );
        if fraction > 0. {
            ui.scope(|ui| {
                ui.set_opacity(fraction);
                self.home_mix_tracks(ui, &indices);
            });
        }
    }

    pub(super) fn home_sense(&mut self, ui: &mut Ui) {
        self.home_sense_snapshot();
        let r = section(ui, 65.);
        let p = ui.painter().clone();
        panel(&p, r, 18.);
        icon(
            &p,
            "AudioLines",
            r.left_center() + vec2(30., 0.),
            22.,
            WHITE,
        );
        let x = r.left() + 52.;
        let name = local("Открыть Sense", "Open Sense");
        let w = if r.width() > 370. {
            width(&p, name, 13., true) + 33.
        } else {
            34.
        };
        let action = rect(r.right() - w - 14., r.center().y - 17., w, 34.);
        line(
            &p,
            rect(x, r.top() + 11., action.left() - x - 10., 23.),
            "Sense",
            18.,
            true,
            WHITE,
        );
        line(
            &p,
            rect(x, r.top() + 34., action.left() - x - 10., 19.),
            local("Подборки из ваших файлов", "Mixes from your files"),
            12.,
            false,
            MUTED,
        );
        let clicked = if w > 34. {
            btn(ui, action, Id::new("sense-home"), "", name, false).clicked()
        } else {
            tool(
                ui,
                action,
                Id::new("sense-home"),
                "ChevronRight",
                name,
                false,
            )
            .clicked()
        };
        if clicked {
            self.navigate("sense");
            return;
        }
        if self.updates_private() {
            return;
        }
        self.home_last_mix(ui);
        let presets = luma_discovery::sense_presets(self.settings());
        if !presets.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for preset in presets.into_iter().take(4) {
                    if button(ui, "PlayFill", string(&preset["name"]), false, true) {
                        self.start_sense_preset(preset);
                        break;
                    }
                }
            });
        }
    }
}
