//! The cursor points to a stable identity, not an array index. Incoming
//! provider suggestions may be inserted while the keyboard is in use.
use super::*;
use crate::chrome::SECTIONS;
use rank::Terms;

#[derive(Default)]
pub(super) struct Menu {
    query: Option<String>,
    rows: Vec<Row>,
    selected: Option<String>,
    scroll: bool,
    previous: Option<Id>,
    composing: bool,
    english: bool,
}
impl Menu {
    pub(super) fn invalidate(&mut self) {
        self.query = None;
    }
    pub(super) fn reset(&mut self) {
        self.invalidate();
        self.selected = None;
        self.rows.clear();
        self.scroll = false;
    }
    fn selected_index(&self, command: bool) -> Option<usize> {
        match &self.selected {
            Some(key) => self.rows.iter().position(|row| row.key == *key),
            None if command && !self.rows.is_empty() => Some(0),
            _ => None,
        }
    }
    fn move_cursor(&mut self, down: bool, command: bool) {
        let size = self.rows.len();
        if size == 0 {
            return;
        }
        let index = match self.selected_index(command) {
            Some(i) if down => (i + 1) % size,
            Some(i) => (i + size - 1) % size,
            None if down => 0,
            None => size - 1,
        };
        self.selected = Some(self.rows[index].key.clone());
        self.scroll = true;
    }
}
enum Action {
    Play(Value),
    Open(Value),
    Route(&'static str),
    Drawer(&'static str),
    Sleep(bool),
    Undo,
    Profile(String),
    Prefs(&'static str),
    History(bool),
    Clear,
    Results,
}
struct Row {
    key: String,
    symbol: &'static str,
    title: String,
    hint: String,
    action: Action,
}
impl Row {
    fn new(
        key: impl Into<String>,
        symbol: &'static str,
        title: impl Into<String>,
        hint: impl Into<String>,
        action: Action,
    ) -> Self {
        Self {
            key: key.into(),
            symbol,
            title: title.into(),
            hint: hint.into(),
            action,
        }
    }
    fn removable(&self) -> bool {
        matches!(self.action, Action::History(_))
    }
}
fn ranked(items: Vec<(Row, String)>, term: &str, terms: &Terms, count: usize) -> Vec<Row> {
    if term.is_empty() {
        return items.into_iter().map(|(r, _)| r).take(count).collect();
    }
    let mut scores: Vec<_> = items
        .into_iter()
        .filter_map(|(r, keywords)| {
            terms
                .score(&r.title, &r.hint, &keywords, usize::MAX)
                .map(|score| (score, r))
        })
        .collect();
    scores.sort_by_key(|(score, _)| *score);
    scores.into_iter().take(count).map(|(_, r)| r).collect()
}

impl Luma {
    fn quick_commands(&self, output: &mut Vec<Row>, term: &str, terms: &Terms, command: bool) {
        let group = say("Действия", "Actions");
        let mut actions = vec![
            (
                Row::new(
                    "lyrics",
                    "Mic2",
                    say("Открыть текст", "Open lyrics"),
                    group,
                    Action::Drawer("lyrics"),
                ),
                "lyrics текст песни".to_owned(),
            ),
            (
                Row::new(
                    "queue",
                    "ListMusic",
                    say("Открыть очередь", "Open queue"),
                    group,
                    Action::Drawer("queue"),
                ),
                "queue очередь".to_owned(),
            ),
            (
                Row::new(
                    "sleep",
                    "Timer",
                    say("Таймер на 30 минут", "Sleep after 30 minutes"),
                    group,
                    Action::Sleep(true),
                ),
                "sleep timer таймер сна".to_owned(),
            ),
        ];
        if self.player.sleep.is_some() || self.player.at_end {
            actions.push((
                Row::new(
                    "wake",
                    "Timer",
                    say("Выключить таймер", "Turn off sleep timer"),
                    group,
                    Action::Sleep(false),
                ),
                String::new(),
            ));
        }
        if self.can_undo_quick_sound() {
            actions.push((
                Row::new(
                    "undo",
                    "Undo2",
                    say("Вернуть прежний звук", "Restore previous sound"),
                    group,
                    Action::Undo,
                ),
                String::new(),
            ));
        }
        for (page, icon, title, words) in [
            (
                "stats",
                "ChartNoAxesColumn",
                say("Статистика", "Statistics"),
                "replay statistics итоги",
            ),
            (
                "library",
                "Library",
                say("Медиатека", "Library"),
                "playlists плейлисты",
            ),
            (
                "likes",
                "Heart",
                say("Мне нравится", "Favorites"),
                "favorite liked избранное лайки",
            ),
            (
                "history",
                "History",
                say("История", "History"),
                "history recent",
            ),
            (
                "files",
                "FolderOpen",
                say("Мои файлы", "My files"),
                "files local папка локальные",
            ),
            ("home", "House", say("Главная", "Home"), "home"),
            (
                "releases",
                "Disc3",
                say("Новые релизы", "New releases"),
                "releases followed подписки",
            ),
            (
                "transfer",
                "FileInput",
                say("Перенос музыки", "Transfer music"),
                "import export импорт экспорт",
            ),
            ("sense", "Sparkles", "Sense", "по настроению mood"),
            (
                "discover",
                "Compass",
                say("Открытия", "Discover"),
                "discover рекомендации",
            ),
            (
                "smart",
                "ListFilter",
                say("Умные плейлисты", "Smart playlists"),
                "smart rules правила",
            ),
        ] {
            actions.push((
                Row::new(page, icon, title, group, Action::Route(page)),
                words.to_owned(),
            ));
        }
        let count = if command { usize::MAX } else { 3 };
        output.extend(ranked(actions, term, terms, count));
        let profiles = self
            .quick_sound_profiles()
            .into_iter()
            .map(|(key, name)| {
                (
                    Row::new(
                        format!("sound/{key}"),
                        "AudioLines",
                        name,
                        say("Профиль звука", "Sound profile"),
                        Action::Profile(key),
                    ),
                    String::new(),
                )
            })
            .collect();
        output.extend(ranked(profiles, term, terms, count));
        let settings = SECTIONS
            .iter()
            .map(|&(field, label, icon, keywords)| {
                (
                    Row::new(
                        format!("prefs/{field}"),
                        icon,
                        tr(label),
                        say("Настройки", "Settings"),
                        Action::Prefs(field),
                    ),
                    keywords.to_owned(),
                )
            })
            .collect();
        output.extend(ranked(settings, term, terms, count));
    }

    fn quick_music(&self, output: &mut Vec<Row>, term: &str, terms: &Terms) {
        let suggestions = &self.search_state.suggestions;
        if !term.is_empty() && suggestions.title == term {
            let local = &suggestions.files.hits;
            let remote = self
                .search_state
                .preview
                .as_ref()
                .filter(|p| p.search == self.search_for(term))
                .map_or(&[][..], |p| rows(&p.data["tracks"]));
            let mut seen = HashSet::new();
            for i in 0..5 {
                let track = local
                    .get(i)
                    .map(|&(score, index)| (score, &self.data["files"][index]));
                let found = remote.get(i).map(|t| (0, t));
                let renamed = suggestions
                    .renamed
                    .hits
                    .get(i)
                    .and_then(|&(score, slot)| self.renamed_source(slot).map(|t| (score, t)));
                for (score, t) in track.into_iter().chain(renamed).chain(found) {
                    let id = id_of(t);
                    if id.is_empty() || !seen.insert(id.clone()) {
                        continue;
                    }
                    let mut display = t.clone();
                    self.file_display(&mut display);
                    let mut hint = string(&display["artist"]).to_owned();
                    let extra = if score >= 400 {
                        say("Похожее написание", "Similar spelling")
                    } else if score >= 240 {
                        say("Другая раскладка", "Different keyboard layout")
                    } else {
                        ""
                    };
                    if !extra.is_empty() {
                        if !hint.is_empty() {
                            hint.push_str(" · ")
                        }
                        hint.push_str(extra);
                    }
                    output.push(Row::new(
                        format!("track/{id}"),
                        "Music2",
                        string(&display["title"]),
                        hint,
                        Action::Play(t.clone()),
                    ));
                }
            }
            for artist in [true, false] {
                for &(_, i) in local {
                    if let Some(item) = self.track_route(&self.data["files"][i], artist)
                        && terms
                            .score(string(&item["title"]), "", "", usize::MAX)
                            .is_some()
                    {
                        let icon = if artist { "UserRound" } else { "Disc3" };
                        let label = if artist {
                            say("Артист", "Artist")
                        } else {
                            say("Альбом", "Album")
                        };
                        output.push(Row::new(
                            id_of(&item),
                            icon,
                            string(&item["title"]).to_owned(),
                            label,
                            Action::Open(item),
                        ));
                        break;
                    }
                }
            }
            for &(_, i) in &suggestions.lists.hits {
                let list = &self.data["lists"][i];
                output.push(Row::new(
                    format!("list/{}", id_of(list)),
                    "ListMusic",
                    string(&list["title"]),
                    say("Плейлист", "Playlist"),
                    Action::Open(json!({"kind":"list","id":list["id"]})),
                ));
            }
        }
        if self.settings()["privateMode"] == true {
            return;
        }
        let needle = term.to_lowercase();
        let recent = query::recent(&self.data["searchHistory"], 20);
        for entry in recent
            .iter()
            .filter(|entry| string(&entry["text"]).to_lowercase().contains(&needle))
            .take(if term.is_empty() { 5 } else { 2 })
        {
            let title = string(&entry["text"]);
            let private = entry["source"] == "На устройстве";
            let hint = if private {
                say("Только на устройстве", "On this device only")
            } else {
                say("Недавний запрос", "Recent search")
            };
            output.push(Row::new(
                format!("recent/{title}"),
                "Clock3",
                title,
                hint,
                Action::History(private),
            ));
        }
        if term.is_empty() && !recent.is_empty() {
            output.push(Row::new(
                "clear",
                "X",
                say("Очистить историю поиска", "Clear search history"),
                "",
                Action::Clear,
            ));
        }
    }
    fn prepare_quick(&mut self) {
        if self.search_state.menu.query.as_deref() == Some(&self.nav.query)
            && self.search_state.menu.english == english()
        {
            return;
        }
        let raw = self.nav.query.trim();
        let command = raw.starts_with('>');
        let term = if command { raw[1..].trim() } else { raw };
        let mut output = Vec::new();
        if term.encode_utf16().count() <= 160 && !query::sensitive(&self.nav.query) {
            let terms = Terms::new(term);
            if !command {
                self.quick_music(&mut output, term, &terms);
            }
            if command || !term.is_empty() {
                self.quick_commands(&mut output, term, &terms, command);
                if !command {
                    output.push(Row::new(
                        "all",
                        "Search",
                        say("Все результаты", "All results"),
                        "Enter",
                        Action::Results,
                    ));
                }
            }
        }
        let menu = &mut self.search_state.menu;
        if menu.query.as_deref().is_some_and(|s| s != self.nav.query) {
            menu.selected = None;
        }
        menu.query = Some(self.nav.query.clone());
        menu.english = english();
        menu.rows = output;
    }

    pub(super) fn dismiss_quick(&mut self, restore: bool) {
        self.temp["quick"] = json!(false);
        self.nav.requested = None;
        self.search_state.edited = false;
        self.search_state.suggestions = Default::default();
        self.search_state.menu.reset();
        if self.nav.query.trim_start().starts_with('>') {
            self.nav.query.clear();
        }
        let previous = self.search_state.menu.previous.take();
        self.context.memory_mut(|m| {
            m.surrender_focus(Id::new("search-text"));
            if restore && let Some(previous) = previous {
                m.request_focus(previous);
            }
        });
    }

    fn remove_quick(&mut self, index: usize) {
        if let Some(row) = self
            .search_state
            .menu
            .rows
            .get(index)
            .filter(|r| r.removable())
        {
            let text = row.title.clone();
            self.keep_recent(&text, true);
            self.search_state.menu.reset();
            self.nav.search_focus = true;
        }
    }

    fn choose_quick(&mut self, index: usize) {
        if index >= self.search_state.menu.rows.len() {
            return;
        }
        let row = self.search_state.menu.rows.swap_remove(index);
        let query = self.nav.query.trim().to_owned();
        self.dismiss_quick(false);
        match row.action {
            Action::Play(track) => {
                self.keep_recent(&query, false);
                self.play_rows(Value::Array(vec![track]), 0, false);
            }
            Action::Open(item) => self.open_catalog_card(&item),
            Action::Route(page) => {
                if page == "library" {
                    self.temp["libraryTab"] = json!("lists");
                }
                self.navigate(page)
            }
            Action::Drawer(page) => {
                if self.nav.drawer != page {
                    self.drawer(page);
                }
            }
            Action::Sleep(on) => {
                self.player.at_end = false;
                self.player.sleep = on.then(|| Instant::now() + Duration::from_secs(1800));
                self.action("sleep", if on { json!([1800]) } else { json!([null]) });
                self.notice(row.title);
            }
            Action::Undo => self.undo_quick_sound(),
            Action::Profile(id) => {
                if self.apply_quick_sound(&id) {
                    self.notice(row.title);
                }
            }
            Action::Prefs(field) => {
                self.nav.prefs = field.to_owned();
                self.nav.search_settings.clear();
                if self.nav.page == "settings" {
                    self.settings_entry();
                } else {
                    self.navigate("settings");
                }
            }
            Action::History(local) => {
                if local {
                    self.temp["privateSearch"] = json!(row.title.trim());
                }
                self.nav.query = row.title;
                self.run_search();
            }
            Action::Clear => {
                self.put("searchHistory", json!([]));
                self.nav.search_focus = true;
            }
            Action::Results => self.run_search(),
        }
    }

    fn open_commands(&mut self) {
        self.nav.query = "> ".into();
        self.nav.stage = false;
        self.nav.search_focus = true;
        self.temp["quick"] = json!(true);
        self.nav.requested = None;
        self.search_state.suggestions = Default::default();
        self.search_state.menu.reset();
        self.context.request_repaint();
    }

    pub(crate) fn quick_submit(&mut self) {
        if self.search_state.menu.composing {
            return;
        }
        if self.temp["quick"] == true {
            self.prepare_quick();
            let command = self.nav.query.trim_start().starts_with('>');
            if let Some(index) = self.search_state.menu.selected_index(command) {
                self.choose_quick(index);
                return;
            }
            if command {
                return;
            }
        }
        self.run_search();
    }

    pub(crate) fn quick_keys(&mut self, ctx: &Context) {
        let command_key =
            ctx.input_mut(|input| input.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::P));
        if command_key || ctx.input(|i| i.modifiers.command && i.key_pressed(Key::K)) {
            self.search_state.menu.previous = ctx
                .memory(|m| m.focused())
                .filter(|id| *id != Id::new("search-text"));
            if command_key {
                self.open_commands();
            }
            return;
        }
        if self.temp["quick"] != true {
            return;
        }
        ctx.input(|i| {
            for event in &i.events {
                if let eframe::egui::Event::Ime(event) = event {
                    self.search_state.menu.composing =
                        matches!(event, ImeEvent::Enabled | ImeEvent::Preedit(_));
                }
            }
        });
        if self.search_state.menu.composing {
            return;
        }
        let key = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if key(Key::Escape) {
            self.dismiss_quick(true);
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Tab)) {
            self.dismiss_quick(false);
            return;
        }
        self.prepare_quick();
        let command = self.nav.query.trim_start().starts_with('>');
        if !self.search_state.menu.rows.is_empty() {
            if key(Key::ArrowDown) {
                self.search_state.menu.move_cursor(true, command);
            } else if key(Key::ArrowUp) {
                self.search_state.menu.move_cursor(false, command);
            } else if let Some(i) = self.search_state.menu.selected_index(command)
                && self.search_state.menu.rows[i].removable()
                && key(Key::Delete)
            {
                self.remove_quick(i);
            }
        }
        if key(Key::Enter) {
            self.quick_submit();
        }
    }

    pub(crate) fn quick_search(&mut self, ctx: &Context, r: Rect, _focused: bool) {
        if self.temp["quick"] != true {
            return;
        }
        self.prepare_quick();
        if self.nav.query.trim().is_empty() && self.search_state.menu.rows.is_empty() {
            return;
        }
        let bounds = ctx.content_rect();
        let available = (bounds.bottom() - r.bottom() - 30.).max(60.);
        let width = (r.width().max(430.)).min((bounds.width() - 24.).max(120.));
        let pos = pos2(
            r.left()
                .min(bounds.right() - width - 12.)
                .max(bounds.left() + 12.),
            r.bottom() + 8.,
        );
        let command = self.nav.query.trim_start().starts_with('>');
        let selected = self.search_state.menu.selected_index(command);
        let scroll = std::mem::take(&mut self.search_state.menu.scroll);
        let mut choose = None;
        let mut remove = None;
        let area = Area::new(Id::new("quick-results"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .movable(false)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(25, 25, 26, 248))
                    .stroke(Stroke::new(1.0_f32, white(31)))
                    .corner_radius(18)
                    .shadow(Shadow {
                        color: black(95),
                        offset: [0, 7],
                        blur: 26,
                        spread: 1,
                    })
                    .inner_margin(9)
                    .show(ui, |ui| {
                        ui.set_width((width - 20.).max(70.));
                        ui.spacing_mut().item_spacing.y = 2.;
                        if self.search_state.menu.rows.is_empty() {
                            let guidance = if command {
                                say("Команд не найдено", "No commands found")
                            } else if query::destination(&self.nav.query).is_some() {
                                say("Enter · открыть ссылку", "Enter · open link")
                            } else if query::sensitive(&self.nav.query) {
                                say(
                                    "Личные адреса в поиск не отправляются.",
                                    "Private addresses are not sent to search.",
                                )
                            } else {
                                say("Enter · показать результаты", "Enter · show results")
                            };
                            message(ui, guidance);
                        }
                        ScrollArea::vertical()
                            .id_salt("quick-menu")
                            .max_height(available.min(516.))
                            .show(ui, |ui| {
                                for (i, row) in self.search_state.menu.rows.iter().enumerate() {
                                    let (rect, out) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 45.),
                                        Sense::hover(),
                                    );
                                    if selected == Some(i) && scroll {
                                        ui.scroll_to_rect(rect, None);
                                    }
                                    if !ui.is_rect_visible(rect) {
                                        continue;
                                    }
                                    let remove_area = if row.removable() { 38. } else { 0. };
                                    let click = hit(
                                        ui,
                                        rect.with_max_x(rect.right() - remove_area),
                                        out.id.with(&row.key),
                                        &row.title,
                                        Sense::click(),
                                    );
                                    let alpha = anim(
                                        ui.ctx(),
                                        click.id.with("hover"),
                                        click.hovered(),
                                        0.12,
                                    );
                                    let p = ui.painter();
                                    if selected == Some(i) {
                                        lens(p, rect.shrink(1.));
                                    } else if alpha > 0. {
                                        p.rect_filled(rect, 12., white((alpha * 14.) as u8));
                                    }
                                    icon(
                                        p,
                                        row.symbol,
                                        rect.left_center() + vec2(23., 0.),
                                        17.,
                                        MUTED,
                                    );
                                    let x = rect.left() + 47.;
                                    let w = rect.width() - 56. - remove_area;
                                    let y = rect.center().y;
                                    let single = row.hint.is_empty();
                                    line(
                                        p,
                                        crate::kit::rect(
                                            x,
                                            if single { y - 10. } else { y - 18. },
                                            w,
                                            20.,
                                        ),
                                        &row.title,
                                        13.5,
                                        true,
                                        WHITE,
                                    );
                                    if !single {
                                        line(
                                            p,
                                            crate::kit::rect(x, y + 1., w, 17.),
                                            &row.hint,
                                            12.,
                                            false,
                                            MUTED,
                                        );
                                    }
                                    if click.clicked() {
                                        choose = Some(i);
                                    }
                                    if row.removable()
                                        && tool(
                                            ui,
                                            center(rect.right_center() - vec2(19., 0.), 32., 32.),
                                            out.id.with("delete"),
                                            "X",
                                            say("Удалить запрос", "Remove query"),
                                            false,
                                        )
                                        .clicked()
                                    {
                                        remove = Some(i);
                                    }
                                }
                            });
                    });
            });
        if let Some(i) = choose {
            self.choose_quick(i);
        } else if let Some(i) = remove {
            self.remove_quick(i);
        } else if ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .hover_pos()
                    .is_some_and(|p| !area.response.rect.contains(p) && !r.contains(p))
        }) {
            self.dismiss_quick(false);
        }
    }
}
