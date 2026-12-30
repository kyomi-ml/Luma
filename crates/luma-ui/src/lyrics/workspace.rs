use super::*;
use timing::{chapters, timestamp, track_chapters};

impl Luma {
    pub(crate) fn lyrics_view(&mut self, ui: &mut Ui) {
        if self.player.active.is_null() {
            message(ui, say("Выберите трек", "Choose a track"));
            return;
        }
        self.load_lyrics(true);
        ui.push_id(("lyrics", self.player.serial), |ui| {
            ui.spacing_mut().item_spacing = vec2(6., 9.);
            let mut tab = self.temp["lyrics"]["tab"]
                .as_str()
                .unwrap_or("text")
                .to_owned();
            ui.horizontal_wrapped(|ui| {
                for (id, ru, en) in [
                    ("text", "Текст", "Lyrics"),
                    ("editor", "Разметка", "Timing"),
                    ("markers", "Метки", "Markers"),
                ] {
                    if button(ui, "", say(ru, en), tab == id) {
                        tab = id.to_owned();
                    }
                }
            });
            self.temp["lyrics"]["tab"] = json!(tab);
            match tab.as_str() {
                "editor" => self.lyric_editor(ui),
                "markers" => self.lyric_markers(ui),
                _ => {
                    if self.library_lyrics.pending.is_some() {
                        self.lyric_import_preview(ui);
                    } else {
                        let current = &self.library_lyrics.current;
                        let sources = current.sources.clone();
                        let selected = current.source;
                        if sources.len() > 1 {
                            ui.horizontal_wrapped(|ui| {
                                for source in sources {
                                    if button(ui, "", source.label(), selected == source)
                                        && selected != source
                                    {
                                        self.lyric_edit(json!({"source":source.id()}));
                                        self.temp["lyrics"]["query"] = Value::Null;
                                        self.temp["lyrics"]["follow-reader"] = json!(true);
                                        self.load_lyrics(true);
                                    }
                                }
                            });
                        }
                        self.lyric_present(ui);
                        let overlay = self.overlay_visible();
                        if button(
                            ui,
                            "PanelLeft",
                            if overlay {
                                say("Убрать текст", "Hide floating lyrics")
                            } else {
                                say("Текст поверх окон", "Floating lyrics")
                            },
                            false,
                        ) {
                            self.set_overlay_visible(!overlay);
                        }
                        ui.collapsing(
                            say("Источник и синхронизация", "Source and timing"),
                            |ui| self.lyric_tools(ui),
                        );
                    }
                }
            }
            ui.add_space(4.);
            self.lyric_transport(ui, tab == "editor");
        });
    }
    fn lyric_transport(&mut self, ui: &mut Ui, editing: bool) {
        let max = self.lyric_duration();
        let mut at = self.player.elapsed;
        ui.horizontal_wrapped(|ui| {
            let playing = self.player.playing;
            let name = if playing {
                say("Пауза", "Pause")
            } else {
                say("Слушать", "Play")
            };
            if tool_button(
                ui,
                if playing { "PauseFill" } else { "PlayFill" },
                name,
                true,
            ) && !self.player.loading
            {
                self.control("toggle");
            }
            ui.label(RichText::new(format!("{} / {}", clock(at), clock(max))).size(13.));
        });
        if max > 0. {
            ui.scope(|ui| {
                ui.spacing_mut().slider_width = ui.available_width() - 2.;
                if ui
                    .add_enabled(
                        !self.player.loading,
                        Slider::new(&mut at, 0.0..=max)
                            .step_by(0.01)
                            .show_value(false),
                    )
                    .on_hover_text(say("Перейти к отметке", "Jump to a marker"))
                    .changed()
                {
                    self.lyric_jump(at);
                }
            });
        }
        let slow = self.library_lyrics.slow_preview;
        if editing
            && !self.player.loading
            && button(
                ui,
                "Gauge",
                if slow {
                    say("Обычная скорость", "Normal speed")
                } else {
                    say("Замедлить до 0,75×", "Slow to 0.75×")
                },
                slow,
            )
        {
            self.library_lyrics.slow_preview = !slow;
            if slow {
                self.configure();
            } else {
                let mut config = self.settings().clone();
                config["rate"] = json!(0.75);
                config["slowed"] = json!(false);
                self.fire("configure", json!([config, self.effective_eq()]));
            }
        }
    }

    fn lyric_import_file(&mut self) {
        if self.temp["lyrics"]["fileBusy"] == true {
            return;
        }
        self.temp["lyrics"]["fileBusy"] = json!(true);
        let key = self.library_lyrics.current.key.clone();
        self.call("openLyrics", json!([]), move |app, response| {
            if app.library_lyrics.current.key != key {
                return;
            }
            app.temp["lyrics"]["fileBusy"] = json!(false);
            match response {
                Ok(Value::String(s)) if s.len() > MAX_BYTES => app.notice(Problem::Size.label()),
                Ok(Value::String(s)) if !s.trim().is_empty() => {
                    let text: Arc<str> = match timing::import_text(&s) {
                        Ok(text) => text.into(),
                        Err(Problem::Size) => {
                            app.notice(Problem::Size.label());
                            return;
                        }
                        Err(_) => {
                            app.notice(say(
                                "Проверьте кодировку и временные метки файла.",
                                "Check the encoding and timestamps.",
                            ));
                            return;
                        }
                    };
                    let mut preview = Parsed::default();
                    preview.request(
                        &app.context,
                        Parse {
                            text: text.clone(),
                            duration: 0.,
                            shift: 0,
                            scale: 1.,
                        },
                    );
                    app.library_lyrics.pending = Some(Imported { text, preview });
                }
                Ok(Value::Null) => {}
                Ok(_) => app.notice(say("В этом файле нет текста.", "This file is empty.")),
                Err(err) => app.notice(err),
            }
        });
    }
    fn lyric_export_file(&mut self, text: &str) {
        if self.temp["lyrics"]["fileBusy"] == true {
            return;
        }
        if text.len() > MAX_BYTES {
            self.notice(Problem::Size.label());
            return;
        }
        self.temp["lyrics"]["fileBusy"] = json!(true);
        let key = self.library_lyrics.current.key.clone();
        self.call(
            "saveDocument",
            json!([{"kind":"lyrics","text":text}]),
            move |app, response| {
                if app.library_lyrics.current.key != key {
                    return;
                }
                app.temp["lyrics"]["fileBusy"] = json!(false);
                match response {
                    Ok(v) if !v.is_null() && v != false => {
                        app.notice(say("Копия сохранена", "Copy saved"))
                    }
                    Err(_) => app.notice(say(
                        "Не удалось сохранить файл. Проверьте папку и повторите.",
                        "Could not save this file. Check the folder and try again.",
                    )),
                    _ => {}
                }
            },
        );
    }
    fn lyric_import_preview(&mut self, ui: &mut Ui) {
        let Some(pending) = self.library_lyrics.pending.as_ref() else {
            return;
        };
        if pending.preview.busy() {
            message(ui, say("Чтение файла…", "Reading file…"));
            return;
        }
        let doc = pending.preview.doc.clone();
        let content = pending.text.clone();
        if doc.rows.is_empty() {
            message(
                ui,
                if doc.limited() {
                    Problem::Size.label()
                } else {
                    say("В этом файле нет текста.", "This file is empty.")
                },
            );
            if button(ui, "X", say("Отмена", "Cancel"), false) {
                self.library_lyrics.pending = None;
            }
            return;
        }
        heading(ui, say("Импорт текста", "Import lyrics"));
        message(
            ui,
            &format!(
                "{} · {}  /  {} · {}",
                say("Строк", "Lines"),
                doc.rows.len(),
                say("Меток слов", "Word marks"),
                doc.words
            ),
        );
        for row in doc.rows.iter().take(3) {
            raw_message(ui, &row.text.chars().take(120).collect::<String>());
        }
        let replace = self.lyric_record()["imported"]["text"].is_string();
        if replace {
            message(
                ui,
                say(
                    "Старый импорт будет заменён. Можно сохранить его копию.",
                    "This replaces your previous import. Save a copy first if needed.",
                ),
            );
            if button(
                ui,
                "FileDown",
                say("Сохранить старый текст", "Save previous text"),
                false,
            ) {
                let text = string(&self.lyric_record()["imported"]["text"]).to_owned();
                self.lyric_export_file(&text);
            }
        }
        ui.add_enabled_ui(self.temp["lyrics"]["fileBusy"]!=true,|ui|{
            ui.horizontal_wrapped(|ui|{
                if button(ui,"Check",if replace{say("Заменить","Replace")}else{say("Импортировать","Import")},true){
                    let mut offsets=self.lyric_record()["offsets"].clone();
                    if !offsets.is_object(){offsets=json!({});}
                    offsets["imported"]=json!(0);
                    self.lyric_edit(json!({"source":"imported","imported":{"text":content.as_ref()},"offsets":offsets,"showCaption":false}));
                    self.library_lyrics.current.phase=Phase::Idle;
                    self.library_lyrics.pending=None;
                    self.library_lyrics.editor=None;
                    self.temp["lyrics"]["query"]=Value::Null;
                    self.load_lyrics(true);
                }
                if button(ui,"X",say("Отмена","Cancel"),false){self.library_lyrics.pending=None;}
            });
        });
    }
    fn lyric_tools(&mut self, ui: &mut Ui) {
        let c = &self.library_lyrics.current;
        let source = c.source;
        let shift = c.correction;
        let doc = c.display.doc.clone();
        heading(ui, source.label());
        if self.temp["lyrics"]["fileBusy"] == true {
            message(ui, say("Работа с файлом…", "Reading file…"));
        } else if button(ui, "FileUp", say("Открыть текст", "Open lyrics"), false) {
            self.lyric_import_file();
        }
        message(
            ui,
            say(
                "LRC, TXT, SRT или WebVTT до 1 МиБ. UTF-8 или UTF-16 с BOM.",
                "LRC, TXT, SRT or WebVTT up to 1 MiB. UTF-8 or UTF-16 with BOM.",
            ),
        );
        if source.remote() {
            if !self.lyric_private() {
                ui.horizontal_wrapped(|ui| {
                    if button(ui, "RefreshCw", say("Обновить", "Refresh"), false) {
                        self.lyric_refresh(false);
                    }
                    if button(ui, "Trash2", say("Забыть", "Forget"), false) {
                        self.lyric_refresh(true);
                    }
                });
                message(
                    ui,
                    say(
                        "Текст из каталога остаётся в памяти до выхода. Экспорт и копирование в редактор недоступны.",
                        "Catalog lyrics stay in memory until exit. They cannot be exported or copied into the editor.",
                    ),
                );
            }
        } else if !doc.rows.is_empty() && !doc.limited() {
            if doc.words > 0 {
                let mut enhanced = self.temp["lyrics"]["simple"] != true;
                if check(ui, say("Метки слов", "Word timing"), &mut enhanced) {
                    self.temp["lyrics"]["simple"] = json!(!enhanced);
                }
            }
            if button(ui, "FileDown", say("Сохранить LRC", "Save LRC"), false) {
                let text = doc.serialize(self.temp["lyrics"]["simple"] != true);
                self.lyric_export_file(&text);
            }
        }
        if !doc.timed.is_empty() {
            heading(ui, say("Сдвиг текста", "Timing adjustment"));
            let mut updated = shift;
            ui.horizontal_wrapped(|ui| {
                if tool_button(
                    ui,
                    "Minus",
                    say("Раньше на 0,25 с", "Earlier by 0.25s"),
                    false,
                ) {
                    updated -= 250;
                }
                ui.strong(format!("{shift:+} {}", say("мс", "ms")));
                if tool_button(ui, "Plus", say("Позже на 0,25 с", "Later by 0.25s"), false)
                {
                    updated += 250;
                }
                if action(ui, say("Сбросить", "Reset")) {
                    updated = 0;
                }
            });
            if updated != shift {
                let mut offsets = self.lyric_record()["offsets"].clone();
                if !offsets.is_object() {
                    offsets = json!({});
                }
                offsets[source.id()] = json!(updated.clamp(-120000, 120000));
                self.lyric_edit(json!({"offsets":offsets}));
                self.load_lyrics(true);
            }
            message(
                ui,
                say(
                    "Сдвиг действует только для этой записи и источника текста.",
                    "Adjustment is local to this recording and source.",
                ),
            );
        }
        if self.lyric_private() {
            message(
                ui,
                say(
                    "В приватном режиме окно поверх приложений скрывает текст.",
                    "Floating lyrics are hidden in private mode.",
                ),
            );
        } else if source.personal() {
            let mut visible = self.lyric_record()["showCaption"] == source.id();
            if check(
                ui,
                say("В окне поверх приложений", "In the floating window"),
                &mut visible,
            ) {
                let value = if visible {
                    json!(source.id())
                } else {
                    json!(false)
                };
                self.lyric_edit(json!({"showCaption":value}));
            }
            message(
                ui,
                say(
                    "Личный текст не передаётся во внешние статусы.",
                    "Personal lyrics never appear in external activity.",
                ),
            );
        }
    }

    fn save_notes(&mut self, mut notes: Vec<Value>) {
        notes.sort_by(|a, b| num(&a["time"], 0.).total_cmp(&num(&b["time"], 0.)));
        let notes = if notes.is_empty() {
            Value::Null
        } else {
            Value::Array(notes)
        };
        self.lyric_patch("trackNotes", json!({"notes":notes}));
    }
    fn lyric_markers(&mut self, ui: &mut Ui) {
        let duration = self.lyric_duration();
        if let Some(value) = self.temp["lyrics"]["chapters"].as_str() {
            let mut draft = value.to_owned();
            heading(ui, say("Главы", "Chapters"));
            message(
                ui,
                say(
                    "Одна глава на строку. Пример «00:12 Вступление».",
                    "One chapter per line. Example “00:12 Introduction”.",
                ),
            );
            ui.add(
                TextEdit::multiline(&mut draft)
                    .desired_rows(9)
                    .char_limit(65536)
                    .desired_width(ui.available_width()),
            );
            let proposed = chapters(&draft, duration);
            let invalid = proposed.len() != draft.lines().filter(|s| !s.trim().is_empty()).count();
            self.temp["lyrics"]["chapters"] = json!(draft);
            if invalid {
                message(
                    ui,
                    say(
                        "Проверьте время, повторяющиеся отметки и названия.",
                        "Check times, duplicate markers and titles.",
                    ),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if !invalid && button(ui, "Save", say("Применить", "Apply"), true) {
                    self.lyric_patch("trackNotes", json!({"chapters":draft}));
                    self.temp["lyrics"]["chapters"] = Value::Null;
                }
                if self.lyric_timeline()["chapters"].is_string()
                    && button(ui, "RotateCcw", say("Из записи", "From track"), false)
                {
                    self.lyric_patch("trackNotes", json!({"chapters":null}));
                    self.temp["lyrics"]["chapters"] = Value::Null;
                }
                if action(ui, say("Отмена", "Cancel")) {
                    self.temp["lyrics"]["chapters"] = Value::Null;
                }
            });
            return;
        }
        let mut note = string(&self.temp["lyrics"]["comment"]).to_owned();
        let entry = ui.add(
            TextEdit::singleline(&mut note)
                .hint_text(say("Послушать ещё раз", "Listen again"))
                .char_limit(180)
                .desired_width(ui.available_width()),
        );
        self.temp["lyrics"]["comment"] = json!(note);
        let notes = rows(&self.lyric_timeline()["notes"]);
        if notes.len() >= 500 {
            message(
                ui,
                say(
                    "Уже есть 500 отметок. Удалите лишние.",
                    "500 markers saved. Remove some to make room.",
                ),
            );
        } else if !self.player.loading
            && (button(
                ui,
                "BookmarkPlus",
                say("Отметить момент", "Mark moment"),
                true,
            ) || entry.lost_focus() && ui.input(|s| s.key_pressed(Key::Enter)))
        {
            let text = if note.trim().is_empty() {
                say("Послушать ещё раз", "Listen again")
            } else {
                note.trim()
            };
            let mut next = notes.to_vec();
            next.push(json!({"id":uuid::Uuid::new_v4().to_string(),"time":timing::round(self.player.elapsed.max(0.)),"text":text}));
            self.save_notes(next);
            self.temp["lyrics"]["comment"] = Value::Null;
        }
        message(
            ui,
            say(
                "Метки и черновики видны только в этом профиле.",
                "Markers and drafts are visible only in this profile.",
            ),
        );
        if self.library_lyrics.chapters.is_none() {
            self.library_lyrics.chapters = Some(track_chapters(
                &self.player.active,
                &self.lyric_timeline()["chapters"],
                duration,
            ));
        }
        if let Some(chapters) = &self.library_lyrics.chapters {
            let mut jump = None;
            let custom = &self.data["trackNotes"][&self.library_lyrics.current.key]["chapters"];
            ui.horizontal_wrapped(|ui| {
                heading(
                    ui,
                    &format!("{} · {}", say("Главы", "Chapters"), chapters.len()),
                );
                if tool_button(ui, "Pencil", say("Изменить главы", "Edit chapters"), false)
                {
                    let value = custom.as_str().map(str::to_owned).unwrap_or_else(|| {
                        chapters
                            .iter()
                            .map(|c| format!("{} {}", timestamp(c.time), c.title))
                            .collect::<Vec<_>>()
                            .join("\n")
                    });
                    self.temp["lyrics"]["chapters"] = json!(value);
                }
            });
            ScrollArea::vertical()
                .id_salt("lyric-chapters")
                .max_height(190.)
                .show_rows(ui, 35., chapters.len(), |ui, range| {
                    for i in range {
                        let c = &chapters[i];
                        if button(ui, "", &format!("{} · {}", clock(c.time), c.title), false) {
                            jump = Some(c.time);
                        }
                    }
                });
            if let Some(t) = jump {
                self.lyric_jump(t);
            }
        }
        let notes = rows(&self.lyric_timeline()["notes"]);
        let mut remove = None;
        let mut jump = None;
        heading(
            ui,
            &format!(
                "{} · {}",
                say("Личные заметки", "Personal notes"),
                notes.len()
            ),
        );
        if notes.is_empty() {
            message(
                ui,
                say(
                    "Сохраните момент, к которому захотите вернуться.",
                    "Mark a moment you would like to revisit.",
                ),
            );
        }
        ScrollArea::vertical()
            .id_salt("lyric-notes")
            .max_height(265.)
            .show_rows(ui, 43., notes.len(), |ui, range| {
                for i in range {
                    let note = &notes[i];
                    let time = num(&note["time"], 0.);
                    let (r, out) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 43.), Sense::hover());
                    let content = rect(r.left(), r.top(), r.width() - 37., 43.);
                    let value = string(&note["text"]);
                    if raw_hit(
                        ui,
                        content,
                        out.id.with(("seek-note", i)),
                        value,
                        Sense::click(),
                    )
                    .on_hover_text(value)
                    .clicked()
                    {
                        jump = Some(time);
                    }
                    line(
                        ui.painter(),
                        rect(r.left(), r.top(), content.width(), 19.),
                        &timestamp(time),
                        12.,
                        false,
                        MUTED,
                    );
                    line(
                        ui.painter(),
                        rect(r.left(), r.top() + 19., content.width(), 24.),
                        value,
                        13.,
                        true,
                        WHITE,
                    );
                    if tool(
                        ui,
                        center(r.right_center() - vec2(16., 0.), 32., 32.),
                        out.id.with(("remove-note", i)),
                        "Trash2",
                        say("Удалить отметку", "Remove marker"),
                        false,
                    )
                    .clicked()
                    {
                        remove = Some(i);
                    }
                }
            });
        if let Some(i) = remove {
            let mut next = notes.to_vec();
            let removed = next.remove(i);
            self.temp["lyrics"]["removedNote"] = removed;
            self.save_notes(next);
        } else if let Some(time) = jump {
            self.lyric_jump(time);
        }
        if self.temp["lyrics"]["removedNote"].is_object()
            && rows(&self.lyric_timeline()["notes"]).len() < 500
            && button(ui, "Undo2", say("Вернуть отметку", "Restore marker"), false)
        {
            let mut next = rows(&self.lyric_timeline()["notes"]).to_vec();
            next.push(self.temp["lyrics"]["removedNote"].take());
            self.save_notes(next);
        }
    }
}

#[cfg(test)]
mod accessibility_tests {
    use super::*;

    #[test]
    fn import_preview_and_seek_labels_keep_dictionary_words_verbatim() {
        let ctx = Context::default();
        let mut app = Luma::with_context(ctx.clone(), crate::Graphics::default());
        ctx.enable_accesskit();
        let text = "[00:01]Главная\n[00:02]Настройки\n[00:03]Громкость";
        let doc = Arc::new(Document::parse(text, 60., 0, 1.));
        app.library_lyrics.pending = Some(Imported {
            text: text.into(),
            preview: Parsed {
                doc: doc.clone(),
                ..Default::default()
            },
        });
        for english in [false, true] {
            appearance(english, false, false);
            let out = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    app.lyric_import_preview(ui);
                    app.lyric_sheet(ui, &doc, "reader", 350., false);
                });
            });
            let tree = out.platform_output.accesskit_update.unwrap();
            for word in ["Главная", "Настройки", "Громкость"] {
                assert!(
                    tree.nodes.iter().any(|(_, n)| n.value() == Some(word)),
                    "preview: {word}"
                );
                assert!(
                    tree.nodes.iter().any(|(_, n)| n.label() == Some(word)),
                    "seek: {word}"
                );
            }
        }
        appearance(false, true, false);
    }
}
