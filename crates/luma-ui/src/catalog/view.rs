use super::actions::Action;
use super::catalog_grid::{Grid, tabs};
use super::*;

pub(super) fn shuffled(mut tracks: Vec<Value>, seed: u64) -> Vec<Value> {
    let mut random = seed | 1;
    for end in (1..tracks.len()).rev() {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        let i = ((random as u128 * (end + 1) as u128) >> 64) as usize;
        tracks.swap(i, end);
    }
    tracks
}

fn summary(item: &Value, kind: &str) -> String {
    let mut parts = Vec::new();
    if let Some(artist) = item["artist"].as_str().filter(|v| !v.is_empty()) {
        parts.push(artist.to_owned());
    }
    if let Some(version) = item["tracks"][0]["version"]
        .as_str()
        .filter(|s| kind == "trackDetails" && !s.is_empty())
    {
        parts.push(version.to_owned());
    }
    if !key(&item["year"]).is_empty() {
        parts.push(key(&item["year"]));
    }
    let count = rows(&item["tracks"]).len();
    if kind != "trackDetails" && count > 0 {
        parts.push(format!("{count} {}", say("треков", "tracks")));
    }
    if kind.starts_with("local") {
        parts.push(say("На устройстве", "On this device").to_owned());
    } else if matches!(kind, "playlist" | "artist" | "album") {
        parts.push(say("Яндекс Музыка", "Yandex Music").to_owned());
    }
    parts.join(" · ")
}

impl Luma {
    /// Resolve personalized edits only once per change. Keep the provider's
    /// original record available for the editor and "reset" action.
    fn apply_display_album(&mut self) {
        if self.nav.page != "album" || !self.remote["collection"].is_object() {
            return;
        }
        let next = self.data.guard("albumEdits");
        if matches!((&self.catalog_state.album_edits, &next), (Some(old), Some(new)) if old.ptr_eq(new))
        {
            return;
        }
        self.catalog_state.album_edits = next;
        let saved = &self.data["albumEdits"][&self.nav.target];
        if saved["tracks"].is_array() && id_of(saved) == self.nav.target {
            if self.catalog_state.source_album.is_none() {
                self.catalog_state.source_album = Some(self.remote["collection"].take());
                self.remote["collection"] = saved.clone();
                self.temp["filterKey"] = Value::Null;
            } else if self.remote["collection"] != *saved {
                self.remote["collection"] = saved.clone();
                self.temp["filterKey"] = Value::Null;
            }
        } else if let Some(original) = self.catalog_state.source_album.take() {
            self.remote["collection"] = original;
            self.temp["filterKey"] = Value::Null;
        }
    }

    fn catalog_header(&mut self, ui: &mut Ui) {
        let page = self.nav.page.as_str();
        let data = &self.remote["collection"];
        let artist = matches!(page, "artist" | "localArtist");
        let verified = data["verified"] == true;
        let explicit = page == "trackDetails" && data["tracks"][0]["explicit"] == true;
        let title = string(&data["title"]);
        let desc = summary(data, page);
        let image = string(&data["cover"]).to_owned();
        let narrow = ui.available_width() < 495. || ui.available_height() < 410.;
        let height = if narrow { 92. } else { 125. };
        let (r, out) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let p = ui.painter();
        let d = height - 12.;
        let cover = rect(r.left() + 4., r.top() + 6., d, d);
        let x = cover.right() + if narrow { 14. } else { 22. };
        let w = (r.right() - x - 8.).max(8.);
        let y = r.center().y;
        let caption = caption(page);
        let heading = if title.is_empty() { caption } else { title };
        let size = if narrow { 22. } else { 31. };
        let space = if narrow { 26. } else { 34. };
        let top = y - space;
        line(p, rect(x, top - 10., w, 20.), caption, 12.5, true, MUTED);
        let badge_x = x + width(p, caption, 12.5, true) + 13.;
        if verified && badge_x + 10. < r.right() {
            icon(p, "CheckCircle2", pos2(badge_x, top), 15., WHITE);
            ui.interact(
                center(pos2(badge_x, top), 21., 21.),
                out.id.with("verified"),
                Sense::hover(),
            )
            .on_hover_text(say("Подтверждённый артист", "Verified artist"));
        }
        if explicit && badge_x + 19. < r.right() {
            let rect = center(pos2(badge_x + 3., top), 18., 15.);
            p.rect_filled(rect, 4., white(42));
            text(
                p,
                rect.center(),
                Align2::CENTER_CENTER,
                "E",
                11.,
                true,
                WHITE,
            );
            ui.interact(rect, out.id.with("explicit"), Sense::hover())
                .on_hover_text(say("Ненормативная лексика", "Explicit lyrics"));
        }
        let title_rect = rect(x, y - size * 0.65, w, size * 1.3);
        line(p, title_rect, heading, size, true, WHITE);
        if width(p, heading, size, true) > w {
            ui.interact(title_rect, out.id.with("caption"), Sense::hover())
                .on_hover_text(heading);
        }
        line(p, rect(x, y + space - 9., w, 20.), &desc, 13., false, MUTED);
        let radius = if artist { d * 0.5 } else { 16. };
        shadow(p, cover, radius, 50);
        self.cover_path(p, cover, &image, radius);
    }

    fn catalog_actions(&mut self, ui: &mut Ui) {
        if self.action_progress(ui) {
            return;
        }
        let page = self.nav.page.clone();
        let target = self.nav.target.clone();
        let count = rows(&self.remote["collection"]["tracks"]).len();
        ui.horizontal_wrapped(|ui| {
            if page == "artist" {
                let following = self.data["following"][&target].is_object();
                let label = if following {
                    say("Не следить за релизами", "Unfollow releases")
                } else {
                    say("Следить за релизами", "Follow releases")
                };
                if pill(ui, if following { "Check" } else { "Plus" }, label, false) {
                    self.toggle_follow(&target);
                }
                if following && glyph(ui, "Disc3", say("Новые релизы", "New releases"), false)
                {
                    self.navigate("releases");
                    return;
                }
            }
            if matches!(page.as_str(), "album" | "trackDetails" | "localAlbum") {
                let data = &self.remote["collection"];
                let source = if page == "trackDetails" {
                    &data["tracks"][0]
                } else {
                    data
                };
                if let Some(route) = self.track_route(source, true)
                    && pill(ui, "UserRound", say("К артисту", "Artist"), false)
                {
                    self.open_catalog_card(&route);
                    return;
                }
                if page == "trackDetails"
                    && let Some(route) =
                        self.track_route(&self.remote["collection"]["tracks"][0], false)
                    && pill(ui, "Disc3", say("К альбому", "Album"), false)
                {
                    self.open_catalog_card(&route);
                    return;
                }
            }
            if count > 0 {
                if matches!(page.as_str(), "artist" | "trackDetails" | "album") {
                    // Native "similar" accepts a track ID, never an artist, UID or file name.
                    // Use the first playable top track as the seed, matching 3.x.
                    let seed = rows(&self.remote["collection"]["tracks"]).iter().find(|t| {
                        !t["file"].is_string() && t["unavailable"] != true && service_id(&id_of(t))
                    });
                    if let Some(track) = seed
                        && glyph(
                            ui,
                            "Radio",
                            if page == "artist" {
                                say("Волна по артисту", "Artist radio")
                            } else {
                                say("Похожие треки", "Track radio")
                            },
                            false,
                        )
                    {
                        self.start_wave(Some(track.clone()));
                    }
                }
                if count > 1 && glyph(ui, "Shuffle", say("Перемешать", "Shuffle"), false)
                {
                    self.begin_catalog_action(Action::Shuffle);
                }
                if glyph(
                    ui,
                    "ListPlus",
                    say("Слушать следующими", "Play next"),
                    false,
                ) {
                    self.begin_catalog_action(Action::Next);
                }
                if glyph(
                    ui,
                    "Timer",
                    say("Микс на время", "Timed mix"),
                    self.nav.drawer == "mix",
                ) {
                    self.temp["discoveryMix"] = Value::Null;
                    self.drawer("mix");
                }
                if glyph(
                    ui,
                    "Copy",
                    say("Скопировать в свой плейлист", "Copy to your own playlist"),
                    false,
                ) {
                    self.begin_catalog_action(Action::Copy);
                }
            }
            if page == "album"
                && glyph(
                    ui,
                    "Pencil",
                    say("Подменить альбом", "Customize album"),
                    false,
                )
            {
                if let Some(source) = self.catalog_state.source_album.take() {
                    self.file_album_edit(&source);
                    self.catalog_state.source_album = Some(source);
                } else {
                    let source = self.remote["collection"].take();
                    self.file_album_edit(&source);
                    self.remote["collection"] = source;
                }
            }
        });
    }

    pub(crate) fn catalog_view(&mut self, ui: &mut Ui) {
        if self.nav.page == "releases" {
            self.release_view(ui);
            return;
        }
        if matches!(self.nav.page.as_str(), "localArtist" | "localAlbum")
            && !self.collect_catalog(ui, "albums", "year")
        {
            return;
        }
        if let Some(error) = self.temp["errors"]["collection"].as_str() {
            message(ui, error);
            ui.horizontal_wrapped(|ui| {
                if pill(ui, "RefreshCw", say("Повторить", "Retry"), false) {
                    self.retry_catalog_page();
                }
                if self.nav.page == "playlist"
                    && self.remote["account"].is_null()
                    && pill(
                        ui,
                        "UserRound",
                        say("Войти в Яндекс", "Sign in to Yandex"),
                        true,
                    )
                {
                    self.begin_login();
                }
            });
            return;
        }
        if !self.remote["collection"]["tracks"].is_array() {
            ui.horizontal(|ui| {
                ui.spinner();
                message(ui, say("Загрузка…", "Loading…"));
            });
            return;
        }
        self.apply_display_album();
        let serial = self.catalog_state.serial;
        let current = self.nav.page.clone();
        self.catalog_header(ui);
        if current == "playlist" {
            self.saved_playlist_notice(ui);
        }
        self.catalog_actions(ui);
        if self.nav.page != current || self.catalog_state.serial != serial {
            return;
        }
        ui.add_space(5.);
        let data = &self.remote["collection"];
        let n = rows(&data["tracks"]).len();
        if matches!(current.as_str(), "artist" | "localArtist") {
            let mut labels = Vec::new();
            if n > 0 {
                labels.push(("tracks", say("Треки", "Tracks")));
            }
            if !rows(&data["albums"]).is_empty() {
                labels.push(("albums", say("Альбомы", "Albums")));
            }
            if !rows(&data["artists"]).is_empty() {
                labels.push(("artists", say("Похожие артисты", "Similar artists")));
            }
            if !string(&data["bio"]).trim().is_empty() {
                labels.push(("bio", say("Об артисте", "Biography")));
            }
            if !labels.is_empty() {
                let old = self.temp["catalogSection"].clone();
                if labels.len() == 1 {
                    self.temp["catalogSection"] = json!(labels[0].0);
                } else {
                    tabs(ui, "artist-tabs", &mut self.temp["catalogSection"], &labels);
                }
                if old != self.temp["catalogSection"] {
                    self.temp["catalogPageSize"] = json!(100);
                }
            }
            ui.add_space(5.);
            match string(&self.temp["catalogSection"]) {
                "albums" => {
                    self.catalog_grid(ui, Grid::Details("albums"), "artist-albums");
                    return;
                }
                "artists" => {
                    self.catalog_grid(ui, Grid::Details("artists"), "artist-similar");
                    return;
                }
                "bio" => {
                    ScrollArea::vertical()
                        .id_salt(("artist-bio", &self.nav.target))
                        .show(ui, |ui| {
                            ui.add_space(5.);
                            ui.add(
                                Label::new(
                                    RichText::new(string(&self.remote["collection"]["bio"]))
                                        .font(font(16., false))
                                        .color(MUTED),
                                )
                                .wrap(),
                            );
                        });
                    return;
                }
                _ => {}
            }
        }
        if n > 0 {
            self.track_table(ui, n);
        } else {
            message(ui, say("Пока нет треков", "No tracks yet"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shuffle_is_repeatable_and_keeps_each_occurrence() {
        let src: Vec<_> = (0..60).map(|i| json!(i / 2)).collect();
        let mut next = shuffled(src.clone(), 888);
        assert_ne!(src, next);
        assert_eq!(next, shuffled(src.clone(), 888));
        next.sort_by_key(|v| v.as_u64());
        assert_eq!(next, src);
        assert!(shuffled(vec![], 0).is_empty());
    }
}
