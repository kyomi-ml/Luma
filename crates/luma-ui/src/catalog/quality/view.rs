use super::*;
use crate::{num, transfer::widgets::button};

impl Luma {
    pub(crate) fn quality_view(&mut self, ui: &mut Ui) {
        let old = self.temp["qualityTab"].clone();
        super::super::catalog_grid::tabs(
            ui,
            "quality-category",
            &mut self.temp["qualityTab"],
            &[
                ("quality", say("Качество", "Quality")),
                ("duplicates", say("Дубли", "Duplicates")),
            ],
        );
        if self.temp["qualityTab"] != old {
            self.quality_reset();
        }
        ui.add_space(6.);
        let edit = ui.add(
            TextEdit::singleline(&mut self.nav.filter)
                .hint_text(say(
                    "Фильтр по названию или артисту",
                    "Filter by title or artist",
                ))
                .desired_width(ui.available_width().min(470.))
                .char_limit(180),
        );
        if edit.has_focus()
            && !self.nav.filter.is_empty()
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.nav.filter.clear();
        }
        let grouped = self.temp["qualityTab"] == "duplicates";
        message(
            ui,
            if grouped {
                say(
                    "Совпадение по названию и исполнителю. Разные издания могут звучать по-разному.",
                    "Same title and artist. Different editions may sound different.",
                )
            } else {
                say(
                    "Любимые треки, свои файлы и локальные плейлисты. Проверяется версия из каталога без подмен.",
                    "Favorites, your files and local playlists. Checks catalog editions without personal replacements.",
                )
            },
        );
        if !self.table_collect(ui) {
            return;
        }
        if !self.quality_prepare() {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                message(ui, say("Собираю медиатеку…", "Loading your library…"));
            });
            return;
        }
        if grouped {
            message(
                ui,
                &format!(
                    "{} · {}",
                    say("Похожих групп", "Similar groups"),
                    self.catalog_state.quality.result.groups
                ),
            );
        } else {
            self.quality_controls(ui);
            self.alternative_controls(ui);
        }
        if self.nav.page != "tools" {
            return;
        }
        if self.catalog_state.quality.result.flat.is_empty() {
            message(
                ui,
                if grouped {
                    say("Похожих записей нет", "No similar recordings")
                } else if self.nav.filter.is_empty() {
                    say("В медиатеке пока нет записей.", "Your library is empty.")
                } else {
                    say(
                        "По этому фильтру ничего не найдено.",
                        "No tracks match this filter.",
                    )
                },
            );
            return;
        }
        self.quality_table(ui, grouped);
    }

    fn quality_controls(&mut self, ui: &mut Ui) {
        let q = &self.catalog_state.quality;
        let allowed = q.stamp.as_ref().is_some_and(|s| s.authority);
        let remote = q.result.provider.len();
        let lossless = q.result.lossless;
        let saving = q.saving;
        let work = q.work.as_ref().map(|w| {
            let (action, n) = match &w.next {
                Kind::Search(_) => (say("Ищу другие издания…", "Looking for other editions…"), 0),
                Kind::Catalog => (say("Проверяю качество", "Checking quality"), remote),
                Kind::Alternatives(c) => (
                    say("Проверяю другие издания…", "Checking other editions…"),
                    c.len(),
                ),
                Kind::Save(_) => (
                    say("Создаю плейлист", "Creating playlist"),
                    q.result.flat.len(),
                ),
            };
            (action, w.i, n)
        });
        ui.horizontal_wrapped(|ui| {
            if let Some((action, at, total)) = work {
                ui.spinner();
                message(ui, action);
                if total > 0 {
                    message(ui, &format!("{at} / {total}"));
                }
                if button(ui, "X", say("Остановить", "Stop"), false, true) {
                    self.quality_stop();
                }
            } else {
                if button(
                    ui,
                    "ScanLine",
                    say("Проверить качество", "Check quality"),
                    true,
                    allowed && remote > 0 && !saving,
                ) {
                    self.quality_scan();
                }
                if button(
                    ui,
                    "ListPlus",
                    say("Сохранить FLAC и Hi-Res", "Save FLAC and Hi-Res"),
                    false,
                    lossless > 0 && !saving,
                ) {
                    self.quality_save();
                }
            }
            message(
                ui,
                &format!("{} · {lossless}", say("Без потерь", "Lossless")),
            );
        });
        if let Some((_, at, n)) = work
            && n > 0
        {
            ui.add(
                ProgressBar::new(at as f32 / n as f32)
                    .desired_height(4.)
                    .fill(WHITE),
            );
        }
        if !allowed {
            if self.settings()["privateMode"] == true {
                message(
                    ui,
                    say(
                        "В приватном режиме доступны только локальные сведения.",
                        "Only local metadata is available in private mode.",
                    ),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    message(
                        ui,
                        say(
                            "Для проверки каталога войдите в Яндекс.",
                            "Sign in to Yandex to check the catalog.",
                        ),
                    );
                    if pill(
                        ui,
                        "UserRound",
                        say("Войти в Яндекс", "Sign in to Yandex"),
                        false,
                    ) {
                        self.begin_login();
                    }
                });
            }
        }
        if let Some(note) = self.catalog_state.quality.report.as_ref() {
            message(ui, note);
        }
    }

    fn alternative_controls(&mut self, ui: &mut Ui) {
        let q = &self.catalog_state.quality;
        let Some(alt) = &q.alternate else { return };
        if q.work.is_some() || alt.found.is_empty() {
            return;
        }
        let mut play = None;
        let mut save = false;
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(&alt.title);
            save = button(
                ui,
                "ListPlus",
                say("Сохранить версии", "Save editions"),
                false,
                !q.saving,
            );
            close = glyph(ui, "X", say("Закрыть", "Close"), false);
        });
        ScrollArea::vertical()
            .id_salt(("alternate-flac", &alt.id))
            .max_height(105.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, t) in alt.found.iter().enumerate() {
                    let name = format!(
                        "FLAC · {} · {}",
                        string(&t["album"]),
                        clock(num(&t["seconds"], 0.))
                    );
                    let (r, _) = ui.allocate_exact_size(
                        vec2(ui.available_width().max(20.), 31.),
                        Sense::hover(),
                    );
                    let b = hit(
                        ui,
                        r,
                        ui.make_persistent_id(("flac", i)),
                        &name,
                        Sense::click(),
                    );
                    if b.hovered() || b.has_focus() {
                        lens(ui.painter(), r);
                    }
                    icon(
                        ui.painter(),
                        "PlayFill",
                        r.left_center() + vec2(16., 0.),
                        12.,
                        WHITE,
                    );
                    line(
                        ui.painter(),
                        rect(r.left() + 34., r.top(), r.width() - 40., 31.),
                        &name,
                        13.,
                        true,
                        WHITE,
                    );
                    if b.clicked() {
                        play = Some(t.clone());
                    }
                }
            });
        if let Some(t) = play {
            self.play_rows(Value::Array(vec![t]), 0, false);
        }
        if save {
            self.quality_save_alternatives();
        }
        if close {
            self.catalog_state.quality.alternate = None;
        }
    }

    fn quality_table(&mut self, ui: &mut Ui, grouped: bool) {
        let total = self.catalog_state.quality.result.flat.len();
        let allowed = self
            .catalog_state
            .quality
            .stamp
            .as_ref()
            .is_some_and(|s| s.authority)
            && self.catalog_state.quality.work.is_none();
        let id = ui.make_persistent_id(("quality-table", self.epoch, grouped, &self.nav.filter));
        let height = 54. * self.spacing_ratio();
        ui.spacing_mut().item_spacing.y = 2.;
        let mut play = None;
        let mut find = None;
        ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .show_rows(ui, height, total, |ui, range| {
                for k in range {
                    let row = self.catalog_state.quality.result.flat[k];
                    let slot = match row {
                        Row::Track(i) | Row::Group(i, _) => i,
                    };
                    let t = self.library_track(slot);
                    let name = format!("{} · {}", string(&t["title"]), string(&t["artist"]));
                    let (r, _) = ui.allocate_exact_size(
                        vec2((ui.available_width() - 8.).max(40.), height),
                        Sense::hover(),
                    );
                    if let Row::Group(_, count) = row {
                        line(
                            ui.painter(),
                            r.shrink2(vec2(8., 0.)),
                            &format!("{count} · {name}"),
                            15.,
                            true,
                            WHITE,
                        );
                        continue;
                    }
                    let tag = format(self, t);
                    let find_flac = !grouped
                        && allowed
                        && !tag.is_empty()
                        && !tag.contains("FLAC")
                        && remote_id(t).is_some();
                    let mut area = r;
                    if find_flac {
                        let short = r.width() < 350.;
                        let w = if short { 35. } else { 110. };
                        let action = center(r.right_center() - vec2(w * 0.5, 0.), w, 32.);
                        let label = say("Найти FLAC", "Find FLAC");
                        let chosen = if short {
                            tool(ui, action, id.with(("flac", k)), "Search", label, false).clicked()
                        } else {
                            btn(ui, action, id.with(("flac", k)), "", label, false).clicked()
                        };
                        if chosen {
                            find = Some(slot);
                        }
                        area.max.x = action.left() - 5.;
                    }
                    let format = if !tag.is_empty() {
                        tr_status(tag).into_owned()
                    } else if t["file"].is_string() {
                        say("Файл", "File").to_owned()
                    } else {
                        "—".to_owned()
                    };
                    let detail = if grouped && !string(&t["album"]).is_empty() {
                        format!(
                            "{} · {}",
                            string(&t["album"]),
                            clock(num(&t["seconds"], 0.))
                        )
                    } else {
                        format!("{format} · {}", clock(num(&t["seconds"], 0.)))
                    };
                    let b = hit(
                        ui,
                        area,
                        id.with(k),
                        &format!("{} · {name} · {detail}", say("Слушать", "Play")),
                        Sense::click(),
                    );
                    let p = ui.painter();
                    if b.has_focus() || b.hovered() {
                        lens(p, area);
                    }
                    icon(
                        p,
                        "PlayFill",
                        area.left_center() + vec2(17., 0.),
                        13.,
                        WHITE,
                    );
                    let x = area.left() + 34.;
                    let w = (area.width() - 41.).max(10.);
                    let y = area.center().y;
                    line(p, rect(x, y - 20., w, 21.), &name, 13., true, WHITE);
                    line(p, rect(x, y + 1., w, 19.), &detail, 12., false, MUTED);
                    if b.clicked() {
                        play = Some(if grouped { t.clone() } else { pin(t.clone()) });
                    }
                    if width(p, &name, 13., true) > w || width(p, &detail, 12., false) > w {
                        b.on_hover_text(format!("{name}\n{detail}"));
                    }
                }
            });
        if let Some(t) = play {
            self.play_rows(Value::Array(vec![t]), 0, false);
        }
        if let Some(slot) = find {
            self.find_flac(slot);
        }
    }
}
