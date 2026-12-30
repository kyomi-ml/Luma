use super::*;
use editing::{Cursor, History, Revision, stamp, target};
use eframe::egui::text::{CCursor, CCursorRange};
use timing::timestamp;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Edit,
    Preview,
    Scale,
}

#[derive(Default)]
pub(super) struct Editor {
    history: History,
    words: bool,
    mode: Mode,
    parsed: Parsed,
    rescaled: Parsed,
    basis: String,
    locate: bool,
    changed: bool,
    message: String,
}
impl Editor {
    fn new(text: String, ctx: &Context, duration: f64) -> Self {
        let mut editor = Self {
            history: History::from(text),
            ..Self::default()
        };
        editor.parse(ctx, duration);
        editor
    }
    fn parse(&mut self, ctx: &Context, duration: f64) {
        self.parsed.request(
            ctx,
            Parse {
                text: Arc::from(self.history.current.text.as_str()),
                duration,
                shift: 0,
                scale: 1.,
            },
        );
    }
    fn update(&mut self, next: Revision, locate: bool) {
        if self.history.change(next).is_err() {
            self.message = Problem::Size.label().to_owned();
            return;
        }
        self.locate = locate;
        self.changed = true;
        self.message.clear();
    }
    fn move_history(&mut self, back: bool) {
        if self.history.move_history(back) {
            self.locate = true;
            self.changed = true;
            self.message.clear();
        }
    }
    fn go(&mut self, line: usize) {
        self.history.current.cursor = Cursor { line, word: 0 };
        self.locate = true;
    }
    fn input(&mut self, ui: &mut Ui, key: Id, active: bool) {
        if !active {
            ui.memory_mut(|m| m.surrender_focus(key));
        }
        let mut draft = self.history.current.text.clone();
        let mut output = TextEdit::multiline(&mut draft)
            .id(key)
            .hint_text(say(
                "Вставьте свой текст. Каждая строка начинается с новой строки.",
                "Paste your own lyrics, one line per row.",
            ))
            .desired_rows(8)
            .char_limit(MAX_BYTES)
            .desired_width(ui.available_width())
            .font(font(13.5, false))
            .show(ui);
        let cursor = output.cursor_range.map_or(0, |r| r.primary.index);
        let line = draft.chars().take(cursor).filter(|c| *c == '\n').count();
        if output.response.changed() {
            let replaced = self.history.current.text.is_empty()
                || ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Paste(_))));
            let next = Cursor {
                line: if replaced { 0 } else { line },
                word: 0,
            };
            self.update(
                Revision {
                    text: draft,
                    cursor: next,
                },
                false,
            );
        } else if output.response.clicked()
            || output.response.has_focus()
                && ui.input(|i| {
                    [
                        Key::ArrowUp,
                        Key::ArrowDown,
                        Key::Home,
                        Key::End,
                        Key::PageUp,
                        Key::PageDown,
                    ]
                    .iter()
                    .any(|k| i.key_pressed(*k))
                })
        {
            self.history.current.cursor = Cursor { line, word: 0 };
        }
        if self.locate && active {
            self.locate = false;
            let position = self
                .history
                .current
                .text
                .split_inclusive('\n')
                .take(self.history.current.cursor.line)
                .map(|s| s.chars().count())
                .sum();
            output
                .state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(position))));
            output.state.store(ui.ctx(), key);
            output.response.request_focus();
        }
    }
    fn scale(&mut self, ui: &mut Ui, duration: f64) {
        heading(ui, say("Подогнать по длительности", "Fit to duration"));
        message(
            ui,
            say(
                "Укажите длину исходной версии в секундах. Сравните начало и конец перед применением.",
                "Enter the original duration in seconds. Check both ends before applying.",
            ),
        );
        let changed = ui
            .add(
                TextEdit::singleline(&mut self.basis)
                    .desired_width(ui.available_width())
                    .char_limit(16)
                    .hint_text(say("Длительность, с", "Duration, seconds")),
            )
            .changed();
        let ratio = duration
            / self
                .basis
                .trim()
                .replace(',', ".")
                .parse::<f64>()
                .unwrap_or(0.);
        let valid = ratio.is_finite() && ratio > 0. && duration > 0.;
        if changed {
            self.rescaled = Parsed::default();
        }
        if valid
            && !self.rescaled.busy()
            && self.rescaled.doc.rows.is_empty()
            && self.rescaled.doc.issues.is_empty()
        {
            self.rescaled.request(
                ui.ctx(),
                Parse {
                    text: Arc::from(self.history.current.text.as_str()),
                    duration,
                    shift: 0,
                    scale: ratio,
                },
            );
        }
        self.rescaled.poll(ui.ctx());
        let next = self.rescaled.doc.clone();
        let doc = &self.parsed.doc;
        let ready =
            valid && !self.rescaled.busy() && !next.timed.is_empty() && next.issues.is_empty();
        if ready {
            for (item, label) in [
                (0, say("Начало", "First")),
                (next.timed.len() - 1, say("Конец", "Last")),
            ] {
                let old = doc
                    .timed
                    .get(item)
                    .and_then(|i| doc.rows[*i].time)
                    .unwrap_or_default();
                let new = next.rows[next.timed[item]].time.unwrap_or_default();
                message(
                    ui,
                    &format!("{} · {} → {}", label, timestamp(old), timestamp(new)),
                );
            }
        } else if !self.rescaled.busy() {
            message(
                ui,
                say(
                    "Проверьте исходную длительность и разметку.",
                    "Check original duration and timing.",
                ),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if action(ui, say("Отмена", "Cancel")) {
                self.mode = Mode::Edit;
            }
            if ready && button(ui, "Gauge", say("Пересчитать", "Rescale"), true) {
                self.update(
                    Revision {
                        text: next.serialize(true),
                        cursor: Cursor::default(),
                    },
                    true,
                );
                self.mode = Mode::Edit;
            }
        });
    }
}
impl Luma {
    fn lyric_editor_seed(&self) -> String {
        let current = &self.library_lyrics.current;
        let record = self.lyric_record();
        if let Some(s) = record["draft"]["text"].as_str() {
            return local_text(s).to_owned();
        }
        if !current.source.remote() && !current.text.is_empty() {
            return current.text.to_string();
        }
        local_text(string(&record["personal"]["text"])).to_owned()
    }
    fn publish_lyrics(&mut self, text: &str, duration: f64) {
        let mut offsets = self.lyric_record()["offsets"].clone();
        if !offsets.is_object() {
            offsets = json!({});
        }
        offsets["personal"] = json!(0);
        self.lyric_edit(
            json!({"personal":{"text":text,"duration":duration},"draft":null,"source":"personal",
                          "showCaption":false,"offsets":offsets}),
        );
        self.library_lyrics.current.phase = Phase::Idle;
        self.temp["lyrics"]["tab"] = json!("text");
        self.temp["lyrics"]["query"] = Value::Null;
        self.load_lyrics(true);
        self.notice(say(
            "Личный текст выбран для этой записи",
            "Personal lyrics selected for this recording",
        ));
    }
    pub(super) fn lyric_editor(&mut self, ui: &mut Ui) {
        let duration = self.lyric_duration();
        let mut ed = self
            .library_lyrics
            .editor
            .take()
            .unwrap_or_else(|| Editor::new(self.lyric_editor_seed(), ui.ctx(), duration));
        ed.parsed.poll(ui.ctx());
        let doc = ed.parsed.doc.clone();
        let busy = ed.parsed.busy();
        let mut publish = false;
        if ed.mode == Mode::Scale {
            ed.scale(ui, duration);
        } else if ed.mode == Mode::Preview {
            self.lyric_sheet(ui, &doc, "edit-preview", 310., false);
            if button(
                ui,
                "Pencil",
                say("Продолжить правку", "Continue editing"),
                false,
            ) {
                ed.mode = Mode::Edit;
            }
            if !busy && doc.issues.is_empty() && !ed.history.current.text.trim().is_empty() {
                publish = button(ui, "Check", say("Применить", "Apply"), true);
            }
        } else {
            let key = ui.make_persistent_id("personal-lyrics");
            let active = !self.shortcuts_blocked(ui.ctx()) && self.temp["quick"] != true;
            let owns_keys = active && ui.memory(|m| m.focused().is_none_or(|id| id == key));
            let command = ui.input_mut(|i| {
                if !owns_keys {
                    ""
                } else if i.consume_key(Modifiers::CTRL, Key::Enter) {
                    "stamp"
                } else if i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Z)
                    || i.consume_key(Modifiers::CTRL, Key::Y)
                {
                    "redo"
                } else if i.consume_key(Modifiers::CTRL, Key::Z) {
                    "undo"
                } else {
                    ""
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (value, label) in [
                    (false, say("Строки", "Lines")),
                    (true, say("Слова", "Words")),
                ] {
                    if button(ui, "", label, ed.words == value) {
                        ed.words = value;
                        ed.go(ed.history.current.cursor.line);
                    }
                }
                if ed.history.undoable()
                    && (tool_button(ui, "Undo2", say("Отменить правку", "Undo edit"), false)
                        || command == "undo")
                {
                    ed.move_history(true);
                }
                if ed.history.redoable()
                    && (tool_button(ui, "Redo2", say("Повторить правку", "Redo edit"), false)
                        || command == "redo")
                {
                    ed.move_history(false);
                }
                if !busy
                    && !doc.timed.is_empty()
                    && duration > 0.
                    && tool_button(
                        ui,
                        "Gauge",
                        say("Подогнать по длительности", "Fit to duration"),
                        false,
                    )
                {
                    let selected = self.library_lyrics.current.source;
                    let original = num(&self.lyric_record()[selected.id()]["duration"], duration);
                    ed.basis = if doc.length > 0. {
                        doc.length.to_string()
                    } else {
                        original.to_string()
                    };
                    ed.rescaled = Parsed::default();
                    ed.mode = Mode::Scale;
                }
                if !busy
                    && !ed.history.current.text.trim().is_empty()
                    && !doc.limited()
                    && tool_button(ui, "Eye", say("Проверить", "Preview"), false)
                {
                    ed.mode = Mode::Preview;
                }
            });
            message(
                ui,
                say(
                    "Выберите строку. Нажмите Ctrl+Enter в момент начала строки или слова.",
                    "Select a line. Press Ctrl+Enter at the start of each line or word.",
                ),
            );
            ScrollArea::vertical()
                .id_salt(("editor", self.player.serial))
                .max_height(240.)
                .show(ui, |ui| ed.input(ui, key, active));
            if !busy && !doc.limited() && !ed.changed {
                let text = &ed.history.current.text;
                if let Some(next) = target(text, ed.history.current.cursor, ed.words) {
                    let caption = next.label.chars().take(100).collect::<String>();
                    message(
                        ui,
                        &format!("{} {} · {caption}", say("Строка", "Line"), next.line + 1),
                    );
                    if !self.player.loading
                        && (button(ui, "Crosshair", say("Поставить время", "Mark time"), true)
                            || command == "stamp")
                        && let Some(revision) =
                            stamp(text, &next, ed.words, self.player.elapsed, doc.offset)
                    {
                        ed.update(revision, true);
                    }
                } else if !text.trim().is_empty() {
                    message(
                        ui,
                        say(
                            "Разметка завершена. Для уточнения выберите строку.",
                            "Timing complete. Select a line to adjust it.",
                        ),
                    );
                    if action(ui, say("К первой строке", "First line")) {
                        ed.go(0);
                    }
                }
            }
            if busy {
                message(ui, say("Проверяем разметку…", "Checking timing…"));
            } else if let Some(&(line, issue)) = doc.issues.first() {
                let caption = format!("{} {} · {}", say("Строка", "Line"), line, issue.label());
                if ui
                    .add(Button::new(RichText::new(caption).size(12.)).wrap())
                    .clicked()
                {
                    ed.go(line.saturating_sub(1));
                }
                if issue == Problem::Order
                    && button(ui, "ArrowDownUp", say("По времени", "Sort by time"), false)
                {
                    ed.update(
                        Revision {
                            text: doc.serialize(true),
                            cursor: Cursor::default(),
                        },
                        true,
                    );
                }
            }
            if !ed.message.is_empty() {
                message(ui, &ed.message);
            }
            if !busy && !doc.limited() && !ed.history.current.text.trim().is_empty() {
                ui.horizontal_wrapped(|ui| {
                    if button(ui, "Save", say("Сохранить черновик", "Save draft"), false)
                    {
                        self.lyric_edit(json!({"draft":{"text":ed.history.current.text}}));
                        self.notice(say(
                            "Черновик сохранён в профиле",
                            "Draft saved to this profile",
                        ));
                    }
                    if !ed.changed
                        && doc.issues.is_empty()
                        && button(ui, "Check", say("Применить", "Apply"), true)
                    {
                        publish = true;
                    }
                });
                let c = &self.library_lyrics.current;
                if !c.source.remote()
                    && !c.text.is_empty()
                    && c.text.as_ref() != ed.history.current.text
                    && self.lyric_record()["draft"]["text"].is_string()
                    && action(ui, say("Вернуть текст источника", "Use source lyrics"))
                {
                    ed.update(
                        Revision {
                            text: c.text.to_string(),
                            cursor: Cursor::default(),
                        },
                        true,
                    );
                }
            }
        }
        if ed.changed {
            // Update in-memory state now; the normal SQLite writer coalesces
            // edits and flushes before a profile switch or application exit.
            self.lyric_edit(json!({"draft":{"text":ed.history.current.text}}));
            ed.parse(ui.ctx(), duration);
            ed.changed = false;
            ui.ctx().request_repaint();
        } else if publish {
            self.publish_lyrics(&ed.history.current.text, duration);
            return;
        }
        self.library_lyrics.editor = Some(ed);
    }
}

#[cfg(test)]
#[test]
fn undo_in_a_playlist_dialog_does_not_change_the_lyrics_draft() {
    use crate::chrome::tests::{frame, press};
    let mut app = Luma::with_context(Context::default(), Default::default());
    app.ready = true;
    app.epoch = 42;
    app.nav.visible = true;
    app.nav.page = "home".into();
    app.player.active = json!({"id":"local-hello","file":"hello","title":"Fixture"});
    app.player.serial = 7;
    app.player.duration = 125.;
    app.drawer("lyrics");
    app.load_lyrics(true);
    app.temp["lyrics"]["tab"] = json!("editor");
    let mut editor = Editor::new("one".into(), &app.context, 125.);
    editor.update(
        Revision {
            text: "two".into(),
            cursor: Cursor::default(),
        },
        false,
    );
    assert!(editor.history.undoable());
    app.library_lyrics.editor = Some(editor);
    app.new_playlist();
    frame(&mut app, vec![]);
    frame(&mut app, vec![Event::Text("Sample".into())]);
    assert_eq!(app.temp["listName"], "Sample");
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    press(&mut app, Key::Z, ctrl);
    assert_eq!(app.nav.modal, "create");
    assert_eq!(app.lyric_record()["draft"]["text"], "two");
    assert_eq!(app.temp["listName"], "");
    press(&mut app, Key::Escape, Modifiers::NONE);
    assert!(app.nav.modal.is_empty());
    press(&mut app, Key::K, ctrl);
    frame(&mut app, vec![Event::Text("Query".into())]);
    assert_eq!(app.nav.query, "Query");
    press(&mut app, Key::Z, ctrl);
    assert_eq!(app.nav.query, "");
    assert_eq!(app.lyric_record()["draft"]["text"], "two");
    press(&mut app, Key::Escape, Modifiers::NONE);
    assert_eq!(app.nav.drawer, "lyrics");
    press(&mut app, Key::Z, ctrl);
    assert_eq!(app.lyric_record()["draft"]["text"], "one");
}
