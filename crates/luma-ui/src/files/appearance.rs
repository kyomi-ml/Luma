//! Personal presentation is profile-local and independent of audio versions.
//! Keep the original display fields on transient rows only. Never copy a
//! custom title or picture back into the queue, history or Yandex requests.
use super::*;

const MARKER: &str = "_appearance";
const TITLE_LIMIT: usize = 240;

fn title_valid(title: &str) -> bool {
    !title.trim().is_empty()
        && !title.chars().any(char::is_control)
        && title.chars().count() <= TITLE_LIMIT
}

fn cover_valid(cover: &str) -> bool {
    Luma::is_personal_cover(cover)
}

impl Luma {
    /// Opaque, profile-scoped URI. No path, network or file-location authority.
    pub fn is_personal_cover(cover: &str) -> bool {
        cover.strip_prefix("cover:").is_some_and(|key| {
            key.len() == 64
                && key
                    .bytes()
                    .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
        })
    }

    pub(crate) fn strip_track_appearance(track: &mut Value) {
        Self::strip_picture(track);
        Self::strip_uploaded_source(track);
    }

    fn strip_picture(track: &mut Value) {
        let Some(row) = track.as_object_mut() else {
            return;
        };
        let Some(Value::Object(mut raw)) = row.remove(MARKER) else {
            return;
        };
        for field in ["title", "cover"] {
            if let Some(value) = raw.remove(field) {
                if value.is_null() {
                    row.remove(field);
                } else if value.is_string() {
                    row.insert(field.to_owned(), value);
                }
            }
        }
    }

    pub(crate) fn apply_track_appearance(&self, track: &mut Value) {
        if track.get(MARKER).is_some() {
            Self::strip_picture(track);
        }
        let Some(all) = self.data["trackAppearance"]
            .as_object()
            .filter(|m| !m.is_empty())
        else {
            return;
        };
        let id = id_of(track);
        if id.is_empty() || !track.is_object() {
            return;
        }
        let Some(patch) = all.get(&id) else { return };
        for field in ["title", "cover"] {
            let Some(value) = patch[field].as_str() else {
                continue;
            };
            if (if field == "title" {
                title_valid(value)
            } else {
                cover_valid(value)
            }) && track[field] != value
            {
                let old = track[field].take();
                track[MARKER][field] = old;
                track[field] = value.into();
            }
        }
    }
}

pub(super) struct Editor {
    source: Value,
    id: String,
    title: String,
    cover: Option<String>,
    focus: bool,
    picker: Option<u64>,
    error: String,
}

impl Editor {
    fn original(&self) -> &str {
        string(&self.source["title"])
    }

    fn patch(&self) -> Option<Value> {
        let title = self.title.trim();
        let rename = !title.is_empty() && title != self.original().trim();
        if rename && !title_valid(title) {
            return None;
        }
        let mut item = json!({});
        if rename {
            item["title"] = title.into();
            if let Some(track) = catalog_ref(&self.source) {
                item["track"] = track;
            }
        }
        if let Some(name) = &self.cover {
            if !cover_valid(name) {
                return None;
            }
            item["cover"] = name.clone().into();
        }
        Some(item)
    }
}

/// A renamed Yandex track can be found by the user's title even if the
/// server has never heard of this name. Index only a minimal playable row.
/// Never persist a stream/preview URL, a local binding, or song lyrics here.
fn catalog_ref(source: &Value) -> Option<Value> {
    let id = id_of(source);
    if source["file"].is_string()
        || source["private"] == true
        || !((1..=18).contains(&id.len()) && id.bytes().all(|v| v.is_ascii_digit())
            || id.len() == 36 && uuid::Uuid::parse_str(&id).is_ok())
    {
        return None;
    }
    let mut row = json!({"id": source["id"]});
    for field in ["title", "artist", "album", "genre", "version", "kind"] {
        if let Some(s) = source[field]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 2048)
        {
            row[field] = s.into();
        }
    }
    if let Some(url) = luma_links::media::cover(&source["cover"]) {
        row["cover"] = url.into();
    }
    for field in ["artistId", "albumId"] {
        let id = key(&source[field]);
        if (1..=18).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) {
            row[field] = source[field].clone();
        }
    }
    for field in ["seconds", "year", "explicit", "unavailable"] {
        if source[field].is_number() || source[field].is_boolean() {
            row[field] = source[field].clone();
        }
    }
    Some(row)
}

impl Luma {
    pub(super) fn index_renamed(&mut self) {
        self.files.renamed = self.data["trackAppearance"]
            .as_object()
            .into_iter()
            .flat_map(|v| v.iter())
            .filter(|(id, patch)| patch["title"].is_string() && **id == id_of(&patch["track"]))
            .map(|(id, _)| id.clone())
            .collect();
        self.files.renamed.sort_unstable();
    }

    /// Update the two search indices for one edit without walking every
    /// metadata match in a large local collection.
    fn refresh_appearance_index(&mut self, id: &str) {
        let patch = &self.data["trackAppearance"][id];
        let listed = patch["title"].is_string() && id == id_of(&patch["track"]);
        let names = &mut self.files.renamed;
        match names.binary_search_by(|name| name.as_str().cmp(id)) {
            Ok(i) if !listed => {
                names.remove(i);
            }
            Err(i) if listed => names.insert(i, id.to_owned()),
            _ => {}
        }
        let Some(i) = self.temp["filesIndex"][id].as_u64().map(|n| n as usize) else {
            return;
        };
        let key = string(&self.data["files"][i]["file"]);
        if patch.is_object()
            || self.data["fileTags"].get(key).is_some()
            || self.data["fileMatches"]["entries"][key]["match"].is_object()
        {
            self.files.overrides.insert(i);
        } else {
            self.files.overrides.remove(&i);
        }
    }
    pub(crate) fn renamed_count(&self) -> usize {
        if self.settings()["privateMode"] == true || self.player.private {
            return 0;
        }
        self.files.renamed.len()
    }
    pub(crate) fn renamed_source(&self, slot: usize) -> Option<&Value> {
        let id = self.files.renamed.get(slot)?;
        let track = &self.data["trackAppearance"][id]["track"];
        track.is_object().then_some(track)
    }

    pub(crate) fn begin_track_edit(&mut self, t: &Value) {
        let id = id_of(t);
        if id.is_empty() || self.files.appearance_saving {
            return;
        }
        let mut source = t.clone();
        Self::strip_track_appearance(&mut source);
        let patch = &self.data["trackAppearance"][&id];
        let title = patch["title"]
            .as_str()
            .filter(|s| title_valid(s))
            .unwrap_or_else(|| string(&source["title"]))
            .to_owned();
        self.files.edit = Some(Editor {
            id,
            source,
            title,
            cover: patch["cover"]
                .as_str()
                .filter(|s| cover_valid(s))
                .map(str::to_owned),
            focus: true,
            picker: None,
            error: String::new(),
        });
        self.modal("track-edit");
    }

    pub(crate) fn end_track_edit(&mut self) {
        self.files.edit = None;
    }

    fn pick_track_cover(&mut self) {
        let Some(e) = self.files.edit.as_mut().filter(|e| e.picker.is_none()) else {
            return;
        };
        let ticket = self.channel.next + 1;
        e.error.clear();
        e.picker = Some(ticket);
        self.call("pick", json!(["personalCover"]), move |app, reply| {
            let Some(e) = app.files.edit.as_mut().filter(|e| e.picker == Some(ticket)) else {
                return;
            };
            e.picker = None;
            match reply {
                Ok(Value::Array(rows)) if rows.is_empty() => {}
                Ok(Value::Array(rows))
                    if rows.len() == 1 && rows[0].as_str().is_some_and(cover_valid) =>
                {
                    e.cover = rows[0].as_str().map(str::to_owned);
                }
                _ => {
                    e.error = local(
                        "Не удалось открыть обложку. Выберите PNG, JPEG или WebP до 16 МиБ.",
                        "Cannot read this picture. Choose a PNG, JPEG or WebP up to 16 MiB.",
                    )
                    .into()
                }
            }
        });
    }

    fn save_track_edit(&mut self) -> bool {
        let Some(e) = self.files.edit.as_ref().filter(|e| e.picker.is_none()) else {
            return false;
        };
        let Some(patch) = e.patch() else { return false };
        let id = e.id.clone();
        if !self.data["trackAppearance"].is_object() {
            self.data["trackAppearance"] = json!({});
        }
        let Some(items) = self.data["trackAppearance"].as_object_mut() else {
            return false;
        };
        if patch.as_object().is_some_and(|m| m.is_empty()) {
            items.remove(&id);
        } else {
            items.insert(id.clone(), patch);
        }
        self.changed("trackAppearance");
        self.refresh_appearance_index(&id);
        if id_of(&self.player.active) == id {
            let mut active = self.player.active.take();
            Self::strip_picture(&mut active);
            let source = &self.data["queue"][self.player.index];
            if id_of(source) == id && source["pinned"] != true {
                let latest = self.resolve_source(source);
                if latest["audio"] == active["audio"] && latest["file"] == active["file"] {
                    for field in ["title", "cover"] {
                        if latest[field].is_string() {
                            active[field] = latest[field].clone();
                        }
                    }
                }
            }
            self.apply_track_appearance(&mut active);
            self.player.active = active;
            self.player.old_status.clear();
        }
        self.files.edit = None;
        self.files.appearance_saving = true;
        self.after_save(|app| {
            app.files.appearance_saving = false;
            app.notice(local(
                "Оформление трека сохранено",
                "Track appearance saved",
            ));
        });
        true
    }
}

impl Luma {
    pub(super) fn track_editor(&mut self, ui: &mut Ui) {
        use super::track::track_row;
        use egui::{Key, Rect, Sense, Vec2, vec2};
        let Some(e) = self.files.edit.as_ref() else {
            return;
        };
        let pending = e.picker.is_some();
        let cover = e
            .cover
            .as_deref()
            .unwrap_or_else(|| string(&e.source["cover"]))
            .to_owned();
        let size = if ui.available_width() >= 360. {
            132.
        } else {
            103.
        };
        let (top, _) = ui.allocate_exact_size(vec2(ui.available_width(), size), Sense::hover());
        let pic = Rect::from_center_size(top.center(), Vec2::splat(size));
        self.cover_path(ui.painter(), pic, &cover, 17.);
        let choose = local("Выбрать обложку", "Choose cover");
        let preview = hit(
            ui,
            pic,
            ui.make_persistent_id("pick-cover"),
            choose,
            Sense::click(),
        )
        .on_hover_text(choose);
        let mut pick = preview.clicked();
        let Some(e) = self.files.edit.as_mut() else {
            return;
        };
        let picked = e.cover.is_some();
        pick |= track_row(
            ui,
            "ImagePlus",
            if pending {
                local("Подготовка обложки…", "Preparing cover…")
            } else if picked {
                local("Изменить обложку", "Change cover")
            } else {
                choose
            },
        );
        if picked
            && track_row(
                ui,
                "ImageOff",
                local("Вернуть исходную обложку", "Restore original cover"),
            )
            && !pending
        {
            e.cover = None;
            e.error.clear();
        }
        let hint = local("Название трека", "Track title");
        ui.add_space(3.);
        let original = e.original().to_owned();
        let mut reset_title = false;
        ui.horizontal(|ui| {
            let (id, r) = ui.allocate_space(vec2(ui.available_width(), 27.));
            line(
                ui.painter(),
                rect(r.left(), r.top(), r.width() - 36., r.height()),
                hint,
                13.,
                true,
                MUTED,
            );
            if e.title.trim() != original.trim() {
                reset_title = tool(
                    ui,
                    center(r.right_center() - vec2(15., 0.), 28., 27.),
                    id,
                    "RotateCcw",
                    local("Вернуть исходное название", "Restore original title"),
                    false,
                )
                .clicked();
            }
        });
        if reset_title {
            e.title.clone_from(&original);
            e.focus = true;
        }
        let response = field(
            ui,
            &mut e.title,
            if original.is_empty() { hint } else { &original },
            TITLE_LIMIT,
            &mut e.focus,
        );
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if !e.error.is_empty() {
            note(ui, &e.error);
        }
        let valid = e.patch().is_some();
        if !valid {
            note(
                ui,
                local(
                    "Укажите название без управляющих символов.",
                    "Remove control characters from the title.",
                ),
            );
        }
        note(
            ui,
            local(
                "Только в этом профиле Luma. Исходный файл и каталог Яндекса останутся без изменений.",
                "Only in this Luma profile. The source file and Yandex catalog stay unchanged.",
            ),
        );
        let can_reset = self.data["trackAppearance"].get(&e.id).is_some()
            || e.cover.is_some()
            || e.title != original;
        if can_reset
            && track_row(
                ui,
                "RotateCcw",
                local("Сбросить название и обложку", "Reset title and cover"),
            )
            && !pending
        {
            e.title = original;
            e.cover = None;
            e.error.clear();
        }
        let mut save = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            save = button(
                ui,
                "Check",
                local("Сохранить", "Save"),
                true,
                valid && !pending,
            );
            cancel = button(ui, "", local("Отмена", "Cancel"), false, true);
        });
        if cancel {
            self.end_track_edit();
            ui.close();
        } else if pick && !pending {
            self.pick_track_cover();
        } else if (enter || save) && valid && !pending && self.save_track_edit() {
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, request};
    use super::*;
    use crate::Event;

    fn image() -> String {
        format!("cover:{}", "a".repeat(64))
    }
    fn source() -> Value {
        json!({"id":"95","title":"Cloud","artist":"Nova","album":"Light","seconds":120,
            "cover":"https://avatars.yandex.net/get-music-content/42/abcd/400x400",
            "albumId":"8", "artistId":"9"})
    }

    #[test]
    fn title_and_cover_change_and_reset_during_playback_without_replacing_audio() {
        let mut a = fixture();
        let original = source();
        a.data["queue"] = json!([original]);
        a.data["lists"][0]["tracks"] = json!([original]);
        a.data["edits"]["95"] = json!({"title":"Other recording","audio":"synthetic"});
        a.data["choices"]["95"] = json!("catalog");
        a.remote["versions"]["tracks"]["95"] = json!({"title":"Auto","audio":true});
        a.restore_player();
        a.player.playing = true;
        a.player.started = true;
        a.player.elapsed = 36.5;
        a.player.serial = 9;
        let before = a.player.active.clone();
        a.requests();
        a.begin_track_edit(&before);
        a.files.edit.as_mut().unwrap().title = "  Midnight  ".into();
        a.pick_track_cover();
        a.pick_track_cover();
        let pick = request(&mut a, "pick");
        assert_eq!(pick.args, json!(["personalCover"]));
        assert!(!a.save_track_edit());
        a.receive(Event::Result(pick.id, Ok(json!([image()]))));
        assert!(a.save_track_edit());
        let write = request(&mut a, "storageWrite");
        let patch = &write.args[0];
        assert_eq!(patch.as_object().unwrap().len(), 1);
        assert_eq!(patch["trackAppearance"]["95"]["title"], "Midnight");
        assert_eq!(patch["trackAppearance"]["95"]["cover"], image());
        assert_eq!(patch["trackAppearance"]["95"]["track"], original);
        a.receive(Event::Result(write.id, Ok(Value::Null)));
        assert_eq!(
            a.resolve(&a.data["lists"][0]["tracks"][0])["title"],
            "Midnight"
        );
        assert_eq!(a.data["queue"][0], original);
        assert_eq!(a.data["lists"][0]["tracks"][0], original);
        assert_eq!(a.data["choices"]["95"], "catalog");
        assert_eq!(a.data["edits"]["95"]["title"], "Other recording");
        assert_eq!(a.player.active["title"], "Midnight");
        assert_eq!(a.player.active["cover"], image());
        assert_eq!(a.renamed_count(), 1);
        assert_eq!(a.renamed_source(0), Some(&original));
        let current = a.player.active.clone();
        let mut shown = a.resolve(&current);
        assert_eq!(shown, current);
        Luma::strip_track_appearance(&mut shown);
        assert_eq!(shown, original);
        a.begin_track_edit(&current);
        let e = a.files.edit.as_mut().unwrap();
        assert_eq!(e.original(), "Cloud");
        e.title = String::new();
        e.cover = None;
        assert!(a.save_track_edit());
        let clear = request(&mut a, "storageWrite");
        assert_eq!(clear.args[0]["trackAppearance"], json!({}));
        a.receive(Event::Result(clear.id, Ok(Value::Null)));
        assert_eq!(a.player.active, before);
        assert_eq!(a.player.elapsed, 36.5);
        assert_eq!(a.player.serial, 9);
        assert!(a.player.playing && a.player.started);
        assert_eq!(a.renamed_count(), 0);
        assert!(a.requests().is_empty());
    }

    #[test]
    fn local_pinned_and_numeric_tracks_keep_their_own_source() {
        let mut a = fixture();
        let file = a.data["files"][1].clone();
        let mut cloud = source();
        cloud["pinned"] = true.into();
        cloud["id"] = 95.into();
        a.data["queue"] = json!([cloud]);
        a.restore_player();
        a.requests();
        a.begin_track_edit(&file);
        let edit = a.files.edit.as_mut().unwrap();
        edit.title = "Offline title".into();
        edit.cover = Some(image());
        assert!(a.save_track_edit());
        ok(&mut a, "storageWrite", Value::Null);
        let displayed = a.resolve(&file);
        assert_eq!(displayed["title"], "Offline title");
        assert_eq!(displayed["file"], file["file"]);
        assert_eq!(displayed["cover"], image());
        assert_eq!(a.data["files"][1], file);
        assert_eq!(a.file_edited_indices().collect::<Vec<_>>(), [1]);
        assert_eq!(a.player.active, cloud);
        a.begin_track_edit(&cloud);
        a.files.edit.as_mut().unwrap().title = "Favorite".into();
        assert!(a.save_track_edit());
        ok(&mut a, "storageWrite", Value::Null);
        let saved = a.data["trackAppearance"].clone();
        assert!(saved["local-two"].get("track").is_none());
        let mut reboot = fixture();
        reboot
            .install(&mut json!({
                "profile":{"epoch":45,"owner":18},
                "data":{"queue":[cloud],"files":[file],"trackAppearance":saved}
            }))
            .unwrap();
        assert_eq!(reboot.player.active["title"], "Favorite");
        assert_eq!(reboot.player.active["pinned"], true);
        assert_eq!(reboot.resolve(&file)["title"], "Offline title");
        assert_eq!(reboot.resolve(&source())["title"], "Favorite");
        reboot
            .install(&mut json!({"profile":{"epoch":46,"owner":19},"data":{"queue":[cloud]}}))
            .unwrap();
        assert_eq!(reboot.player.active["title"], "Cloud");
        assert_eq!(reboot.resolve(&file), file);
        assert_eq!(reboot.renamed_count(), 0);
    }

    #[test]
    fn resetting_personal_titles_keeps_only_the_remaining_search_overrides() {
        let mut a = fixture();
        a.data["trackAppearance"] = json!({
            "3":{"title":"three","track":{"id":3}},
            "1":{"title":"one","track":{"id":1}},
            "local-two":{"title":"edited"}
        });
        a.index_renamed();
        a.file_overrides();
        assert_eq!(a.files.renamed, ["1", "3"]);
        a.data["trackAppearance"]["2"] = json!({"title":"two","track":{"id":"2"}});
        a.refresh_appearance_index("2");
        a.refresh_appearance_index("2");
        assert_eq!(a.files.renamed, ["1", "2", "3"]);
        a.data["trackAppearance"] = json!({});
        a.data["fileTags"] = json!({"two":{"title":"file tag"}});
        for id in ["2", "3", "1", "local-two"] {
            a.refresh_appearance_index(id);
        }
        assert!(a.files.renamed.is_empty());
        assert_eq!(a.file_edited_indices().collect::<Vec<_>>(), [1]);
        a.data["fileTags"] = json!({});
        a.refresh_appearance_index("local-two");
        assert_eq!(a.file_edited_indices().count(), 0);
    }

    #[test]
    fn cancelled_and_stale_picker_cannot_change_a_different_song() {
        let mut a = fixture();
        a.begin_track_edit(&source());
        a.pick_track_cover();
        let late = request(&mut a, "pick");
        a.end_track_edit();
        let t = a.data["files"][1].clone();
        a.begin_track_edit(&t);
        a.receive(Event::Result(late.id, Ok(json!([image()]))));
        assert!(a.files.edit.as_ref().unwrap().cover.is_none());
        a.pick_track_cover();
        ok(&mut a, "pick", json!([]));
        assert!(a.files.edit.as_ref().unwrap().error.is_empty());
        a.pick_track_cover();
        ok(&mut a, "pick", json!(["https://invalid.example/photo.png"]));
        let edit = a.files.edit.as_mut().unwrap();
        assert!(!edit.error.is_empty() && edit.cover.is_none());
        edit.title = "X\nY".into();
        assert!(!a.save_track_edit());
        assert!(a.requests().is_empty());
        for v in ["cover:..", "cover:/img", "", "nm://app/files/another-user"] {
            assert!(!Luma::is_personal_cover(v));
        }
    }

    #[test]
    fn modified_catalog_titles_search_locally_without_shipping_picture_or_audio_urls() {
        let mut a = fixture();
        let mut catalog = source();
        catalog["audio"] = "forbidden".into();
        catalog["cover"] = "https://not-public.invalid/file".into();
        catalog["lyrics"] = "not exported".into();
        a.begin_track_edit(&catalog);
        a.files.edit.as_mut().unwrap().title = "Synthstar".into();
        a.save_track_edit();
        let saved = request(&mut a, "storageWrite");
        let payload = saved.args.to_string();
        assert!(
            !payload.contains("forbidden")
                && !payload.contains("not-public")
                && !payload.contains("lyrics")
        );
        a.receive(Event::Result(saved.id, Ok(Value::Null)));
        a.nav.query = "Synthstar".into();
        a.run_search();
        let query = request(&mut a, "search");
        assert_eq!(query.args, json!(["Synthstar", 0]));
        a.receive(Event::Result(query.id, Ok(json!({"tracks":[]}))));
        a.search_tick();
        assert_eq!(a.search_track(0)["id"], "95");
        assert_eq!(a.search_track(0)["title"], "Cloud");
        assert_eq!(a.resolve(a.search_track(0))["title"], "Synthstar");
        a.data["settings"]["privateMode"] = true.into();
        a.search_tick();
        assert_eq!(a.renamed_count(), 0);
        assert!(a.search_track(0).is_null());
    }
}
