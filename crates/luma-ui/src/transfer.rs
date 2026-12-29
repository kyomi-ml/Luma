//! Profile-scoped, offline-first playlist assistant. Provider exports live only
//! for the active page. Explicitly confirmed queries use the normal Yandex
//! service, and playlist success is acknowledged after SQLite's commit.
use crate::{Luma, Reply, id_of, key, kit::*, rows, string};
use eframe::egui::{self, RichText, ScrollArea, Ui};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

mod catalog;
mod export;
mod model;
mod review;
mod save;
mod search;
mod source;
#[cfg(test)]
mod tests;
pub(crate) mod widgets;
mod workflow;

use catalog::{Build, Locator};
pub(crate) use model::Transfer;
use model::*;
use widgets::*;

pub(crate) fn local(ru: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { ru }
}

impl Luma {
    fn transfer_busy_view(&mut self, ui: &mut Ui, phase: Phase) {
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if motion() && phase != Phase::Picker {
                    ui.spinner();
                }
                heading(ui, phase.name());
            });
            if phase == Phase::Lookup {
                let b = &self.transfer.batch;
                let total = b.groups.len().max(1);
                let label = format!("{} / {}", b.next, total);
                ui.add(
                    egui::ProgressBar::new(b.next as f32 / total as f32)
                        .fill(white(80))
                        .text(label),
                );
            } else if let Some(build) = &self.transfer.build {
                note(
                    ui,
                    &format!("{} {}", local("Обработано", "Processed"), build.processed()),
                );
            } else if let Some(work) = &self.transfer.export.work {
                note(
                    ui,
                    &format!("{} {}", local("Обработано", "Processed"), work.processed()),
                );
            } else if let Some(work) = &self.transfer.commit {
                note(
                    ui,
                    &format!("{} {}", local("Обработано", "Processed"), work.processed()),
                );
            } else if phase == Phase::Write && self.storage.failed.is_some() {
                note(
                    ui,
                    local(
                        "Изменения ожидают записи. Повторите сохранение.",
                        "Changes are waiting to be written. Retry saving.",
                    ),
                );
                if button(ui, "RefreshCw", local("Повторить", "Retry"), false, true) {
                    self.modal("save-error")
                }
            }
            if phase.cancellable() && button(ui, "X", local("Отмена", "Cancel"), false, true)
            {
                self.transfer_cancel()
            }
        });
    }

    fn transfer_consent_view(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            heading(ui, local("Поиск в Яндекс Музыке", "Search Yandex Music"));
            note(
                ui,
                local(
                    "После подтверждения Яндекс получит только эти поисковые фразы, по одной в секунду. Файл и весь плейлист отправляться не будут.",
                    "After confirmation, only these search phrases go to Yandex, one per second. The file and the rest of the playlist stay on this computer.",
                ),
            );
            for (i, g) in self.transfer.batch.groups.iter().enumerate() {
                ui.label(format!("{}. {}", i + 1, string(&g["query"])));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if back(ui) {
                self.transfer.back()
            }
            if button(
                ui,
                "Search",
                local("Отправить запросы", "Send queries"),
                true,
                true,
            ) {
                self.transfer_send()
            }
        });
    }

    fn transfer_unmatched_view(&mut self, ui: &mut Ui) {
        note(
            ui,
            local(
                "В списке только нерешённые строки с их исходными номерами.",
                "Only unresolved rows, with their original numbers.",
            ),
        );
        if button(ui, "Copy", local("Скопировать", "Copy"), true, true) {
            ui.ctx().copy_text(self.transfer.unmatched.clone());
            self.transfer.status = local("Скопировано", "Copied").into();
        }
        let text = &self.transfer.unmatched;
        let width = (ui.available_width() - 26.).max(40.);
        card(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("transfer-copy")
                .max_height(380.)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut text.as_str())
                            .desired_width(width)
                            .frame(false),
                    );
                });
        })
    }

    pub(crate) fn transfer_view(&mut self, ui: &mut Ui) {
        self.transfer_enter();
        self.transfer_export_step();
        self.transfer_commit_step();
        self.transfer_build_tick();
        self.transfer_search_tick();
        let phase = self.transfer.busy();
        let view = self.transfer.view;
        let heading = match view {
            View::Source => local("Импорт плейлиста", "Import playlist"),
            View::Export => local("Экспорт плейлиста", "Export playlist"),
            View::Review => local("Проверка треков", "Review tracks"),
            View::Edit => local("Выбор записи", "Choose a match"),
            View::Consent => local("Проверка запросов", "Review queries"),
            View::Unmatched => local("Без совпадений", "Unmatched tracks"),
            View::Confirm => local("Сохранение плейлиста", "Save playlist"),
        };
        let narrow = ui.available_width() < 450.;
        ui.horizontal_wrapped(|ui| {
            if phase.is_none() && !matches!(view, View::Source | View::Export | View::Consent) {
                let caption = if view == View::Review {
                    local("Другой список", "Change list")
                } else {
                    local("Назад", "Back")
                };
                if button(ui, "ArrowLeft", caption, false, true) {
                    self.transfer.back()
                }
            }
            ui.label(
                RichText::new(heading)
                    .font(font(if narrow { 21. } else { 25. }, true))
                    .color(WHITE),
            );
        });
        if self.transfer.view != view {
            return;
        }
        if phase.is_none() && matches!(view, View::Source | View::Export) {
            let modes = [
                ("FileInput", local("Импорт", "Import")),
                ("FileOutput", local("Экспорт", "Export")),
            ];
            if let Some(i) = segmented(
                ui,
                "transfer-mode",
                &modes,
                usize::from(view == View::Export),
            ) {
                self.transfer
                    .show(if i == 1 { View::Export } else { View::Source });
                if i == 1 {
                    self.transfer_preview()
                }
                return;
            }
        }
        let key = (
            self.epoch,
            view,
            phase.is_some(),
            self.transfer.review.filter,
            self.transfer.review.page,
        );
        ScrollArea::vertical()
            .id_salt(("transfer-page", key))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 4.).max(50.));
                ui.add_space(2.);
                if let Some(phase) = phase {
                    self.transfer_busy_view(ui, phase);
                    return;
                }
                if !self.transfer.error.is_empty() {
                    card(ui, |ui| {
                        ui.label(&self.transfer.error);
                    })
                }
                if !self.transfer.status.is_empty() {
                    note(ui, &self.transfer.status)
                }
                match view {
                    View::Source => self.transfer_source(ui),
                    View::Export => self.transfer_export_view(ui),
                    View::Review => self.transfer_review(ui),
                    View::Edit => self.transfer_editor(ui),
                    View::Consent => self.transfer_consent_view(ui),
                    View::Unmatched => self.transfer_unmatched_view(ui),
                    View::Confirm => self.transfer_confirm(ui),
                }
                ui.add_space(18.);
            });
    }
}
