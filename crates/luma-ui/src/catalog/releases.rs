//! One in-flight artist at a time. "Known" outlives the notification so a
//! collaboration does not resurface through a second artist after dismissal.
use super::*;
use luma_discovery::{artist_releases, unique_releases};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Tracker {
    due: Option<Instant>,
    serial: u64,
    busy: Option<(usize, usize)>,
    revisions: HashMap<String, u64>,
    undo: Vec<Value>,
}
#[derive(Default)]
struct Check {
    serial: u64,
    silent: bool,
    pending: VecDeque<(String, u64)>,
    seen: HashSet<String>,
    fresh: usize,
    failed: usize,
}
const INITIAL: Duration = Duration::from_secs(14);
const INTERVAL: Duration = Duration::from_secs(6 * 3600);

fn release_date(item: &Value) -> String {
    let date = string(&item["releaseDate"]);
    if date.len() == 10
        && date.as_bytes().iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
    {
        return if english() {
            date.to_owned()
        } else {
            format!("{}.{}.{}", &date[8..], &date[5..7], &date[..4])
        };
    }
    key(&item["year"])
}
fn news(mut fresh: Vec<Value>, old: &[Value]) -> Vec<Value> {
    fresh.extend_from_slice(old);
    let mut list = unique_releases(&fresh);
    list.truncate(40);
    list
}

impl Luma {
    pub(crate) fn release_home_status(&self) -> Option<(usize, usize)> {
        self.catalog_state.release.busy
    }
    pub(crate) fn release_home_date(&self, item: &Value) -> String {
        release_date(item)
    }
    pub(crate) fn updates_private(&self) -> bool {
        self.settings()["privateMode"] == true || self.player.private
    }

    pub(crate) fn stop_release_check(&mut self) {
        let run = &mut self.catalog_state.release;
        run.serial = run.serial.wrapping_add(1);
        run.busy = None;
    }
    pub(super) fn tick_releases(&mut self) {
        if self.updates_private() {
            if self.catalog_state.release.busy.is_some() {
                self.stop_release_check();
            }
            return;
        }
        let now = Instant::now();
        let due = *self.catalog_state.release.due.get_or_insert(now + INITIAL);
        if now >= due {
            self.catalog_state.release.due = Some(now + INTERVAL);
            self.check_releases(true);
            crate::motion::repaint_in(&self.context, INTERVAL);
        } else {
            crate::motion::repaint_in(&self.context, due - now);
        }
    }
    pub(crate) fn check_releases(&mut self, silent: bool) {
        if self.updates_private() || self.catalog_state.release.busy.is_some() {
            return;
        }
        let Some(follow) = self.data["following"].as_object().filter(|v| !v.is_empty()) else {
            return;
        };
        let run = &mut self.catalog_state.release;
        run.serial = run.serial.wrapping_add(1);
        run.due = Some(Instant::now() + INTERVAL);
        let mut job = Check {
            serial: run.serial,
            silent,
            ..Default::default()
        };
        job.seen.extend(rows(&self.data["news"]).iter().map(id_of));
        for (id, artist) in follow {
            if !service_id(id) || !artist.is_object() {
                continue;
            }
            job.pending.push_back((
                id.clone(),
                run.revisions.get(id).copied().unwrap_or_default(),
            ));
            job.seen.extend(rows(&artist["known"]).iter().map(key));
        }
        run.busy = Some((0, job.pending.len()));
        self.check_next_release(job);
    }

    fn check_next_release(&mut self, mut job: Check) {
        if job.serial != self.catalog_state.release.serial {
            return;
        }
        if self.updates_private() {
            self.stop_release_check();
            return;
        }
        while let Some((id, revision)) = job.pending.pop_front() {
            if !self.valid_follow(&id, revision) {
                continue;
            }
            if let Some((progress, total)) = &mut self.catalog_state.release.busy {
                *progress = total.saturating_sub(job.pending.len());
            }
            let saved = self.data["following"][&id].clone();
            self.call("artist", json!([id, false]), move |app, result| {
                if app.catalog_state.release.serial != job.serial {
                    return;
                }
                if app.updates_private() {
                    app.stop_release_check();
                    return;
                }
                if app.valid_follow(&id, revision) && app.data["following"][&id] == saved {
                    match result {
                        Ok(data) if !rows(&data["albums"]).is_empty() => {
                            let mut updates = artist_releases(
                                &saved,
                                rows(&data["albums"]),
                                &mut job.seen,
                                millis() as i64,
                            );
                            if let Value::Array(fresh) = updates["fresh"].take()
                                && !fresh.is_empty()
                            {
                                job.fresh += fresh.len();
                                app.put("news", Value::Array(news(fresh, rows(&app.data["news"]))));
                            }
                            if updates["known"].is_array() && saved["known"] != updates["known"] {
                                app.data["following"][&id]["known"] = updates["known"].take();
                                app.changed("following");
                            }
                        }
                        Ok(_) => {}
                        Err(_) => job.failed += 1,
                    }
                }
                app.check_next_release(job);
            });
            return;
        }
        self.catalog_state.release.busy = None;
        if job.fresh != 0 {
            self.notice(format!(
                "{} · {}",
                say("Новых релизов", "New releases"),
                job.fresh
            ));
            self.cue("success");
        } else if !job.silent {
            self.notice(if job.failed == 0 {
                say("Новых релизов нет", "No new releases")
            } else {
                say(
                    "Не все артисты доступны",
                    "Some artists could not be checked",
                )
            });
        }
    }

    fn valid_follow(&self, id: &str, revision: u64) -> bool {
        self.data["following"][id].is_object()
            && self
                .catalog_state
                .release
                .revisions
                .get(id)
                .copied()
                .unwrap_or_default()
                == revision
    }
    pub(super) fn toggle_follow(&mut self, id: &str) {
        if !service_id(id) {
            return;
        }
        let follows = &mut self.data["following"];
        if !follows.is_object() {
            *follows = json!({});
        }
        if follows[id].is_object() {
            if let Some(items) = follows.as_object_mut() {
                items.remove(id);
            }
        } else {
            if self.nav.page != "artist"
                || self.nav.target != id
                || !self.remote["collection"]["title"].is_string()
            {
                return;
            }
            let known: Vec<_> = rows(&self.remote["collection"]["albums"])
                .iter()
                .map(id_of)
                .filter(|v| !v.is_empty())
                .take(800)
                .collect();
            follows[id] = json!({"title":self.remote["collection"]["title"],"known":known});
        }
        let rev = self
            .catalog_state
            .release
            .revisions
            .entry(id.to_owned())
            .or_default();
        *rev = rev.wrapping_add(1);
        self.changed("following");
    }
    pub(crate) fn dismiss_release(&mut self, id: Option<&str>) {
        let items = unique_releases(rows(&self.data["news"]));
        let (removed, remaining) = items
            .into_iter()
            .partition(|v| id.is_none_or(|id| id_of(v) == id));
        self.catalog_state.release.undo = removed;
        self.put("news", Value::Array(remaining));
    }
    pub(super) fn release_view(&mut self, ui: &mut Ui) {
        let private = self.updates_private();
        let count = self.data["following"].as_object().map_or(0, |v| v.len());
        let alerts = unique_releases(rows(&self.data["news"]));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(say("Новые релизы", "New releases")).font(font(28., true)));
            if let Some((n, total)) = self.catalog_state.release.busy {
                ui.spinner();
                message(ui, &format!("{n} / {total}"));
                if glyph(ui, "X", say("Отменить", "Cancel"), false) {
                    self.stop_release_check();
                }
            } else if count > 0
                && !private
                && pill(
                    ui,
                    "RefreshCw",
                    say("Проверить", "Check for updates"),
                    false,
                )
            {
                self.check_releases(false);
            }
            if !alerts.is_empty() && pill(ui, "Check", say("Прочитано", "Mark all read"), false)
            {
                self.dismiss_release(None);
            }
            if !self.catalog_state.release.undo.is_empty()
                && glyph(
                    ui,
                    "Undo2",
                    say("Вернуть скрытые релизы", "Restore hidden releases"),
                    false,
                )
            {
                let recent = std::mem::take(&mut self.catalog_state.release.undo);
                self.put("news", Value::Array(news(recent, rows(&self.data["news"]))));
            }
        });
        if private {
            message(
                ui,
                say(
                    "В приватном режиме подписки не обновляются.",
                    "Release checks are paused in private mode.",
                ),
            );
        }
        ui.add_space(8.);
        ScrollArea::vertical()
            .id_salt(("releases", self.epoch))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if alerts.is_empty() {
                    message(
                        ui,
                        if count == 0 {
                            say(
                                "Откройте страницу артиста и нажмите «Следить за релизами».",
                                "Open an artist page and select Follow releases.",
                            )
                        } else {
                            say("Новых релизов пока нет.", "You're all caught up.")
                        },
                    );
                    if pill(ui, "Search", say("Найти артиста", "Find an artist"), false)
                    {
                        self.navigate("browse");
                    }
                }
                for item in alerts.iter().take(40) {
                    let (r, out) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 66.), Sense::hover());
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let name = string(&item["title"]);
                    let open = hit(
                        ui,
                        r.with_max_x(r.right() - 45.),
                        out.id.with("release"),
                        name,
                        Sense::click(),
                    );
                    let hover = anim(ui.ctx(), open.id.with("active"), open.hovered(), 0.15);
                    if hover > 0. {
                        ui.painter().rect_filled(r, 15., white((hover * 14.) as u8));
                    }
                    self.cover(
                        ui.painter(),
                        center(r.left_center() + vec2(31., 0.), 50., 50.),
                        item,
                        11.,
                    );
                    let date = release_date(item);
                    let dw = if r.width() > 375. && !date.is_empty() {
                        97.
                    } else {
                        0.
                    };
                    let main = (r.width() - 120. - dw).max(4.);
                    line(
                        ui.painter(),
                        rect(r.left() + 68., r.top() + 10., main, 23.),
                        name,
                        15.,
                        true,
                        WHITE,
                    );
                    line(
                        ui.painter(),
                        rect(r.left() + 68., r.top() + 34., main, 20.),
                        string(&item["artist"]),
                        13.,
                        false,
                        MUTED,
                    );
                    if dw > 0. {
                        line(
                            ui.painter(),
                            rect(r.right() - dw - 45., r.top(), dw, 66.),
                            &date,
                            13.,
                            false,
                            MUTED,
                        );
                    }
                    if open.clicked() {
                        self.open_catalog_card(item);
                    }
                    if tool(
                        ui,
                        center(r.right_center() - vec2(23., 0.), 34., 34.),
                        out.id.with("dismiss"),
                        "X",
                        &format!("{} · {name}", say("Скрыть", "Hide")),
                        false,
                    )
                    .clicked()
                    {
                        self.dismiss_release(Some(&id_of(item)));
                    }
                }
                if count == 0 {
                    return;
                }
                ui.add_space(18.);
                ui.label(
                    RichText::new(format!("{} · {count}", say("Подписки", "Following")))
                        .font(font(20., true)),
                );
                let mut selected = None;
                let mut remove = None;
                if let Some(artists) = self.data["following"].as_object() {
                    for (id, artist) in artists {
                        let (r, out) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::hover());
                        if !ui.is_rect_visible(r) {
                            continue;
                        }
                        let name = string(&artist["title"]);
                        let response = hit(
                            ui,
                            r.with_max_x(r.right() - 46.),
                            out.id.with("artist"),
                            name,
                            Sense::click(),
                        );
                        if response.hovered() {
                            ui.painter().rect_filled(r, 12., white(12));
                        }
                        icon(
                            ui.painter(),
                            "UserRound",
                            r.left_center() + vec2(22., 0.),
                            17.,
                            MUTED,
                        );
                        line(
                            ui.painter(),
                            rect(r.left() + 46., r.top(), r.width() - 95., r.height()),
                            name,
                            14.,
                            true,
                            WHITE,
                        );
                        if response.clicked() {
                            selected = Some(id.clone());
                        }
                        if tool(
                            ui,
                            center(r.right_center() - vec2(23., 0.), 34., 34.),
                            out.id.with("unfollow"),
                            "CircleMinus",
                            say("Не следить за релизами", "Unfollow releases"),
                            false,
                        )
                        .clicked()
                        {
                            remove = Some(id.clone());
                        }
                    }
                }
                if let Some(id) = selected {
                    self.go("artist", &id);
                }
                if let Some(id) = remove {
                    self.toggle_follow(&id);
                }
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_dates_no_timezone_shift() {
        assert_eq!(
            release_date(&json!({"releaseDate":"2024-01-01"})),
            if english() {
                "2024-01-01"
            } else {
                "01.01.2024"
            }
        );
        assert_eq!(
            release_date(&json!({"releaseDate":"20月abcde","year":1998})),
            "1998"
        );
    }
    #[test]
    fn newest_release_wins_and_feed_is_bounded() {
        let old: Vec<_> = (0..60).map(|id| json!({"id":id})).collect();
        let fresh = news(vec![json!({"id":"1","title":"new"})], &old);
        assert_eq!(fresh.len(), 40);
        assert_eq!(fresh[0]["title"], "new");
        assert_eq!(fresh.iter().filter(|v| id_of(v) == "1").count(), 1);
    }
}

#[cfg(test)]
mod races {
    use super::super::tests::{fixture, ok, take};
    use super::*;
    use crate::Event as HostEvent;

    fn followed() -> Luma {
        let mut app = fixture();
        app.data["following"] =
            json!({"1":{"title":"First","known":["41"]},"2":{"title":"Other","known":[]}});
        app
    }
    #[test]
    fn dismissed_collaboration_survives_an_offline_artist() {
        let mut app = followed();
        app.check_releases(false);
        app.check_releases(false);
        let first = take(&mut app, "artist");
        assert_eq!(first.args, json!(["1", false]));
        ok(
            &mut app,
            first.id,
            json!({"albums":[{"id":"42","title":"Together"}]}),
        );
        app.dismiss_release(Some("42"));
        let second = take(&mut app, "artist");
        assert_eq!(second.args, json!(["2", false]));
        app.receive(HostEvent::Result(second.id, Err("Unavailable".into())));
        assert!(rows(&app.data["news"]).is_empty());
        app.check_releases(true);
        let first = take(&mut app, "artist");
        app.receive(HostEvent::Result(first.id, Err("Unavailable".into())));
        let second = take(&mut app, "artist");
        ok(
            &mut app,
            second.id,
            json!({"albums":[{"id":"42","title":"Together"},{"id":"44","title":"Only once"},{"id":44,"title":"Duplicate"}]}),
        );
        assert_eq!(rows(&app.data["news"]).len(), 1);
        assert_eq!(app.data["news"][0]["title"], "Only once");
        assert_eq!(app.data["following"]["2"]["known"], json!(["42", "44"]));
        assert!(app.catalog_state.release.busy.is_none());
    }
    #[test]
    fn unsubscribed_then_refollowed_ignores_response_even_with_identical_details() {
        let mut app = followed();
        app.nav.page = "artist".into();
        app.nav.target = "1".into();
        app.remote["collection"] = json!({"title":"First","albums":[{"id":"41"}]});
        app.check_releases(false);
        let first = take(&mut app, "artist");
        app.toggle_follow("1");
        app.toggle_follow("1");
        ok(
            &mut app,
            first.id,
            json!({"albums":[{"id":"42","title":"Stale"}]}),
        );
        assert!(rows(&app.data["news"]).is_empty());
        assert_eq!(app.data["following"]["1"]["known"], json!(["41"]));
    }
    #[test]
    fn private_mode_stops_the_chain_and_suppresses_late_notifications() {
        let mut app = followed();
        app.check_releases(false);
        let first = take(&mut app, "artist");
        app.data["settings"]["privateMode"] = json!(true);
        app.tick_releases();
        ok(
            &mut app,
            first.id,
            json!({"albums":[{"id":"42","title":"Stale"}]}),
        );
        app.check_releases(false);
        assert!(app.requests().is_empty());
        assert!(rows(&app.data["news"]).is_empty());
        assert!(app.catalog_state.release.busy.is_none());
        assert!(app.notice.is_none());
    }
}
