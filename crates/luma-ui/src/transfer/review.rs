use super::*;
use crate::sound::widgets::choice_rows;
use egui::{Key, Sense, Ui, pos2, vec2};

impl Luma {
    fn transfer_archive(&mut self, ui: &mut Ui) {
        let review = &mut self.transfer.review;
        let size = review.playlists.len();
        if size < 2 {
            return;
        }
        let mut chosen = review.playlist;
        let mut submitted = false;
        if let Some(n) = choice_rows(
            ui,
            "transfer-archive",
            local("Плейлист в файле", "Playlist in file"),
            Some(review.playlist),
            size,
            |n| format!("{}. {}", n + 1, string(&review.playlists[n])).into(),
        ) {
            chosen = n;
            submitted = chosen != review.playlist;
        }
        if size > 100 {
            ui.horizontal_wrapped(|ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut review.number)
                        .char_limit(6)
                        .desired_width(80.),
                );
                let number = review
                    .number
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=size).contains(n));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (button(
                    ui,
                    "ListMusic",
                    local("Открыть по номеру", "Open by number"),
                    false,
                    number.is_some(),
                ) || enter)
                    && let Some(n) = number
                {
                    chosen = n - 1;
                    submitted = chosen != review.playlist;
                }
            });
        }
        if submitted {
            let original = review.archive.clone();
            self.transfer_read(original, chosen, Value::Null)
        }
    }

    fn transfer_filters(&mut self, ui: &mut Ui) {
        let review = &mut self.transfer.review;
        ui.horizontal_wrapped(|ui| {
            for f in [
                Filter::All,
                Filter::Pending,
                Filter::Ready,
                Filter::Review,
                Filter::Missing,
                Filter::Skip,
            ] {
                if f == Filter::Pending && review.saved() == 0 {
                    continue;
                }
                if review.source_local && matches!(f, Filter::Review | Filter::Missing) {
                    continue;
                }
                let name = format!("{} {}", f.name(), review.count(f));
                if button(ui, "", &name, review.filter == f, true) {
                    review.select(f);
                }
            }
        });
    }

    fn transfer_pages(&mut self, ui: &mut Ui) {
        let r = &mut self.transfer.review;
        let pages = r.visible.len().div_ceil(PAGE);
        if pages <= 1 {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                "ChevronLeft",
                local("Назад", "Previous"),
                false,
                r.page > 0,
            ) {
                r.page = r.page.saturating_sub(1)
            }
            note(ui, &format!("{} / {}", r.page + 1, pages));
            if button(
                ui,
                "ChevronRight",
                local("Далее", "Next"),
                false,
                r.page + 1 < pages,
            ) {
                r.page += 1
            }
        });
    }

    fn transfer_review_row(&mut self, ui: &mut Ui, i: usize) {
        let review = &self.transfer.review;
        let e = &review.entries[i];
        let saved = e["saved"] == true;
        let excluded = e["excluded"] == true;
        let picked = review.item(self, &e["track"]);
        let choice = if review.source_local {
            None
        } else {
            picked.map(|track| self.resolve(track))
        };
        let origin = if review.source_local {
            picked.unwrap_or(&Value::Null)
        } else {
            &e["row"]
        };
        let narrow = ui.available_width() < 530. && !review.source_local;
        let (r, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), if narrow { 104. } else { 60. }),
            Sense::hover(),
        );
        if !ui.is_rect_visible(r) {
            return;
        }
        let active = !saved && !review.source_local;
        let edit = rect(
            r.left(),
            r.top(),
            r.width() - if saved { 0. } else { 40. },
            r.height(),
        );
        let id = ui.make_persistent_id(("review-row", i));
        let next = if active {
            row_hover(ui, edit, id, title_of(origin))
        } else {
            ui.painter().rect_filled(r, 12., white(7));
            false
        };
        index_label(ui, r, i);
        let x = r.left()
            + if review.entries.len() >= 10000 {
                54.
            } else {
                38.
            };
        let w = (edit.right() - x - 8.).max(40.);
        let first = rect(
            x,
            r.top() + 7.,
            if narrow || review.source_local {
                w
            } else {
                w * 0.49
            },
            46.,
        );
        track_text(ui, first, origin, excluded);
        if !review.source_local {
            let second = if narrow {
                rect(x, r.top() + 53., w, 45.)
            } else {
                rect(x + w * 0.5, r.top() + 7., w * 0.50, 46.)
            };
            let symbol = if excluded {
                "CircleMinus"
            } else if saved {
                "Lock"
            } else if choice.is_some() {
                "Check"
            } else {
                "Search"
            };
            icon(
                ui.painter(),
                symbol,
                pos2(second.left() + 9., second.center().y),
                16.,
                MUTED,
            );
            let area = rect(
                second.left() + 25.,
                second.top(),
                second.width() - 26.,
                second.height(),
            );
            if !excluded && let Some(t) = choice {
                track_text(ui, area, &t, false)
            } else {
                let text = if excluded {
                    local("Пропущено", "Skipped")
                } else if e["failed"] == true {
                    local("Повторить поиск", "Retry search")
                } else if !e["track"].is_null() {
                    local("Файл изменился", "File changed")
                } else if !rows(&e["candidates"]).is_empty() {
                    local("Выбрать совпадение", "Choose a match")
                } else {
                    local("Подобрать вручную", "Match manually")
                };
                line(ui.painter(), area, text, 13., true, MUTED)
            }
        }
        let toggle = !saved
            && tool(
                ui,
                center(pos2(r.right() - 19., r.center().y), 34., 36.),
                id.with("skip"),
                if excluded { "Undo2" } else { "Minus" },
                if excluded {
                    local("Вернуть", "Restore")
                } else {
                    local("Пропустить", "Skip")
                },
                false,
            )
            .clicked();
        if next {
            self.transfer.start_edit(i)
        }
        if toggle {
            self.transfer.skip(i)
        }
    }

    pub(super) fn transfer_review(&mut self, ui: &mut Ui) {
        self.transfer_archive(ui);
        let r = &mut self.transfer.review;
        let saved = r.saved();
        let ready = r.count(Filter::Ready);
        let total = r.entries.len();
        let skipped = r.skipped;
        let unresolved = r.count(Filter::Review) + r.count(Filter::Missing);
        let searchable = r.can_query;
        let retry = r.attempt > 0;
        let resume = r.progress["slots"].is_string();
        let conflict = r.progress["conflict"] == true;
        card(ui, |ui| {
            if resume {
                heading(ui, &r.title);
                note(
                    ui,
                    &if english() {
                        format!(
                            "Already saved {saved} · New matches {}",
                            ready.saturating_sub(saved)
                        )
                    } else {
                        format!(
                            "Сохранено ранее {saved} · Новых совпадений {}",
                            ready.saturating_sub(saved)
                        )
                    },
                );
            } else {
                let name = local("Название плейлиста", "Playlist name");
                heading(ui, name);
                field(ui, &mut r.title, name, 150, &mut false);
            }
            if conflict {
                note(
                    ui,
                    local(
                        "Сохранённый список изменён. Можно создать отдельную копию.",
                        "The saved list changed. You can create a separate copy.",
                    ),
                )
            }
            let mut summary = if english() {
                format!("Ready to save {ready} of {total}")
            } else {
                format!("Готово к сохранению {ready} из {total}")
            };
            if skipped > 0 {
                summary.push_str(&format!(
                    " · {} {skipped}",
                    local("Пропущено при чтении", "Skipped while reading")
                ))
            }
            note(ui, &summary);
        });
        let name = if resume && ready > saved {
            local("Дополнить список", "Complete playlist")
        } else if resume || conflict {
            local("Выбрать действие", "Choose action")
        } else {
            local("Сохранить плейлист", "Save playlist")
        };
        let can_save = ready > 0 && !self.transfer.review.title.trim().is_empty();
        let online = self.transfer_uid().is_some();
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Save", name, true, can_save) {
                self.transfer_save(false)
            }
            if searchable
                && online
                && button(
                    ui,
                    "Search",
                    if retry {
                        local("Продолжить поиск", "Continue search")
                    } else {
                        local("Поиск в Яндексе", "Search Yandex")
                    },
                    false,
                    true,
                )
            {
                self.transfer_consent(false)
            }
            if unresolved > 0
                && button(
                    ui,
                    "Copy",
                    local("Без совпадений", "Unmatched"),
                    false,
                    true,
                )
            {
                self.transfer_unmatched()
            }
        });
        if unresolved > 0 {
            note(
                ui,
                if online {
                    local(
                        "Нажмите на строку, чтобы выбрать версию. Перед поиском в Яндексе вы увидите все запросы.",
                        "Select a row to choose a version. Review every query before searching Yandex.",
                    )
                } else {
                    local(
                        "Поиск доступен в медиатеке. Нажмите на строку для ручного подбора.",
                        "Search is limited to your library. Select a row to choose a match.",
                    )
                },
            )
        }
        self.transfer_filters(ui);
        self.transfer_pages(ui);
        let r = &self.transfer.review;
        let slice = r
            .visible
            .iter()
            .skip(r.page * PAGE)
            .take(PAGE)
            .copied()
            .collect::<Vec<_>>();
        if slice.is_empty() {
            note(
                ui,
                local("Нет строк для этого фильтра", "No rows for this filter"),
            )
        }
        for i in slice {
            if i >= self.transfer.review.entries.len() {
                break;
            }
            self.transfer_review_row(ui, i)
        }
        self.transfer_pages(ui);
    }

    pub(super) fn transfer_editor(&mut self, ui: &mut Ui) {
        let i = self.transfer.editor.index;
        let e = &self.transfer.review.entries[i];
        let excluded = e["excluded"] == true;
        let current = self.transfer.review.item(self, &e["track"]).map(id_of);
        card(ui, |ui| {
            heading(ui, &format!("{} {}", local("Строка", "Row"), i + 1));
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.), Sense::hover());
            track_text(ui, r, &e["row"], false);
        });
        let r = field(
            ui,
            &mut self.transfer.editor.query,
            local("Исполнитель и название", "Artist and title"),
            250,
            &mut self.transfer.focus,
        );
        let submit = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let online = self.transfer_uid().is_some();
        let enabled = !self.transfer.editor.query.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                "Search",
                local("В медиатеке", "My library"),
                true,
                enabled,
            ) || submit
            {
                self.transfer.local_lookup()
            }
            if online
                && button(
                    ui,
                    "Search",
                    local("В Яндексе", "Yandex Music"),
                    false,
                    enabled,
                )
            {
                self.transfer_consent(true)
            }
            if button(
                ui,
                if excluded { "Undo2" } else { "CircleMinus" },
                if excluded {
                    local("Вернуть", "Restore")
                } else {
                    local("Пропустить", "Skip")
                },
                false,
                true,
            ) {
                self.transfer.skip(i)
            }
        });
        if self.transfer.view != View::Edit {
            return;
        }
        heading(
            ui,
            if self.transfer.editor.remote {
                local("Яндекс Музыка", "Yandex Music")
            } else {
                local("Варианты", "Matches")
            },
        );
        if self.transfer.editor.results.is_empty() {
            note(
                ui,
                local(
                    "Совпадений нет. Измените запрос или пропустите строку.",
                    "No matches. Edit the search or skip this row.",
                ),
            )
        }
        let mut chosen = None;
        for (n, item) in self.transfer.editor.results.iter().enumerate() {
            let Some(t) = self.transfer.review.item(self, item) else {
                continue;
            };
            let title = self.resolve(t);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 59.), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            let id = ui.make_persistent_id(("candidate", i, n));
            if row_hover(ui, r, id, title_of(&title)) {
                chosen = Some(item.clone())
            }
            let p = ui.painter();
            icon(
                p,
                if current.as_deref() == Some(&id_of(t)) {
                    "Check"
                } else if t["file"].is_string() {
                    "FileMusic"
                } else {
                    "Disc3"
                },
                pos2(r.left() + 21., r.center().y),
                17.,
                WHITE,
            );
            track_text(
                ui,
                rect(r.left() + 42., r.top() + 7., r.width() - 77., 45.),
                &title,
                false,
            );
            icon(
                p,
                "ChevronRight",
                pos2(r.right() - 18., r.center().y),
                15.,
                MUTED,
            )
        }
        if let Some(item) = chosen {
            self.transfer.choose(item)
        }
    }

    pub(super) fn transfer_confirm(&mut self, ui: &mut Ui) {
        let details = &self.transfer.confirm;
        let old = &self.transfer.review.progress;
        let merge = (details["resume"] == true
            && old["slots"].is_string()
            && self.transfer.review.count(Filter::Ready) > self.transfer.review.saved())
            || details["legacy"]["list"].is_object();
        let help = if merge {
            local(
                "Можно добавить недостающие записи в исходные позиции. Ранее сохранённые треки останутся на месте.",
                "Fill the gaps in the original order. Previously saved tracks stay in place.",
            )
        } else if details["duplicate"] == true {
            local(
                "Плейлист с тем же названием и порядком треков уже существует.",
                "A playlist with the same title and track order already exists.",
            )
        } else {
            local(
                "Уже есть похожий или изменённый плейлист. Чтобы сохранить его, создайте отдельную копию.",
                "A similar or modified playlist exists. Create a separate copy to keep the original.",
            )
        };
        card(ui, |ui| {
            heading(ui, &self.transfer.review.title);
            note(ui, help)
        });
        ui.horizontal_wrapped(|ui| {
            if merge
                && button(
                    ui,
                    "ListPlus",
                    local("Дополнить список", "Complete playlist"),
                    true,
                    true,
                )
            {
                self.transfer_save(false)
            }
            if button(
                ui,
                "Copy",
                local("Создать копию", "Create copy"),
                !merge,
                true,
            ) {
                self.transfer_save(true)
            }
            if button(
                ui,
                "Check",
                local("Оставить как есть", "Keep original"),
                false,
                true,
            ) {
                self.navigate("library")
            }
        });
    }
}
