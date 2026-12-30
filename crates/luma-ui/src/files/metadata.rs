//! Background metadata lookup. Only explicitly tagged recordings owned by
//! the active account are eligible for search. Filenames can be compared
//! against an already loaded chart or likes but never become network queries.
use super::display::{fingerprint, lookup_fields, match_track, named, numeric_id, query, revision};
use super::*;
use luma_links::media;
use std::collections::HashMap;

const DAY: u64 = 86_400_000;
const LIMIT: usize = 120;
const MAX_ENTRIES: usize = 4096;
const OWNERSHIP_PAGE: usize = 1024;

#[derive(Default, PartialEq, Eq)]
struct Stamp {
    uid: String,
    selected: String,
    count: usize,
    favorites: usize,
    chart: usize,
}
#[derive(Default)]
pub(super) struct Metadata {
    stamp: Stamp,
    generation: u64,
    due: Option<Instant>,
    waiting: bool,
    owned: HashSet<String>,
    known: HashMap<String, Vec<(bool, usize)>>,
    known_index: usize,
    selected: Option<usize>,
    cursor: usize,
    page_end: usize,
    attempts: usize,
    pending: usize,
    first: bool,
    rate: Option<Instant>,
    pub matched: usize,
    pub paused: bool,
}

impl Metadata {
    fn total(&self) -> usize {
        self.stamp.count + usize::from(self.selected.is_some())
    }
    /// The playing file goes first, then alternating starts and ends of
    /// the device library. Picked files prepend and folder scans append.
    fn item(&self, cursor: usize) -> Option<usize> {
        if cursor >= self.total() {
            return None;
        }
        let Some(step) = cursor.checked_sub(usize::from(self.selected.is_some())) else {
            return self.selected;
        };
        let i = if step.is_multiple_of(2) {
            step / 2
        } else {
            self.stamp.count - step.div_ceil(2)
        };
        (Some(i) != self.selected).then_some(i)
    }
}

fn entry_fresh(t: &Value, e: &Value, now: u64) -> bool {
    let Some(at) = e["at"].as_u64() else {
        return false;
    };
    now >= at
        && now - at
            < if e["match"].is_object() {
                30 * DAY
            } else {
                DAY
            }
        && e["revision"] == revision(t)
}

impl Luma {
    fn meta_stamp(&self) -> Stamp {
        let uid = if self.settings()["autoFileMetadata"] == false {
            String::new()
        } else {
            self.file_uid().unwrap_or_default()
        };
        Stamp {
            uid,
            selected: string(&self.player.active["file"]).to_owned(),
            count: rows(&self.data["files"]).len(),
            favorites: rows(&self.remote["favorites"]).len(),
            chart: rows(&self.remote["chart"]).len(),
        }
    }

    pub(super) fn metadata_restart(&mut self) {
        let s = &mut self.files.meta;
        if s.pending > 0 {
            self.changed("fileMatches")
        }
        let stamp = self.meta_stamp();
        let due = (!stamp.uid.is_empty() && stamp.count > 0)
            .then(|| Instant::now() + Duration::from_millis(700));
        let m = &self.files.meta;
        self.files.meta = Metadata {
            generation: m.generation + 1,
            rate: m.rate,
            stamp,
            due,
            ..Metadata::default()
        };
        if due.is_some() {
            crate::motion::repaint_in(&self.context, Duration::from_millis(700))
        }
    }

    pub(super) fn metadata_stop(&mut self) {
        if self.files.meta.pending > 0 {
            self.changed("fileMatches")
        }
        let m = &mut self.files.meta;
        m.generation += 1;
        m.due = None;
        m.waiting = false;
        m.paused = true;
        m.pending = 0;
        m.owned = HashSet::new();
        m.known = HashMap::new();
    }

    fn current_generation(&self, generation: u64) -> bool {
        generation == self.files.meta.generation && self.files.meta.stamp == self.meta_stamp()
    }

    fn metadata_start(&mut self) {
        let generation = self.files.meta.generation;
        self.files.meta.waiting = true;
        self.after_save(move |app| {
            if !app.current_generation(generation) {
                return;
            }
            let m = &mut app.files.meta;
            if m.cursor == 0 {
                let id = id_of(&app.player.active);
                m.selected = app.temp["filesIndex"][&id]
                    .as_u64()
                    .map(|n| n as usize)
                    .filter(|&i| {
                        i < m.stamp.count && app.data["files"][i]["file"] == m.stamp.selected
                    });
            }
            let end = (m.cursor + OWNERSHIP_PAGE).min(m.total());
            let keys: Vec<Value> = (m.cursor..end)
                .filter_map(|cursor| m.item(cursor))
                .filter_map(|i| {
                    app.data["files"][i]["file"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                })
                .map(Value::from)
                .collect();
            if keys.is_empty() {
                m.cursor = end;
                m.page_end = end;
                m.waiting = false;
                app.context.request_repaint();
                return;
            }
            let mut query = json!({});
            query["keys"] = Value::Array(keys);
            app.call(
                "ownedFiles",
                Value::Array(vec![query]),
                move |app, result| {
                    if !app.current_generation(generation) {
                        return;
                    }
                    let Ok(Value::Array(keys)) = result else {
                        app.metadata_stop();
                        return;
                    };
                    let m = &mut app.files.meta;
                    m.waiting = false;
                    m.page_end = end;
                    m.owned = keys
                        .into_iter()
                        .filter_map(|k| {
                            if let Value::String(s) = k {
                                Some(s)
                            } else {
                                None
                            }
                        })
                        .collect();
                    if m.owned.is_empty() {
                        m.cursor = end;
                    }
                    app.context.request_repaint()
                },
            );
        })
    }

    fn metadata_cache(&mut self, i: usize, track: &Value, matched: Value) {
        let key = string(&track["file"]).to_owned();
        if self.data["fileMatches"]["uid"] != self.files.meta.stamp.uid
            || !self.data["fileMatches"]["entries"].is_object()
        {
            self.data.replace(
                "fileMatches",
                json!({"uid":self.files.meta.stamp.uid,"entries":{}}),
            );
            self.file_overrides();
        }
        let has_match = matched.is_object();
        let cache = &mut self.data["fileMatches"]["entries"];
        cache[&key] = json!({"revision":revision(track),"at":crate::millis(),"match":matched});
        if let Some(map) = cache.as_object_mut()
            && map.len() > MAX_ENTRIES
        {
            let oldest = map
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, e)| e["at"].as_u64().unwrap_or_default())
                .map(|(k, _)| k.clone());
            if let Some(id) = oldest {
                let old = map.remove(&id);
                if old.as_ref().is_some_and(|entry| entry["match"].is_object())
                    && self.data["fileTags"].get(&id).is_none()
                {
                    if let Some(n) = self.temp["filesIndex"][format!("local-{id}")].as_u64()
                        && self.data["files"][n as usize]["file"] == id
                    {
                        if self.data["trackAppearance"]
                            .get(format!("local-{id}"))
                            .is_none()
                        {
                            self.files.overrides.remove(&(n as usize));
                        }
                    } else {
                        let files = &self.data["files"];
                        let display = &self.data["trackAppearance"];
                        self.files.overrides.retain(|i| {
                            files[*i]["file"] != id || display.get(id_of(&files[*i])).is_some()
                        });
                    }
                }
            }
        }
        let m = &mut self.files.meta;
        if has_match {
            m.matched += 1;
            self.files.overrides.insert(i);
        } else if self.data["fileTags"].get(&key).is_none()
            && self.data["trackAppearance"]
                .get(id_of(&self.data["files"][i]))
                .is_none()
        {
            self.files.overrides.remove(&i);
        }
        m.pending += 1;
        let flush = m.pending >= 8 || (!m.first && has_match);
        if flush {
            m.pending = 0;
            m.first = true;
            self.changed("fileMatches")
        }
        if has_match
            && self.player.active["file"] == key
            && self.player.active["id"] == self.data["files"][i]["id"]
        {
            let track = self.resolve(&self.data["files"][i]);
            for k in [
                "title",
                "artist",
                "cover",
                "_appearance",
                "lyricCatalogId",
                "album",
                "genre",
                "year",
            ] {
                if !track[k].is_null() {
                    self.player.active[k] = track[k].clone()
                }
            }
            self.load_lyrics(false);
        }
    }

    // Only build the in-memory lookup index when we encounter a basename.
    fn known_ready(&mut self, until: Instant) -> bool {
        let m = &mut self.files.meta;
        let favorites = rows(&self.remote["favorites"]);
        let chart = rows(&self.remote["chart"]);
        while m.known_index < favorites.len() + chart.len() {
            let idx = m.known_index;
            if idx.is_multiple_of(32) && Instant::now() >= until {
                return false;
            }
            m.known_index += 1;
            let source = idx < favorites.len();
            let i = if source { idx } else { idx - favorites.len() };
            let t = if source { &favorites[i] } else { &chart[i] };
            if !numeric_id(t)
                || t["file"].is_string()
                || t["audio"].is_string()
                || t["unavailable"] == true
            {
                continue;
            }
            let bucket = m.known.entry(fingerprint(t)).or_default();
            if bucket.len() <= 30 {
                bucket.push((source, i))
            }
        }
        true
    }

    pub(super) fn metadata_tick(&mut self) {
        if self.meta_stamp() != self.files.meta.stamp {
            self.metadata_restart()
        }
        let Some(due) = self.files.meta.due else {
            return;
        };
        if self.files.meta.waiting {
            return;
        }
        if due > Instant::now() {
            crate::motion::repaint_in(&self.context, due.saturating_duration_since(Instant::now()));
            return;
        }
        let until = Instant::now() + Duration::from_millis(3);
        let now = crate::millis();
        while Instant::now() < until {
            let m = &self.files.meta;
            if m.cursor >= m.total() || m.attempts >= LIMIT {
                self.metadata_stop();
                return;
            }
            if m.cursor >= m.page_end {
                self.metadata_start();
                return;
            }
            let i = m.item(m.cursor);
            self.files.meta.cursor += 1;
            let Some(i) = i else { continue };
            let track = &self.data["files"][i];
            let key = string(&track["file"]);
            if !self.files.meta.owned.contains(key) {
                continue;
            }
            let mut item = lookup_fields(track);
            self.file_manual(&mut item);
            if self.data["fileMatches"]["uid"] == self.files.meta.stamp.uid
                && entry_fresh(&item, &self.data["fileMatches"]["entries"][key], now)
            {
                continue;
            }
            if ["cover", "lyrics", "genre"]
                .into_iter()
                .all(|k| !string(&track[k]).is_empty())
                && !string(&item["album"]).is_empty()
                && item["year"].as_u64().unwrap_or_default() > 0
            {
                continue;
            }
            if media::hidden(&item) {
                let Some(t) = named(&item) else { continue };
                if !self.known_ready(until) {
                    self.files.meta.cursor -= 1;
                    break;
                }
                let Some(bucket) = self
                    .files
                    .meta
                    .known
                    .get(&fingerprint(&t))
                    .filter(|b| b.len() <= 30)
                else {
                    continue;
                };
                let candidates: Vec<_> = bucket
                    .iter()
                    .map(|(favorite, id)| {
                        self.remote[if *favorite { "favorites" } else { "chart" }][*id].clone()
                    })
                    .collect();
                let matched = match_track(&t, &candidates);
                if matched.is_null() {
                    continue;
                }
                self.files.meta.attempts += 1;
                self.metadata_cache(i, &item, matched);
                continue;
            }
            let Some(text) = query(&item) else { continue };
            if let Some(next) = self.files.meta.rate
                && next > Instant::now()
            {
                self.files.meta.cursor -= 1;
                self.files.meta.due = Some(next);
                crate::motion::repaint_in(
                    &self.context,
                    next.saturating_duration_since(Instant::now()),
                );
                return;
            }
            let generation = self.files.meta.generation;
            self.files.meta.waiting = true;
            self.files.meta.rate = Some(Instant::now() + Duration::from_secs(1));
            self.files.meta.attempts += 1;
            self.call("search", json!([text, 0]), move |app, result| {
                if !app.current_generation(generation) {
                    return;
                }
                app.files.meta.waiting = false;
                let candidates = result
                    .ok()
                    .and_then(|v| luma_import::call("searchCatalog", &[v]).ok());
                let Some(Value::Array(candidates)) = candidates else {
                    app.metadata_stop();
                    return;
                };
                let mut current = lookup_fields(&app.data["files"][i]);
                app.file_manual(&mut current);
                if current["file"] == item["file"] && revision(&current) == revision(&item) {
                    app.metadata_cache(i, &item, match_track(&item, &candidates));
                }
                app.context.request_repaint();
            });
            return;
        }
        self.context.request_repaint();
    }

    pub(super) fn metadata_setting(&mut self, ui: &mut Ui) {
        let mut enabled = self.settings()["autoFileMetadata"] != false;
        if check(
            ui,
            local("Автопоиск обложек и текстов", "Find artwork and lyrics"),
            &mut enabled,
        ) {
            self.set("autoFileMetadata", enabled.into());
            self.metadata_restart();
        }
        note(
            ui,
            local(
                "Для ваших записей ищем обложки и тексты в Яндекс Музыке по тегам исполнителя и названия. Имена файлов, пути и звук не отправляются.",
                "Luma searches Yandex Music using artist and title tags from your own files. Filenames, paths and audio stay on this computer.",
            ),
        );
        if enabled && self.file_uid().is_some() {
            if self.files.meta.due.is_some() {
                note(
                    ui,
                    &format!(
                        "{} {} · {} {}",
                        local("Проверено", "Checked"),
                        self.files.meta.attempts,
                        local("Найдено", "Matched"),
                        self.files.meta.matched
                    ),
                );
                if button(
                    ui,
                    "X",
                    local("Остановить поиск", "Stop lookup"),
                    false,
                    true,
                ) {
                    self.metadata_stop()
                }
            } else if button(
                ui,
                "RefreshCw",
                local("Проверить метаданные", "Check metadata"),
                false,
                true,
            ) {
                self.metadata_restart()
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, request};
    use super::*;
    use crate::Event;
    #[test]
    fn ownership_is_paged_prioritizes_selected_and_skips_empty_pages() {
        let mut app = fixture();
        let mut files = std::mem::take(app.data["files"].as_array_mut().unwrap());
        files.extend((3..2200).map(|i| json!({"id":format!("local-{i}"),"file":i.to_string()})));
        app.data["files"] = Value::Array(files);
        app.player.active = app.data["files"][1129].clone();
        app.reindex();
        app.metadata_restart();
        app.files.meta.due = Some(Instant::now());
        app.metadata_tick();
        let mut seen = HashSet::new();
        for n in 0..3 {
            let req = request(&mut app, "ownedFiles");
            let keys = rows(&req.args[0]["keys"]);
            assert!(keys.len() <= OWNERSHIP_PAGE);
            assert!(!keys.is_empty());
            if n == 0 {
                assert_eq!(&keys[..4], &["1129", "one", "2199", "two"]);
            }
            for key in keys {
                assert!(seen.insert(string(key).to_owned()), "duplicate {key}");
            }
            app.receive(Event::Result(req.id, Ok(json!([]))));
            app.metadata_tick();
        }
        assert_eq!(seen.len(), 2200);
        assert!(app.requests().is_empty());
        assert!(app.files.meta.paused);

        app.data["files"] = json!([{},{"file":""}]);
        app.metadata_restart();
        app.files.meta.due = Some(Instant::now());
        app.metadata_tick();
        app.metadata_tick();
        assert!(app.requests().is_empty());
        assert!(app.files.meta.paused);
    }

    #[test]
    fn metadata_projection_keeps_privacy_markers_but_never_copies_payloads() {
        let mut app = fixture();
        let t = &mut app.data["files"][0];
        t["lyrics"] = "Local text".repeat(10_000).into();
        t["cover"] = "Private cover".into();
        t["path"] = "D:/fixture".into();
        let row = lookup_fields(t);
        assert_eq!(revision(t), revision(&row));
        assert_eq!(query(t), query(&row));
        for key in ["path", "cover", "lyrics"] {
            assert!(row.get(key).is_none());
        }
        t["reference"] = t["title"].clone();
        assert!(query(&lookup_fields(t)).is_none());
        t["reference"] = Value::Null;
        t["private"] = true.into();
        assert!(query(&lookup_fields(t)).is_none());
    }

    #[test]
    fn expiring_or_evicting_matches_keeps_the_sparse_index_exact() {
        let mut app = fixture();
        app.metadata_restart();
        let seed = json!({"at":0,"match":{"id":"3"}});
        let values = (1..MAX_ENTRIES)
            .map(|i| (i.to_string(), json!({"at":i,"match":null})))
            .chain(std::iter::once(("one".to_owned(), seed)));
        app.data["fileMatches"] = json!({"uid":"18"});
        app.data["fileMatches"]["entries"] = Value::Object(values.collect());
        app.file_overrides();
        assert!(app.files.overrides.contains(&0));
        let current = app.data["files"][1].clone();
        app.metadata_cache(1, &current, json!({"id":"4"}));
        assert!(!app.files.overrides.contains(&0));
        assert!(app.files.overrides.contains(&1));
        assert_eq!(
            app.data["fileMatches"]["entries"]
                .as_object()
                .unwrap()
                .len(),
            MAX_ENTRIES
        );
        app.metadata_cache(1, &current, Value::Null);
        assert!(app.files.overrides.is_empty());
        app.data["fileTags"] = json!({"two":{"patch":{"artist":"Cloud"}}});
        app.file_overrides();
        app.metadata_cache(1, &current, Value::Null);
        assert!(app.files.overrides.contains(&1));
    }
    #[test]
    fn restored_opt_out_never_schedules_a_search_for_unmatched_files() {
        let mut app = fixture();
        app.data["settings"]["autoFileMetadata"] = false.into();
        app.metadata_restart();
        assert!(app.files.meta.due.is_none());
        app.player.active = app.data["files"][1].clone();
        app.metadata_tick();
        assert!(app.files.meta.due.is_none());
        assert!(app.requests().is_empty());
        app.data["settings"]["autoFileMetadata"] = true.into();
        app.metadata_tick();
        assert!(app.files.meta.due.is_some());
        app.files.meta.due = Some(Instant::now());
        app.metadata_tick();
        ok(&mut app, "ownedFiles", json!(["two"]));
        app.metadata_tick();
        assert_eq!(request(&mut app, "search").args, json!(["Nova Cloud", 0]));
    }

    #[test]
    fn owner_filter_stops_on_private_profile_and_ignores_late_results() {
        let mut app = fixture();
        app.metadata_restart();
        app.files.meta.due = Some(Instant::now());
        app.metadata_tick();
        ok(&mut app, "ownedFiles", json!(["two"]));
        app.metadata_tick();
        let req = request(&mut app, "search");
        assert_eq!(req.args, json!(["Nova Cloud", 0]));
        app.data["settings"]["privateMode"] = true.into();
        app.metadata_tick();
        app.receive(Event::Result(
            req.id,
            Ok(json!({"tracks":[{"id":"13","artist":"Nova","title":"Cloud","seconds":100}]})),
        ));
        assert!(app.data["fileMatches"].is_null());
        assert!(app.requests().is_empty());
    }
    #[test]
    fn basename_match_stays_local_and_uses_verified_known_entry() {
        let mut app = fixture();
        let t = &mut app.data["files"][0];
        t["title"] = "Nova — Breeze".into();
        t["artist"] = "Локальный файл".into();
        t["titleFromFile"] = true.into();
        app.remote["favorites"] = json!([{"id":"37","artist":"Nova","title":"Breeze","seconds":120,"album":"Cold","year":2024}]);
        app.metadata_restart();
        app.files.meta.due = Some(Instant::now());
        app.metadata_tick();
        ok(&mut app, "ownedFiles", json!(["one"]));
        for _ in 0..4 {
            app.metadata_tick()
        }
        assert!(app.requests().is_empty());
        assert_eq!(
            app.data["fileMatches"]["entries"]["one"]["match"]["id"],
            "37"
        );
        assert_eq!(app.data["files"][0]["title"], "Nova — Breeze");
        let row = app.resolve(&app.data["files"][0]);
        assert_eq!(row["title"], "Breeze");
        assert_eq!(row["artist"], "Nova");
    }
}
