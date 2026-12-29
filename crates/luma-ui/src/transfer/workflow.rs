use super::*;

impl Transfer {
    pub(super) fn fail(&mut self, code: &str) {
        self.status.clear();
        // Native dialog and network errors can contain private paths or URLs.
        // Match only the public codes and never echo raw input or credentials.
        self.error = match code {
            "IMPORT_TOO_LARGE" => local(
                "Список больше 8 МиБ. Выберите файл поменьше.",
                "The list exceeds 8 MiB. Choose a smaller file.",
            ),
            "IMPORT_TOO_MANY_ROWS" => local(
                "Разделите список на части до 50 000 строк.",
                "Split the list into parts of up to 50,000 rows.",
            ),
            "IMPORT_UNSUPPORTED" => local(
                "Этот формат не поддерживается. Попробуйте CSV или JSON.",
                "Unsupported format. Try CSV or JSON.",
            ),
            "IMPORT_EMPTY" | "EXPORT_EMPTY" => local(
                "Нет записей с доступными названиями.",
                "No records with usable titles.",
            ),
            "IMPORT_INDEX" => local(
                "Такого плейлиста в файле нет.",
                "This playlist is missing from the file.",
            ),
            "IMPORT_INVALID" => local(
                "Не удалось прочитать список. Проверьте формат и кодировку.",
                "Could not read the playlist. Check the format and encoding.",
            ),
            "LINK_UNAVAILABLE" => local(
                "Плейлист недоступен. Проверьте ссылку и права доступа.",
                "Playlist unavailable. Check the link and permissions.",
            ),
            "offline" => local(
                "Для Яндекс Музыки нужен вход в сеть без приватного режима.",
                "Sign in to Yandex Music and turn off private mode to use online search.",
            ),
            "noFiles" => local(
                "Совпадений нет. Сначала добавьте исходные записи в «Мои файлы».",
                "No matches. Add the source tracks to My Files first.",
            ),
            "changedFiles" => local(
                "Медиатека изменилась. Откройте список заново для повторного подбора.",
                "Your library changed. Reopen the list to match it again.",
            ),
            "changed" => local(
                "Плейлист уже изменён. Заново откройте его перед продолжением.",
                "The playlist has changed. Reopen it before continuing.",
            ),
            "search" => local(
                "Поиск не удался. Проверьте подключение и повторите запрос.",
                "Search failed. Check your connection and try again.",
            ),
            "query" => local(
                "Используйте только название и исполнителя, без ссылок и кодов.",
                "Use only the title and artist, without links or identifiers.",
            ),
            "save" => local(
                "Файл не сохранён. Проверьте свободное место и доступ к папке.",
                "Could not save the file. Check free space and folder permissions.",
            ),
            _ => local(
                "Не удалось завершить действие. Проверьте исходные данные и повторите попытку.",
                "Could not complete the action. Check the source and try again.",
            ),
        }
        .into();
    }

    pub(super) fn update_link(&mut self) {
        let s = if self.draft.input == Input::Paste {
            &self.draft.text
        } else {
            &self.draft.link
        };
        self.error.clear();
        self.draft.supported = Value::Null;
        self.draft.hint = Value::Null;
        if s.len() > 8192 || s.is_empty() {
            return;
        }
        let input = [Value::from(s.as_str())];
        self.draft.supported =
            luma_import::call("parseYandexPlaylistLink", &input).unwrap_or_default();
        if self.draft.supported.is_null() {
            self.draft.hint = luma_import::call("playlistFileSource", &input).unwrap_or_default();
        }
    }

    pub(super) fn start_edit(&mut self, i: usize) {
        let Some(entry) = self.review.entries.get(i) else {
            return;
        };
        if entry["saved"] == true || self.review.source_local {
            return;
        }
        let mut results = rows(&entry["candidates"]).to_vec();
        let current = &entry["track"];
        if !current.is_null() && !results.contains(current) {
            results.insert(0, current.clone())
        }
        self.editor = Editor {
            index: i,
            query: string(&entry["row"]["query"]).into(),
            results,
            remote: false,
        };
        self.show(View::Edit)
    }

    pub(super) fn choose(&mut self, track: Value) {
        let Some(e) = self.review.entries.get_mut(self.editor.index) else {
            return;
        };
        if self.view != View::Edit || e["saved"] == true {
            return;
        }
        e["track"] = track;
        e["excluded"] = false.into();
        e["failed"] = false.into();
        self.review.recount();
        self.back();
    }

    pub(super) fn skip(&mut self, i: usize) {
        let Some(e) = self.review.entries.get_mut(i) else {
            return;
        };
        if e["saved"] == true {
            return;
        }
        e["excluded"] = Value::Bool(e["excluded"] != true);
        self.review.recount();
        if self.view == View::Edit {
            self.back()
        }
    }

    pub(super) fn local_lookup(&mut self) {
        if self.busy().is_none() && !self.editor.query.trim().is_empty() {
            self.error.clear();
            self.build = Some(Build::search(self.editor.query.trim().to_owned()))
        }
    }
}

impl Luma {
    pub(super) fn transfer_uid(&self) -> Option<String> {
        let a = &self.remote["account"];
        let uid = key(&a["uid"]);
        (!uid.is_empty()
            && uid != "0"
            && a["offline"] != true
            && self.settings()["privateMode"] != true
            && !self.player.private)
            .then_some(uid)
    }

    pub(super) fn transfer_cancel(&mut self) {
        if self
            .transfer
            .busy()
            .is_some_and(|phase| !phase.cancellable())
        {
            return;
        }
        let searching = self.transfer.busy() == Some(Phase::Lookup);
        if let Some((id, _)) = self.transfer.request.take() {
            self.channel.pending.remove(&id);
            self.channel.outgoing.retain(|req| req.id != id);
        }
        self.transfer.build = None;
        self.transfer.commit = None;
        self.transfer.export.work = None;
        self.transfer.batch = Batch::default();
        self.transfer.error.clear();
        self.transfer.status = if searching {
            self.transfer.review.recount();
            local(
                "Поиск остановлен. Уже найденные треки сохранены в предпросмотре.",
                "Search stopped. Matches so far are still in the preview.",
            )
        } else {
            local("Отменено", "Cancelled")
        }
        .into();
    }

    pub(super) fn transfer_request(
        &mut self,
        phase: Phase,
        name: &str,
        args: Value,
        answer: impl FnOnce(&mut Luma, Reply) + 'static,
    ) {
        if self.transfer.request.is_some() {
            return;
        }
        let id = self.channel.next + 1;
        let epoch = self.epoch;
        let user = self.transfer_uid();
        self.transfer.request = Some((id, phase));
        self.transfer.error.clear();
        self.transfer.status.clear();
        self.call(name, args, move |app, result| {
            if app.nav.page != "transfer"
                || app.epoch != epoch
                || app.transfer.request != Some((id, phase))
            {
                return;
            }
            app.transfer.request = None;
            if matches!(phase, Phase::Link | Phase::Lookup)
                && (user.is_none() || user != app.transfer_uid())
            {
                app.transfer_cancel();
                app.transfer.fail("offline");
                return;
            }
            answer(app, result);
            app.context.request_repaint();
        })
    }

    pub(super) fn transfer_job(
        &mut self,
        phase: Phase,
        op: &str,
        args: Vec<Value>,
        answer: impl FnOnce(&mut Luma, Value) + 'static,
    ) {
        let payload = Value::Array(vec![op.into(), Value::Array(args)]);
        self.transfer_request(phase, "transfer", payload, move |app, reply| match reply {
            Ok(out) => answer(app, out),
            Err(code) => {
                if phase == Phase::Lookup {
                    app.transfer_cancel()
                }
                app.transfer.fail(&code);
            }
        })
    }

    /// Borrow the immutable playlist column for large profiles. Small profiles
    /// stay inline for the original JSON worker contract. In both paths the
    /// worker sees all lists, so duplicate IDs cannot bypass resume validation.
    pub(super) fn transfer_lists_job(
        &mut self,
        phase: Phase,
        op: &str,
        mut args: Vec<Value>,
        answer: impl FnOnce(&mut Luma, Value) + 'static,
    ) {
        let version = self.data.guard("lists");
        let shared = self.data.snapshot("lists");
        if shared.is_none() {
            args[2] = if self.data["lists"].is_array() {
                self.data["lists"].clone()
            } else {
                json!([])
            };
        }
        self.transfer_job(phase, op, args, move |app, out| {
            if version
                .as_ref()
                .is_some_and(|v| !std::ptr::eq(v.as_ptr(), &app.data["lists"]))
            {
                app.transfer.fail("changed");
                return;
            }
            answer(app, out);
        });
        if let Some(lists) = shared
            && let Some((id, _)) = self.transfer.request
            && let Some(req) = self
                .channel
                .outgoing
                .last_mut()
                .filter(|req| req.id == id && req.name == "transfer")
        {
            req.fields.insert("lists".into(), lists);
        }
    }

    pub(super) fn transfer_pick(&mut self, local_paths: bool) {
        if self.transfer.busy().is_some() {
            return;
        }
        let command = if local_paths {
            "playlistImport"
        } else {
            "openPlaylist"
        };
        self.transfer_request(
            Phase::Picker,
            command,
            json!([]),
            move |app, reply| match reply {
                Ok(Value::Null) => {}
                Ok(result) if local_paths => app.transfer.build = Some(Build::local(result)),
                Ok(doc) => app.transfer_read(doc, 0, Value::Null),
                Err(e) => app.transfer.fail(&e),
            },
        )
    }

    pub(super) fn transfer_link(&mut self) {
        if self.transfer.busy().is_some() {
            return;
        }
        if self.transfer_uid().is_none() {
            self.transfer.fail("offline");
            return;
        }
        let link = luma_import::call(
            "parseYandexPlaylistLink",
            &[Value::from(self.transfer.draft.link.as_str())],
        )
        .unwrap_or_default();
        if link.is_null() {
            self.transfer.fail("LINK_UNAVAILABLE");
            return;
        }
        // Never send the raw URL, tracking parameters or fragment.
        self.transfer_request(
            Phase::Link,
            "playlist",
            json!([link["id"], link["uid"]]),
            |app, reply| match reply {
                Ok(linked) if linked["tracks"].is_array() => {
                    app.transfer_read(Value::Null, 0, linked)
                }
                _ => app.transfer.fail("LINK_UNAVAILABLE"),
            },
        )
    }

    pub(super) fn transfer_read(&mut self, source: Value, number: usize, linked: Value) {
        if self.transfer.busy().is_some() {
            return;
        }
        let mut job = json!({"playlistIndex":number,"linked":!linked.is_null()});
        job["source"] = if linked.is_null() {
            source.clone()
        } else {
            linked.clone()
        };
        self.transfer_job(Phase::Read, "transferJob", vec![job], move |app, out| {
            if rows(&out["rows"]).is_empty() {
                app.transfer.fail("IMPORT_EMPTY");
                return;
            }
            app.transfer.build = Some(Build::review(source, out, linked));
        })
    }

    pub(super) fn transfer_unmatched(&mut self) {
        let entries = self.transfer.review.pending(false);
        self.transfer_job(
            Phase::Preview,
            "unmatchedText",
            vec![entries, local("Без названия", "Unavailable").into()],
            |app, out| {
                if let Value::String(s) = out {
                    app.transfer.unmatched = s;
                    app.transfer.show(View::Unmatched);
                }
            },
        )
    }
}
