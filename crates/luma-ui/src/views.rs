use crate::{Luma, kit::*, num, string};
use eframe::egui::*;
use serde_json::{Value, json};
use std::time::Instant;
mod overlays;
mod queue;
pub(crate) mod search;
mod tracks;

impl Luma {
    pub(crate) fn on_navigate(&mut self) {
        self.files_enter();
        self.lists_enter();
        if self.nav.page != "transfer" {
            self.transfer = Default::default();
            self.temp["transferListId"] = Value::Null;
            self.temp["transferMode"] = Value::Null;
            self.temp["transferService"] = Value::Null;
            self.temp["transferLink"] = Value::Null;
        }
        match self.nav.page.as_str() {
            "settings" => self.settings_entry(),
            "artist" | "album" | "playlist" | "trackDetails" | "releases" | "localArtist"
            | "localAlbum" => self.catalog_enter(),
            "likes" => self.favorite_view(),
            _ => {}
        }
    }
    pub(crate) fn tick_views(&mut self) {
        self.search_tick();
        self.updates_tick();
        self.catalog_tick();
        self.files_tick();
        self.lyrics_tick();
        self.discovery_tick();
        let now = Instant::now();
        if let Some(at) = self.nav.requested {
            if now >= at {
                self.nav.requested = None;
                self.lookup(false);
            } else {
                crate::motion::repaint_in(&self.context, at - now);
            }
        }
    }
    pub(crate) fn body(&mut self, ui: &mut Ui, r: Rect) {
        let page = self.nav.page.clone();
        let key = (
            page.clone(),
            self.nav.target.clone(),
            self.nav.prefs.clone(),
            self.epoch,
        );
        match page.as_str() {
            "settings" => self.settings_page(ui, r),
            "artist" | "album" | "playlist" | "trackDetails" | "releases" | "localArtist"
            | "localAlbum" => self.catalog_view(ui),
            "transfer" => self.transfer_view(ui),
            "tools" => self.files_view(ui),
            "list" | "shared" => self.playlist_view(ui),
            "queue" => self.queue_page(ui),
            "sense" | "smart" | "discover" | "mix" => {
                ScrollArea::vertical().id_salt(key).show(ui, |ui| {
                    ui.set_width(r.width());
                    self.discovery_view(ui, &page);
                });
            }
            "home" => {
                ScrollArea::vertical()
                    .id_salt(key)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(r.width());
                        self.home(ui);
                    });
            }
            _ => self.collection_page(ui, r),
        }
    }
    pub(crate) fn add_files(&mut self) {
        self.files_pick()
    }
    pub(crate) fn new_playlist(&mut self) {
        self.temp["listName"] = json!("");
        self.temp["listFocus"] = Value::Null;
        self.temp["attachTrack"] = Value::Null;
        self.modal("create");
    }
    pub(crate) fn stage(&mut self, ui: &mut Ui, r: Rect) {
        self.listening_room(ui, r);
    }
    pub fn song_row(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        id: impl std::hash::Hash,
        t: &Value,
        number: Option<usize>,
    ) -> bool {
        let current = !t["id"].is_null() && self.player.active["id"] == t["id"];
        self.song_row_at(ui, r, id, t, number, current)
    }
    pub(crate) fn song_row_at(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        id: impl std::hash::Hash,
        t: &Value,
        number: Option<usize>,
        current: bool,
    ) -> bool {
        if !ui.is_rect_visible(r) {
            return false;
        }
        let p = ui.painter().clone();
        let id = Id::new(id);
        let availability = self.saved_song_label(t);
        let title = string(&t["title"]);
        let accessible = availability.map(|label| format!("{title} · {label}"));
        let resp = hit(
            ui,
            r,
            id,
            accessible.as_deref().unwrap_or(title),
            Sense::click(),
        );
        let hover = anim(ui.ctx(), id.with("hover"), resp.hovered(), 0.125);
        if current || hover > 0. {
            p.rect_filled(
                r,
                12.,
                white((hover * 14.) as u8 + if current { 18 } else { 0 }),
            );
        }
        let h = r.height();
        let mut x = r.left() + 8.;
        let compact = r.width() < 388.;
        if let Some(n) = number
            && r.width() >= 360.
        {
            let space = if n >= 10_000 { 50. } else { 34. };
            text(
                &p,
                pos2(x + space - 8., r.center().y),
                Align2::RIGHT_CENTER,
                &n.to_string(),
                12.,
                false,
                MUTED,
            );
            x += space;
        }
        let d = (h - 10.).min(43.);
        let art = center(pos2(x + d * 0.5, r.center().y), d, d);
        self.cover(&p, art, t, 8.);
        if hover > 0. || current && self.player.playing {
            p.rect_filled(art, 8., black((hover * 102.) as u8));
            icon(
                &p,
                if current && self.player.playing {
                    "PauseFill"
                } else {
                    "PlayFill"
                },
                art.center(),
                17.,
                WHITE,
            );
        }
        x += d + 12.;
        let artist = string(&t["artist"]);
        let subtitle = availability.map(|label| {
            if artist.is_empty() {
                label.to_owned()
            } else {
                format!("{label} · {artist}")
            }
        });
        let end = r.right() - if compact { 82. } else { 132. };
        let wide = r.width() > 670.;
        let body = if wide {
            r.width() * 0.40
        } else {
            (end - x).max(0.)
        };
        line(
            &p,
            rect(x, r.center().y - 20., body, 20.),
            string(&t["title"]),
            13.5,
            true,
            WHITE,
        );
        line(
            &p,
            rect(x, r.center().y, body, 20.),
            subtitle.as_deref().unwrap_or(artist),
            12.5,
            false,
            MUTED,
        );
        if wide {
            line(
                &p,
                rect(x + body + 22., r.top(), end - x - body - 32., h),
                string(&t["album"]),
                12.5,
                false,
                MUTED,
            );
        }
        let time = num(&t["seconds"], 0.);
        if !compact && time > 0. {
            text(
                &p,
                r.right_center() - vec2(88., 0.),
                Align2::RIGHT_CENTER,
                &clock(time),
                12.,
                false,
                MUTED,
            );
        }
        let liked = self.liked(t);
        if tool(
            ui,
            center(r.right_center() - vec2(57., 0.), 31., 31.),
            id.with("fav"),
            if liked { "HeartFill" } else { "Heart" },
            "Мне нравится",
            liked,
        )
        .clicked()
        {
            self.toggle_like(t.clone());
            return false;
        }
        if tool(
            ui,
            center(r.right_center() - vec2(21., 0.), 31., 31.),
            id.with("more"),
            "Ellipsis",
            "Ещё",
            false,
        )
        .clicked()
            || resp.secondary_clicked()
        {
            self.temp["selected"] = t.clone();
            self.modal("track");
            return false;
        }
        if !resp.clicked_by(PointerButton::Primary) {
            return resp.clicked();
        }
        // egui counts successive clicks across widgets. Only coalesce clicks
        // on the same occurrence of the same recording.
        let row = id.with((self.epoch, crate::id_of(t)));
        let now = ui.input(|i| i.time);
        let delay = ui.ctx().options(|o| o.input_options.max_double_click_delay);
        ui.data_mut(|data| {
            let key = Id::new("last-song-click");
            let last = data.get_temp::<(Id, f64)>(key);
            data.insert_temp(key, (row, now));
            !last.is_some_and(|(prev, time)| prev == row && now - time < delay)
        })
    }
}
