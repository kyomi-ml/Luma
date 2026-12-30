use super::*;
use crate::transfer::widgets::{button, heading, note};

impl Luma {
    pub(super) fn home_releases(&mut self, ui: &mut Ui) -> bool {
        let any = self.data["following"]
            .as_object()
            .is_some_and(|o| !o.is_empty());
        if !any && rows(&self.data["news"]).is_empty() {
            return false;
        }
        let busy = self.release_home_status();
        let private = self.updates_private();
        ui.horizontal_wrapped(|ui| {
            heading(ui, local("Новые релизы", "New releases"));
            if let Some((n, total)) = busy {
                note(ui, &format!("{n} / {total}"));
                if button(ui, "X", local("Отменить", "Cancel"), false, true) {
                    self.stop_release_check();
                }
            } else if any
                && button(
                    ui,
                    "RefreshCw",
                    local("Проверить", "Check"),
                    false,
                    !private,
                )
            {
                self.check_releases(false);
            }
            if !rows(&self.data["news"]).is_empty()
                && button(
                    ui,
                    "Check",
                    local("Прочитано", "Mark all read"),
                    false,
                    true,
                )
            {
                self.dismiss_release(None);
            }
            if button(
                ui,
                "ChevronRight",
                local("Все релизы", "All releases"),
                false,
                true,
            ) {
                self.navigate("releases");
            }
        });
        if private {
            note(
                ui,
                local(
                    "В приватном режиме подписки не обновляются.",
                    "Release checks are paused in private mode.",
                ),
            );
        }
        let mut seen = HashSet::new();
        let mut close = None;
        for i in 0..rows(&self.data["news"]).len() {
            let item = &self.data["news"][i];
            let key = id_of(item);
            if key.is_empty() || !seen.insert(key.clone()) {
                continue;
            }
            let r = section(ui, 57.);
            if !ui.is_rect_visible(r) {
                continue;
            }
            let item = item.clone();
            let id = Id::new(("release-home", &key));
            let name = string(&item["title"]);
            let open = raw_hit(ui, r.with_max_x(r.right() - 41.), id, name, Sense::click());
            let over = anim(ui.ctx(), id.with("hover"), open.hovered(), 0.14);
            let p = ui.painter().clone();
            p.rect_filled(r, 14., white((8. + 14. * over) as u8));
            self.cover(
                &p,
                center(r.left_center() + vec2(31., 0.), 43., 43.),
                &item,
                9.,
            );
            let date = self.release_home_date(&item);
            let date_w = if r.width() > 405. && !date.is_empty() {
                97.
            } else {
                0.
            };
            let w = (r.width() - 110. - date_w).max(15.);
            line(
                &p,
                rect(r.left() + 63., r.top() + 7., w, 23.),
                name,
                13.5,
                true,
                WHITE,
            );
            line(
                &p,
                rect(r.left() + 63., r.top() + 30., w, 19.),
                string(&item["artist"]),
                12.,
                false,
                MUTED,
            );
            if date_w > 0. {
                text(
                    &p,
                    r.right_center() - vec2(52., 0.),
                    Align2::RIGHT_CENTER,
                    &date,
                    12.,
                    false,
                    MUTED,
                );
            }
            if open.clicked() {
                self.go("album", &key);
                break;
            }
            let hide = format!("{} · {name}", local("Скрыть", "Hide"));
            if tool(
                ui,
                center(r.right_center() - vec2(21., 0.), 30., 30.),
                id.with("hide"),
                "X",
                &hide,
                false,
            )
            .clicked()
            {
                close = Some(key);
            }
        }
        if let Some(id) = close {
            self.dismiss_release(Some(&id));
        }
        if seen.is_empty() {
            note(
                ui,
                local("Новых релизов пока нет.", "You're all caught up."),
            );
        }
        true
    }
}
