use super::*;

/// A shared moving selector. Narrow views wrap at whole labels, so a long
/// translation cannot push a button outside the interactive region.
pub(super) fn tabs(ui: &mut Ui, slot: &str, value: &mut Value, items: &[(&str, &str)]) {
    if items.is_empty() {
        return;
    }
    if !items.iter().any(|(key, _)| *value == *key) {
        *value = json!(items[0].0);
    }
    let w = ui.available_width().max(48.);
    let id = ui.make_persistent_id(("catalog-tabs", slot));
    let mut x = 0.;
    let mut y = 0.;
    let mut regions = Vec::with_capacity(items.len());
    for (field, label) in items {
        let d = (width(ui.painter(), label, 13., true) + 26.).clamp(48., w);
        if x > 0. && x + d > w {
            x = 0.;
            y += 37.;
        }
        regions.push((*field, *label, rect(x, y, d, 33.)));
        x += d + 5.;
    }
    let (all, _) = ui.allocate_exact_size(vec2(w, y + 33.), Sense::hover());
    let mut selected = Rect::NOTHING;
    let mut responses = Vec::new();
    let mut dragging = false;
    for &(key, name, r) in &regions {
        let r = r.translate(all.min.to_vec2());
        let res = hit(ui, r, id.with(key), name, Sense::click_and_drag());
        if res.clicked() {
            *value = json!(key);
        }
        dragging |= res.dragged() || res.drag_stopped();
        responses.push(res);
    }
    if let Some(i) = responses.iter().position(Response::has_focus) {
        let next = ui.input_mut(|input| {
            if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                Some((i + 1) % regions.len())
            } else if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                Some((i + regions.len() - 1) % regions.len())
            } else if input.consume_key(Modifiers::NONE, Key::Home) {
                Some(0)
            } else if input.consume_key(Modifiers::NONE, Key::End) {
                Some(regions.len() - 1)
            } else {
                None
            }
        });
        if let Some(next) = next {
            *value = json!(regions[next].0);
            // egui resolves cardinal navigation after painting. We have
            // already selected a logical neighbor (potentially on a new row).
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
            responses[next].request_focus();
        }
    }
    if dragging
        && let Some(p) = ui.input(|i| i.pointer.interact_pos())
        && let Some(&(key, _, _)) = regions
            .iter()
            .find(|(_, _, r)| r.translate(all.min.to_vec2()).contains(p))
    {
        *value = json!(key);
    }
    for (key, _, r) in &regions {
        if *value == *key {
            selected = *r;
            break;
        }
    }
    let paint = ui.painter();
    if selected.is_positive() {
        let follow = |tag: &str, v: f32| {
            if motion() {
                ui.ctx().animate_value_with_time(
                    id.with(tag),
                    v,
                    if dragging { 0.06 } else { 0.19 },
                )
            } else {
                v
            }
        };
        let left = follow("left", selected.left());
        let right = follow("right", selected.right());
        let top = follow("top", selected.top());
        let stretch = ((selected.left() - left).abs() * 0.10).min(8.);
        let area = rect(
            (left - stretch).max(0.),
            top,
            (right - left + stretch * 2.).min(w - (left - stretch).max(0.)),
            33.,
        );
        lens(paint, area.translate(all.min.to_vec2()));
    }
    for ((key, name, r), res) in regions.into_iter().zip(responses) {
        let area = r.translate(all.min.to_vec2());
        let active = *value == key;
        res.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, res.enabled(), active, name)
        });
        let hover = anim(ui.ctx(), res.id.with("hover"), res.hovered(), 0.12);
        if hover > 0. && !active {
            paint.rect_filled(area, 16., white((hover * 14.) as u8));
        }
        line(
            paint,
            area.shrink2(vec2(13., 0.)),
            name,
            13.,
            true,
            if active {
                WHITE
            } else {
                MUTED.lerp_to_gamma(WHITE, hover)
            },
        );
    }
}
#[derive(Clone, Copy)]
pub(super) enum Grid {
    Library,
    Details(&'static str),
}
impl Luma {
    fn grid_item(&self, source: Grid, index: usize) -> Value {
        match source {
            Grid::Library => self
                .catalog_state
                .library
                .cards
                .get(index)
                .map(local::Card::as_json)
                .unwrap_or_default(),
            Grid::Details(field) => self.remote["collection"][field][index].clone(),
        }
    }

    fn item_card(&mut self, ui: &mut Ui, r: Rect, id: Id, card: &Value) -> bool {
        if !r.is_positive() || !ui.is_rect_visible(r) {
            return false;
        }
        let kind = string(&card["kind"]);
        let artist = matches!(kind, "artist" | "localArtist");
        let title = string(&card["title"]);
        let title = if title.is_empty() {
            caption(kind)
        } else {
            title
        };
        let response = raw_hit(ui, r, id, title, Sense::click());
        let hover = anim(ui.ctx(), id.with("hover"), response.hovered(), 0.18);
        let press = anim(
            ui.ctx(),
            id.with("press"),
            response.is_pointer_button_down_on(),
            0.09,
        );
        let inset = 7. - hover * 2. + press * 2.;
        let d = (r.width() - inset * 2.).max(8.);
        let cover = rect(r.left() + inset, r.top() + inset, d, d);
        let radius = if artist { d * 0.5 } else { 16. };
        let p = ui.painter();
        if hover > 0. {
            p.rect_filled(r, 19., white((hover * 12.) as u8));
        }
        shadow(p, cover, radius, 47);
        self.cover(p, cover, card, radius);
        if hover > 0. && !artist {
            let at = cover.right_bottom() - vec2(23., 23.);
            p.circle_filled(at, 14., black((hover * 129.) as u8));
            icon(p, "ChevronRight", at, 16., white((hover * 249.) as u8));
        }
        let x = r.left() + 8.;
        let y = r.top() + r.width() + 1.;
        let w = (r.width() - 16.).max(4.);
        line(p, rect(x, y, w, 21.), title, 14., true, WHITE);
        let mut meta = Vec::new();
        if let Some(name) = card["artist"].as_str().filter(|v| !v.is_empty()) {
            meta.push(name.to_owned());
        }
        if kind.starts_with("local") || kind == "list" {
            meta.push(say("На устройстве", "On this device").to_owned());
        }
        if !key(&card["year"]).is_empty() {
            meta.push(key(&card["year"]));
        } else if let Some(n) = card["count"].as_u64() {
            meta.push(format!("{n} {}", say("треков", "tracks")));
        }
        if meta.is_empty() {
            meta.push(caption(kind).into());
        }
        line(
            p,
            rect(x, y + 21., w, 18.),
            &meta.join(" · "),
            12.5,
            false,
            MUTED,
        );
        response.on_hover_text(title).clicked()
    }
    pub(super) fn catalog_grid(&mut self, ui: &mut Ui, source: Grid, slot: &str) {
        let len = match source {
            Grid::Library => self.catalog_state.library.cards.len(),
            Grid::Details(field) => rows(&self.remote["collection"][field]).len(),
        };
        if len == 0 {
            if self.nav.page == "search" && self.temp["catalogBusy"] == true {
                ui.spinner();
                message(ui, say("Ищу музыку…", "Searching…"));
            } else if self.nav.page == "library" {
                message(
                    ui,
                    say(
                        "Альбомы и артисты появятся здесь, когда вы добавите файлы, плейлисты или любимые треки.",
                        "Add files, playlists or favorites to see artists and albums here.",
                    ),
                );
            } else {
                message(ui, say("Ничего не найдено", "No matches"));
            }
            return;
        }
        let page = self.temp["catalogPageSize"]
            .as_u64()
            .unwrap_or(100)
            .clamp(100, 1_000_000) as usize;
        let visible = len.min(page);
        let width = (ui.available_width() - 12.).max(80.);
        let columns = ((width / 158.).floor() as usize).clamp(if width >= 230. { 2 } else { 1 }, 8);
        let w = (width / columns as f32).min(250.);
        let row_height = w + 49.;
        let n = visible.div_ceil(columns);
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 9.;
        let scope = (
            self.epoch,
            self.nav.page.clone(),
            self.nav.target.clone(),
            slot,
        );
        ScrollArea::vertical()
            .id_salt(&scope)
            .auto_shrink([false, false])
            .show_rows(
                ui,
                row_height,
                n + usize::from(len > visible),
                |ui, range| {
                    for row in range {
                        if row == n {
                            if pill(
                                ui,
                                "Plus",
                                &format!(
                                    "{} · {}",
                                    say("Показать ещё", "Show more"),
                                    (len - visible).min(100)
                                ),
                                false,
                            ) {
                                self.temp["catalogPageSize"] = json!(page + 100);
                            }
                            break;
                        }
                        let (r, out) =
                            ui.allocate_exact_size(vec2(width, row_height), Sense::hover());
                        for column in 0..columns {
                            let i = row * columns + column;
                            if i >= visible {
                                break;
                            }
                            let item = self.grid_item(source, i);
                            let x = r.left() + w * column as f32;
                            if self.item_card(
                                ui,
                                rect(x, r.top(), w - 3., r.height()),
                                out.id.with((slot, i)),
                                &item,
                            ) {
                                open = Some(item);
                            }
                        }
                    }
                },
            );
        if let Some(card) = open {
            self.open_catalog_card(&card);
        }
    }
    pub(crate) fn catalog_library(&mut self, ui: &mut Ui, artists: bool) {
        let field = if artists { "artists" } else { "albums" };
        let order = if artists {
            "title".to_owned()
        } else {
            tabs(
                ui,
                "album-order",
                &mut self.temp["catalogAlbumOrder"],
                &[
                    ("title", say("По названию", "Title")),
                    ("artist", say("По артисту", "Artist")),
                    ("year", say("По году", "Year")),
                ],
            );
            string(&self.temp["catalogAlbumOrder"]).to_owned()
        };
        if self.collect_catalog(ui, field, &order) {
            self.catalog_grid(ui, Grid::Library, field);
        }
    }
    pub(crate) fn catalog_search_cards(&mut self, ui: &mut Ui) -> bool {
        let private = self.temp["queryLocal"] == true || self.settings()["privateMode"] == true;
        let mut options = vec![
            ("tracks", say("Треки", "Tracks")),
            ("albums", say("Альбомы", "Albums")),
            ("artists", say("Артисты", "Artists")),
            ("playlists", say("Плейлисты", "Playlists")),
        ];
        if !private {
            options.push(("episodes", say("Эпизоды", "Episodes")));
        }
        let previous = self.temp["catalogSearchTab"].clone();
        tabs(
            ui,
            "search-categories",
            &mut self.temp["catalogSearchTab"],
            &options,
        );
        if previous != self.temp["catalogSearchTab"] {
            self.nav.filter.clear();
            self.temp["filterKey"] = Value::Null;
        }
        if private {
            message(
                ui,
                say(
                    "Поисковый запрос остаётся на этом компьютере.",
                    "Your query stays on this device.",
                ),
            );
        }
        let field = string(&self.temp["catalogSearchTab"]).to_owned();
        if matches!(field.as_str(), "tracks" | "episodes") {
            self.catalog_state.library.release();
            if self.temp["catalogBusy"] == true {
                ui.horizontal(|ui| {
                    ui.spinner();
                    message(ui, say("Ищу в каталоге…", "Searching the catalog…"));
                });
            }
            return false;
        }
        if self.collect_catalog(ui, &field, "title") {
            self.catalog_grid(ui, Grid::Library, &field);
        }
        true
    }
    pub(crate) fn table_sections(&mut self, ui: &mut Ui) {
        let previous = self.temp["libraryTab"].clone();
        tabs(
            ui,
            "library-sections",
            &mut self.temp["libraryTab"],
            &[
                ("lists", say("Списки", "Playlists")),
                ("tracks", say("Треки", "Tracks")),
                ("artists", say("Артисты", "Artists")),
                ("albums", say("Альбомы", "Albums")),
            ],
        );
        if previous != self.temp["libraryTab"] {
            self.nav.filter.clear();
            self.temp["filterKey"] = Value::Null;
            self.temp["catalogPageSize"] = Value::Null;
            if self.temp["libraryTab"] == "tracks" {
                self.catalog_favorite_view();
            }
        }
    }
    pub(crate) fn browse_albums(&mut self, ui: &mut Ui) {
        if self.settings()["privateMode"] == true || self.temp["queryLocal"] == true {
            return;
        }
        let mut ids = HashSet::new();
        let albums=rows(&self.remote["chart"]).iter().filter_map(|t|{
            let id=key(&t["albumId"]);
            if !service_id(&id)||!ids.insert(id.clone()){return None;}
            Some(json!({"id":id,"kind":"album","title":t["album"],"artist":t["artist"],"cover":t["cover"],"year":t["year"]}))
        }).take(10).collect::<Vec<_>>();
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(say("Альбомы из чарта", "Chart albums")).font(font(19., true)));
            if !albums.is_empty() && pill(ui, "ChevronRight", say("Чарт", "Chart"), false) {
                self.navigate("chart");
            }
        });
        if albums.is_empty() {
            if !self.temp["retrieving"]["chart"].is_null() {
                ui.spinner();
            } else {
                message(
                    ui,
                    say(
                        "Чарт временно недоступен. Файлы на компьютере можно слушать без сети.",
                        "The chart is unavailable. You can still play your files offline.",
                    ),
                );
                if pill(
                    ui,
                    "RefreshCw",
                    say("Повторить загрузку", "Try again"),
                    false,
                ) {
                    self.fetch("chart", json!([]), "chart");
                }
            }
            return;
        }
        let width = (ui.available_width() - 8.).max(60.);
        let cols = ((width / 166.) as usize).clamp(if width > 242. { 2 } else { 1 }, 5);
        let side = (width / cols as f32).min(251.);
        for (row, group) in albums.chunks(cols).enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(width, side + 51.), Sense::hover());
            if ui.is_rect_visible(r) {
                for (col, card) in group.iter().enumerate() {
                    let r = rect(r.left() + side * col as f32, r.top(), side, side + 51.);
                    if self.item_card(ui, r, Id::new(("chart-album", self.epoch, row, col)), card) {
                        self.open_catalog_card(card);
                        return;
                    }
                }
            }
        }
    }
}
