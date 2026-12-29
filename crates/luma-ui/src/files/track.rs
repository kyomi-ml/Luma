//! Track overview and compact action rows for the dialog and active player.

use super::*;
use crate::num;
use egui::{Context, Frame, Id, Modal, Rect, ScrollArea, Sense, Ui, Vec2, vec2};

const GAP: f32 = 8.;

fn space(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_space(vec2(ui.available_width(), height)).1
}

fn item(ui: &mut Ui, r: Rect, symbol: &str, caption: &str, route: bool) -> bool {
    let id = ui.make_persistent_id(("track-action", symbol, caption));
    let clicked = row_hover(ui, r, id, caption);
    let p = ui.painter();
    icon(p, symbol, r.left_center() + vec2(20., 0.), 16., MUTED);
    let arrow = if route { 28. } else { 9. };
    line(
        p,
        rect(r.left() + 37., r.top(), r.width() - 37. - arrow, r.height()),
        caption,
        13.,
        true,
        WHITE,
    );
    if route {
        icon(
            p,
            "ChevronRight",
            r.right_center() - vec2(16., 0.),
            14.,
            QUIET,
        );
    }
    clicked
}

/// One target per row, shared with the playlist subview and title editor.
pub(crate) fn track_row(ui: &mut Ui, symbol: &str, caption: &str) -> bool {
    let r = space(ui, 38.);
    item(ui, r, symbol, caption, true)
}

fn pair(ui: &mut Ui, a: (&str, &str), b: (&str, &str), route: bool) -> (bool, bool) {
    let title_width = width(ui.painter(), a.1, 13., true).max(width(ui.painter(), b.1, 13., true));
    let min = if route { 66. } else { 48. };
    let (a_rect, b_rect) = if ui.available_width() < (title_width + min) * 2. + GAP {
        (space(ui, 38.), space(ui, 38.))
    } else {
        let r = space(ui, 38.);
        let w = (r.width() - GAP) * 0.5;
        (
            Rect::from_min_size(r.min, vec2(w, r.height())),
            Rect::from_min_size(r.min + vec2(w + GAP, 0.), vec2(w, r.height())),
        )
    };
    (
        item(ui, a_rect, a.0, a.1, route),
        item(ui, b_rect, b.0, b.1, route),
    )
}

impl Luma {
    pub(crate) fn track_modal(&mut self, ctx: &Context) {
        let mode = self.nav.modal.clone();
        let kind = mode.as_str();
        let title = match kind {
            "track-edit" => local("Название и обложка", "Title and cover"),
            "track-playlist" => local("Плейлисты", "Playlists"),
            _ => local("О треке", "About this track"),
        };
        let id = Id::new(("track-sheet", kind));
        let result = Modal::new(id)
            .frame(Frame::window(&ctx.style()).inner_margin(18))
            .show(ctx, |ui| {
                ui.set_width(424_f32.min((ctx.content_rect().width() - 60.).max(200.)));
                // Egui areas initially offer 400 points even on a large display.
                // Size the scroll viewport against the real window instead.
                ui.set_max_height((ctx.content_rect().height() - 72.).max(174.));
                ui.spacing_mut().item_spacing.y = GAP;
                let top = space(ui, 32.);
                label(
                    ui.painter(),
                    top.shrink2(vec2(1., 0.)),
                    title,
                    18.,
                    true,
                    WHITE,
                );
                if tool(
                    ui,
                    center(top.right_center() - vec2(16., 0.), 32., 32.),
                    id.with("close"),
                    "X",
                    "Закрыть",
                    false,
                )
                .clicked()
                {
                    ui.close();
                }
                ui.add_space(3.);
                ScrollArea::vertical()
                    .id_salt(id.with("body"))
                    .max_height((ctx.content_rect().height() - 115.).max(128.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width() - 3.).max(0.));
                        if kind == "track-edit" {
                            self.track_editor(ui);
                            return;
                        }
                        let mut t = self.temp["selected"].clone();
                        self.apply_track_appearance(&mut t);
                        if !t.is_object() {
                            message(ui, "Выберите трек");
                            return;
                        }
                        if kind == "track-playlist" {
                            self.track_hero(ui, &t, true);
                            Self::strip_track_appearance(&mut t);
                            self.playlist_add_ui(ui, &t);
                        } else {
                            self.track_sheet(ui, &t, false);
                        }
                    });
            });
        if result.should_close() && kind == self.nav.modal {
            if kind == "track-edit" {
                self.end_track_edit();
            }
            self.modal("");
        }
    }

    fn track_hero(&mut self, ui: &mut Ui, t: &Value, small: bool) {
        let size = if small {
            64.
        } else if ui.available_width() < 325. {
            86.
        } else {
            108.
        };
        let r = space(ui, size);
        let art = Rect::from_min_size(r.min, Vec2::splat(size));
        self.cover(ui.painter(), art, t, 15.);
        let gap = if small { 12. } else { 16. };
        let x = art.right() + gap;
        let w = (r.right() - x).max(0.);
        let h = if small { 24. } else { 29. };
        let mid = r.center().y + if small { -1. } else { 1. };
        let title = string(&t["title"]);
        let artist = string(&t["artist"]);
        let full = format!("{title}\n{artist}");
        ui.interact(r, ui.id().with("track-full-title"), Sense::hover())
            .on_hover_text(full);
        let p = ui.painter();
        line(
            p,
            rect(x, mid - if small { h } else { h + 13. }, w, h),
            title,
            if small { 16. } else { 20. },
            true,
            WHITE,
        );
        line(
            p,
            rect(x, mid - if small { 0. } else { 12. }, w, 23.),
            artist,
            14.,
            false,
            MUTED,
        );
        if !small {
            let time = num(&t["seconds"], 0.);
            let mut context = if t["file"].is_string() {
                local("На устройстве", "On this device")
            } else {
                local("Яндекс Музыка", "Yandex Music")
            }
            .to_owned();
            if time > 0. {
                context.push_str("  ·  ");
                context.push_str(&clock(time));
            }
            line(p, rect(x, mid + 16., w, 22.), &context, 12., false, QUIET);
        }
    }

    pub(crate) fn track_sheet(&mut self, ui: &mut Ui, t: &Value, drawer: bool) {
        if t.is_null() {
            message(ui, "Выберите трек");
            return;
        }
        ui.spacing_mut().item_spacing.y = GAP;
        self.track_hero(ui, t, false);
        ui.add_space(4.);
        let r = space(ui, 38.);
        let active = drawer && (self.player.playing || self.player.loading);
        let like = center(r.right_center() - vec2(19., 0.), 38., 38.);
        let w = (r.width() - like.width() - 2. * GAP) * 0.5;
        let primary = Rect::from_min_size(r.min, vec2(w, 38.));
        let edit = primary.translate(vec2(w + GAP, 0.));
        let id = ui.id().with("track-main");
        if btn(
            ui,
            primary,
            id.with("play"),
            if active { "PauseFill" } else { "PlayFill" },
            if active {
                local("Пауза", "Pause")
            } else {
                local("Слушать", "Play")
            },
            true,
        )
        .clicked()
        {
            if drawer {
                self.control("toggle");
            } else {
                self.play_rows(json!([t]), 0, false);
                ui.close();
            }
            return;
        }
        let edit_label = if self.files.appearance_saving {
            local("Сохранение…", "Saving…")
        } else {
            local("Изменить", "Edit")
        };
        if btn(ui, edit, id.with("edit"), "Pencil", edit_label, false)
            .on_hover_text(local("Изменить название и обложку", "Edit title and cover"))
            .clicked()
        {
            self.begin_track_edit(t);
            return;
        }
        let liked = self.liked(t);
        if tool(
            ui,
            like,
            id.with("like"),
            if liked { "HeartFill" } else { "Heart" },
            if liked {
                local("Убрать из любимых", "Remove from likes")
            } else {
                local("Мне нравится", "Like")
            },
            liked,
        )
        .clicked()
        {
            self.toggle_like(t.clone());
        }
        ui.add_space(4.);
        let (next, end) = pair(
            ui,
            ("ListStart", local("Следующим", "Play next")),
            ("ListEnd", local("В очередь", "Add to queue")),
            false,
        );
        if next || end {
            self.enqueue(vec![t.clone()], next);
            if !drawer {
                ui.close();
            }
            return;
        }

        if track_row(
            ui,
            "ListPlus",
            local("Добавить в плейлист", "Add to playlist"),
        ) {
            self.temp["selected"] = t.clone();
            self.modal("track-playlist");
            return;
        }
        if self.file_index(t).is_some()
            && track_row(
                ui,
                "CloudUpload",
                local("Загрузить в Яндекс Музыку", "Upload to Yandex Music"),
            )
        {
            self.file_upload_open(Some(t));
            return;
        }
        if !t["file"].is_string()
            && track_row(ui, "Radio", local("Похожие треки", "Similar tracks"))
        {
            let mut seed = t.clone();
            Self::strip_track_appearance(&mut seed);
            self.start_wave(Some(seed));
            if !drawer {
                ui.close();
            }
            return;
        }
        let album = self.track_route(t, false).is_some();
        let artist = self.track_route(t, true).is_some();
        if album || artist {
            let left = ("Disc3", local("Альбом", "Album"));
            let right = ("UserRound", local("Исполнитель", "Artist"));
            let (go_album, go_artist) = if album && artist {
                pair(ui, left, right, true)
            } else if album {
                (track_row(ui, left.0, left.1), false)
            } else {
                (false, track_row(ui, right.0, right.1))
            };
            if go_album || go_artist {
                self.open_track_collection(t, go_artist);
                return;
            }
        }
        if track_row(ui, "AudioLines", local("Версия трека", "Track version")) {
            let mut original = t.clone();
            Self::strip_track_appearance(&mut original);
            self.nav.modal.clear();
            self.nav.drawer.clear();
            self.file_details(&original);
            return;
        }
        if drawer {
            if track_row(
                ui,
                "Share2",
                local("Поделиться моментом", "Share this moment"),
            ) {
                self.share_time();
            }
            ui.add_space(3.);
            let details = [
                (local("Альбом", "Album"), string(&t["album"]).to_owned()),
                (local("Качество", "Quality"), self.player.label.clone()),
                (local("Жанр", "Genre"), key(&t["genre"])),
                (local("Формат", "Format"), key(&t["format"])),
                (local("Год", "Year"), key(&t["year"])),
                (local("Битрейт", "Bitrate"), key(&t["bitrate"])),
                (local("Частота", "Sample rate"), key(&t["sampleRate"])),
            ];
            for (name, value) in details {
                if value.is_empty() || value == "0" {
                    continue;
                }
                let row = space(ui, 20.);
                let w = row.width().min(300.) * 0.36;
                line(
                    ui.painter(),
                    rect(row.left(), row.top(), w - 5., row.height()),
                    name,
                    12.,
                    false,
                    MUTED,
                );
                line(
                    ui.painter(),
                    rect(row.left() + w, row.top(), row.width() - w, row.height()),
                    &value,
                    12.,
                    true,
                    WHITE,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, request};
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput, Shape};

    fn frame(a: &mut Luma, w: f32, h: f32, events: Vec<Event>) -> Vec<(String, Rect, Rect)> {
        let ctx = a.context.clone();
        let out = ctx.run(
            RawInput {
                screen_rect: Some(rect(0., 0., w, h)),
                events,
                ..Default::default()
            },
            |ctx| {
                if !a.nav.modal.is_empty() {
                    a.dialog(ctx)
                }
            },
        );
        out.shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    Rect::from_min_size(t.pos, t.galley.size()),
                    s.clip_rect,
                )),
                _ => None,
            })
            .collect()
    }
    fn click(a: &mut Luma, caption: &str) {
        frame(a, 1330., 875., vec![]);
        let labels = frame(a, 1330., 875., vec![]);
        let pos = labels
            .iter()
            .find(|(t, _, _)| t == caption)
            .unwrap_or_else(|| panic!("{caption:?} not found in {labels:?}"))
            .1
            .center();
        for pressed in [true, false] {
            frame(
                a,
                1330.,
                875.,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    }

    #[test]
    fn track_dialog_displays_last_action_on_first_open_and_editor_on_narrow_screen() {
        for en in [false, true] {
            let mut a = fixture();
            crate::kit::appearance(en, false, false);
            a.nav.page = "files".into();
            let mut t = a.data["files"][0].clone();
            t["title"] = "Long synthetic title ".repeat(20).into();
            t["artist"] = "An unusual performer".repeat(12).into();
            a.temp["selected"] = t;
            a.modal("track");
            for (w, h) in [(1330., 875.), (750., 680.), (372., 720.)] {
                frame(&mut a, w, h, vec![]);
                let labels = frame(&mut a, w, h, vec![]);
                let wanted = local("Версия трека", "Track version");
                let (_, r, clip) = labels
                    .iter()
                    .find(|(s, _, _)| s == wanted)
                    .unwrap_or_else(|| panic!("missing bottom action in {w}x{h}: {labels:?}"));
                assert!(
                    clip.expand(1.).contains_rect(*r),
                    "{r:?} clipped at {clip:?}, {w}x{h}"
                );
                for (text, r, _) in labels {
                    assert!(r.left() >= 0. && r.right() <= w, "{w} {text} {r:?}");
                }
            }
            click(&mut a, local("Изменить", "Edit"));
            assert_eq!(a.nav.modal, "track-edit");
            frame(&mut a, 372., 720., vec![]);
            let labels = frame(&mut a, 372., 720., vec![]);
            assert!(
                labels.iter().any(
                    |(s, r, clip)| s == local("Сохранить", "Save") && clip.contains(r.center())
                )
            );
            click(&mut a, local("Выбрать обложку", "Choose cover"));
            let pick = request(&mut a, "pick");
            assert_eq!(pick.args, json!(["personalCover"]));
            a.receive(crate::Event::Result(pick.id, Ok(json!([]))));
            click(&mut a, local("Отмена", "Cancel"));
            assert!(a.nav.modal.is_empty());
            assert!(a.files.edit.is_none());
            assert!(a.requests().is_empty());
        }
    }

    #[test]
    fn clicking_upload_from_a_local_track_opens_a_review_and_only_checks_that_track() {
        let mut a = fixture();
        crate::kit::appearance(false, false, false);
        a.nav.page = "files".into();
        a.temp["selected"] = a.data["files"][2].clone();
        a.modal("track");
        click(&mut a, "Загрузить в Яндекс Музыку");
        assert_eq!(a.nav.page, "tools");
        assert!(a.nav.modal.is_empty());
        assert_eq!(a.files.page, Page::Uploads);
        let inventory = request(&mut a, "yandexFiles");
        a.receive(crate::Event::Result(inventory.id, Ok(json!({"files":[]}))));
        let review = request(&mut a, "yandexFiles");
        assert_eq!(review.args[0]["keys"], json!(["three"]));
    }

    #[test]
    fn adding_to_playlist_does_not_embed_a_private_title_or_cover() {
        let mut a = fixture();
        crate::kit::appearance(false, false, false);
        let t = json!({"id":"42","title":"Shared","artist":"Nova"});
        a.data["trackAppearance"] =
            json!({"42":{"title":"Private","cover":format!("cover:{}","a".repeat(64))}});
        a.temp["selected"] = a.resolve(&t);
        a.modal("track");
        click(&mut a, "Добавить в плейлист");
        assert_eq!(a.nav.modal, "track-playlist");
        click(&mut a, "Новый плейлист");
        assert_eq!(a.nav.modal, "create");
        assert_eq!(a.temp["attachTrack"], t);
    }
}
