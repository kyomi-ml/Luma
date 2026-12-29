//! The suggestions popover and the submitted search have separate lifetimes.
//! Enter can claim an in-flight provider read, but credentials and device-only
//! queries must never cross that boundary.
use crate::{
    Luma,
    discover::{pill, say},
    id_of, key,
    kit::*,
    rows, string,
};
use eframe::egui::*;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::{Duration, Instant};
mod history;
mod local;
mod palette;
mod query;
mod rank;
#[cfg(test)]
mod tests;

pub(crate) use history::Route;

pub(crate) fn safe_catalog_query(term: &str) -> bool {
    !term.trim().is_empty() && term.encode_utf16().count() <= 250 && !query::sensitive(term)
}

#[derive(Default)]
pub(crate) struct State {
    full: Option<Search>,
    sqlite: Option<u64>,
    scan: Option<local::Scan>,
    merge: Option<local::Merge>,
    suggestions: local::Suggestions,
    preview: Option<Preview>,
    pending: Option<Pending>,
    menu: palette::Menu,
    edited: bool,
    private: bool,
    revision: u64,
    generation: u64,
    route: String,
    base_page: usize,
    catalog_ended: bool,
    extras_requested: bool,
}
#[derive(Clone, PartialEq, Eq)]
struct Search {
    text: String,
    owner: String,
    local: bool,
}
struct Pending {
    request: u64,
    search: Search,
    page: usize,
    submitted: bool,
}
struct Preview {
    search: Search,
    expires: Instant,
    data: Value,
}

fn merge_page(data: &mut Value, mut reply: Value) -> usize {
    let mut added = 0;
    for field in ["tracks", "albums", "artists", "playlists", "episodes"] {
        if !data[field].is_array() {
            data[field] = json!([]);
        }
        let Some(items) = data[field].as_array_mut() else {
            continue;
        };
        let identity = |row: &Value| {
            if field == "playlists" {
                format!("{}:{}", key(&row["uid"]), id_of(row))
            } else {
                id_of(row)
            }
        };
        let mut keys: HashSet<_> = items.iter().map(identity).collect();
        if let Value::Array(page) = reply[field].take() {
            for row in page {
                if !id_of(&row).is_empty() && keys.insert(identity(&row)) {
                    items.push(row);
                    added += 1;
                }
            }
        }
    }
    added
}

impl Luma {
    fn search_for(&self, text: &str) -> Search {
        Search {
            text: text.to_owned(),
            owner: key(&self.remote["account"]["uid"]),
            local: self.settings()["privateMode"] == true
                || self.temp["privateSearch"] == text
                || self
                    .search_state
                    .full
                    .as_ref()
                    .is_some_and(|s| s.local && s.text == text),
        }
    }

    fn keep_recent(&mut self, text: &str, remove: bool) {
        if self.settings()["privateMode"] != true && (remove || !self.search_for(text).local) {
            self.put(
                "searchHistory",
                query::history(&self.data["searchHistory"], text, remove),
            );
        }
    }

    fn online_lookup(&mut self, search: Search, page: usize, submitted: bool) {
        if search.local
            || self.settings()["privateMode"] == true
            || query::sensitive(&search.text)
            || page > 500
        {
            return;
        }
        if let Some(pending) = self.search_state.pending.as_mut() {
            if pending.search == search && pending.page == page {
                pending.submitted |= submitted;
                return;
            }
            if !submitted {
                // At most one speculative provider call at a time.
                self.search_state.suggestions.due =
                    Some(Instant::now() + Duration::from_millis(150));
                crate::motion::repaint_in(&self.context, Duration::from_millis(150));
                return;
            }
        }
        let request = self.channel.next + 1;
        let args = json!([search.text, page]);
        self.search_state.pending = Some(Pending {
            request,
            search,
            page,
            submitted,
        });
        if submitted {
            self.temp["catalogBusy"] = json!(true);
        }
        self.call("search", args, move |app, result| {
            if !app
                .search_state
                .pending
                .as_ref()
                .is_some_and(|p| p.request == request)
            {
                return;
            }
            let Some(pending) = app.search_state.pending.take() else {
                return;
            };
            let Pending {
                search,
                page,
                submitted,
                ..
            } = pending;
            if submitted {
                app.temp["catalogBusy"] = json!(false);
            }
            if app.settings()["privateMode"] == true
                || search.owner != key(&app.remote["account"]["uid"])
            {
                return;
            }
            let result = result.and_then(|data| {
                if data.is_object()
                    && ["tracks", "albums", "artists", "playlists", "episodes"]
                        .iter()
                        .any(|key| data[*key].is_array())
                {
                    Ok(data)
                } else {
                    Err(say(
                        "Каталог вернул неполные данные.",
                        "Incomplete catalog response.",
                    )
                    .to_owned())
                }
            });
            if submitted {
                if app.search_state.full.as_ref() != Some(&search) {
                    return;
                }
                match result {
                    Ok(data) => app.accept_page(page, data),
                    Err(message) => app.temp["searchError"] = Value::String(message),
                }
            } else if app.temp["quick"] == true
                && app.nav.query.trim() == search.text
                && !app.search_for(&search.text).local
                && let Ok(data) = result
            {
                app.search_state.preview = Some(Preview {
                    search,
                    expires: Instant::now() + Duration::from_secs(3),
                    data,
                });
                app.search_state.menu.invalidate();
            }
        });
    }

    fn accept_page(&mut self, page: usize, data: Value) {
        if page == 0 {
            self.remote["search"] = json!({});
        }
        let added = merge_page(&mut self.remote["search"], data);
        self.search_state.catalog_ended = added == 0 || page >= 500;
        self.temp["catalogBusy"] = json!(false);
        self.temp["searchPage"] = json!(page);
        self.temp["searchError"] = Value::Null;
        self.rebuild_matches();
    }

    pub(crate) fn run_search(&mut self) {
        self.nav.requested = None;
        self.lookup(true);
    }

    pub(super) fn lookup(&mut self, submit: bool) {
        self.nav.requested = None;
        let raw = self.nav.query.clone();
        let text = raw.trim();
        if !submit {
            if self.temp["quick"] != true || text.starts_with('>') || !query::keep_history(&raw) {
                return;
            }
            let search = self.search_for(text);
            let online = !search.local
                && !search.owner.is_empty()
                && self.remote["account"]["offline"] != true
                && self.search_state.edited
                && text.encode_utf16().count() >= 3;
            self.search_state.suggestions = local::Suggestions::start(self, text, online);
            self.search_state.menu.invalidate();
            self.context.request_repaint();
            return;
        }
        if text.is_empty() {
            self.quick_changed();
            self.nav.requested = None;
            if self.nav.page == "search" {
                self.reset_results();
                self.search_state.full = None;
            }
            return;
        }
        if text.starts_with('>') {
            return;
        }
        self.dismiss_quick(false);
        if let Some(target) = query::destination(text) {
            self.nav.query.clear();
            match target {
                query::Destination::Item(page, id) => self.go(page, &id),
                query::Destination::Transfer { service, link } => {
                    self.transfer = Default::default();
                    self.temp["transferListId"] = Value::Null;
                    self.temp["transferMode"] = Value::Null;
                    self.temp["transferService"] = json!(service);
                    self.temp["transferLink"] = json!(link);
                    self.navigate("transfer");
                }
            }
            return;
        }
        if query::sensitive(&raw) {
            self.nav.query.clear();
            self.notice(say(
                "Нужна публичная ссылка на музыку. Личные адреса в поиск не отправляются.",
                "Use a public music link. Private addresses are never sent to search.",
            ));
            return;
        }
        if text.encode_utf16().count() > 250 {
            self.notice(say(
                "Сократите запрос до 250 символов.",
                "Use up to 250 characters.",
            ));
            return;
        }
        let search = self.search_for(text);
        if !search.local {
            self.keep_recent(text, false);
        }
        let target = self.search_state.generation.wrapping_add(1).to_string();
        self.go("search", &target);
        self.submit_search(search, 0);
    }

    fn submit_search(&mut self, search: Search, number: usize) {
        let text = search.text.as_str();
        self.reset_results();
        self.nav.filter.clear();
        self.nav.query = text.to_owned();
        self.temp["queryText"] = json!(text);
        self.search_state.generation = self.search_state.generation.wrapping_add(1);
        self.temp["queryId"] = json!(self.search_state.generation);
        self.temp["queryLocal"] = json!(search.local);
        self.temp["privateSearch"] = if search.local {
            json!(text)
        } else {
            Value::Null
        };
        self.temp["catalogSearchTab"] = json!("tracks");
        self.temp["catalogBusy"] = json!(!search.local);
        self.search_state.full = Some(search.clone());
        self.search_state.route = self.nav.target.clone();
        self.search_state.base_page = number;
        self.search_state.revision = self.temp["catalogRevision"].as_u64().unwrap_or_default();
        self.search_state.catalog_ended = false;
        self.search_state.private = self.settings()["privateMode"] == true;
        self.local_lookup_start();
        let preview = self.search_state.preview.take();
        if !search.local {
            if number == 0
                && let Some(preview) =
                    preview.filter(|p| p.search == search && Instant::now() < p.expires)
            {
                self.accept_page(0, preview.data);
            } else {
                self.online_lookup(search, number, true);
            }
        } else {
            self.search_state.pending = None;
        }
    }

    fn reset_results(&mut self) {
        self.local_cancel();
        self.temp["queryId"] = Value::Null;
        self.temp["queryText"] = Value::Null;
        self.temp["searchPage"] = json!(0);
        self.temp["searchResults"] = json!([]);
        self.temp["searchCopies"] = Value::Null;
        self.search_state.extras_requested = false;
        self.temp["searchExtras"] = Value::Null;
        self.temp["searchError"] = Value::Null;
        self.temp["filterKey"] = Value::Null;
        self.temp["catalogBusy"] = json!(false);
        self.remote["search"] = Value::Null;
        self.remote["local"] = Value::Null;
    }
    // Supplemental records already exist in memory. A blocking worker scans
    // the local index and returns only matching IDs, leaving live metadata first.
    fn search_version_index(&mut self) {
        if self.search_state.extras_requested
            || self.settings()["privateMode"] == true
            || self.nav.page != "search"
            || !["tracks", "albums"].iter().any(|k| {
                self.remote["versions"][*k]
                    .as_object()
                    .is_some_and(|m| !m.is_empty())
            })
        {
            return;
        }
        let Some(active) = self.search_state.full.as_ref().filter(|s| !s.local) else {
            return;
        };
        self.search_state.extras_requested = true;
        let serial = self.search_state.generation;
        self.call(
            "versionMatches",
            json!([active.text]),
            move |app, response| {
                if app.search_state.generation != serial
                    || app.settings()["privateMode"] == true
                    || !app.search_state.extras_requested
                    || app.search_state.full.as_ref().is_none_or(|s| s.local)
                {
                    return;
                }
                if let Ok(result) = response
                    && result["tracks"].is_array()
                    && result["albums"].is_array()
                {
                    app.temp["searchExtras"] = result;
                    app.rebuild_matches();
                }
            },
        );
    }
    pub fn search_more(&mut self) {
        let Some(search) = self.search_state.full.clone() else {
            return;
        };
        if self.temp["catalogBusy"] == true
            || self.search_state.catalog_ended
            || search.local
            || self.search_for(&search.text) != search
        {
            return;
        }
        let next = if self.remote["search"].is_object() {
            self.temp["searchPage"].as_u64().unwrap_or_default() as usize + 1
        } else {
            self.search_state.base_page
        };
        self.temp["searchError"] = Value::Null;
        self.online_lookup(search, next, true);
    }
    pub(crate) fn search_in_progress(&self) -> bool {
        self.temp["localBusy"] == true
            || self.temp["catalogBusy"] == true
            || self.search_state.merge.is_some()
    }
    pub(crate) fn search_controls(&mut self, ui: &mut Ui) {
        if self.search_state.base_page > 0
            && self.temp["queryLocal"] != true
            && self.temp["catalogBusy"] != true
            && let Some(search) = self.search_state.full.clone()
            && self.search_for(&search.text) == search
            && pill(
                ui,
                "ChevronLeft",
                say("К первым результатам", "First results"),
                false,
            )
        {
            self.submit_search(search, 0);
        }
        if let Some(reason) = self.temp["localSearchError"].as_str() {
            message(ui, reason);
        }
        if let Some(reason) = self.temp["searchError"].as_str() {
            message(ui, reason);
            if pill(ui, "RefreshCw", say("Повторить", "Retry"), false) {
                self.search_more();
            }
        } else if self.temp["queryLocal"] != true
            && !self.search_state.catalog_ended
            && self.temp["catalogBusy"] != true
            && self.search_state.full.is_some()
            && pill(ui, "ChevronRight", say("Дальше", "More results"), false)
        {
            self.search_more();
        }
        if self.temp["localBusy"] == true || self.search_state.merge.is_some() {
            ui.spinner();
        }
        if self.temp["queryLocal"] == true
            && rows(&self.temp["searchResults"]).is_empty()
            && self.temp["localBusy"] != true
            && self.search_state.merge.is_none()
            && let Some(other) = rank::other_layout(string(&self.temp["queryText"]))
            && pill(
                ui,
                "Search",
                &format!("{} «{other}»", say("Искать", "Search")),
                false,
            )
        {
            self.temp["privateSearch"] = json!(other);
            self.nav.query = other;
            self.run_search();
        }
    }
    pub(crate) fn search_tick(&mut self) {
        let private = self.settings()["privateMode"] == true;
        if self.search_state.private != private {
            self.search_state.private = private;
            self.search_state.pending = None;
            self.search_state.preview = None;
            self.search_state.suggestions = Default::default();
            self.search_state.menu.invalidate();
            self.temp["catalogBusy"] = json!(false);
            if private {
                self.forget_search_routes();
                self.search_state.full = None;
                self.reset_results();
                self.temp["queryLocal"] = json!(true);
            }
        }
        self.search_version_index();
        if self.search_state.full.is_some()
            && self.nav.page == "search"
            && self.temp["catalogRevision"].as_u64().unwrap_or_default()
                != self.search_state.revision
        {
            self.search_state.revision = self.temp["catalogRevision"].as_u64().unwrap_or_default();
            self.temp["searchResults"] = json!([]);
            self.remote["local"] = Value::Null;
            self.local_lookup_start();
        } else {
            self.advance_search_local();
        }
        if self.temp["quick"] == true {
            let mut work = std::mem::take(&mut self.search_state.suggestions);
            let before = (
                work.files.hits.clone(),
                work.lists.hits.clone(),
                work.renamed.hits.clone(),
            );
            work.advance(self);
            if before.0 != work.files.hits
                || before.1 != work.lists.hits
                || before.2 != work.renamed.hits
            {
                self.search_state.menu.invalidate();
            }
            let due = work.due;
            let name = work.title.clone();
            self.search_state.suggestions = work;
            if let Some(due) = due {
                let now = Instant::now();
                if due > now {
                    crate::motion::repaint_in(&self.context, due - now);
                } else {
                    self.search_state.suggestions.due = None;
                    if self.nav.query.trim() == name && self.search_state.edited && !private {
                        self.online_lookup(self.search_for(&name), 0, false);
                    }
                }
            }
        }
    }
    pub(crate) fn quick_changed(&mut self) {
        self.search_state.edited = true;
        self.search_state.menu.reset();
        self.search_state.suggestions = Default::default();
        self.search_state.preview = None;
        self.context.request_repaint();
    }
}
