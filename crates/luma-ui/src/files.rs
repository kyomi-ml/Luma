//! Device files and profile-scoped file operations. Physical paths remain in
//! the native host, with only mount keys passed through the UI.
use crate::{
    Luma, id_of, key,
    kit::*,
    rows, string,
    transfer::{local, widgets::*},
};
use eframe::egui::{self, Ui};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::{Duration, Instant};

mod album;
mod appearance;
mod catalog;
mod checks;
mod display;
mod folder;
mod health;
mod legacy;
mod metadata;
mod recording;
mod storage;
#[cfg(test)]
mod tests;
mod track;
mod upload;
mod uploaded;
use folder::Folder;
pub(crate) use track::track_row;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Page {
    #[default]
    Folders,
    Health,
    Audit,
    Reindex,
    Edit,
    Batch,
    Versions,
    Copies,
    Catalog,
    Uploads,
    Album,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Folders => local("Мои файлы", "My Files"),
            Self::Health => local("Проверка файлов", "Library health"),
            Self::Audit => local("Доступность офлайн", "Offline availability"),
            Self::Reindex => local("Теги альбомов", "Album tags"),
            Self::Edit => local("Теги записи", "Recording tags"),
            Self::Batch => local("Личные теги", "Personal tags"),
            Self::Versions => local("Версия трека", "Track version"),
            Self::Copies => local("Личные копии", "Personal copies"),
            Self::Catalog => local("Отправить в Яндекс Музыку", "Export to Yandex Music"),
            Self::Uploads => local("Загрузка в Яндекс Музыку", "Upload to Yandex Music"),
            Self::Album => local("Моя версия альбома", "My album version"),
        }
    }
}

fn paginate(ui: &mut Ui, page: &mut usize, count: usize, limit: usize) {
    *page = (*page).min(count.saturating_sub(1) / limit);
    if count <= limit {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        if button(
            ui,
            "ChevronLeft",
            local("Назад", "Previous"),
            false,
            *page > 0,
        ) {
            *page = page.saturating_sub(1)
        }
        note(ui, &format!("{} / {}", *page + 1, count.div_ceil(limit)));
        if button(
            ui,
            "ChevronRight",
            local("Далее", "Next"),
            false,
            (*page + 1) * limit < count,
        ) {
            *page += 1
        }
    });
}

#[derive(Default)]
pub(crate) struct FileTools {
    revision: u64,
    legacy: Option<legacy::Offer>,
    folder: Folder,
    picking: bool,
    track: Value,
    overrides: HashSet<usize>,
    meta: metadata::Metadata,
    copies: storage::Copies,
    cache: storage::Cache,
    audit: checks::Audit,
    reindex: checks::Reindex,
    health: health::Health,
    page: Page,
    record: recording::Recording,
    edit: Option<appearance::Editor>,
    appearance_saving: bool,
    renamed: Vec<String>,
    catalog: catalog::CatalogExport,
    upload: upload::Uploads,
    upload_target: Option<String>,
    album: album::Album,
}

impl Luma {
    /// Build once from the same immutable data the host will deliver. The
    /// index is a transient sibling of the profile, never a stored key. Keep
    /// the last slot of a repeated legacy ID, just like the original index.
    pub fn prepare_file_index(files: &Value) -> Value {
        let mut index = serde_json::Map::new();
        for (i, t) in rows(files).iter().enumerate() {
            index.insert(id_of(t), Value::from(i));
        }
        Value::Object(index)
    }

    pub(crate) fn install_file_index(&mut self, index: Value) {
        let files = rows(&self.data["files"]);
        if index.as_object().is_some_and(|m| m.len() <= files.len())
            && files
                .last()
                .is_some_and(|last| index[id_of(last)] == files.len() - 1)
        {
            self.temp["filesIndex"] = index;
        } else {
            self.reindex();
        }
    }

    pub(crate) fn files_ready(&mut self) {
        self.files = FileTools::default();
        self.index_renamed();
        self.file_overrides();
        self.metadata_restart();
        self.folder_load();
    }
    pub(crate) fn files_suspend(&mut self) {
        self.upload_stop();
        self.checks_stop();
        self.metadata_stop();
    }
    pub(crate) fn files_revision(&self) -> u64 {
        self.files.revision
    }
    pub(crate) fn files_enter(&mut self) {
        if self.nav.page == "tools" && self.nav.target == "quality" {
            self.checks_stop();
        } else {
            self.quality_reset();
        }
        if self.nav.page != "tools" {
            self.checks_stop();
            self.files.health = health::Health::default();
            self.files.page = Page::Folders;
            self.temp["locateAudioFile"] = Value::Null;
            self.temp["locateAudioFocus"] = Value::Null;
            self.files.track = Value::Null;
            self.files.record = recording::Recording::default();
            self.files.album = album::Album::default();
            if !self.files.catalog.sending {
                self.files.catalog = catalog::CatalogExport::default();
            }
            self.temp["pickRevision"] = Value::Null;
        }
        if self.nav.page == "files" && !self.files.folder.busy() {
            self.folder_load()
        }
    }
    pub(crate) fn files_tick(&mut self) {
        if !self.ready || self.storage.reload || self.storage.exit {
            return;
        }
        self.legacy_tick();
        self.folder_tick();
        self.metadata_tick();
        self.upload_tick();
    }
    fn files_replaced(&mut self, index: Value) {
        self.files.revision = self.files.revision.wrapping_add(1);
        self.install_file_index(index);
        self.file_details_changed();
    }

    // Both tag edits and small picker changes have a current index here.
    fn files_indexed(&mut self) {
        self.changed("files");
        self.files.revision = self.files.revision.wrapping_add(1);
        self.file_details_changed();
    }

    fn shift_file_slots(&mut self, added: usize, removed: Option<(String, usize)>) {
        let files = rows(&self.data["files"]);
        let complete = self.temp["filesIndex"]
            .as_object_mut()
            .is_some_and(|index| {
                if let Some((id, i)) = &removed
                    && index.remove(id) != Some(Value::from(*i))
                {
                    return false;
                }
                if index.len() + added != files.len() {
                    return false;
                }
                for slot in index.values_mut() {
                    let Some(i) = slot.as_u64().map(|n| n as usize) else {
                        return false;
                    };
                    let offset =
                        usize::from(removed.as_ref().is_some_and(|(_, deleted)| i > *deleted));
                    let position = i.saturating_add(added).saturating_sub(offset);
                    if position >= files.len() {
                        return false;
                    }
                    *slot = Value::from(position);
                }
                for (i, file) in files.iter().take(added).enumerate() {
                    index.insert(id_of(file), Value::from(i));
                }
                index.len() == files.len()
            });
        if !complete {
            self.reindex();
        }
        self.files_indexed();
    }

    fn file_details_changed(&mut self) {
        self.files.health.invalidate();
        self.uploads_changed();
        self.file_overrides();
        self.metadata_restart();
    }
    pub(crate) fn open_quality_tools(&mut self) {
        self.go("tools", "quality");
    }
    pub(crate) fn file_route(&self) -> Option<Page> {
        if self.nav.page != "tools" || self.nav.target == "quality" {
            return None;
        }
        // Keep only a panel identifier. Editors, transfers and record-specific
        // views cannot be reconstructed without their transient selection.
        Some(match self.files.page {
            Page::Edit | Page::Batch => Page::Health,
            Page::Versions | Page::Album | Page::Catalog | Page::Uploads => Page::Folders,
            page => page,
        })
    }

    pub(crate) fn file_page(&mut self, page: Page) {
        self.checks_stop();
        self.files.page = page;
        if self.nav.page != "tools" || self.nav.target == "quality" {
            self.navigate("tools")
        }
        match page {
            Page::Audit => self.files_audit(),
            Page::Reindex => self.files_reindex(),
            _ => {}
        }
    }
    pub(crate) fn files_pick(&mut self) {
        if self.files.picking || self.files.folder.applying {
            return;
        }
        self.files.picking = true;
        self.call("pick", json!(["files"]), |app, reply| {
            app.files.picking = false;
            match reply {
                Ok(Value::Array(items)) => {
                    if items.is_empty() {
                        return;
                    }
                    let existing = rows(&app.data["files"]);
                    let index = app.temp["filesIndex"]
                        .as_object()
                        .filter(|m| m.len() == existing.len());
                    let mut seen: HashSet<String> = if index.is_some() {
                        HashSet::with_capacity(items.len())
                    } else {
                        existing.iter().map(id_of).collect()
                    };
                    let new: Vec<Value> = items
                        .into_iter()
                        .filter(|v| {
                            let id = id_of(v);
                            !string(&v["file"]).is_empty()
                                && !id.is_empty()
                                && !index.is_some_and(|m| m.contains_key(&id))
                                && seen.insert(id)
                        })
                        .collect();
                    if new.is_empty() {
                        app.notice("Эти треки уже в медиатеке");
                        return;
                    }
                    let count = new.len();
                    if let Some(files) = app.data["files"].as_array_mut() {
                        files.splice(0..0, new);
                        app.shift_file_slots(count, None);
                        app.notice(format!("{} · {count}", tr("Добавлено")));
                        app.navigate("files");
                    }
                }
                Ok(_) => {}
                Err(_) => app.notice(local(
                    "Не удалось добавить файлы. Проверьте доступ.",
                    "Unable to add files. Check permissions.",
                )),
            }
        });
    }
    pub(crate) fn files_actions(&mut self, ui: &mut Ui) {
        if action(ui, "Добавить файлы") {
            self.files_pick()
        }
        if action(ui, "Добавить папку") {
            self.folder_choose(false)
        }
        if !rows(&self.data["files"]).is_empty()
            && action(ui, local("В Яндекс Музыку", "Upload to Yandex Music"))
        {
            self.file_upload_open(None);
        }
        if action(ui, "Качество и дубли") {
            self.open_quality_tools()
        }
        if self.files.folder.job.is_object() && action(ui, "Проверка папки") {
            self.file_page(Page::Folders)
        }
        if !rows(&self.remote["copies"]).is_empty()
            && action(ui, local("Личные копии", "Personal copies"))
        {
            self.file_page(Page::Copies)
        }
    }
    pub(crate) fn files_settings(&mut self, ui: &mut Ui) {
        heading(ui, local("Файлы и резервные копии", "Files and backups"));
        self.metadata_setting(ui);
        self.uploads_panel(ui);
        if action(ui, "Мои файлы") {
            self.navigate("files")
        }
        self.backup_panel(ui);
        heading(ui, local("Хранилище", "Storage"));
        self.cache_panel(ui);
    }
    pub(crate) fn file_list_actions(&mut self, ui: &mut Ui) {
        if self.file_uid().is_some() && action(ui, local("В Яндекс Музыку", "To Yandex Music"))
        {
            self.catalog_open()
        }
    }
    pub(crate) fn files_view(&mut self, ui: &mut Ui) {
        if self.nav.target == "quality" {
            ui.horizontal_wrapped(|ui| {
                if back(ui) {
                    if self.nav.previous.is_empty() {
                        self.navigate("library");
                    } else {
                        self.history_go(false);
                    }
                    return;
                }
                ui.label(
                    egui::RichText::new(tr("Качество и дубли"))
                        .font(font(24., true))
                        .color(WHITE),
                );
                if button(ui, "LibraryBig", Page::Health.title(), false, true) {
                    self.file_page(Page::Health)
                }
            });
            if self.nav.page == "tools" && self.nav.target == "quality" {
                self.quality_view(ui);
            }
            return;
        }
        let page = self.files.page;
        ui.horizontal_wrapped(|ui| {
            if back(ui) {
                match page {
                    Page::Edit | Page::Batch => self.file_page(Page::Health),
                    Page::Folders => self.navigate("files"),
                    Page::Versions | Page::Album | Page::Catalog | Page::Uploads
                        if !self.nav.previous.is_empty() =>
                    {
                        self.history_go(false)
                    }
                    _ => self.file_page(Page::Folders),
                }
            }
            ui.label(
                egui::RichText::new(page.title())
                    .font(font(24., true))
                    .color(WHITE),
            );
        });
        if page != self.files.page || self.nav.page != "tools" {
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt(("file-tools", page))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match page {
                    Page::Folders => {
                        self.folder_panel(ui);
                        ui.horizontal_wrapped(|ui| {
                            for (p, symbol) in [
                                (Page::Health, "LibraryBig"),
                                (Page::Audit, "FolderSearch"),
                                (Page::Reindex, "RotateCcw"),
                            ] {
                                if button(ui, symbol, p.title(), false, true) {
                                    self.file_page(p)
                                }
                            }
                        });
                    }
                    Page::Health => {
                        ui.horizontal_wrapped(|ui| {
                            for (p, symbol) in [
                                (Page::Folders, "FolderOpen"),
                                (Page::Audit, "FolderSearch"),
                                (Page::Reindex, "RotateCcw"),
                            ] {
                                if button(ui, symbol, p.title(), false, true) {
                                    self.file_page(p)
                                }
                            }
                        });
                        self.health_panel(ui)
                    }
                    Page::Audit => self.audit_panel(ui),
                    Page::Reindex => self.reindex_panel(ui),
                    Page::Edit => self.single_tags(ui),
                    Page::Batch => self.batch_panel(ui),
                    Page::Versions => self.recording_panel(ui),
                    Page::Copies => self.copies_view(ui),
                    Page::Catalog => self.catalog_panel(ui),
                    Page::Uploads => self.uploads_panel(ui),
                    Page::Album => self.album_panel(ui),
                }
            });
    }
}
