use super::*;
use eframe::egui::text::{LayoutJob, TextWrapping};
use timing::Line;

fn countdown(n: u64) -> String {
    if english() {
        format!("Next line in {n}s")
    } else {
        format!("До строки · {n} с")
    }
}

#[derive(Clone, Copy)]
struct Style {
    size: f32,
    active: bool,
    word: Option<usize>,
    centered: bool,
    lines: usize,
}
fn draw_row(p: &Painter, r: Rect, row: &Line, style: Style) {
    if !r.is_positive() || !p.clip_rect().intersects(r) {
        return;
    }
    let mut job = LayoutJob::default();
    let (size, bold, col) = if row.section {
        (style.size * 0.83, true, QUIET)
    } else if style.active {
        (style.size, true, WHITE)
    } else {
        (style.size * 0.92, false, MUTED)
    };
    job.wrap = TextWrapping {
        max_width: r.width(),
        max_rows: style.lines,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let append = |job: &mut LayoutJob, s: &str, color: Color32, bg: Color32| {
        job.append(
            s,
            0.,
            TextFormat {
                font_id: font(size, bold),
                color,
                background: bg,
                ..Default::default()
            },
        );
    };
    if style.active
        && let Some(n) = style.word
        && row.words.get(n).is_some_and(|p| !p.text.is_empty())
    {
        let start = row.words[..n].iter().map(|w| w.text.len()).sum::<usize>();
        let end = start + row.words[n].text.len();
        if let (Some(a), Some(w), Some(b)) = (
            row.text.get(..start),
            row.text.get(start..end),
            row.text.get(end..),
        ) {
            append(&mut job, a, white(195), Color32::TRANSPARENT);
            append(&mut job, w, WHITE, white(43));
            append(&mut job, b, white(154), Color32::TRANSPARENT);
        }
    } else {
        append(&mut job, &row.text, col, Color32::TRANSPARENT);
    }
    let galley = p.layout_job(job);
    let at = if style.centered {
        r.center() - galley.size() * 0.5
    } else {
        r.left_center() - vec2(0., galley.size().y * 0.5)
    };
    p.with_clip_rect(p.clip_rect().intersect(r))
        .galley(at, galley, col);
}
fn status(c: &Current) -> &'static str {
    if c.display.busy() {
        return say("Обрабатываем текст…", "Reading lyrics…");
    }
    if c.display.doc.limited() {
        return Problem::Size.label();
    }
    match c.phase {
        Phase::Loading => say("Загрузка…", "Loading…"),
        Phase::Offline => say(
            "Не удалось загрузить текст. Проверьте подключение.",
            "Could not load lyrics. Check your connection.",
        ),
        Phase::Forgotten => say("Копия удалена из памяти.", "Cached copy removed."),
        Phase::Private => say(
            "Каталог недоступен в приватном режиме. Используйте личный текст.",
            "Use your own lyrics in private mode.",
        ),
        _ if c.source == Source::Embedded => say("В файле нет текста", "No embedded lyrics"),
        _ => say(
            "Текст недоступен для этой записи",
            "No lyrics for this recording",
        ),
    }
}

impl Luma {
    pub(super) fn lyric_sheet(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        key: &str,
        height: f32,
        large: bool,
    ) {
        if doc.rows.is_empty() {
            message(ui, status(&self.library_lyrics.current));
            return;
        }
        let moment = doc.moment(self.player.elapsed);
        let width = ui.available_width();
        let size = if large {
            (width * 0.056).clamp(18., 29.)
        } else {
            15.
        };
        let row_height = (size * 3.1).ceil() + 12.;
        let stride = row_height + 3.;
        let max_height = height.max(88.);
        let follow_key = format!("follow-{key}");
        let mut follow = self.temp["lyrics"][&follow_key] != false;
        let mut target = None;
        let mut jump = None;
        let area = rect(
            ui.next_widget_position().x,
            ui.next_widget_position().y,
            width,
            max_height,
        );
        if ui.rect_contains_pointer(area)
            && ui.input(|i| i.raw_scroll_delta.y.abs() > 0.1 || i.pointer.is_decidedly_dragging())
        {
            follow = false;
        }
        if let Some(i) = self.temp["lyrics"]["row"].take().as_u64() {
            follow = false;
            target = Some(i as usize);
        }
        if follow {
            target = moment.row;
        }
        let salt = ui.make_persistent_id((key, &self.library_lyrics.current.cache_key));
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            let mut list = ScrollArea::vertical()
                .id_salt(salt)
                .max_height(max_height)
                .auto_shrink([false, true]);
            if let Some(i) = target {
                let y = (i as f32 * stride + (row_height - max_height) * 0.5).max(0.);
                let offset = ui.ctx().animate_value_with_time(
                    salt.with("position"),
                    y,
                    if motion() && follow { 0.25 } else { 0. },
                );
                list = list.vertical_scroll_offset(offset);
            }
            list.show_rows(ui, row_height, doc.rows.len(), |ui, range| {
                for i in range {
                    let row = &doc.rows[i];
                    let (r, out) = ui.allocate_exact_size(
                        vec2(ui.available_width(), row_height),
                        Sense::hover(),
                    );
                    let at = row.time.or(row.jump);
                    let active = moment.row == Some(i) && moment.count == 0;
                    let response = if let Some(at) = at {
                        let hit =
                            raw_hit(ui, r, out.id.with(("seek", i)), &row.text, Sense::click());
                        if hit.clicked() {
                            jump = Some(at);
                            follow = true;
                        }
                        hit
                    } else {
                        out
                    };
                    if active || response.hovered() {
                        let alpha = if active { 21 } else { 10 };
                        ui.painter().rect_filled(r, 13., white(alpha));
                    }
                    if row.text.chars().count() > 60 {
                        response.on_hover_text(&row.text);
                    }
                    draw_row(
                        ui.painter(),
                        r.shrink2(vec2(9., 3.)),
                        row,
                        Style {
                            size,
                            active,
                            word: moment.word,
                            centered: false,
                            lines: 2,
                        },
                    );
                }
            });
        });
        if follow && moment.count > 0 {
            message(ui, &countdown(moment.count));
        }
        if !follow && moment.row.is_some() && action(ui, say("К текущей строке", "Current line"))
        {
            follow = true;
        }
        self.temp["lyrics"][&follow_key] = json!(follow);
        if let Some(time) = jump {
            self.lyric_jump(time);
        }
    }
    pub(super) fn lyric_present(&mut self, ui: &mut Ui) {
        let c = &self.library_lyrics.current;
        let doc = c.display.doc.clone();
        let busy = c.display.busy() || c.phase == Phase::Loading;
        if busy || doc.rows.is_empty() {
            message(ui, status(c));
            if !busy && c.source.remote() && !c.private && action(ui, say("Повторить", "Retry"))
            {
                self.lyric_refresh(false);
            }
            return;
        }
        let mut query = string(&self.temp["lyrics"]["query"]).to_owned();
        if !doc.sections.is_empty()
            && let Some(section) = crate::sound::widgets::choice_rows(
                ui,
                "lyric_sections",
                say("Часть песни", "Song section"),
                None,
                doc.sections.len(),
                |i| doc.rows[doc.sections[i]].text.as_str().into(),
            )
            && let Some(&i) = doc.sections.get(section)
        {
            query.clear();
            if let Some(at) = doc.rows[i].jump {
                self.lyric_jump(at);
                self.temp["lyrics"]["follow-reader"] = json!(true);
            } else {
                self.temp["lyrics"]["row"] = json!(i);
            }
        }
        ui.add(
            TextEdit::singleline(&mut query)
                .hint_text(say("Найти в тексте", "Find in lyrics"))
                .desired_width(ui.available_width())
                .char_limit(120),
        );
        if query != string(&self.temp["lyrics"]["query"]) {
            let needle = query.trim().to_lowercase();
            self.temp["lyrics"]["matches"] = Value::Array(if needle.is_empty() {
                vec![]
            } else {
                doc.rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.text.to_lowercase().contains(&needle))
                    .map(|(i, _)| json!(i))
                    .collect()
            });
            self.temp["lyrics"]["query"] = json!(query);
        }
        if query.trim().is_empty() {
            self.lyric_sheet(ui, &doc, "reader", 380., false);
        } else {
            let matches = rows(&self.temp["lyrics"]["matches"]);
            if matches.is_empty() {
                message(ui, say("Совпадений нет", "No matches"));
                return;
            }
            let mut jump = None;
            ScrollArea::vertical()
                .id_salt("lyric_results")
                .max_height(330.)
                .show_rows(ui, 46., matches.len(), |ui, range| {
                    for i in range {
                        let Some(n) = matches[i].as_u64().map(|n| n as usize) else {
                            continue;
                        };
                        let Some(row) = doc.rows.get(n) else { continue };
                        let (r, out) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 46.), Sense::hover());
                        let button =
                            raw_hit(ui, r, out.id.with(("match", n)), &row.text, Sense::click());
                        if button.hovered() {
                            ui.painter().rect_filled(r, 11., white(16));
                        }
                        draw_row(
                            ui.painter(),
                            r.shrink2(vec2(6., 1.)),
                            row,
                            Style {
                                size: 14.,
                                word: None,
                                active: false,
                                centered: false,
                                lines: 2,
                            },
                        );
                        if button.clicked() {
                            jump = Some((n, row.time.or(row.jump)));
                        }
                    }
                });
            if let Some((i, at)) = jump {
                self.temp["lyrics"]["query"] = Value::Null;
                if let Some(at) = at {
                    self.lyric_jump(at);
                    self.temp["lyrics"]["follow-reader"] = json!(true);
                } else {
                    self.temp["lyrics"]["row"] = json!(i);
                }
            }
        }
    }
    pub(crate) fn lyrics_stage(&mut self, ui: &mut Ui, r: Rect) {
        if !r.is_positive() {
            return;
        }
        self.load_lyrics(false);
        let c = &self.library_lyrics.current;
        let doc = c.display.doc.clone();
        if c.display.busy() || doc.rows.is_empty() {
            line(ui.painter(), r, status(c), 16., false, MUTED);
            return;
        }
        ui.scope_builder(UiBuilder::new().id_salt("lyric-stage").max_rect(r), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(r));
            self.lyric_sheet(ui, &doc, "stage", (r.height() - 44.).max(75.), true);
        });
    }
    pub fn lyrics_overlay(&mut self, ui: &mut Ui, r: Rect) {
        if !self.overlay_visible() || !r.is_positive() {
            return;
        }
        let p = ui.painter().clone();
        let bg = r.shrink(2.);
        gradient(&p, bg, 20., gray(46, 235), gray(13, 237));
        border(&p, bg, 20., white(43));
        let close = center(pos2(r.right() - 23., r.center().y), 31., 31.);
        let body = rect(
            r.left() + 6.,
            r.top() + 2.,
            r.width() - 49.,
            r.height() - 4.,
        );
        let drag = ui
            .interact(body, Id::new("lyric-overlay-drag"), Sense::drag())
            .on_hover_cursor(CursorIcon::Grab);
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if tool(
            ui,
            close,
            Id::new("lyric-overlay-close"),
            "X",
            say("Закрыть", "Close"),
            false,
        )
        .clicked()
        {
            self.set_overlay_visible(false);
            return;
        }
        let c = &self.library_lyrics.current;
        let hidden = self.lyric_private()
            || c.private
            || c.serial != self.player.serial
            || c.key != recording_key(&self.player.active)
            || c.source.personal() && self.lyric_record()["showCaption"] != c.source.id();
        let doc = &c.display.doc;
        let active = doc.moment(self.player.elapsed);
        let span = body.shrink2(vec2(12., 3.));
        let size = (span.height() * 0.29).clamp(14., 23.);
        if !hidden
            && !c.display.busy()
            && c.phase == Phase::Ready
            && active.count == 0
            && let Some(i) = active.row
            && !doc.rows[i].text.is_empty()
        {
            draw_row(
                &p,
                span,
                &doc.rows[i],
                Style {
                    size,
                    active: true,
                    word: active.word,
                    centered: true,
                    lines: 2,
                },
            );
        } else {
            let caption = if hidden {
                "Luma".to_owned()
            } else if active.count > 0 {
                countdown(active.count)
            } else {
                self.player.active["title"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .unwrap_or("Luma")
                    .to_owned()
            };
            let line = Line::plain(caption);
            draw_row(
                &p,
                span,
                &line,
                Style {
                    size,
                    active: true,
                    word: None,
                    centered: true,
                    lines: 2,
                },
            );
        }
    }
}
