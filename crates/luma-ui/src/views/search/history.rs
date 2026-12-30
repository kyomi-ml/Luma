//! One in-memory entry per navigation visit, like 3.4's useListView. Search
//! results, raw files, service credentials and private text never enter these
//! stacks. On a return visit the still-active search can be reused directly.
use super::*;

pub(crate) struct Route {
    page: String,
    target: String,
    prefs: String,
    file_tool: Option<crate::files::Page>,
    filter: String,
    tab: String,
    sort: String,
    search: Option<Search>,
    number: usize,
}

fn tab_field(page: &str) -> Option<&'static str> {
    match page {
        "search" => Some("catalogSearchTab"),
        "library" => Some("libraryTab"),
        "artist" | "localArtist" => Some("catalogSection"),
        _ => None,
    }
}
impl Route {
    fn forget_text(&mut self) {
        self.search = None;
        self.filter.clear();
    }
}

impl Luma {
    pub(crate) fn capture_route(&self) -> Route {
        let private = self.settings()["privateMode"] == true
            || self.nav.page == "search" && self.temp["queryLocal"] == true;
        let search = if self.nav.page == "search" && !private {
            self.search_state
                .full
                .as_ref()
                .filter(|s| !s.local && query::keep_history(&s.text))
                .cloned()
        } else {
            None
        };
        let filter = if !private
            && self.nav.filter.len() <= 1024
            && !self.nav.filter.is_empty()
            && !query::sensitive(&self.nav.filter)
        {
            self.nav.filter.clone()
        } else {
            String::new()
        };
        Route {
            page: self.nav.page.clone(),
            target: self.nav.target.clone(),
            prefs: self.nav.prefs.clone(),
            file_tool: self.file_route(),
            filter,
            tab: tab_field(&self.nav.page)
                .map(|k| string(&self.temp[k]).to_owned())
                .unwrap_or_default(),
            sort: string(&self.temp["catalogAlbumOrder"]).to_owned(),
            search,
            number: self.temp["searchPage"]
                .as_u64()
                .unwrap_or_default()
                .min(500) as usize,
        }
    }

    pub(crate) fn forget_search_routes(&mut self) {
        for entry in self.nav.previous.iter_mut().chain(&mut self.nav.future) {
            entry.forget_text();
        }
    }

    pub(crate) fn revisit_route(&mut self, entry: Route, direction: f32) {
        self.nav.page = entry.page;
        self.nav.target = entry.target;
        if self.nav.page == "settings" {
            self.nav.prefs = entry.prefs;
        }
        self.arrive(direction);
        if let Some(page) = entry.file_tool {
            self.file_page(page);
        }
        let private = self.settings()["privateMode"] == true;
        if self.nav.page == "search" {
            let owner = key(&self.remote["account"]["uid"]);
            if self.search_state.route == self.nav.target
                && let Some(active) = self.search_state.full.as_ref()
                && active.owner == owner
                && (!private || active.local)
            {
                self.nav.query = active.text.clone();
            } else if let Some(search) = entry.search.filter(|s| {
                !s.local && !private && s.owner == owner && query::keep_history(&s.text)
            }) {
                self.submit_search(search, entry.number);
            } else {
                // A private or previous-profile query can only be viewed in its
                // original active session. Never replay it as an online search.
                self.reset_results();
                self.search_state.pending = None;
                self.search_state.full = None;
                self.nav.query.clear();
                self.nav.page = "browse".into();
                self.nav.target.clear();
                self.nav.search_focus = true;
                return;
            }
        }
        if !private {
            self.nav.filter = entry.filter;
        }
        if let Some(field) = tab_field(&self.nav.page)
            && !entry.tab.is_empty()
        {
            self.temp[field] = Value::String(entry.tab);
        }
        if self.nav.page == "library" && !entry.sort.is_empty() {
            self.temp["catalogAlbumOrder"] = Value::String(entry.sort);
        }
    }
}
