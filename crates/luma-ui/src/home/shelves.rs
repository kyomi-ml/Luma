use super::*;
use std::collections::HashMap;

/// Preserve the order of the most recent successful play of each song.
/// Repeat counts cover all history, but only the last 24 unique songs enter
/// the shelf. Equal counts keep recency order.
pub(super) fn history_indices(history: &[Value]) -> (Vec<usize>, Vec<usize>) {
    let mut counts = HashMap::<String, usize>::new();
    let mut recent = Vec::with_capacity(24);
    for (i, t) in history
        .iter()
        .enumerate()
        .filter(|(_, t)| t["failed"] != true && !t["id"].is_null())
    {
        let id = id_of(t);
        if id.is_empty() {
            continue;
        }
        if let Some(n) = counts.get_mut(&id) {
            *n += 1;
        } else if recent.len() < 24 {
            counts.insert(id, 1);
            recent.push(i);
        }
    }
    let count = |&i: &usize| counts.get(&id_of(&history[i])).copied().unwrap_or_default();
    let mut repeat: Vec<_> = recent.iter().copied().filter(|i| count(i) > 1).collect();
    repeat.sort_by_key(|i| std::cmp::Reverse(count(i)));
    (recent, repeat)
}

enum Positions {
    Direct(usize),
    Subset(Vec<usize>),
}
impl Positions {
    fn len(&self) -> usize {
        match self {
            Self::Direct(n) => *n,
            Self::Subset(v) => v.len(),
        }
    }
    fn item(&self, i: usize) -> Option<usize> {
        match self {
            Self::Direct(n) => (i < *n).then_some(i),
            Self::Subset(v) => v.get(i).copied(),
        }
    }
}

fn thumb(t: &Value, list: bool) -> Value {
    if list {
        let cover = if string(&t["cover"]).is_empty() {
            &t["tracks"][0]["cover"]
        } else {
            &t["cover"]
        };
        json!({"id":t["id"],"title":t["title"],"artist":format!("{} · {}",tr("Треков"),rows(&t["tracks"]).len()),"cover":cover})
    } else {
        json!({"id":t["albumId"],"title":t["album"],"artist":t["artist"],"cover":t["cover"]})
    }
}

impl Luma {
    fn history_shelf(&mut self, block: &str) -> Positions {
        let history = rows(&self.data["history"]);
        let key = json!([
            self.temp["historyRevision"],
            history.len(),
            history.first().map(|t| &t["at"])
        ]);
        if self.temp["homeHistory"]["key"] != key {
            let (recent, repeat) = history_indices(history);
            self.temp["homeHistory"] = json!({"key":key,"recent":recent,"repeat":repeat});
        }
        Positions::Subset(
            rows(&self.temp["homeHistory"][block])
                .iter()
                .filter_map(|n| n.as_u64().map(|n| n as usize))
                .collect(),
        )
    }

    fn home_positions(&mut self, block: &str) -> Positions {
        match block {
            "recent" | "repeat" => self.history_shelf(block),
            "albums" => {
                let mut ids = HashSet::new();
                let unique = rows(&self.remote["chart"])
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| {
                        let id = crate::key(&t["albumId"]);
                        (!id.is_empty() && id != "0" && ids.insert(id)).then_some(i)
                    })
                    .collect();
                Positions::Subset(unique)
            }
            "lists" | "files" => Positions::Direct(rows(&self.data[block]).len()),
            _ => Positions::Direct(0),
        }
    }

    fn shelf_item(&self, block: &str, slot: usize) -> Value {
        match block {
            "albums" => thumb(&self.remote["chart"][slot], false),
            "lists" => thumb(&self.data["lists"][slot], true),
            "files" => self.resolve(&self.data["files"][slot]),
            _ => self.resolve(&self.data["history"][slot]),
        }
    }

    pub(super) fn home_more(&mut self, block: &str) {
        match block {
            "files" => self.navigate("files"),
            "recent" => self.navigate("history"),
            "lists" => {
                self.temp["libraryTab"] = json!("lists");
                self.navigate("library");
            }
            _ => {}
        }
    }

    fn open_card(&mut self, block: &str, positions: &Positions, n: usize) {
        let Some(i) = positions.item(n) else { return };
        if matches!(block, "lists" | "albums") {
            let t = self.shelf_item(block, i);
            let id = id_of(&t);
            if !id.is_empty() {
                self.go(if block == "lists" { "list" } else { "album" }, &id);
            }
        } else {
            let queue = match positions {
                Positions::Direct(_) => self.data["files"].clone(),
                Positions::Subset(indices) => Value::Array(
                    indices
                        .iter()
                        .filter_map(|&j| self.data["history"].get(j).cloned())
                        .collect(),
                ),
            };
            if n < rows(&queue).len() {
                self.play_rows(queue, n, false);
            }
        }
    }

    fn horizontal_step(&mut self, ui: &mut Ui, area: Rect, block: &str) -> Option<bool> {
        let hovered = ui.rect_contains_pointer(area);
        if !self.nav.modal.is_empty() || !ui.is_enabled() {
            self.temp["homeSwipe"][block] = Value::Null;
            return None;
        }
        // On button-up egui has already discarded press_origin(). Remember
        // this shelf's press, leaving vertical movement to the page scroller.
        let (pressed, down, released, pos) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
            )
        });
        if pressed {
            self.temp["homeSwipe"][block] = pos
                .filter(|p| hovered && area.contains(*p))
                .map_or(Value::Null, |p| json!([p.x, p.y]));
        }
        if released || !down {
            let start = self.temp["homeSwipe"][block].take();
            if let (Some(x), Some(y), Some(end)) = (start[0].as_f64(), start[1].as_f64(), pos) {
                let motion = end - pos2(x as f32, y as f32);
                if released && motion.x.abs() > 42. && motion.x.abs() > motion.y.abs() * 1.25 {
                    return Some(motion.x < 0.);
                }
            }
        }
        if !hovered {
            return None;
        }
        let (delta, now) = ui.input(|i| (i.smooth_scroll_delta.x, i.time));
        if delta.abs() < 0.5 {
            return None;
        }
        let entry = &mut self.temp["homeWheel"][block];
        let last = entry["at"].as_f64().unwrap_or(-1.);
        let same = entry["right"] == (delta < 0.);
        if same && now - last < 0.24 {
            return None;
        }
        *entry = json!({"at":now,"right":delta<0.});
        Some(delta < 0.)
    }

    pub(super) fn home_shelf(&mut self, ui: &mut Ui, block: &str) -> bool {
        let Some((_, name)) = BLOCKS.iter().find(|(k, _)| *k == block) else {
            return false;
        };
        let indices = self.home_positions(block);
        let len = indices.len();
        if len == 0 {
            return false;
        }
        let w = ui.available_width();
        let count = (w / 163.).round().clamp(2., 10.) as usize;
        let d = (w - (count - 1) as f32 * 16.) / count as f32;
        let r = section(ui, d + 92.);
        if !ui.is_rect_visible(r) {
            return true;
        }
        let max = len.saturating_sub(count);
        let offset = (self.temp["shelves"][block].as_u64().unwrap_or(0) as usize).min(max);
        let p = ui.painter().clone();
        let header = rect(r.left(), r.top(), r.width(), 30.);
        let more = matches!(block, "lists" | "files" | "recent");
        let margin = if len > count { 68. } else { 0. };
        let edge = header.right() - margin;
        line(
            &p,
            rect(
                header.left(),
                header.top(),
                w - margin - if more { 66. } else { 0. },
                30.,
            ),
            tr(name),
            20.,
            true,
            WHITE,
        );
        if more {
            let all = rect(edge - 58., header.top(), 58., 29.);
            let title = format!("{} · {}", tr("Все"), tr(name));
            let open = hit(ui, all, Id::new(("all", block)), &title, Sense::click());
            text(
                &p,
                all.center() - vec2(6., 0.),
                Align2::CENTER_CENTER,
                tr("Все"),
                13.,
                false,
                MUTED,
            );
            icon(
                &p,
                "ChevronRight",
                all.right_center() - vec2(10., 0.),
                15.,
                MUTED,
            );
            if open.clicked() {
                self.home_more(block);
                return true;
            }
        }
        let mut step = None;
        if max > 0 {
            step = self.horizontal_step(ui, r.with_min_y(header.bottom()), block);
            for (i, next) in [false, true].into_iter().enumerate() {
                let arrow = center(
                    header.right_center() - vec2(48. - i as f32 * 33., 0.),
                    28.,
                    28.,
                );
                let enabled = if next { offset < max } else { offset > 0 };
                border(&p, arrow, 14., white(24));
                let symbol = if next { "ChevronRight" } else { "ChevronLeft" };
                if enabled {
                    let label = format!(
                        "{} · {}",
                        tr(if next { "Дальше" } else { "Назад" }),
                        tr(name)
                    );
                    if tool(
                        ui,
                        arrow,
                        Id::new((block, "shelf", i)),
                        symbol,
                        &label,
                        false,
                    )
                    .clicked()
                    {
                        step = Some(next);
                    }
                } else {
                    icon(&p, symbol, arrow.center(), 16., white(57));
                }
            }
        }
        let mut choose = None;
        for i in 0..count.min(len - offset) {
            let slot = offset + i;
            let Some(index) = indices.item(slot) else {
                continue;
            };
            let t = self.shelf_item(block, index);
            let x = r.left() + i as f32 * (d + 16.);
            let area = rect(x, r.top() + 42., d, d + 48.);
            let title = string(&t["title"]);
            let resp = hit(
                ui,
                area,
                Id::new(("item", block, slot)),
                title,
                Sense::click(),
            );
            let over = anim(ui.ctx(), resp.id.with("over"), resp.hovered(), 0.18);
            let image = rect(x, area.top() - over * 2., d, d);
            self.cover(&p, image, &t, 13.);
            if over > 0. && !matches!(block, "lists" | "albums") {
                p.circle_filled(
                    image.right_bottom() - vec2(24., 24.),
                    15.,
                    white((over * 233.) as u8),
                );
                icon(
                    &p,
                    "PlayFill",
                    image.right_bottom() - vec2(23., 24.),
                    15.,
                    black((over * 231.) as u8),
                );
            }
            line(
                &p,
                rect(x, area.top() + d + 6., d, 20.),
                title,
                13.5,
                true,
                WHITE,
            );
            line(
                &p,
                rect(x, area.top() + d + 25., d, 19.),
                string(&t["artist"]),
                13.,
                false,
                MUTED,
            );
            if resp.clicked() {
                choose = Some(slot);
            }
            if resp.secondary_clicked() {
                if block == "lists" {
                    self.playlist_editor_for(&id_of(&t));
                } else if block != "albums" {
                    self.temp["selected"] = if block == "files" {
                        self.data["files"][index].clone()
                    } else {
                        self.data["history"][index].clone()
                    };
                    self.modal("track");
                }
            }
        }
        if let Some(next) = step {
            let at = if next {
                (offset + count).min(max)
            } else {
                offset.saturating_sub(count)
            };
            if at != offset {
                self.temp["shelves"][block] = json!(at);
                ui.ctx().request_repaint();
            }
        } else if let Some(slot) = choose {
            self.open_card(block, &indices, slot);
        }
        true
    }
}
