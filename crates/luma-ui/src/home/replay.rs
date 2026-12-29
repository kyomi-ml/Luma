//! Weekly starts come from the bounded journal. Duration comes only from the
//! device's measured listening intervals and is never inferred from starts.
use super::*;
use chrono::{Datelike, Local, TimeZone};
use luma_replay::Period;
use std::{collections::HashMap, time::Duration};

fn duration(ms: u64) -> String {
    match ms {
        0 => String::new(),
        1..1000 => local("< 1 с", "< 1 s").to_owned(),
        1000..60000 => format!("{} {}", ms / 1000, local("с", "s")),
        _ => format!("{} {}", ms / 60000, local("мин", "min")),
    }
}
fn week(journal: &[Value], now: i64, en: bool) -> Option<Value> {
    let period = Period::new("week", 0, now, en)?;
    let month = Period::new("month", 0, now, en)?;
    let prev = Period::new("month", month.current.from.checked_sub(1)?, now, en)?;
    let mut at = period.current.from;
    let mut days = Vec::with_capacity(7);
    let mut starts = [0_u32; 7];
    let mut ends = [0_i64; 7];
    let names = if en {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    } else {
        ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]
    };
    for end in &mut ends {
        let d = Period::new("day", at, now, en)?;
        let local = Local.timestamp_millis_opt(at).single()?;
        days.push(
            json!({"from":d.current.from,"to":d.current.to,"date":d.label,
            "short":names[local.weekday().num_days_from_monday() as usize]}),
        );
        *end = d.current.to;
        at = d.current.to;
    }
    let mut artists: HashMap<&str, u32> = HashMap::new();
    let mut top = "";
    let mut high = 0;
    let mut recent = false;
    for event in journal {
        let Some(t) = event["at"]
            .as_i64()
            .filter(|t| *t >= 0 && *t <= now && event["failed"] != true)
        else {
            continue;
        };
        if t >= prev.current.from && t < month.current.from {
            recent = true;
        }
        if t < period.current.from {
            continue;
        }
        let Some(i) = ends.iter().position(|&end| t < end) else {
            continue;
        };
        starts[i] += 1;
        let name = string(&event["artist"]).trim();
        if !name.is_empty() {
            let count = artists.entry(name).or_default();
            *count += 1;
            if *count > high {
                high = *count;
                top = name;
            }
        }
    }
    for (day, count) in days.iter_mut().zip(starts) {
        day["starts"] = count.into();
    }
    let date = Local
        .timestamp_millis_opt(now)
        .single()?
        .date_naive()
        .succ_opt()?;
    // A timezone can skip midnight. Find the first local time of the next
    // calendar day instead of adding an assumed 24 hours to today.
    let midnight = date.and_hms_opt(0, 0, 0)?;
    let next = (0..=180)
        .find_map(|m| {
            Local
                .from_local_datetime(&(midnight + chrono::Duration::minutes(m)))
                .earliest()
        })
        .map_or(now + 60_000, |t| t.timestamp_millis() + 50);
    let mut result = json!({"at":now,"bounds":period.current.json(),"next":next,"days":days,"artist":top,
        "max":starts.into_iter().max().unwrap_or_default().max(1),"starts":starts.into_iter().sum::<u32>()});
    if recent {
        let date = Local.timestamp_millis_opt(prev.current.from).single()?;
        result["month"] = json!({"key":date.format("%Y-%m").to_string(),"from":prev.current.from,"label":prev.label});
    }
    Some(result)
}

impl Luma {
    fn home_week_key(&self) -> Value {
        let journal = rows(&self.data["journal"]);
        json!([
            self.epoch,
            english(),
            self.player.playing,
            self.temp["historyRevision"],
            journal.len(),
            journal.first().map(|t| &t["at"]),
            journal.last().map(|t| &t["at"])
        ])
    }

    pub(super) fn refresh_home_week(&mut self, force: bool) {
        if self.updates_private() || !self.nav.visible || self.nav.stage {
            return;
        }
        let now = crate::millis() as i64;
        let key = self.home_week_key();
        let data = &self.temp["homeWeek"];
        let due = data["due"].as_i64().unwrap_or_default();
        if !force
            && data["key"] == key
            && now < due
            && data["at"].as_i64().is_some_and(|start| start <= now)
        {
            let mut wake = due;
            if data["request"].is_number() {
                let timeout = data["at"].as_i64().unwrap_or(now) + 5_000;
                if timeout <= now {
                    self.temp["homeWeek"]["request"] = Value::Null;
                    self.temp["homeWeek"]["error"] = true.into();
                } else {
                    wake = wake.min(timeout);
                }
            }
            crate::motion::repaint_in(
                &self.context,
                Duration::from_millis((wake - now).max(10) as u64),
            );
            return;
        }
        let Some(mut out) = week(rows(&self.data["journal"]), now, english()) else {
            return;
        };
        let next = out["next"].as_i64().unwrap_or(now + 60_000);
        let due = if self.player.playing {
            next.min(now + 60_000)
        } else {
            next
        };
        let ticket = self.channel.next + 1;
        out["key"] = key;
        out["request"] = ticket.into();
        out["due"] = due.into();
        if out["bounds"]["from"] == data["bounds"]["from"] {
            out["ms"] = data["ms"].clone();
        }
        let bounds = out["bounds"].clone();
        self.temp["homeWeek"] = out;
        crate::motion::repaint_in(&self.context, Duration::from_millis(5_000));
        self.call("listenSummary", json!([bounds]), move |app, response| {
            if app.temp["homeWeek"]["request"] != ticket
                || app.updates_private()
                || app.temp["homeWeek"]["key"] != app.home_week_key()
            {
                return;
            }
            let view = &mut app.temp["homeWeek"];
            view["request"] = Value::Null;
            match response
                .ok()
                .and_then(|v| v["ms"].as_u64())
                .filter(|&ms| ms <= 9_007_199_254_740_991)
            {
                Some(ms) => view["ms"] = ms.into(),
                None => view["error"] = true.into(),
            }
        });
    }

    fn home_month(&mut self, ui: &mut Ui, r: Rect, month: &Value) {
        let key = &month["key"];
        if self.nav.visible
            && self.nav.drawer != "home"
            && r.intersect(ui.clip_rect()).area() >= r.area() * 0.5
            && self.settings()["replayMonthShown"] != *key
        {
            self.temp["homeMonthPresented"] = key.clone();
            self.data["settings"]["replayMonthShown"] = key.clone();
            self.changed("settings");
        }
        let heading = format!(
            "{} · {}",
            local("Итоги месяца", "Monthly recap"),
            string(&month["label"])
        );
        let link = r.with_max_x(r.right() - 34.);
        let resp = hit(
            ui,
            link,
            Id::new("home-replay-month"),
            &heading,
            Sense::click(),
        );
        line(
            ui.painter(),
            link,
            &heading,
            13.,
            true,
            if resp.hovered() { WHITE } else { MUTED },
        );
        if resp.clicked() {
            self.replay("month", month["from"].as_i64().unwrap_or_default());
        }
        let close = center(r.right_center() - vec2(16., 0.), 30., 30.);
        if tool(
            ui,
            close,
            Id::new("home-replay-dismiss"),
            "X",
            local("Скрыть итоги месяца", "Dismiss monthly recap"),
            false,
        )
        .clicked()
        {
            self.data["settings"]["replayMonthSeen"] = key.clone();
            self.changed("settings");
        }
    }

    pub(super) fn home_replay(&mut self, ui: &mut Ui) {
        self.refresh_home_week(false);
        let view = self.temp["homeWeek"].clone();
        let month = &view["month"];
        let key = &month["key"];
        let show_month = key.is_string()
            && self.settings()["replayMonthSeen"] != *key
            && (self.settings()["replayMonthShown"] != *key
                || self.temp["homeMonthPresented"] == *key);
        let stack = ui.available_width() < 545.;
        let full_h = if stack { 224. } else { 166. };
        let r = section(ui, full_h + if show_month { 36. } else { 0. });
        if !ui.is_rect_visible(r) {
            return;
        }
        let p = ui.painter().clone();
        panel(&p, r, 18.);
        let left = r.left() + 19.;
        let right = r.right() - 16.;
        let cy = r.top() + 32.;
        text(
            &p,
            pos2(left, cy - 9.),
            Align2::LEFT_CENTER,
            "Replay",
            18.,
            true,
            WHITE,
        );
        text(
            &p,
            pos2(left, cy + 11.),
            Align2::LEFT_CENTER,
            local("Последние 7 дней", "Last 7 days"),
            12.,
            false,
            MUTED,
        );
        let open = local("Открыть Replay", "Open Replay");
        let w = if r.width() > 360. {
            width(&p, open, 13., true) + 32.
        } else {
            36.
        };
        let button = rect(right - w, cy - 17., w, 34.);
        let clicked = if w > 36. {
            btn(ui, button, Id::new("home-replay-open"), "", open, false).clicked()
        } else {
            tool(
                ui,
                button,
                Id::new("home-replay-open"),
                "ChevronRight",
                open,
                false,
            )
            .clicked()
        };
        if clicked {
            self.replay("year", 0)
        }
        let refresh = center(button.left_center() - vec2(23., 0.), 31., 31.);
        if view["request"].is_number() {
            icon(&p, "RefreshCw", refresh.center(), 15., QUIET);
        } else if tool(
            ui,
            refresh,
            Id::new("home-replay-refresh"),
            "RefreshCw",
            local("Обновить Replay", "Refresh Replay"),
            false,
        )
        .clicked()
        {
            self.refresh_home_week(true);
        }
        let group = rect(left, r.top() + 62., right - left, full_h - 76.);
        let labels = if stack {
            group.with_max_y(group.top() + 62.)
        } else {
            group.with_max_x(group.left() + group.width() * 0.38)
        };
        let bars = if stack {
            group.with_min_y(labels.bottom() + 6.)
        } else {
            group.with_min_x(labels.right() + 13.)
        };
        let time = duration(view["ms"].as_u64().unwrap_or_default());
        let count = view["starts"].as_u64().unwrap_or_default();
        let mut summary = if time.is_empty() {
            format!("{} · {count}", local("Запусков", "Starts"))
        } else {
            format!("{time} · {} {count}", local("запусков", "starts"))
        };
        if view["error"] == true && time.is_empty() {
            summary.push_str(local(" · время недоступно", " · duration unavailable"));
        }
        let resp = hit(
            ui,
            labels,
            Id::new("home-replay-week"),
            &summary,
            Sense::click(),
        );
        let over = anim(ui.ctx(), resp.id.with("over"), resp.hovered(), 0.14);
        if over > 0. {
            p.rect_filled(labels, 12., white((over * 12.) as u8));
        }
        line(
            &p,
            rect(left, labels.top() + 2., labels.width(), 24.),
            &summary,
            14.,
            true,
            WHITE,
        );
        let artist = string(&view["artist"]);
        if !artist.is_empty() {
            line(
                &p,
                rect(left, labels.top() + 28., labels.width(), 17.),
                local("Слушали чаще всего", "Top artist"),
                12.,
                false,
                MUTED,
            );
            line(
                &p,
                rect(left, labels.top() + 45., labels.width(), 18.),
                artist,
                13.,
                true,
                WHITE,
            );
        }
        if resp.clicked() {
            self.replay("week", 0);
        }
        let max = view["max"].as_u64().unwrap_or(1).max(1) as f32;
        let col = bars.width() / 7.;
        for (i, d) in rows(&view["days"]).iter().take(7).enumerate() {
            let item = rect(bars.left() + i as f32 * col, bars.top(), col, bars.height());
            let n = d["starts"].as_u64().unwrap_or_default();
            let caption = format!(
                "{} · {} · {n}",
                string(&d["date"]),
                local("Запусков", "Starts")
            );
            let id = Id::new(("home-replay-day", i));
            let hit = hit(ui, item, id, &caption, Sense::click()).on_hover_text(caption);
            let hover = anim(ui.ctx(), id.with("hover"), hit.hovered(), 0.13);
            let tint = MUTED.lerp_to_gamma(WHITE, hover);
            let number = if n > 0 {
                n.to_string()
            } else {
                "–".to_owned()
            };
            text(
                &p,
                item.center_top() + vec2(0., 8.),
                Align2::CENTER_CENTER,
                &number,
                11.,
                true,
                tint,
            );
            text(
                &p,
                item.center_bottom() - vec2(0., 8.),
                Align2::CENTER_CENTER,
                string(&d["short"]),
                11.,
                false,
                tint,
            );
            let bar_h = (item.height() - 42.).max(4.) * n as f32 / max;
            let h = ui.ctx().animate_value_with_time(
                id.with("h"),
                bar_h.max(3.),
                if motion() { 0.18 } else { 0. },
            );
            p.rect_filled(
                center(
                    item.center_bottom() - vec2(0., 21. + h * 0.5),
                    (col * 0.45).clamp(7., 20.),
                    h,
                ),
                6.,
                if n > 0 { tint } else { white(35) },
            );
            if hit.clicked() {
                self.replay("day", d["from"].as_i64().unwrap_or_default());
            }
        }
        if show_month {
            self.home_month(
                ui,
                rect(left, r.top() + full_h - 5., right - left, 32.),
                month,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(year: i32, month: u32, day: u32, hour: u32) -> i64 {
        Local
            .with_ymd_and_hms(year, month, day, hour, 0, 0)
            .earliest()
            .unwrap()
            .timestamp_millis()
    }
    #[test]
    fn weekly_starts_restore_local_calendar_boundaries_and_privacy() {
        let now = at(2026, 1, 3, 12);
        let start = at(2025, 12, 28, 0);
        let entries = json!([
            {"at":start-1,"artist":"outside"},{"at":start,"artist":"Nova"},{"at":now,"artist":"Luna"},
            {"at":now-1,"artist":"Nova"},{"at":now+1,"artist":"later"},{"at":now,"artist":"failed","failed":true}
        ]);
        let data = week(rows(&entries), now, false).unwrap();
        assert_eq!(data["month"]["key"], "2025-12");
        assert_eq!(data["starts"], 3);
        assert_eq!(data["days"][0]["starts"], 1);
        assert_eq!(data["days"][6]["starts"], 2);
        assert_eq!(data["artist"], "Nova");
        assert_eq!(data["bounds"]["from"], start);
        assert_eq!(data["bounds"]["to"], now + 1);
        assert_eq!(data["next"], at(2026, 1, 4, 0) + 50);
        assert!(data["ms"].is_null());
        assert_eq!(duration(0), "");
    }
}
