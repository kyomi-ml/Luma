//! User-confirmed export of one playlist to a private Yandex destination.
//! Catalog entries and uploads are separate decisions. The host checks a
//! revision stamp for every local recording before creating the playlist.
use super::*;

// The Yandex catalog endpoint accepts up to 50k entries. Local playlists
// have no such limit. Build and verify projections in short, cancellable steps.
const MAX_ENTRIES: usize = 50_000;
const PAGE: usize = 192;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Allow {
    Skip,
    Catalog,
    Local,
}
struct Preparation {
    list: usize,
    version: Value,
    files: u64,
    count: usize,
    cursor: usize,
    approval: Option<Vec<Allow>>,
    output: Vec<Value>,
}
#[derive(Default)]
pub(super) struct CatalogExport {
    id: String,
    account: String,
    title: String,
    // Preserve the exact bytes shown for approval. Keeping each resolved
    // JSON object a second time would retain tens of thousands of maps.
    snapshot: Vec<String>,
    preparing: Option<Preparation>,
    plan: Value,
    include_files: bool,
    request: u64,
    pub sending: bool,
    failed: bool,
    complete: Option<usize>,
}

fn candidate(t: &Value) -> Value {
    let source = string(&t["source"]).to_lowercase();
    let external = !matches!(
        source.as_str(),
        "" | "яндекс"
            | "яндекс.музыка"
            | "яндекс музыка"
            | "yandex"
            | "yandex.music"
            | "yandex music"
            | "файл"
            | "на устройстве"
            | "local"
            | "catalog"
    ) || !matches!(string(&t["provider"]), "" | "yandex");
    json!({"id":t["id"],"albumId":t["albumId"],"title":t["title"],"artist":t["artist"],
           "file":t["file"],"unavailable":t["unavailable"],"audio":!t["audio"].is_null()&&t["audio"]!=false&&t["audio"]!="","external":external})
}

pub(super) fn reason(id: &str) -> &'static str {
    match id {
        "external" => local("Сторонние источники", "External sources"),
        "unavailable" => local("Недоступные записи", "Unavailable tracks"),
        "invalid" => local("Нет данных каталога", "Missing catalog data"),
        "missing" => local("Файл не найден", "Missing file"),
        "owner" => local("Другой владелец", "Another owner"),
        "duplicate" => local("Повторы", "Duplicates"),
        "already" => local("Уже загружены", "Already uploaded"),
        "changedFile" => local("Изменились после проверки", "Changed since review"),
        "reindex" => local("Нужно пересканировать", "Rescan needed"),
        _ => local("Формат или размер", "Format or size"),
    }
}

impl CatalogExport {
    fn approved(&self) -> Option<Vec<Allow>> {
        let mut allowed = vec![Allow::Skip; self.snapshot.len()];
        for (group, mode) in [("ready", Allow::Catalog), ("local", Allow::Local)] {
            if mode == Allow::Local && !self.include_files {
                continue;
            }
            for raw in self.plan[group].as_array()? {
                let slot = allowed.get_mut(usize::try_from(raw.as_u64()?).ok()?)?;
                if *slot != Allow::Skip {
                    return None;
                }
                *slot = mode;
            }
        }
        allowed
            .iter()
            .any(|mode| *mode != Allow::Skip)
            .then_some(allowed)
    }
}

impl Luma {
    pub(super) fn catalog_open(&mut self) {
        if self.files.catalog.sending {
            return;
        }
        let Some(i) = self.list_index() else { return };
        let Some(account) = self.file_uid() else {
            self.notice(local(
                "Для отправки нужен вход в Яндекс Музыку без приватного режима.",
                "Sign in to Yandex Music and turn off private mode to export.",
            ));
            return;
        };
        let row = &self.data["lists"][i];
        let title = string(&row["title"]).trim().to_owned();
        if title.is_empty() || rows(&row["tracks"]).is_empty() {
            self.notice(local("Плейлист пуст", "Empty playlist"));
            return;
        }
        if rows(&row["tracks"]).len() > MAX_ENTRIES {
            self.notice(local(
                "Для отправки в Яндекс выберите плейлист до 50 000 записей",
                "To export to Yandex, choose a playlist with up to 50,000 tracks",
            ));
            return;
        }
        self.files.catalog = CatalogExport {
            id: id_of(row),
            title,
            account,
            ..CatalogExport::default()
        };
        self.file_page(Page::Catalog);
        self.catalog_preview();
    }

    fn catalog_preview(&mut self) {
        self.catalog_prepare(false);
    }
    pub(super) fn catalog_send(&mut self) {
        self.catalog_prepare(true);
    }

    fn catalog_prepare(&mut self, send: bool) {
        let e = &self.files.catalog;
        if e.request != 0
            || e.preparing.is_some()
            || e.sending
            || self.files.page != Page::Catalog
            || send && (e.failed || e.complete.is_some())
        {
            return;
        }
        if self.files.upload.busy {
            self.notice(local(
                "Дождитесь окончания передачи файлов",
                "Wait for the file transfer to finish",
            ));
            return;
        }
        let Some((list, row)) = rows(&self.data["lists"])
            .iter()
            .enumerate()
            .find(|(_, row)| row["id"] == e.id)
        else {
            self.files.catalog.failed = true;
            return;
        };
        let count = rows(&row["tracks"]).len();
        let title = string(&row["title"]).trim();
        if self.file_uid().as_deref() != Some(&e.account)
            || title.is_empty()
            || !(1..=MAX_ENTRIES).contains(&count)
            || send && (title != e.title || count != e.snapshot.len())
        {
            self.files.catalog.failed = true;
            return;
        }
        let approval = if send {
            let Some(approved) = e.approved() else {
                self.files.catalog.failed = true;
                return;
            };
            Some(approved)
        } else {
            None
        };
        let files = self.files_revision();
        let e = &mut self.files.catalog;
        if !send {
            e.title = title.to_owned();
            e.snapshot = Vec::with_capacity(count);
            e.plan = Value::Null;
            e.failed = false;
            e.include_files = false;
            e.complete = None;
        }
        e.preparing = Some(Preparation {
            list,
            files,
            count,
            cursor: 0,
            version: self.temp["listsRevision"].clone(),
            approval,
            output: Vec::with_capacity(count),
        });
        self.catalog_step();
    }

    pub(super) fn catalog_step(&mut self) {
        let Some(mut work) = self.files.catalog.preparing.take() else {
            return;
        };
        let e = &self.files.catalog;
        let row = &self.data["lists"][work.list];
        let tracks = rows(&row["tracks"]);
        if self.files.page != Page::Catalog
            || self.nav.page != "tools"
            || !self.interactive()
            || self.file_uid().as_deref() != Some(&e.account)
            || row["id"] != e.id
            || self.files_revision() != work.files
            || self.temp["listsRevision"] != work.version
            || string(&row["title"]).trim() != e.title
            || tracks.len() != work.count
        {
            self.files.catalog.failed = true;
            return;
        }
        let until = Instant::now() + Duration::from_millis(2);
        let end = (work.cursor + PAGE).min(work.count);
        while work.cursor < end {
            let slot = work.cursor;
            let mut resolved = self.resolve_source(&tracks[slot]);
            Self::strip_uploaded_source(&mut resolved);
            let mut item = candidate(&resolved);
            let encoded = item.to_string();
            if let Some(selection) = &work.approval {
                if self.files.catalog.snapshot.get(slot) != Some(&encoded) {
                    self.files.catalog.failed = true;
                    return;
                }
                match selection[slot] {
                    Allow::Skip => {}
                    Allow::Catalog if !item["file"].is_string() => work.output.push(item),
                    Allow::Local if item["file"].is_string() => {
                        let stamp = &self.files.catalog.plan["stamps"][slot.to_string()];
                        if !stamp.is_string() {
                            self.files.catalog.failed = true;
                            return;
                        }
                        item["stamp"] = stamp.clone();
                        work.output.push(item);
                    }
                    _ => {
                        self.files.catalog.failed = true;
                        return;
                    }
                }
            } else {
                self.files.catalog.snapshot.push(encoded);
                work.output.push(item);
            }
            work.cursor += 1;
            if work.cursor.is_multiple_of(8) && Instant::now() >= until {
                break;
            }
        }
        if work.cursor < work.count {
            self.files.catalog.preparing = Some(work);
            self.context.request_repaint();
            return;
        }
        let request = self.channel.next + 1;
        let e = &mut self.files.catalog;
        let args = Value::Array(vec![
            Value::from(e.title.as_str()),
            Value::Array(work.output),
        ]);
        e.request = request;
        if work.approval.is_some() {
            if self.files.upload.busy {
                e.failed = true;
                e.request = 0;
                return;
            }
            e.sending = true;
            self.dispatch_catalog(request, args);
            return;
        }
        self.call("catalogPreview", args, move |app, reply| {
            let active = app.file_uid();
            let e = &mut app.files.catalog;
            if e.request != request {
                return;
            }
            e.request = 0;
            match reply {
                Ok(plan)
                    if plan["ready"].is_array()
                        && plan["local"].is_array()
                        && active.as_deref() == Some(&e.account) =>
                {
                    e.plan = plan
                }
                _ => e.failed = true,
            }
        });
    }

    fn dispatch_catalog(&mut self, id: u64, args: Value) {
        self.call("upload", args, move |app, reply| {
            let e = &mut app.files.catalog;
            if !e.sending || e.request != id {
                return;
            }
            e.request = 0;
            e.sending = false;
            if let Ok(result) = reply
                && let Some(n) = result["added"].as_u64()
            {
                e.complete = Some(n as usize);
                let account = e.account.clone();
                let mut changed = false;
                for row in rows(&result["uploaded"]) {
                    changed |= app.bind_upload(&account, string(&row["key"]), row);
                }
                if changed {
                    app.changed("edits");
                }
                app.notice(format!(
                    "{} · {n}",
                    local("Добавлено в Яндекс Музыку", "Added to Yandex Music")
                ));
                app.refresh_catalog_lists();
            } else {
                e.failed = true;
                app.notice(local(
                    "Проверьте приватный плейлист в Яндекс Музыке перед повторной отправкой.",
                    "Check the private Yandex playlist before retrying.",
                ));
            }
        })
    }

    pub(super) fn catalog_panel(&mut self, ui: &mut Ui) {
        self.catalog_step();
        let e = &mut self.files.catalog;
        heading(ui, &e.title);
        if let Some(work) = &e.preparing {
            note(
                ui,
                &format!(
                    "{} · {} / {}",
                    local("Проверено", "Checked"),
                    work.cursor,
                    work.count
                ),
            );
            if button(ui, "X", local("Отмена", "Cancel"), false, true) {
                let preview = work.approval.is_none();
                e.preparing = None;
                if preview {
                    if self.nav.previous.is_empty() {
                        self.navigate("library");
                    } else {
                        self.history_go(false);
                    }
                }
            }
            return;
        }
        if e.failed {
            note(
                ui,
                local(
                    "Не удалось завершить отправку. Перед повтором проверьте список в Яндекс Музыке. Он мог сохраниться частично.",
                    "Could not finish the export. Check Yandex Music before retrying. The playlist may be incomplete.",
                ),
            );
            if button(
                ui,
                "RefreshCw",
                local("Проверить заново", "Review again"),
                false,
                true,
            ) {
                self.catalog_preview()
            }
            return;
        }
        if let Some(n) = e.complete {
            note(
                ui,
                &format!(
                    "{} · {n} / {}",
                    local("Добавлено", "Added"),
                    e.snapshot.len()
                ),
            );
            return;
        }
        if e.request != 0 || !e.plan.is_object() {
            note(
                ui,
                if e.sending {
                    local("Отправляем в Яндекс Музыку…", "Sending to Yandex Music…")
                } else {
                    local("Проверяем плейлист…", "Checking playlist…")
                },
            );
            let progress = string(&self.remote["progress"]);
            if e.sending && !progress.is_empty() {
                note(ui, progress)
            }
            return;
        }
        let ready = rows(&e.plan["ready"]).len();
        let files = rows(&e.plan["local"]).len();
        let bytes = storage::size(e.plan["bytes"].as_u64().unwrap_or_default());
        note(
            ui,
            &format!("{} · {ready}", local("Треки каталога", "Catalog tracks")),
        );
        if files > 0 {
            check(
                ui,
                &format!(
                    "{} · {files} · {bytes}",
                    local("Включить мои файлы", "Include my files")
                ),
                &mut e.include_files,
            );
            note(
                ui,
                local(
                    "Отправляйте только те записи, на загрузку которых у вас есть права.",
                    "Upload only recordings you have permission to share.",
                ),
            );
        }
        let total = ready + if e.include_files { files } else { 0 };
        if total < e.snapshot.len() {
            note(
                ui,
                &format!(
                    "{} · {}",
                    local("Останутся только в Luma", "Kept in Luma only"),
                    e.snapshot.len() - total
                ),
            );
            if let Some(excluded) = e.plan["excluded"].as_object() {
                for (id, n) in excluded {
                    note(ui, &format!("{} · {n}", reason(id)))
                }
            }
        }
        note(
            ui,
            local(
                "Будет создан новый приватный плейлист. Локальный список не изменится.",
                "A new private playlist will be created. Your local playlist is unchanged.",
            ),
        );
        if button(
            ui,
            "CloudUpload",
            &format!(
                "{} · {total}",
                local("Создать в Яндексе", "Create in Yandex")
            ),
            true,
            total > 0,
        ) {
            self.catalog_send()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, request};
    use super::*;
    use crate::Event;

    fn start(count: usize) -> Luma {
        let mut app = fixture();
        app.nav.page = "list".into();
        app.nav.target = "test".into();
        app.data["lists"][0]["tracks"]=Value::Array((0..count)
           .map(|n|json!({"id":(n+1).to_string(),"albumId":"1","title":"Synthetic","artist":"Nova"}))
           .collect());
        app.catalog_open();
        app
    }
    fn finish(app: &mut Luma) -> usize {
        let mut passes = 0;
        while app.files.catalog.preparing.is_some() {
            passes += 1;
            app.catalog_step();
            assert!(passes <= MAX_ENTRIES);
        }
        passes
    }
    #[test]
    fn preview_yields_and_rejects_an_account_or_source_change_before_initiating_export() {
        let mut app = start(PAGE * 2);
        assert!(app.requests().is_empty());
        assert!(app.files.catalog.preparing.is_some());
        app.data["settings"]["privateMode"] = true.into();
        finish(&mut app);
        assert!(app.files.catalog.failed);
        assert!(app.requests().is_empty());
        let mut app = start(PAGE + 1);
        assert!(finish(&mut app) > 0);
        ok(
            &mut app,
            "catalogPreview",
            json!({"ready":[1,2],"local":[]}),
        );
        app.catalog_send();
        assert!(app.requests().is_empty());
        app.data["lists"][0]["tracks"][0]["title"] = "Changed".into();
        app.revise("lists");
        finish(&mut app);
        assert!(app.files.catalog.failed);
        assert!(app.requests().is_empty());
    }
    #[test]
    fn only_approved_files_are_sent_in_original_slot_order_with_exact_stamps() {
        let mut app = fixture();
        app.nav.page = "list".into();
        app.nav.target = "test".into();
        app.catalog_open();
        ok(
            &mut app,
            "catalogPreview",
            json!({"ready":[1],"local":[0],"stamps":{"0":"approved"}}),
        );
        app.files.catalog.include_files = true;
        app.catalog_send();
        let send = request(&mut app, "upload");
        assert_eq!(send.args[1][0]["stamp"], "approved");
        assert_eq!(send.args[1][1]["id"], "44");
        assert!(send.args[1][1]["stamp"].is_null());
        app.catalog_send();
        assert!(app.requests().is_empty());
        app.receive(Event::Result(send.id, Ok(json!({"added":2}))));
        assert_eq!(app.files.catalog.complete, Some(2));
    }
    #[test]
    #[ignore = "explicit 50k playlist stress"]
    fn export_maximum_catalog_in_bounded_steps() {
        let mut app = start(MAX_ENTRIES);
        let preview = finish(&mut app);
        let r = request(&mut app, "catalogPreview");
        assert_eq!(rows(&r.args[1]).len(), MAX_ENTRIES);
        app.receive(Event::Result(
            r.id,
            Ok(json!({"ready":(0..MAX_ENTRIES).collect::<Vec<_>>(),"local":[]})),
        ));
        app.catalog_send();
        let send = finish(&mut app);
        assert!(preview > 200 && send > 200);
        let result = request(&mut app, "upload");
        assert_eq!(rows(&result.args[1]).len(), MAX_ENTRIES);
        assert_eq!(
            result.args[1][MAX_ENTRIES - 1]["id"],
            MAX_ENTRIES.to_string()
        );
        eprintln!("50k catalog, preview steps {preview}, validation steps {send}");
    }
}
