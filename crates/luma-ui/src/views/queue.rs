use crate::{Luma, kit::*, rows, string};
use eframe::egui::*;
use serde_json::{Value, json};

#[derive(Clone, Copy)]
struct Grab {
    index: usize,
    revision: u64,
    epoch: u64,
}
enum Change {
    Move(usize, Option<usize>),
    Select(usize),
}
fn reason(row: &Value) -> &'static str {
    if row["queuedByHand"] == true {
        return "Добавлено вручную";
    }
    match string(&row["suggestion"]) {
        "similar" => "Похоже на предыдущую запись",
        "wave" => "Автопродолжение волны",
        "chart" => "Из чарта · нет похожих записей",
        "library" => "Из «Моих файлов»",
        "catalog" => "Из чарта Яндекс Музыки",
        _ => "",
    }
}
impl Luma {
    pub(crate) fn retry_target(&mut self) -> Option<(usize, f64)> {
        let failed = &self.temp["failedOccurrence"];
        let occurrence = failed["occurrence"].as_u64()?;
        if let Some(n) = self
            .player
            .order
            .ids()
            .iter()
            .position(|&i| u64::from(i) == occurrence)
            && self.data["queue"][n]["id"] == failed["id"]
        {
            return Some((n, crate::num(&failed["elapsed"], 0.).max(0.)));
        }
        self.temp["failedOccurrence"] = Value::Null;
        None
    }
    pub(crate) fn share_time(&mut self) {
        if self.player.active.is_null() {
            return;
        }
        let mut moment = luma_queue::share_moment(
            &self.player.active,
            self.player.elapsed,
            tr("Запись на устройстве"),
        );
        let link = moment["link"].is_string();
        self.call(
            "copyMoment",
            json!([moment["text"].take()]),
            move |app, response| match response {
                Ok(v) if v == true => app.notice(if link {
                    "Ссылка и время скопированы"
                } else {
                    "Название и время скопированы"
                }),
                _ => app.notice("Не удалось скопировать момент"),
            },
        );
    }
    fn queue_actions(&mut self, ui: &mut Ui, compact: bool) {
        let size = rows(&self.data["queue"]).len();
        let slot = self.player.index;
        ui.horizontal_wrapped(|ui| {
            if compact {
                if size > 0 {
                    message(ui, &format!("{}{}{size}", slot + 1, tr(" из ")));
                }
                if action(ui, "Все треки") {
                    self.navigate("queue");
                }
            }
            if self.undo_available() && action(ui, "Вернуть") {
                self.undo_queue();
            }
            if size > 0 && action(ui, "Сохранить") {
                self.temp["copyTracks"] = self.data["queue"].clone();
                self.new_playlist();
            }
            if self.has_radio() && action(ui, "Вернуться к своей очереди") {
                self.return_from_radio();
            }
        });
        let recovery = self.transport_panel(ui);
        if !self.player.loading
            && let Some((n, at)) = self.retry_target()
            && (!recovery || n != slot)
            && action(
                ui,
                if slot == n {
                    "Повторить"
                } else {
                    "Повторить недоступную запись"
                },
            )
        {
            self.retry_slot(n, at);
        }
        ui.collapsing(tr("Управление очередью"), |ui| {
            ui.horizontal_wrapped(|ui| {
                if size > 1 {
                    if action(ui, "Очистить далее") {
                        self.clear_upcoming(false);
                    }
                    if action(ui, "Убрать автопредложения") {
                        self.clear_upcoming(true);
                    }
                    if action(ui, "Оставить текущий") {
                        self.keep_current();
                    }
                }
                if size > 0 && action(ui, "Поделиться моментом") {
                    self.share_time();
                }
            });
            self.option(
                ui,
                "skipUnavailable",
                "Пропускать недоступные записи",
                false,
            );
            self.option(ui, "autoplay", "Автопродолжение", true);
        });
    }
    pub(super) fn queue_drawer(&mut self, ui: &mut Ui) {
        self.mix_progress(ui);
        self.queue_actions(ui, true);
        let count = rows(&self.data["queue"]).len();
        if count == 0 {
            message(ui, "Очередь пуста");
            return;
        }
        self.queue_rows(ui, count, true);
    }
    pub(super) fn queue_page(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(tr("Очередь")).font(font(29., true)));
        self.queue_actions(ui, false);
        let count = rows(&self.data["queue"]).len();
        if count == 0 {
            message(ui, "Очередь пуста");
            return;
        }
        self.track_table(ui, count);
    }

    pub(super) fn queue_rows(&mut self, ui: &mut Ui, shown: usize, compact: bool) {
        let len = rows(&self.data["queue"]).len();
        let slot = self.player.index;
        let epoch = self.epoch;
        let revision = self.temp["queueRevision"].as_u64().unwrap_or_default();
        let mut change = None;
        let mut scroll = ScrollArea::vertical()
            .id_salt(("queue", compact, epoch))
            .auto_shrink([false, false]);
        ui.spacing_mut().item_spacing.y = 2.;
        let height = (54. * self.spacing_ratio()).max(44.);
        if compact && self.temp["queueFocus"] != slot {
            self.temp["queueFocus"] = json!(slot);
            scroll = scroll.vertical_scroll_offset(slot.saturating_sub(1) as f32 * (height + 2.));
        }
        let filter = !compact && !self.nav.filter.trim().is_empty();
        let next = if self.data["shuffle"] == true {
            self.player.order.next(0, false, |_| true)
        } else {
            slot.checked_add(1)
        };
        scroll.show_rows(ui, height, shown, |ui, range| {
            for n in range {
                let i = if filter {
                    self.temp["filtered"][n].as_u64().unwrap_or(n as u64) as usize
                } else {
                    n
                };
                if i >= len {
                    continue;
                }
                let active = i == slot;
                let t = self.resolve(&self.data["queue"][i]);
                let raw = &self.data["queue"][i];
                let explanation = reason(raw);
                let name = string(&t["title"]);
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width() - 5., height), Sense::hover());
                let painter = ui.painter().clone();
                let id = Id::new((
                    "queue-item",
                    compact,
                    epoch,
                    self.player.order.ids().get(i).copied().unwrap_or(i as u32),
                ));
                let small = r.width() < 390.;
                let controls = if small { 89. } else { 132. };
                let row = Rect::from_min_max(r.min, r.max - vec2(controls, 0.));
                let resp = hit(
                    ui,
                    row,
                    id,
                    name,
                    if filter {
                        Sense::click()
                    } else {
                        Sense::click_and_drag()
                    },
                );
                if resp.hovered() || active {
                    painter.rect_filled(r, 10., white(if active { 24 } else { 13 }));
                }
                if !filter {
                    resp.dnd_set_drag_payload(Grab {
                        index: i,
                        revision,
                        epoch,
                    });
                    let target = ui.interact(r, id.with("drop"), Sense::hover());
                    if target.dnd_hover_payload::<Grab>().is_some() {
                        let y = if ui
                            .input(|k| k.pointer.hover_pos().is_some_and(|p| p.y < r.center().y))
                        {
                            r.top()
                        } else {
                            r.bottom()
                        };
                        painter.line_segment(
                            [pos2(r.left(), y), pos2(r.right(), y)],
                            Stroke::new(1.5_f32, WHITE),
                        );
                    }
                    if let Some(grab) = target.dnd_release_payload::<Grab>()
                        && grab.epoch == epoch
                        && grab.revision == revision
                        && grab.index != i
                    {
                        let lower = ui
                            .input(|k| k.pointer.hover_pos().is_some_and(|p| p.y >= r.center().y));
                        let to = (i + usize::from(lower))
                            .saturating_sub(usize::from(grab.index < i))
                            .min(len - 1);
                        change = Some(Change::Move(grab.index, Some(to)));
                    }
                }
                let art = center(row.left_center() + vec2(24., 0.), 37., 37.);
                self.cover(&painter, art, &t, 7.);
                if active || resp.hovered() {
                    painter.rect_filled(art, 7., Color32::from_black_alpha(136));
                    icon(
                        &painter,
                        if active && self.player.playing {
                            "PauseFill"
                        } else {
                            "PlayFill"
                        },
                        art.center(),
                        15.,
                        WHITE,
                    );
                }
                let x = art.right() + 8.;
                let width = (row.right() - x - 8.).max(0.);
                line(
                    &painter,
                    rect(x, r.center().y - 19., width, 19.),
                    name,
                    13.5,
                    true,
                    WHITE,
                );
                let subtitle = if active {
                    format!("{} · {}", tr("Сейчас играет"), string(&t["artist"]))
                } else if Some(i) == next {
                    format!("{} · {}", tr("Далее"), string(&t["artist"]))
                } else {
                    string(&t["artist"]).to_owned()
                };
                line(
                    &painter,
                    rect(x, r.center().y, width, 18.),
                    &subtitle,
                    12.5,
                    false,
                    MUTED,
                );
                if resp.clicked() {
                    change = Some(Change::Select(i));
                }
                if resp.secondary_clicked() {
                    self.temp["selected"] = t.clone();
                    self.modal("track");
                }
                if !explanation.is_empty() {
                    resp.on_hover_text(tr(explanation));
                }
                for (col, symbol, tip, enabled, to) in [
                    (0, "X", "Убрать из очереди", !active, None),
                    (1, "ArrowDown", "Ниже", i + 1 < len, Some(i + 1)),
                    (2, "ArrowUp", "Выше", i > 0, Some(i.saturating_sub(1))),
                    (
                        3,
                        "ListStart",
                        "Играть следующим",
                        !small && i > slot + 1,
                        Some(slot + 1),
                    ),
                ] {
                    if !enabled {
                        continue;
                    }
                    let pos = r.right_center()
                        - vec2(15. + col as f32 * if small { 28. } else { 32. }, 0.);
                    if tool(
                        ui,
                        center(pos, 27., 29.),
                        id.with(symbol),
                        symbol,
                        tip,
                        false,
                    )
                    .clicked()
                    {
                        change = Some(Change::Move(i, to));
                    }
                }
            }
        });
        match change {
            Some(Change::Move(from, to)) => self.reorder(from, to),
            Some(Change::Select(i)) if i == slot => self.control("toggle"),
            Some(Change::Select(i)) => self.select_slot(i, 0.),
            None => {}
        }
    }
}
