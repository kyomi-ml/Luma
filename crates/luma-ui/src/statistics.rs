use crate::{Luma, artwork::egui_image, kit::*, millis, rows, string};
use eframe::egui::*;
use serde_json::{Value, json};

fn tr2(ru: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { ru }
}
fn minutes(ms: &Value) -> String {
    let n = ms.as_u64().unwrap_or_default();
    match n {
        0 => "—".to_string(),
        1..1000 => tr2("< 1 с", "< 1 s").to_string(),
        1000..60000 => format!("{} {}", n / 1000, tr2("с", "s")),
        _ => format!("{} {}", n / 60000, tr2("мин", "min")),
    }
}
const PERIODS: [(&str, &str); 5] = [
    ("day", "Сегодня"),
    ("week", "Неделя"),
    ("month", "Месяц"),
    ("year", "Год"),
    ("all", "Всё время"),
];
impl Luma {
    pub(crate) fn replay(&mut self, kind: &str, at: i64) {
        if self.settings()["privateMode"] == true {
            return;
        }
        if self.nav.modal != "replay" || kind != "day" || at != self.temp["date"] {
            self.temp["calendarReturn"] = Value::Null;
        }
        self.temp["period"] = json!(kind);
        self.temp["date"] = json!(at);
        self.temp["ranks"] = json!(0);
        self.temp["ranked"] = Value::Null;
        self.temp["rankMode"] = Value::Null;
        self.temp["postcard"] = Value::Null;
        self.remote["report"] = Value::Null;
        self.modal("replay");
        self.checkpoint();
        let kind = kind.to_owned();
        let en = english();
        self.after_save(move |app| {
            if app.nav.modal != "replay" || kind != app.temp["period"] || app.temp["date"] != at {
                return;
            }
            let token = app.channel.next + 1;
            let journal = app.data.snapshot("journal");
            let args = if journal.is_some() {
                json!([token, kind, at, en, null])
            } else {
                json!([token, kind, at, en, app.data["journal"]])
            };
            app.fetch("replayStats", args, "report");
            if let Some(column) = journal
                && let Some(request) = app.channel.outgoing.last_mut()
            {
                debug_assert_eq!(request.name, "replayStats");
                request.fields.insert("journal".into(), column);
            }
        });
    }
    fn period_select(&mut self, ui: &mut Ui) {
        let kind = string(&self.temp["period"]).to_owned();
        use crate::sound::widgets::compact_choice;
        let current = PERIODS.iter().position(|p| p.0 == kind);
        let mut next = compact_choice(
            ui,
            "period",
            tr("Период"),
            current,
            PERIODS.len(),
            112.,
            |i| tr(PERIODS[i].1).into(),
        )
        .filter(|&i| Some(i) != current)
        .map(|i| (PERIODS[i].0.to_owned(), 0));
        if matches!(kind.as_str(), "month" | "year") {
            let m = &self.remote["report"];
            let name = string(&m["current"]["label"]);
            let mut last = None;
            let mut labels = Vec::new();
            for choice in rows(&m["months"]) {
                let label = if kind == "year" {
                    if last == choice["year"].as_u64() {
                        continue;
                    }
                    last = choice["year"].as_u64();
                    choice["year"].to_string()
                } else {
                    string(&choice["label"]).into()
                };
                labels.push((label, choice["at"].as_i64().unwrap_or_default()));
            }
            let current = labels.iter().position(|x| x.0 == name);
            let (title, w) = if kind == "year" {
                (tr("Год"), 80.)
            } else {
                (tr("Месяц"), 154.)
            };
            if let Some(i) = compact_choice(ui, "years", title, current, labels.len(), w, |i| {
                labels[i].0.as_str().into()
            }) && Some(i) != current
            {
                next = Some((kind.clone(), labels[i].1));
            }
        }
        if let Some((new, at)) = next {
            self.replay(&new, at);
        }
    }
    fn export_poster(&mut self, copy: bool) {
        if self.temp["postcard"] == true {
            return;
        }
        self.temp["postcard"] = json!(true);
        self.call(
            if copy { "replayCopy" } else { "replayExport" },
            json!([self.remote["report"]["poster"]]),
            move |app, res| {
                app.temp["postcard"] = Value::Null;
                match res {
                    Ok(Value::Bool(true)) => app.notice(if copy {
                        "Скопировано"
                    } else {
                        "Сохранено"
                    }),
                    Ok(_) if copy => app.notice("Буфер обмена занят"),
                    Err(error) => app.notice(error),
                    _ => {}
                }
            },
        )
    }
    pub(super) fn replay_dialog(&mut self, ctx: &Context) {
        let result=Modal::new(Id::new("replay")).frame(Frame::window(&ctx.style()).inner_margin(22)).show(ctx,|ui|{
            let inner=(ctx.content_rect().width()-98.).min(634.);
            ui.set_width(inner);
            ui.horizontal(|ui|{
                ui.label(RichText::new("Replay").font(font(22.,true)));
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                    let (r,_)=ui.allocate_exact_size(Vec2::splat(35.),Sense::hover());
                    if tool(ui,r,Id::new("replay-close"),"X","Закрыть",false).clicked(){ui.close();}
                });
            });
            ui.add_space(7.);
            let height=ctx.content_rect().height()-190.;
            ScrollArea::vertical().id_salt("report").max_height(height.max(280.)).auto_shrink([false,true]).show(ui,|ui|{
                ui.set_width(inner-5.);
                ui.spacing_mut().item_spacing.y=10.;
                ui.horizontal_wrapped(|ui|{
                    let wide=if self.temp["period"]=="month"{488.}else if self.temp["period"]=="year"{423.}else{337.};
                    ui.add_space(((inner-wide)/2.).max(0.));
                    self.period_select(ui);
                    let can=self.remote["report"]["poster"].is_string() && self.temp["postcard"]!=true;
                    ui.add_enabled_ui(can,|ui|{
                        let (r,_)=ui.allocate_exact_size(vec2(149.,36.),Sense::hover());
                        if btn(ui,r,Id::new("replay-save"),"Download","Сохранить PNG",true).clicked(){self.export_poster(false);}
                        let (r,_)=ui.allocate_exact_size(Vec2::splat(34.),Sense::hover());
                        if tool(ui,r,Id::new("replay-copy"),"Copy","Скопировать",false).clicked(){self.export_poster(true);}
                    });
                });
                if let Some(err)=self.temp["errors"]["report"].as_str(){
                    message(ui,err);
                    if action(ui,"Повторить"){let period=string(&self.temp["period"]).to_owned();self.replay(&period,self.temp["date"].as_i64().unwrap_or_default());}
                    return
                }
                if self.remote["report"].is_null(){
                    ui.vertical_centered(|ui|{ui.add_space(128.);ui.spinner();ui.add_space(128.);});
                    return
                }
                let path=string(&self.remote["report"]["poster"]).to_owned();
                if path.is_empty(){
                    message(ui,self.remote["report"]["error"].as_str().unwrap_or("В этом периоде пока нет прослушиваний"));
                }else{
                    ui.add_space(12.);
                    ui.vertical_centered(|ui|{
                        let w=394_f32.min(inner-12.).min(((height-152.)/1.25).max(266.));
                        let(r,_)=ui.allocate_exact_size(vec2(w,w*1.25),Sense::hover());
                        if let Some(id)=self.texture(&path,720.){
                            egui_image(ui.painter(),id,r,23.,Color32::WHITE);
                            border(ui.painter(),r,23.,white(61));
                        }else{Spinner::new().paint_at(ui,center(r.center(),30.,30.));}
                        ui.add_space(7.);
                        message(ui,"PNG · 1080 × 1350 · Без имён и названий. Сохраняется на вашем устройстве.");
                    });
                }
                ui.separator();
                ui.collapsing(tr2("Активность и сравнение","Activity and comparison"),|ui|self.report_totals(ui));
                ui.separator();
                ui.collapsing(tr2("Личные рейтинги","Personal rankings"),|ui|self.report_ranks(ui));
                ui.separator();
                ui.collapsing(tr2("Календарь","Calendar"),|ui|self.report_calendar(ui));
                ui.separator();
                ui.collapsing(tr2("Экспорт статистики","Export statistics"),|ui|self.report_export(ui));
                ui.collapsing(tr2("Last.fm и ListenBrainz","Last.fm and ListenBrainz"),|ui|self.scrobbles(ui));
            });
        });
        if result.should_close() {
            self.modal("");
            self.temp["includeNames"] = Value::Null;
            self.remote["report"] = Value::Null;
            self.temp["retrieving"]["report"] = Value::Null;
            self.temp["scrobbles"] = Value::Null;
        }
    }
    fn report_totals(&self, ui: &mut Ui) {
        let data = &self.remote["report"];
        Grid::new("comparison")
            .num_columns(3)
            .spacing(vec2(24., 10.))
            .show(ui, |ui| {
                ui.label("");
                ui.strong(tr2("Выбрано", "Selected"));
                ui.strong(tr2("Ранее", "Previous"));
                ui.end_row();
                for (key, name) in [
                    ("ms", "Время воспроизведения"),
                    ("starts", "Запуски треков"),
                    ("distinct", "Разные треки"),
                    ("artists", "Исполнители"),
                    ("days", "Дни с музыкой"),
                    ("streak", "Дни подряд · рекорд"),
                ] {
                    ui.label(tr(name));
                    for k in ["current", "previous"] {
                        let n = &data[k][key];
                        ui.label(if n.is_null() {
                            "—".to_owned()
                        } else if key == "ms" {
                            minutes(n)
                        } else {
                            n.to_string()
                        });
                    }
                    ui.end_row();
                }
            });
        if data["partial"] == true {
            message(
                ui,
                tr2(
                    "Периоды сравниваются до текущего времени суток.",
                    "Periods are compared up to this time of day.",
                ),
            );
        }
        ui.horizontal_wrapped(|ui| {
            for (i, n) in rows(&data["weekdays"]).iter().enumerate() {
                let weekday = if english() {
                    ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
                } else {
                    ["Вс", "Пн", "Вт", "Ср", "Чт", "Пт", "Сб"]
                };
                ui.label(format!("{} · {n}", weekday[i]));
            }
        });
        message(
            ui,
            &format!(
                "{} · {}",
                tr2("Сейчас дней подряд", "Current streak"),
                data["currentStreak"]
            ),
        );
    }
    fn report_ranks(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (field, yes, no) in [
                ("byArtist", "Исполнители", "Треки"),
                ("byLength", "По времени", "По запускам"),
            ] {
                for (active, title) in [(false, no), (true, yes)] {
                    if ui
                        .selectable_label((self.temp[field] == true) == active, tr(title))
                        .clicked()
                    {
                        self.temp[field] = json!(active);
                    }
                }
            }
        });
        let metric = if self.temp["byLength"] == true {
            "ms"
        } else {
            "starts"
        };
        let category = if self.temp["byArtist"] == true {
            "artists"
        } else {
            "tracks"
        };
        let rank = rows(&self.remote["report"][category]);
        let mode = json!([metric, category]);
        if self.temp["rankMode"] != mode {
            let mut list = (0..rank.len())
                .filter(|&i| rank[i][metric].as_u64().unwrap_or(0) > 0)
                .collect::<Vec<_>>();
            if metric == "ms" {
                list.sort_by_key(|&i| std::cmp::Reverse(rank[i]["ms"].as_u64()));
            }
            self.temp["ranked"] = json!(list);
            self.temp["rankMode"] = mode;
            self.temp["ranks"] = json!(0);
        }
        let list = rows(&self.temp["ranked"]);
        let offset = self.temp["ranks"].as_u64().unwrap_or_default() as usize;
        for (i, key) in list.iter().enumerate().skip(offset).take(10) {
            let t = &rank[key.as_u64().unwrap_or_default() as usize];
            let title = string(&t["title"]);
            let label = if title.is_empty() {
                string(&t["artist"]).to_owned()
            } else {
                format!("{title} · {}", string(&t["artist"]))
            };
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
            line(
                ui.painter(),
                rect(r.left(), r.top(), r.width() - 110., r.height()),
                &format!("{}   {label}", i + 1),
                14.,
                true,
                WHITE,
            );
            text(
                ui.painter(),
                r.right_center(),
                Align2::RIGHT_CENTER,
                &format!("{} · {}", t["starts"], minutes(&t["ms"])),
                13.,
                false,
                MUTED,
            );
        }
        if list.is_empty() {
            message(ui, "Нет данных за выбранный период");
        }
        let length = list.len();
        ui.horizontal(|ui| {
            if offset > 0 && action(ui, "Назад") {
                self.temp["ranks"] = json!(offset.saturating_sub(10));
            }
            if offset + 10 < length && action(ui, "Дальше") {
                self.temp["ranks"] = json!(offset + 10);
            }
        });
        if self.remote["report"]["unassignedMs"]
            .as_u64()
            .is_some_and(|n| n > 0)
        {
            message(
                ui,
                tr2(
                    "Часть времени нельзя однозначно связать с треками из журнала.",
                    "Some listening time cannot be linked to a unique journal entry.",
                ),
            );
        }
    }

    fn calendar_day(&mut self, at: i64) {
        let mut previous = self.temp["calendarReturn"].take();
        if previous.is_object() && self.temp["date"] == at {
            self.replay(
                string(&previous["period"]),
                previous["date"].as_i64().unwrap_or_default(),
            );
            return;
        }
        if previous.is_null() {
            let kind = string(&self.temp["period"]);
            let mut date = self.temp["date"].as_i64().unwrap_or_default();
            if date == 0 && matches!(kind, "month" | "year") {
                // Pin relative months and years even if the date changes while
                // the detail view is open.
                date = self.remote["report"]["current"]["bounds"]["from"]
                    .as_i64()
                    .unwrap_or_default();
            }
            previous = json!({"period":kind,"date":date});
        }
        self.replay("day", at);
        self.temp["calendarReturn"] = previous;
    }

    fn report_calendar(&mut self, ui: &mut Ui) {
        let dates = rows(&self.remote["report"]["calendar"]);
        let months = rows(&self.remote["report"]["months"]);
        let mut month = self.temp["calMonth"].as_u64().unwrap_or_default() as usize;
        month = month.min(months.len().saturating_sub(1));
        let Some(m) = months.get(month) else { return };
        let label = string(&m["label"]);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(month + 1 < months.len(), Button::new("‹"))
                .clicked()
            {
                self.temp["calMonth"] = json!(month + 1);
            }
            ui.strong(label);
            if ui.add_enabled(month > 0, Button::new("›")).clicked() {
                self.temp["calMonth"] = json!(month - 1);
            }
        });
        let from = m["at"].as_i64().unwrap_or(0);
        let to = month
            .checked_sub(1)
            .map(|p| months[p]["at"].as_i64().unwrap_or(i64::MAX))
            .unwrap_or(i64::MAX);
        let active = dates
            .iter()
            .filter(|v| v["at"].as_i64().is_some_and(|t| (from..to).contains(&t)))
            .collect::<Vec<_>>();
        let mut day = None;
        let intensity = active
            .iter()
            .filter_map(|d| d["starts"].as_u64())
            .max()
            .unwrap_or(1) as f32;
        let columns = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];
        let width = (ui.available_width() / 7.).min(73.);
        let first = active.first().map_or(0, |d| {
            (d["weekday"].as_i64().unwrap_or(0) - d["day"].as_i64().unwrap_or(1) + 1).rem_euclid(7)
        });
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 274.), Sense::hover());
        for (i, x) in columns.iter().enumerate() {
            text(
                ui.painter(),
                r.left_top() + vec2(width * (i as f32 + 0.5), 12.),
                Align2::CENTER_CENTER,
                tr(x),
                13.,
                true,
                MUTED,
            );
        }
        for item in active {
            let n = item["day"].as_i64().unwrap_or(1);
            let slot = n - 1 + first;
            let x = (slot % 7) as f32 * width;
            let y = (slot / 7) as f32 * 40.;
            let cell = rect(r.left() + x, r.top() + 28. + y, width - 6., 36.);
            let count = item["starts"].as_u64().unwrap_or_default();
            let response = hit(
                ui,
                cell,
                Id::new(("day", item["at"].as_i64())),
                string(&item["label"]),
                Sense::click(),
            );
            ui.painter().rect_filled(
                cell,
                12.,
                white((28. + count as f32 / intensity * 80.) as u8),
            );
            if response.hovered() {
                border(ui.painter(), cell, 12., white(120));
            }
            text(
                ui.painter(),
                cell.center(),
                Align2::CENTER_CENTER,
                &n.to_string(),
                14.,
                true,
                WHITE,
            );
            if response
                .on_hover_text(format!("{} · {count}", tr("Запуски треков")))
                .clicked()
            {
                day = item["at"].as_i64();
            }
        }
        if let Some(at) = day {
            self.calendar_day(at);
        }
    }
    fn report_export(&mut self, ui: &mut Ui) {
        let mut names = self.temp["includeNames"] == true;
        if check(
            ui,
            tr2(
                "Добавить имена исполнителей и названия треков",
                "Include artist and track names",
            ),
            &mut names,
        ) {
            self.temp["includeNames"] = json!(names);
        }
        if names {
            for t in rows(&self.remote["report"]["tracks"]).iter().take(3) {
                message(
                    ui,
                    &format!(
                        "{} · {}",
                        luma_replay::csv_name(string(&t["artist"])),
                        luma_replay::csv_name(string(&t["title"]))
                    ),
                );
            }
        }
        if self.temp["savingCsv"] != true && action(ui, "Сохранить CSV") {
            self.temp["savingCsv"] = json!(true);
            self.call(
                "replayCSV",
                json!([self.remote["report"], names, english()]),
                |app, res| {
                    app.temp["savingCsv"] = Value::Null;
                    match res {
                        Ok(Value::Bool(true)) => app.notice("Сохранено"),
                        Err(e) => app.notice(e),
                        _ => {}
                    }
                },
            )
        }
    }
    fn scrobbles(&mut self, ui: &mut Ui) {
        message(
            ui,
            tr2(
                "Последние 14 дней. Экспорт сохраняет файл на компьютере. Выберите записи для ручного переноса.",
                "Last 14 days. Export saves a file on this PC for manual import.",
            ),
        );
        ui.horizontal_wrapped(|ui| {
            for (kind, label) in [
                ("lastfm", "Last.fm · CSV"),
                ("listenbrainz", "ListenBrainz · JSON"),
            ] {
                if action(ui, label) {
                    let period = luma_queue::report_period(millis() as i64);
                    let token = self.channel.next + 1;
                    self.temp["scrobbleToken"] = json!(token);
                    self.temp["scrobbles"] = Value::Null;
                    self.call("listenSummary", json!([period]), move |app, res| {
                        if app.temp["scrobbleToken"] != token || app.nav.modal != "replay" {
                            return;
                        }
                        match res.and_then(|m| {
                            luma_queue::listen_report(kind, rows(&app.data["journal"]), &m, &period)
                        }) {
                            Ok(v) => app.temp["scrobbles"] = v,
                            Err(e) => app.notice(e),
                        }
                    })
                }
            }
        });
        if self.temp["scrobbles"].is_null() {
            return;
        }
        let items = rows(&self.temp["scrobbles"]["items"]);
        if items.is_empty() {
            message(ui, "Нет подходящих прослушиваний");
            return;
        }
        let mut remove = None;
        ScrollArea::vertical()
            .id_salt("lastfm")
            .max_height(190.)
            .show_rows(ui, 30., items.len(), |ui, range| {
                for i in range {
                    let t = &items[i];
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
                    line(
                        ui.painter(),
                        rect(r.left(), r.top(), r.width() - 40., 30.),
                        &format!("{} · {}", string(&t["artist"]), string(&t["title"])),
                        13.,
                        true,
                        WHITE,
                    );
                    if tool(
                        ui,
                        center(r.right_center() - vec2(20., 0.), 28., 28.),
                        Id::new(("remove-report", i)),
                        "X",
                        "Убрать",
                        false,
                    )
                    .clicked()
                    {
                        remove = Some(i);
                    }
                }
            });
        if let Some(i) = remove
            && let Some(entries) = self.temp["scrobbles"]["items"].as_array_mut()
        {
            entries.remove(i);
            return;
        }
        if self.temp["savingScrobbles"] != true
            && action(
                ui,
                tr2(
                    "Сохранить и отметить перенесёнными",
                    "Save and mark as exported",
                ),
            )
        {
            let report = self.temp["scrobbles"].clone();
            let document = match luma_queue::report_document(&report) {
                Ok(t) => t,
                Err(e) => {
                    self.notice(e);
                    return;
                }
            };
            self.temp["savingScrobbles"] = json!(true);
            self.call(
                "saveDocument",
                json!([{"kind":report["kind"],"text":document}]),
                move |app, res| {
                    app.temp["savingScrobbles"] = Value::Null;
                    match res {
                        Ok(Value::Bool(true)) => {
                            if let Some(entries) = app.data["journal"].as_array_mut() {
                                luma_queue::receipt(entries, &report);
                                app.changed("journal");
                            }
                            app.temp["scrobbles"] = Value::Null;
                            app.notice("Сохранено");
                        }
                        Err(e) => app.notice(e),
                        _ => {}
                    }
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_calendar_day_restores_original_period_across_new_year() {
        let mut app = Luma::with_context(Context::default(), crate::scene::Graphics::default());
        app.epoch = 3;
        app.ready = true;
        let december = 1_796_083_200_000i64;
        let january = 1_798_761_600_000i64;
        app.replay("month", 0);
        app.remote["report"] = json!({"current":{"bounds":{"from":december}}});
        app.calendar_day(january);
        assert_eq!(app.temp["period"], "day");
        assert_eq!(app.temp["date"], january);
        app.calendar_day(january);
        assert_eq!(app.temp["period"], "month");
        assert_eq!(app.temp["date"], december);
        app.calendar_day(december);
        app.calendar_day(january);
        app.calendar_day(january);
        assert_eq!(app.temp["period"], "month");
        assert_eq!(app.temp["date"], december);
        app.calendar_day(january);
        app.replay("year", january);
        app.calendar_day(january);
        app.calendar_day(january);
        assert_eq!(app.temp["period"], "year");
        assert_eq!(app.temp["date"], january);
    }

    #[test]
    fn replay_uses_an_immutable_journal_for_a_long_history() {
        let mut app = Luma::with_context(Context::default(), crate::scene::Graphics::default());
        app.epoch = 3;
        app.ready = true;
        app.data["journal"] = Value::Array((0..4000).map(|id| json!({"id":id})).collect());
        let original = app.data.snapshot("journal").unwrap();
        app.replay("year", 0);
        let writes = app.requests();
        assert!(
            writes.iter().all(|r| r.name != "replayStats"),
            "Replay must wait for the pending listening interval"
        );
        let save = writes.iter().find(|r| r.name == "storageWrite").unwrap();
        app.receive(crate::Event::Result(save.id, Ok(Value::Null)));
        app.tick_save();
        let request = app
            .requests()
            .into_iter()
            .find(|r| r.name == "replayStats")
            .unwrap();
        assert_eq!(request.epoch, 3);
        assert!(request.args[4].is_null());
        assert!(std::sync::Arc::ptr_eq(
            &original,
            &request.fields["journal"]
        ));
        app.data["journal"][0]["id"] = json!("new");
        assert_eq!(request.fields["journal"][0]["id"], 0);
    }
}
