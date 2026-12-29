//! Build the files view incrementally, keeping selection order separate from
//! the displayed order. Duplicate detection is advisory and never removes data.
use super::display::{PERSONAL, normalize, valid_field};
use super::*;
use crate::sound::widgets::choice_rows;
use std::collections::{HashMap, HashSet};
use std::sync::Weak;
use unicode_normalization::UnicodeNormalization;

#[derive(Default)]
pub(super) struct Health {
    records: Vec<Row>,
    first: HashMap<String, usize>,
    groups: Vec<Vec<usize>>,
    duplicate: Vec<usize>,
    ready: bool,
    query: String,
    category: usize,
    duration: u64,
    visible: Vec<usize>,
    search: Option<Search>,
    page: usize,
    preset: String,
    new_name: String,
    deleting: bool,
    bulk_mode: bool,
    selection: Vec<usize>,
    chosen: HashSet<usize>,
    undo: Option<TagUndo>,
    pub edit: Edit,
}

struct Row {
    text: String,
    incomplete: bool,
    artwork: bool,
    seconds: f64,
}

struct Search {
    terms: Vec<String>,
    cursor: usize,
    total: usize,
}

struct TagUndo {
    revision: Weak<Value>,
    changes: Vec<(String, Option<Value>)>,
}

#[derive(Default)]
pub(super) struct Edit {
    pub index: usize,
    source: Value,
    pub fields: [String; 6],
    preview: Option<Vec<Change>>,
    error: String,
}

pub(super) struct Change {
    pub index: usize,
    pub source: Value,
    pub after: Value,
    file_revision: Option<Weak<Value>>,
    tags_revision: Option<Weak<Value>>,
}

const GROUPS: [&str; 4] = ["all", "duplicates", "artwork", "tags"];

fn artist(t: &Value) -> &str {
    match string(&t["artist"]).trim() {
        "Локальный файл" => "",
        other => other,
    }
}

fn album(t: &Value) -> String {
    let clean = |v: &Value| {
        string(v)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .nfkc()
            .collect::<String>()
            .to_lowercase()
    };
    let title = clean(&t["album"]);
    if title.is_empty() {
        return String::new();
    }
    let release = clean(&t["mbReleaseId"]);
    if !release.is_empty() {
        return format!("mb:{release}");
    }
    let credit = clean(&t["albumArtist"]);
    let performer = if matches!(
        credit.as_str(),
        "various"
            | "various artists"
            | "разные артисты"
            | "разные исполнители"
            | "va"
            | "v.a"
            | "va."
            | "v.a."
    ) || (credit.is_empty() && t["compilation"] == true)
    {
        "разные исполнители".into()
    } else if credit.is_empty() {
        if artist(t).is_empty() {
            String::new()
        } else {
            clean(&t["artist"])
        }
    } else {
        credit
    };
    json!([title, performer, t["year"].as_u64().unwrap_or_default()]).to_string()
}

fn tag_names() -> [&'static str; 6] {
    [
        local("Альбом", "Album"),
        local("Исполнитель альбома", "Album artist"),
        local("Исполнитель", "Artist"),
        local("Год", "Year"),
        local("Номер диска", "Disc number"),
        local("Первый номер трека", "First track number"),
    ]
}

/// The tag table needs fields for display and numbering only. A single
/// recording can include megabytes of embedded text and cover data.
fn tag_row(t: &Value) -> Value {
    let mut row = json!({});
    for k in [
        "file",
        "digest",
        "title",
        "titleFromFile",
        "seconds",
        "format",
        "mbReleaseId",
        "compilation",
    ]
    .into_iter()
    .chain(PERSONAL)
    {
        if let Some(value) = t.get(k) {
            row[k] = value.clone()
        }
    }
    if !string(&t["cover"]).trim().is_empty() {
        row["cover"] = true.into()
    }
    row
}

fn manual_row(app: &Luma, i: usize) -> Value {
    let mut row = tag_row(&app.data["files"][i]);
    app.file_manual(&mut row);
    row
}

fn additions(values: &[String; 6]) -> Result<Value, &'static str> {
    let mut result = json!({});
    for (i, field) in PERSONAL.into_iter().enumerate() {
        let text = values[i].trim();
        if text.is_empty() {
            continue;
        }
        let value = if i < 3 {
            Value::from(text)
        } else if text.bytes().all(|b| b.is_ascii_digit()) {
            Value::from(text.parse::<u64>().unwrap_or_default())
        } else {
            Value::Null
        };
        if !valid_field(field, &value) {
            return Err(local(
                "Проверьте теги. Числа должны быть целыми от 1 до 9999.",
                "Use whole numbers from 1 to 9999 and valid text tags.",
            ));
        }
        result[field] = value
    }
    Ok(result)
}

pub(super) fn plan(
    app: &Luma,
    selected: &[usize],
    draft: &[String; 6],
) -> Result<Vec<Change>, &'static str> {
    let patch = additions(draft)?;
    let mut discs = HashMap::new();
    let mut seen = HashSet::new();
    let mut changes = Vec::new();
    let file_revision = app.data.guard("files");
    let tags_revision = app.data.guard("fileTags");
    for &index in selected {
        let origin = &app.data["files"][index];
        let k = string(&origin["file"]);
        if k.is_empty() || !seen.insert(k) {
            return Err(local(
                "Проверьте выбор файлов.",
                "Check your file selection.",
            ));
        }
        let before = manual_row(app, index);
        let mut after = before.clone();
        crate::merge(&mut after, patch.clone());
        if let Some(first) = patch["trackNumber"].as_u64() {
            let disc = (album(&after), after["discNumber"].as_u64().unwrap_or(1));
            let n = discs.entry(disc).or_insert(first);
            if *n > 9999 {
                return Err(local(
                    "Номер трека превышает 9999.",
                    "Track number exceeds 9999.",
                ));
            }
            after["trackNumber"] = Value::from(*n);
            *n += 1
        }
        if before != after {
            changes.push(Change {
                index,
                source: tag_row(origin),
                after,
                file_revision: file_revision.clone(),
                tags_revision: tags_revision.clone(),
            })
        }
    }
    Ok(changes)
}

impl Health {
    pub(super) fn invalidate(&mut self) {
        self.records.clear();
        self.ready = false;
        self.first.clear();
        self.groups.clear();
        self.duplicate.clear();
        self.visible.clear();
        self.search = None;
        self.clear_selection();
    }
    fn clear_selection(&mut self) {
        self.selection.clear();
        self.chosen.clear();
        self.bulk_mode = false;
        self.edit.preview = None
    }
    fn toggle(&mut self, i: usize) {
        if self.chosen.insert(i) {
            self.selection.push(i)
        } else {
            self.chosen.remove(&i);
            self.selection.retain(|n| *n != i)
        }
    }
    fn insert(&mut self, t: &Value) {
        let index = self.records.len();
        let name = normalize(string(&t["title"]));
        let by = normalize(artist(t));
        let incomplete = name.is_empty()
            || t["titleFromFile"] == true
            || by.is_empty()
            || string(&t["album"]).trim().is_empty();
        let text = format!(
            "{} {} {} {}",
            name,
            by,
            normalize(string(&t["album"])),
            normalize(string(&t["format"]))
        );
        let seconds = t["seconds"].as_f64().unwrap_or_default();
        self.records.push(Row {
            text,
            incomplete,
            artwork: t["cover"] == true || !string(&t["cover"]).trim().is_empty(),
            seconds,
        });
        if name.is_empty() || by.is_empty() && seconds <= 0. {
            return;
        }
        let key = if by.is_empty() {
            format!("@{}|{name}", (seconds * 1000.).round() as u64)
        } else {
            format!("{by}|{name}")
        };
        if let Some(value) = self.first.get_mut(&key) {
            // Distinguish a singleton row from a group with one flag bit.
            const GROUP: usize = 1usize << (usize::BITS - 1);
            if *value & GROUP == 0 {
                let first = *value;
                *value = GROUP | self.groups.len();
                self.groups.push(vec![first, index]);
            } else {
                self.groups[*value & !GROUP].push(index)
            }
        } else {
            self.first.insert(key, index);
        }
    }
    fn filter(&mut self) {
        let query = normalize(&self.query);
        let terms = query
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let total = if self.category == 1 {
            self.duplicate.len()
        } else {
            self.records.len()
        };
        self.visible.clear();
        self.page = 0;
        if self.duration == 0 && self.category <= 1 && terms.is_empty() {
            self.search = None;
            if self.category == 1 {
                self.visible.extend_from_slice(&self.duplicate)
            } else {
                self.visible.extend(0..total)
            }
            return;
        }
        self.search = Some(Search {
            terms,
            cursor: 0,
            total,
        });
    }
    fn filter_step(&mut self) {
        let Some(search) = self.search.as_mut() else {
            return;
        };
        let until = Instant::now() + Duration::from_millis(2);
        let end = (search.cursor + 8192).min(search.total);
        while search.cursor < end {
            let p = search.cursor;
            if p.is_multiple_of(64) && Instant::now() >= until {
                break;
            }
            search.cursor += 1;
            let i = if self.category == 1 {
                self.duplicate[p]
            } else {
                p
            };
            let row = &self.records[i];
            if self.category == 2 && row.artwork || self.category == 3 && !row.incomplete {
                continue;
            }
            if self.duration > 0
                && !(row.seconds > 0. && row.seconds <= (self.duration * 60) as f64)
            {
                continue;
            }
            if search.terms.iter().all(|w| row.text.contains(w)) {
                self.visible.push(i)
            }
        }
        if search.cursor == search.total {
            self.search = None
        }
    }
}

impl Luma {
    fn health_tick(&mut self) {
        let size = rows(&self.data["files"]).len();
        if self.files.health.ready && self.files.health.records.len() == size {
            return;
        }
        if self.files.health.records.len() > size {
            self.files.health.invalidate()
        }
        let until = Instant::now() + Duration::from_millis(3);
        while self.files.health.records.len() < size {
            let i = self.files.health.records.len();
            let t = &self.data["files"][i];
            if self.data["fileTags"].get(string(&t["file"])).is_some() {
                let t = manual_row(self, i);
                self.files.health.insert(&t);
            } else {
                self.files.health.insert(t);
            }
            if i.is_multiple_of(32) && Instant::now() >= until {
                self.context.request_repaint();
                return;
            }
        }
        let h = &mut self.files.health;
        h.ready = true;
        h.first = HashMap::new();
        h.duplicate = std::mem::take(&mut h.groups)
            .into_iter()
            .flatten()
            .collect();
        h.filter();
    }

    fn file_presets(&mut self, ui: &mut Ui) {
        let rules = rows(&self.data["fileRules"]);
        let h = &mut self.files.health;
        let mut save = false;
        let mut remove = false;
        if !rules.is_empty()
            && let Some(i) = choice_rows(
                ui,
                "file-rules",
                local("Мои подборки", "Saved filters"),
                rules.iter().position(|item| item["name"] == h.preset),
                rules.len(),
                |i| string(&rules[i]["name"]).into(),
            )
        {
            let item = &rules[i];
            h.preset = string(&item["name"]).to_owned();
            h.deleting = false;
            h.category = GROUPS
                .iter()
                .position(|k| item["rule"]["category"] == *k)
                .unwrap_or_default();
            h.query = string(&item["rule"]["query"]).to_owned();
            h.duration = item["rule"]["duration"]
                .as_u64()
                .unwrap_or_default()
                .min(15);
            h.filter();
        }
        let same = rules
            .iter()
            .any(|r| string(&r["name"]).to_lowercase() == h.new_name.trim().to_lowercase());
        egui::CollapsingHeader::new(local("Сохранить подборку", "Save filter")).show(ui, |ui| {
            field(
                ui,
                &mut h.new_name,
                local("Название подборки", "Filter name"),
                100,
                &mut false,
            );
            if same {
                note(ui, local("Это название уже занято.", "This name is taken."))
            }
            save = button(
                ui,
                "BookmarkPlus",
                local("Сохранить условия", "Save conditions"),
                true,
                !same && !h.new_name.trim().is_empty(),
            );
        });
        if !h.preset.is_empty() {
            if h.deleting {
                note(
                    ui,
                    local(
                        "Удалить подборку? Все файлы сохранятся.",
                        "Delete the filter? All your files will be kept.",
                    ),
                );
                ui.horizontal_wrapped(|ui| {
                    if button(ui, "X", local("Отмена", "Cancel"), false, true) {
                        h.deleting = false
                    }
                    remove = button(ui, "Trash2", local("Удалить", "Delete"), false, true);
                });
            } else if button(
                ui,
                "Trash2",
                local("Удалить подборку", "Delete filter"),
                false,
                true,
            ) {
                h.deleting = true
            }
        }
        if save || remove {
            let mut list = rules.to_vec();
            if remove {
                list.retain(|r| r["name"] != h.preset);
                h.deleting = false;
                h.preset.clear();
            } else {
                h.preset = h.new_name.trim().to_owned();
                h.new_name.clear();
                list.insert(0,json!({"name":h.preset,"rule":{"category":GROUPS[h.category],"query":h.query,"duration":h.duration}}));
            }
            self.put("fileRules", Value::Array(list));
        }
    }

    pub(super) fn health_panel(&mut self, ui: &mut Ui) {
        self.health_tick();
        let h = &mut self.files.health;
        if !h.ready {
            note(
                ui,
                &format!(
                    "{} · {} / {}",
                    local("Проверяем файлы", "Checking files"),
                    h.records.len(),
                    rows(&self.data["files"]).len()
                ),
            );
            return;
        }
        let mut changed = false;
        let modes = [
            ("FolderOpen", local("Все файлы", "All files")),
            ("Copy", local("Похожие", "Similar")),
            ("ImageOff", local("Без обложки", "No cover")),
            ("Pencil", local("Неполные теги", "Missing tags")),
        ];
        if let Some(n) = segmented(ui, "file-category", &modes, h.category) {
            h.category = n;
            changed = true
        }
        changed |= field(
            ui,
            &mut h.query,
            local(
                "Название, исполнитель, альбом или формат",
                "Title, artist, album or format",
            ),
            250,
            &mut false,
        )
        .changed();
        let label = |n: u64| {
            if n == 0 {
                local("Любая длина", "Any duration").to_owned()
            } else {
                format!("{} {n} {}", local("До", "Up to"), local("мин", "min"))
            }
        };
        let durations = [0, 2, 3, 5, 8, 15];
        if let Some(i) = choice_rows(
            ui,
            "file-duration",
            local("Длительность", "Duration"),
            durations.iter().position(|&n| n == h.duration),
            durations.len(),
            |i| label(durations[i]).into(),
        ) && h.duration != durations[i]
        {
            h.duration = durations[i];
            changed = true;
        }
        if changed {
            h.preset.clear();
            h.deleting = false;
            h.filter()
        }
        self.file_presets(ui);
        let h = &mut self.files.health;
        h.filter_step();
        if let Some(search) = &h.search {
            note(
                ui,
                &format!(
                    "{} · {} / {}",
                    local("Фильтруем", "Filtering"),
                    search.cursor,
                    search.total
                ),
            );
            self.context.request_repaint();
            return;
        }
        let count = h.visible.len();
        note(ui, &format!("{} · {count}", local("Найдено", "Found")));
        paginate(ui, &mut h.page, count, 32);
        let page = h
            .visible
            .iter()
            .skip(h.page * 32)
            .take(32)
            .copied()
            .collect::<Vec<_>>();
        let mut bulk = false;
        let mut undo = false;
        ui.horizontal_wrapped(|ui| {
            if h.bulk_mode {
                if button(
                    ui,
                    "X",
                    local("Отменить выбор", "Cancel selection"),
                    false,
                    true,
                ) {
                    h.clear_selection()
                }
                if button(
                    ui,
                    "SquareCheck",
                    local("Выбрать страницу", "Select page"),
                    false,
                    true,
                ) {
                    for i in &page {
                        if h.chosen.insert(*i) {
                            h.selection.push(*i)
                        }
                    }
                }
                bulk = button(
                    ui,
                    "Pencil",
                    &format!("{} · {}", local("Изменить", "Edit"), h.selection.len()),
                    true,
                    !h.selection.is_empty(),
                );
            } else {
                if button(
                    ui,
                    "SquareCheck",
                    local("Изменить несколько", "Edit several"),
                    false,
                    count > 0,
                ) {
                    h.bulk_mode = true
                }
                if h.undo.is_some() {
                    undo = button(
                        ui,
                        "Undo2",
                        local("Отменить правки", "Undo changes"),
                        false,
                        true,
                    )
                }
            }
        });
        if bulk {
            self.files.health.edit = Edit::default();
            self.file_page(Page::Batch);
            return;
        }
        if undo {
            self.undo_tags();
            return;
        }
        for i in page {
            let track = manual_row(self, i);
            ui.push_id(i, |ui| {
                let mut edit = false;
                ui.horizontal_wrapped(|ui| {
                    let s = &mut self.files.health;
                    if s.bulk_mode {
                        let chosen = s.chosen.contains(&i);
                        if button(
                            ui,
                            if chosen { "Check" } else { "Plus" },
                            if chosen {
                                local("Снять", "Deselect")
                            } else {
                                local("Выбрать", "Select")
                            },
                            chosen,
                            true,
                        ) {
                            s.toggle(i)
                        }
                    } else {
                        if button(ui, "Play", local("Слушать", "Play"), false, true) {
                            self.play_rows(json!([self.data["files"][i]]), 0, false)
                        }
                        edit = button(ui, "Pencil", local("Теги", "Tags"), false, true);
                    }
                    ui.add(egui::Label::new(title_of(&track)).truncate());
                });
                let detail = subtitle(&track);
                let mut info = vec![detail, string(&track["format"]).to_owned()];
                if track["discNumber"].is_number() {
                    info.push(format!("{} {}", local("Диск", "Disc"), track["discNumber"]))
                }
                if track["trackNumber"].is_number() {
                    info.push(format!("#{}", track["trackNumber"]))
                }
                if self.files.health.records[i].incomplete {
                    info.push(local("Неполные теги", "Missing tags").into())
                }
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            info.into_iter()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · "),
                        )
                        .color(MUTED),
                    )
                    .truncate(),
                );
                if edit {
                    self.edit_file_tags(i)
                }
            });
        }
    }

    pub(super) fn edit_file_tags(&mut self, i: usize) {
        let t = &self.data["files"][i];
        let mut draft = Edit {
            index: i,
            source: t.clone(),
            ..Edit::default()
        };
        draft.fields[0] = string(&t["title"]).to_owned();
        draft.fields[1] = artist(t).to_owned();
        draft.fields[2] = string(&t["album"]).to_owned();
        self.files.health.edit = draft;
        self.file_page(Page::Edit)
    }

    pub(super) fn single_tags(&mut self, ui: &mut Ui) {
        let edit = &mut self.files.health.edit;
        let labels = [
            local("Название", "Title"),
            local("Исполнитель", "Artist"),
            local("Альбом", "Album"),
        ];
        note(
            ui,
            local(
                "Правки в медиатеке видны всем профилям этого ПК. Исходный файл не изменится.",
                "Library changes are visible to all profiles on this computer. The source file stays unchanged.",
            ),
        );
        for (i, label) in labels.into_iter().enumerate() {
            note(ui, label);
            field(ui, &mut edit.fields[i], label, 256, &mut false);
        }
        let valid = !edit.fields[0].trim().is_empty() && !self.files.folder.applying;
        if button(ui, "Save", local("Сохранить", "Save"), true, valid) {
            let Some(t) = self.data["files"]
                .get_mut(edit.index)
                .filter(|t| **t == edit.source)
            else {
                self.notice(local(
                    "Файл изменился. Откройте его заново.",
                    "The file changed. Reopen it.",
                ));
                return;
            };
            for (i, k) in ["title", "artist", "album"].into_iter().enumerate() {
                let old = if i == 1 {
                    artist(t)
                } else {
                    string(&t[k]).trim()
                };
                let next = edit.fields[i].trim();
                if old != next {
                    t[k] = Value::from(next);
                    if k == "title" {
                        t["titleFromFile"] = false.into()
                    }
                }
            }
            self.files_indexed();
            self.file_page(Page::Health);
        }
    }

    pub(super) fn batch_panel(&mut self, ui: &mut Ui) {
        let h = &mut self.files.health;
        note(
            ui,
            local(
                "Личные правки видны только в этом профиле. Нумерация следует порядку выбора и начинается заново на каждом диске альбома.",
                "Personal changes are visible only in this profile. Numbering follows selection order and restarts for each album disc.",
            ),
        );
        let mut preview = false;
        let mut apply = false;
        if let Some(items) = &h.edit.preview {
            note(
                ui,
                &format!(
                    "{} · {}",
                    local("Будет обновлено", "To update"),
                    items.len()
                ),
            );
            for c in items.iter().take(6) {
                let detail = PERSONAL
                    .iter()
                    .filter(|k| c.source[**k] != c.after[**k])
                    .map(|k| key(&c.after[*k]))
                    .collect::<Vec<_>>()
                    .join(" · ");
                note(ui, &format!("{} · {detail}", title_of(&c.after)));
            }
            ui.horizontal_wrapped(|ui| {
                apply = button(
                    ui,
                    "Check",
                    local("Применить", "Apply"),
                    true,
                    !items.is_empty() && !self.files.folder.applying,
                );
                if button(ui, "Pencil", local("Исправить", "Change"), false, true) {
                    preview = true
                }
            });
            if preview {
                h.edit.preview = None;
                return;
            }
        } else {
            for (i, label) in tag_names().into_iter().enumerate() {
                note(ui, label);
                field(ui, &mut h.edit.fields[i], label, 256, &mut false);
            }
            preview = button(
                ui,
                "Eye",
                local("Проверить изменения", "Preview changes"),
                true,
                !h.selection.is_empty(),
            );
        }
        if !h.edit.error.is_empty() {
            note(ui, &h.edit.error)
        }
        if preview {
            match plan(
                self,
                &self.files.health.selection,
                &self.files.health.edit.fields,
            ) {
                Ok(items) => {
                    self.files.health.edit.error.clear();
                    self.files.health.edit.preview = Some(items)
                }
                Err(message) => self.files.health.edit.error = message.to_owned(),
            }
        }
        if apply {
            self.commit_tags()
        }
    }

    pub(super) fn commit_tags(&mut self) {
        let Some(items) = self.files.health.edit.preview.take() else {
            return;
        };
        let Some(first) = items.first() else { return };
        let current = |stamp: &Option<Weak<Value>>, name: &str| {
            stamp.as_ref().map_or_else(
                || self.data[name].is_null(),
                |stamp| std::ptr::eq(stamp.as_ptr(), &self.data[name]),
            )
        };
        if !current(&first.file_revision, "files")
            || !current(&first.tags_revision, "fileTags")
            || items
                .iter()
                .any(|item| self.data["files"][item.index]["file"] != item.source["file"])
        {
            self.files.health.edit.error = local(
                "Медиатека изменилась. Выберите треки заново.",
                "Library changed. Select the tracks again.",
            )
            .into();
            return;
        }
        if !self.data["fileTags"].is_object() {
            self.data.replace("fileTags", json!({}));
        }
        let Some(updated) = self.data["fileTags"].as_object_mut() else {
            return;
        };
        let mut changes = Vec::with_capacity(items.len());
        for item in items {
            let k = string(&item.source["file"]);
            let mut patch = json!({});
            for field in PERSONAL {
                if item.after[field] != item.source[field] && valid_field(field, &item.after[field])
                {
                    patch[field] = item.after[field].clone()
                }
            }
            let previous = if patch.as_object().is_some_and(|p| p.is_empty()) {
                updated.remove(k)
            } else {
                updated.insert(
                    k.to_owned(),
                    json!({"digest":item.source["digest"],"patch":patch}),
                )
            };
            changes.push((k.to_owned(), previous));
        }
        self.files.health.undo = self
            .data
            .guard("fileTags")
            .map(|revision| TagUndo { revision, changes });
        self.changed("fileTags");
        self.files.health.invalidate();
        self.file_overrides();
        self.metadata_restart();
        self.file_page(Page::Health);
        self.after_save(|app| app.notice(local("Правки сохранены", "Changes saved")));
    }

    pub(super) fn undo_tags(&mut self) {
        if let Some(undo) = self.files.health.undo.take()
            && std::ptr::eq(undo.revision.as_ptr(), &self.data["fileTags"])
            && let Some(map) = self.data["fileTags"].as_object_mut()
        {
            for (key, old) in undo.changes {
                if let Some(previous) = old {
                    map.insert(key, previous);
                } else {
                    map.remove(&key);
                }
            }
            self.changed("fileTags");
            self.files.health.invalidate();
            self.file_overrides();
            self.metadata_restart();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, request};
    use super::*;
    use crate::Event;
    #[test]
    #[ignore = "explicit timing of the 100k file filter and dense local lyrics"]
    fn health_table_stress() {
        let mut app = fixture();
        let lyrics = "x".repeat(256 * 1024);
        app.data["files"]=Value::Array((0..32).map(|i|
            json!({"file":format!("s{i}"),"id":format!("local-s{i}"),"title":"A","album":"Old","lyrics":lyrics,"digest":"test"})
        ).collect());
        app.data["fileTags"] = Value::Object(
            (0..10_000)
                .map(|i| {
                    (
                        format!("other-{i}"),
                        json!({"digest":i.to_string(),"patch":{"album":"Other"}}),
                    )
                })
                .collect(),
        );
        let start = Instant::now();
        for _ in 0..20 {
            for i in 0..32 {
                std::hint::black_box(manual_row(&app, i));
            }
        }
        let render = start.elapsed();
        let mut health = Health::default();
        for i in 0..100_001 {
            health.records.push(Row {
                text: if i == 100_000 {
                    "moon arctic dance flac"
                } else {
                    "moon arctic breeze flac"
                }
                .into(),
                artwork: false,
                incomplete: false,
                seconds: 60.,
            });
        }
        health.query = "moon arctic dance".into();
        let start = Instant::now();
        health.filter();
        let mut steps = 0;
        let mut longest = Duration::ZERO;
        while health.search.is_some() {
            let slice = Instant::now();
            health.filter_step();
            steps += 1;
            longest = longest.max(slice.elapsed());
        }
        let filter = start.elapsed();
        assert!(steps > 1);
        assert_eq!(health.visible, [100_000]);
        let fields = ["New", "", "", "", "", ""].map(str::to_owned);
        let changes = plan(&app, &[1], &fields).unwrap();
        app.files.health.edit.preview = Some(changes);
        let start = Instant::now();
        app.commit_tags();
        let commit = start.elapsed();
        let write = request(&mut app, "storageWrite");
        assert!(write.fields.contains_key("fileTags"));
        app.receive(Event::Result(write.id, Ok(true.into())));
        drop(write);
        let start = Instant::now();
        app.undo_tags();
        let undo = start.elapsed();
        assert_eq!(app.data["fileTags"].as_object().unwrap().len(), 10_000);
        eprintln!(
            "20 × 32 rows {render:?}, filter {filter:?} in {steps} slices max {longest:?}, commit {commit:?}, undo {undo:?}"
        );
    }
    #[test]
    fn changing_the_query_discards_old_filter_results_before_bulk_selection() {
        let records = (0..35_000)
            .map(|i| Row {
                text: if i == 32_000 || i == 10 {
                    "night".into()
                } else {
                    "day".into()
                },
                incomplete: i == 32_000,
                artwork: i == 10,
                seconds: if i == 10 { 401. } else { 79. },
            })
            .collect();
        let mut h = Health {
            records,
            query: "day".into(),
            ..Default::default()
        };
        h.filter();
        h.filter_step();
        assert!(h.search.is_some());
        assert!(!h.visible.is_empty());
        h.query = "night".into();
        h.duration = 2;
        h.filter();
        assert!(h.visible.is_empty());
        while h.search.is_some() {
            h.filter_step();
        }
        assert_eq!(h.visible, [32_000]);
        h.category = 2;
        h.duration = 0;
        h.filter();
        while h.search.is_some() {
            h.filter_step();
        }
        assert_eq!(h.visible, [32_000]);
        h.query.clear();
        h.category = 0;
        h.filter();
        assert!(h.search.is_none());
        assert_eq!(h.visible.len(), 35_000);
    }

    #[test]
    fn personal_undo_is_sparse_and_never_overwrites_a_newer_change() {
        let mut app = fixture();
        app.data["fileTags"] = json!({"two":{"digest":"b".repeat(64),"patch":{"album":"Earlier"}}});
        let fields = ["New", "", "", "", "", ""].map(str::to_owned);
        let preview = plan(&app, &[1], &fields).unwrap();
        app.files.health.edit.preview = Some(preview);
        app.data["fileTags"]["two"]["patch"]["album"] = "Changed since preview".into();
        app.commit_tags();
        assert!(!app.files.health.edit.error.is_empty());
        assert!(app.requests().is_empty());
        assert_eq!(
            app.data["fileTags"]["two"]["patch"]["album"],
            "Changed since preview"
        );
        app.files.health.edit.preview = Some(plan(&app, &[1], &fields).unwrap());
        app.commit_tags();
        assert_eq!(app.files.health.undo.as_ref().unwrap().changes.len(), 1);
        let write = request(&mut app, "storageWrite");
        app.receive(Event::Result(write.id, Ok(true.into())));
        app.data["fileTags"]["two"]["patch"]["album"] = "Newer".into();
        app.undo_tags();
        assert_eq!(app.data["fileTags"]["two"]["patch"]["album"], "Newer");
        assert!(app.requests().is_empty());
    }
    #[test]
    fn selection_numbers_restart_by_album_disc_and_can_be_undone() {
        let mut app = fixture();
        let draft = ["New album", "Nova", "Nova", "2024", "", "7"].map(str::to_owned);
        let original = app.data["files"].clone();
        let p = plan(&app, &[1, 2, 0], &draft).unwrap();
        assert_eq!(p[0].after["trackNumber"], 7);
        assert_eq!(p[2].after["trackNumber"], 9);
        let mut invalid = draft.clone();
        invalid[5] = "9999".into();
        assert!(plan(&app, &[1, 2], &invalid).is_err());
        assert!(plan(&app, &[1, 1], &draft).is_err());
        app.files.health.edit.preview = Some(p);
        app.commit_tags();
        let write = request(&mut app, "storageWrite");
        assert!(write.args[0]["files"].is_null());
        assert_eq!(
            write.args[0]["fileTags"]["three"]["patch"]["trackNumber"],
            8
        );
        app.receive(Event::Result(write.id, Ok(true.into())));
        assert_eq!(app.data["files"], original);
        app.undo_tags();
        assert_eq!(app.data["fileTags"], json!({}));
        app.data["files"][2]["discNumber"] = 2.into();
        let p = plan(&app, &[1, 2, 0], &draft).unwrap();
        assert_eq!(p[1].after["trackNumber"], 7);
        assert_eq!(p[2].after["trackNumber"], 8);
    }

    #[test]
    fn duplicate_group_filter_requires_duration_if_artist_unknown() {
        let mut app = fixture();
        app.data["files"] = json!([
            {"id":"a","file":"a","title":"Ёж","seconds":1.0},
            {"id":"b","file":"b","title":"еж","seconds":2.0},
            {"id":"c","file":"c","title":"еж","seconds":1.0},
            {"id":"d","file":"d","title":"еж","seconds":1.0}
        ]);
        app.files.health.category = 1;
        // A busy runner can exhaust the 3 ms work budget after the first row.
        // Keep the same bounded, incremental scheduling as the actual view.
        for _ in 0..=rows(&app.data["files"]).len() {
            app.health_tick();
            if app.files.health.ready {
                break;
            }
        }
        assert!(app.files.health.ready);
        assert_eq!(app.files.health.visible, [0, 2, 3]);
    }
}
