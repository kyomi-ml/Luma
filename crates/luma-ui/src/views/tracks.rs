use crate::{
    Luma,
    discover::{glyph, pill, say},
    id_of,
    kit::*,
    rows, string,
};
use eframe::egui::*;
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

impl Luma {
    /// A click on the current recording is a transport command, including
    /// while paused or still opening. Keep its original queue and position.
    pub(crate) fn toggle_current_row(&mut self, track: &Value) -> bool {
        if track["id"].is_null() || self.player.active["id"] != track["id"] {
            return false;
        }
        self.control("toggle");
        true
    }

    pub(crate) fn favorite_view(&mut self) {
        self.catalog_favorite_view();
    }
    pub fn list_index(&self) -> Option<usize> {
        rows(&self.data["lists"])
            .iter()
            .position(|v| id_of(v) == self.nav.target)
    }
    pub fn collection(&self) -> &Value {
        match self.nav.page.as_str() {
            "files" | "library" if self.indexed_library() => &self.temp["librarySlots"],
            "files" | "history" | "queue" => &self.data[&self.nav.page],
            "chart" | "browse" => &self.remote["chart"],
            "library" => match string(&self.temp["libraryTab"]) {
                "local" => &self.data["files"],
                "liked" => self.favorite_rows(),
                "history" => &self.data["history"],
                _ => &Value::Null,
            },
            "list" => self
                .list_index()
                .map(|n| &self.data["lists"][n]["tracks"])
                .unwrap_or(&Value::Null),
            "shared" => rows(&self.profile["shared"])
                .iter()
                .find(|v| crate::lists::shared_key(v) == self.nav.target)
                .map(|v| &v["tracks"])
                .unwrap_or(&Value::Null),
            "album" | "artist" | "playlist" | "localArtist" | "localAlbum" | "trackDetails" => {
                &self.remote["collection"]["tracks"]
            }
            "search" if self.temp["catalogSearchTab"] == "episodes" => {
                &self.remote["search"]["episodes"]
            }
            "search" => &self.temp["searchResults"],
            "likes" => self.favorite_rows(),
            "smart" | "discover" | "sense" | "mix" => &self.temp["generated"],
            _ => &Value::Null,
        }
    }
    pub(crate) fn track_at(&self, index: usize) -> &Value {
        match self.nav.page.as_str() {
            "search" if self.temp["catalogSearchTab"] == "episodes" => {
                &self.remote["search"]["episodes"][index]
            }
            "search" => self.search_track(index),
            "files" | "library" if self.indexed_library() => self.library_track(index),
            "likes" => self.favorite_track(index),
            "library" if self.temp["libraryTab"] == "liked" => self.favorite_track(index),
            _ => &self.collection()[index],
        }
    }
    fn view_title(&self) -> &str {
        match self.nav.page.as_str() {
            "library" => tr("Медиатека"),
            "likes" => tr("Мне нравится"),
            "files" => tr("Мои файлы"),
            "history" => tr("История"),
            "search" => tr("Результаты поиска"),
            "chart" => tr("Чарт Яндекс Музыки"),
            "browse" => tr("Поиск"),
            "stats" => tr("Статистика"),
            "tools" => tr("Качество и дубли"),
            "queue" => tr("Очередь"),
            "sense" => "Sense",
            "discover" => tr("Открытия"),
            "smart" => tr("Умные плейлисты"),
            "mix" => tr("Микс на время"),
            "list" => self
                .list_index()
                .map(|i| string(&self.data["lists"][i]["title"]))
                .unwrap_or(tr("Плейлист")),
            "shared" => tr("Общий плейлист"),
            _ => string(&self.remote["collection"]["title"]),
        }
    }
    fn add_from_device(&mut self, ui: &mut Ui) {
        if pill(ui, "FolderOpen", say("Добавить файлы", "Add files"), false) {
            self.add_files();
        }
        if pill(ui, "FolderPlus", say("Добавить папку", "Add folder"), false) {
            self.navigate("files");
            self.folder_choose(false);
        }
    }

    fn library_shortcuts(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (route, symbol, name) in [
                ("likes", "Heart", say("Мне нравится", "Favorites")),
                ("history", "History", say("История", "History")),
            ] {
                if pill(ui, symbol, name, false) {
                    self.navigate(route);
                    return;
                }
            }
        });
    }

    fn browse_home(&mut self, ui: &mut Ui) {
        ScrollArea::vertical()
            .id_salt(("browse", self.epoch))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(8., 8.);
                message(
                    ui,
                    say(
                        "Нет в каталоге? Добавьте запись с компьютера.",
                        "Can’t find a track? Add it from your computer.",
                    ),
                );
                ui.horizontal_wrapped(|ui| self.add_from_device(ui));
                if self.nav.page != "browse" {
                    return;
                }
                if self.settings()["privateMode"] == true || self.temp["queryLocal"] == true {
                    message(
                        ui,
                        say(
                            "Поисковый запрос остаётся на этом компьютере.",
                            "Your query stays on this device.",
                        ),
                    );
                }
                let n = rows(&self.data["files"]).len();
                if n > 0 {
                    ui.add_space(8.);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr("Медиатека")).font(font(19., true)));
                        if pill(ui, "ChevronRight", say("Все треки", "All tracks"), false) {
                            self.navigate("files");
                        }
                    });
                    if self.nav.page != "browse" {
                        return;
                    }
                    let height = 54. * self.spacing_ratio();
                    self.track_preparation(ui);
                    let mut play = None;
                    for i in 0..n.min(5) {
                        let t = self.resolve(&self.data["files"][i]);
                        let (r, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), height),
                            Sense::hover(),
                        );
                        if self.song_row(ui, r, ("browse-files", self.epoch, i), &t, None)
                            && !self.toggle_current_row(&t)
                        {
                            play = Some(i);
                        }
                    }
                    self.table_playback(n, play, true);
                }
                self.browse_albums(ui);
            });
    }

    fn collection_empty(&mut self, ui: &mut Ui, page: &str) {
        let busy = match page {
            "search" => self.search_in_progress(),
            "likes" => self.favorites_busy(),
            "chart" => !self.temp["retrieving"]["chart"].is_null(),
            _ => false,
        };
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                message(ui, say("Загрузка…", "Loading…"));
            });
            return;
        }
        let (symbol, headline, hint) = match page {
            "likes" => (
                "Heart",
                say(
                    "Здесь будут любимые треки",
                    "Your favorites will appear here",
                ),
                say(
                    "Нажмите на сердце рядом с треком, чтобы добавить его сюда.",
                    "Select the heart next to a track to add it here.",
                ),
            ),
            "history" => (
                "History",
                say("Пока нет прослушиваний", "No listening history yet"),
                if self.settings()["privateMode"] == true {
                    say(
                        "В приватном режиме история не сохраняется.",
                        "History is off in private mode.",
                    )
                } else {
                    say(
                        "Здесь появятся треки, которые вы слушали.",
                        "Tracks you’ve played will appear here.",
                    )
                },
            ),
            "search" => (
                "Search",
                say("Ничего не найдено", "No matches"),
                say(
                    "Попробуйте другое название или добавьте свой файл.",
                    "Try a different title or add a file from your computer.",
                ),
            ),
            "chart" => (
                "Music",
                say("Чарт недоступен", "Chart unavailable"),
                say(
                    "Сохранённые файлы доступны без сети.",
                    "You can still play your saved files offline.",
                ),
            ),
            _ => (
                "FolderOpen",
                say("В медиатеке пока нет треков", "Your library is empty"),
                say(
                    "Добавьте музыку с компьютера или выберите трек в поиске.",
                    "Add music from your computer or select a track in Search.",
                ),
            ),
        };
        ui.add_space(14.);
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(32., 32.), Sense::hover());
            icon(ui.painter(), symbol, r.center(), 20., MUTED);
            ui.label(RichText::new(headline).font(font(17., true)));
        });
        message(ui, hint);
        if matches!(page, "search" | "files") {
            return;
        }
        if page == "chart" {
            if pill(ui, "RefreshCw", say("Повторить", "Retry"), false) {
                self.fetch("chart", json!([]), "chart");
            }
        } else if pill(ui, "Search", say("Найти музыку", "Find music"), false) {
            self.navigate("browse");
        }
    }

    pub(super) fn collection_page(&mut self, ui: &mut Ui, _r: Rect) {
        let page = self.nav.page.clone();
        let title = self.view_title().to_owned();
        ui.spacing_mut().item_spacing = vec2(8., 9.);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(title).font(font(
                if ui.available_width() < 440. {
                    24.
                } else {
                    29.
                },
                true,
            )));
            match page.as_str() {
                "files" => self.files_actions(ui),
                "browse" => {
                    if pill(ui, "Search", say("Ввести запрос", "Enter a query"), true) {
                        self.nav.search_focus = true;
                    }
                }
                "search" => self.add_from_device(ui),
                "library" => {
                    if pill(ui, "FolderOpen", say("Добавить файлы", "Add files"), false)
                    {
                        self.add_files();
                    }
                }
                "history" => self.history_options(ui),
                _ => {}
            }
        });
        if page != self.nav.page {
            return;
        }
        match page.as_str() {
            "browse" => {
                self.browse_home(ui);
                return;
            }
            "library" => {
                self.table_sections(ui);
                match string(&self.temp["libraryTab"]) {
                    "artists" | "albums" => {
                        self.catalog_library(ui, self.temp["libraryTab"] == "artists");
                        return;
                    }
                    "lists" => {
                        ScrollArea::vertical()
                            .id_salt(("playlists", self.epoch))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                self.library_shortcuts(ui);
                                if self.nav.page == "library" {
                                    self.catalog_playlist_status(ui);
                                    self.library_lists(ui);
                                }
                            });
                        return;
                    }
                    _ => {}
                }
            }
            "search" => {
                ui.horizontal_wrapped(|ui| self.search_controls(ui));
                if page != self.nav.page || self.catalog_search_cards(ui) {
                    return;
                }
            }
            "likes" => self.catalog_likes(ui),
            _ => {}
        }
        if page != self.nav.page || !self.table_collect(ui) {
            return;
        }
        let count = rows(self.collection()).len();
        if count == 0 {
            self.collection_empty(ui, &page);
            return;
        }
        self.track_table(ui, count);
    }
    /// An ID can occur more than once in a Yandex playlist. Match its ordinal
    /// in the filtered rows to the same ordinal in the original queue, as in
    /// local lists. Only look it up when the current ID is actually on screen.
    fn provider_playing_slot(&mut self, visible: usize) -> Option<usize> {
        let id = &self.player.active["id"];
        let index = self.player.index;
        let cached = &self.temp["playlistPlaying"];
        // filterKey includes the route, profile, query and queue/catalog revisions.
        if cached["filter"] == self.temp["filterKey"]
            && cached["index"] == index
            && cached["id"] == *id
        {
            return cached["slot"].as_u64().map(|n| n as usize);
        }
        let prior = rows(&self.data["queue"]).get(..index)?;
        let occurrence = prior.iter().filter(|t| t["id"] == *id).count();
        let tracks = self.collection();
        let filtered = &self.temp["filtered"];
        let slot = (0..visible)
            .filter(|&n| {
                let i = filtered[n].as_u64().unwrap_or(n as u64) as usize;
                tracks[i]["id"] == *id
            })
            .nth(occurrence);
        self.temp["playlistPlaying"] = json!({
            "filter":self.temp["filterKey"], "index":index, "id":id, "slot":slot
        });
        slot
    }

    /// Virtualized table shared by album pages, search, library and queue.
    /// Keyboard navigation uses logical slots, preserving repeated occurrences.
    pub(crate) fn track_table(&mut self, ui: &mut Ui, count: usize) {
        let page = self.nav.page.clone();
        let mut start = None;
        let old_filter = self.nav.filter.clone();
        let wide = ui.available_width() >= 410.;
        ui.horizontal_wrapped(|ui| {
            if pill(ui, "PlayFill", say("Слушать", "Play"), true) {
                start = Some(0);
            }
            let w = (ui.available_width() - if wide { 112. } else { 30. }).clamp(92., 288.);
            let filter_name = say("Фильтр", "Filter");
            let edit = ui.add(
                TextEdit::singleline(&mut self.nav.filter)
                    .desired_width(w)
                    .hint_text(filter_name),
            );
            if !self.nav.filter.is_empty()
                && (glyph(ui, "X", say("Очистить фильтр", "Clear filter"), false)
                    || edit.has_focus()
                        && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)))
            {
                self.nav.filter.clear();
                edit.request_focus();
            }
            let active = self.nav.filter == old_filter
                && !self.nav.filter.trim().is_empty()
                && self.temp["filtered"].is_array();
            let caption = if active {
                format!("{} / {}", rows(&self.temp["filtered"]).len(), count)
            } else {
                format!("{} {}", count, track_unit(count))
            };
            message(ui, &caption);
        });
        let filter = self.nav.filter.trim().to_lowercase();
        if !self.filter_tracks(ui, count, &filter) {
            return;
        }
        let visible = if filter.is_empty() {
            count
        } else {
            rows(&self.temp["filtered"]).len()
        };
        if visible == 0 {
            message(
                ui,
                say(
                    "По этому фильтру ничего не найдено.",
                    "No tracks match this filter.",
                ),
            );
            return;
        }
        if page != "queue" && self.playlist_bulk_ui(ui) {
            return;
        }
        if page == "queue" {
            self.queue_rows(ui, visible, false);
            if let Some(slot) = start.filter(|s| *s < visible) {
                let i = self.temp["filtered"][slot].as_u64().unwrap_or(slot as u64) as usize;
                self.select_slot(i, 0.);
            }
            return;
        }
        let tab = match page.as_str() {
            "search" => string(&self.temp["catalogSearchTab"]),
            "library" => string(&self.temp["libraryTab"]),
            _ => "",
        };
        let row_id = ui.make_persistent_id((
            "music-rows",
            &page,
            &self.nav.target,
            self.epoch,
            tab,
            &filter,
            (page == "search")
                .then(|| self.nav.target.parse::<u64>().ok())
                .flatten(),
        ));
        self.track_preparation(ui);
        let mut scroll = ScrollArea::vertical()
            .id_salt(row_id)
            .auto_shrink([false, false]);
        let height = 54. * self.spacing_ratio();
        ui.spacing_mut().item_spacing.y = 2.;
        let jump = (ui.available_height() / (height + 2.)).floor().max(1.) as usize;
        let old = ui.data(|d| d.get_temp::<usize>(row_id));
        let next = old
            .filter(|&n| n < visible && ui.memory(|m| m.has_focus(Id::new((row_id, n)))))
            .and_then(|n| {
                ui.input_mut(|input| {
                    let mut down = |k| input.consume_key(Modifiers::NONE, k);
                    if down(Key::ArrowDown) {
                        Some((n + 1).min(visible - 1))
                    } else if down(Key::ArrowUp) {
                        Some(n.saturating_sub(1))
                    } else if down(Key::PageDown) {
                        Some((n + jump).min(visible - 1))
                    } else if down(Key::PageUp) {
                        Some(n.saturating_sub(jump))
                    } else if down(Key::Home) {
                        Some(0)
                    } else if down(Key::End) {
                        Some(visible - 1)
                    } else {
                        None
                    }
                })
            });
        if let Some(target) = next {
            let frame = ui.data(|d| d.get_temp::<std::ops::Range<usize>>(row_id.with("viewport")));
            if !frame.is_some_and(|range| range.contains(&target)) {
                scroll = scroll
                    .vertical_scroll_offset(target.saturating_sub(jump / 2) as f32 * (height + 2.));
            }
            ui.memory_mut(|m| {
                m.move_focus(FocusDirection::None);
                m.request_focus(Id::new((row_id, target)));
            });
        }
        scroll.show_rows(ui, height, visible, |ui, range| {
            ui.data_mut(|d| d.insert_temp(row_id.with("viewport"), range.clone()));
            for n in range {
                let i = self.temp["filtered"][n].as_u64().unwrap_or(n as u64) as usize;
                let t = self.resolve(self.track_at(i));
                let (r, _) = ui.allocate_exact_size(
                    vec2((ui.available_width() - 9.).max(40.), height),
                    Sense::hover(),
                );
                let focused = ui.memory(|m| m.has_focus(Id::new((row_id, n))));
                if focused {
                    ui.data_mut(|d| d.insert_temp(row_id, n));
                    if next == Some(n) {
                        ui.scroll_to_rect(r, None);
                    }
                }
                let number = (r.width() >= 360.).then_some(n + 1);
                self.catalog_state.row_source =
                    (t["changed"] == true).then(|| self.track_at(i).clone());
                let current = !t["id"].is_null()
                    && self.player.active["id"] == t["id"]
                    && (page != "playlist" || self.provider_playing_slot(visible) == Some(n));
                if self.song_row_at(ui, r, (row_id, n), &t, number, current) {
                    if current {
                        self.control("toggle");
                    } else {
                        start = Some(n);
                    }
                }
                self.catalog_state.row_source = None;
                if self.temp["filterKey"].is_null() {
                    break;
                }
            }
        });
        self.table_playback(visible, start, false);
    }
}
fn track_unit(n: usize) -> &'static str {
    if n == 1 {
        return say("трек", "track");
    }
    match (n % 100, n % 10) {
        (11..=14, _) => say("треков", "tracks"),
        (_, 1) => say("трек", "tracks"),
        (_, 2..=4) => say("трека", "tracks"),
        _ => say("треков", "tracks"),
    }
}
