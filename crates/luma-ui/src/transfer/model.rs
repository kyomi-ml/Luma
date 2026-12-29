use super::*;

pub(super) const PAGE: usize = 25;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum View {
    #[default]
    Source,
    Export,
    Review,
    Edit,
    Consent,
    Unmatched,
    Confirm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Input {
    #[default]
    File,
    Paste,
    Link,
    Local,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Format {
    #[default]
    M3u8,
    M3u,
    Xspf,
    Json,
    Csv,
}
impl Format {
    pub fn id(self) -> &'static str {
        match self {
            Self::M3u8 => "m3u8",
            Self::M3u => "m3u",
            Self::Xspf => "xspf",
            Self::Json => "playlist-json",
            Self::Csv => "playlist-csv",
        }
    }
    pub fn portable(self) -> bool {
        matches!(self, Self::Json | Self::Csv)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Picker,
    Read,
    Match,
    Search,
    Lookup,
    Link,
    Preview,
    Check,
    Write,
    Save,
}
impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Self::Picker => local(
                "Выберите файл в системном окне",
                "Select a file in the system dialog",
            ),
            Self::Read => local("Читаем список…", "Reading playlist…"),
            Self::Match => local("Сопоставляем с медиатекой…", "Matching your library…"),
            Self::Search => local("Ищем в медиатеке…", "Searching your library…"),
            Self::Lookup => local("Ищем в Яндекс Музыке…", "Searching Yandex Music…"),
            Self::Link => local(
                "Получаем плейлист из Яндекс Музыки…",
                "Fetching the playlist from Yandex Music…",
            ),
            Self::Preview => local("Готовим документ…", "Preparing document…"),
            Self::Check => local("Проверяем плейлист…", "Checking playlist…"),
            Self::Write => local("Сохраняем плейлист…", "Saving playlist…"),
            Self::Save => local("Сохраняем файл…", "Saving file…"),
        }
    }
    pub fn cancellable(self) -> bool {
        !matches!(self, Self::Write | Self::Save | Self::Picker)
    }
}

#[derive(Default)]
pub(super) struct Draft {
    pub input: Input,
    pub text: String,
    pub link: String,
    pub service: usize,
    pub hint: Value,
    pub supported: Value,
}

#[derive(Default)]
pub(super) struct Export {
    pub selected: String,
    pub slot: usize,
    pub format: Format,
    pub report: Value,
    pub snapshot: Option<super::export::Snapshot>,
    pub work: Option<super::export::Prep>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(super) enum Filter {
    #[default]
    All,
    Pending,
    Ready,
    Review,
    Missing,
    Skip,
}

impl Filter {
    pub fn name(self) -> &'static str {
        match self {
            Self::All => local("Все", "All"),
            Self::Pending => local("Осталось", "Pending"),
            Self::Ready => local("Готово", "Ready"),
            Self::Review => local("Проверить", "Review"),
            Self::Missing => local("Не найдены", "Missing"),
            Self::Skip => local("Пропущены", "Skipped"),
        }
    }
    pub fn status(entry: &Value) -> Self {
        if entry["excluded"] == true {
            Self::Skip
        } else if !entry["track"].is_null() {
            Self::Ready
        } else if rows(&entry["candidates"]).is_empty() {
            Self::Missing
        } else {
            Self::Review
        }
    }
    pub fn accepts(self, entry: &Value) -> bool {
        self == Self::All
            || (self == Self::Pending && entry["saved"] != true && entry["excluded"] != true)
            || self == Self::status(entry)
    }
}

#[derive(Default)]
pub(super) struct Review {
    pub title: String,
    pub source_key: String,
    pub progress: Value,
    pub target_guard: Option<std::sync::Weak<Value>>,
    pub entries: Vec<Value>,
    pub archive: Value,
    pub playlists: Vec<Value>,
    pub playlist: usize,
    pub number: String,
    pub skipped: usize,
    pub locators: Vec<Locator>,
    pub fetched: Vec<Value>,
    pub filter: Filter,
    pub page: usize,
    pub visible: Vec<usize>,
    pub counts: [usize; 6],
    pub source_local: bool,
    pub attempt: u64,
    pub can_query: bool,
}

fn list(value: &mut Value) -> Vec<Value> {
    match value.take() {
        Value::Array(items) => items,
        _ => Vec::new(),
    }
}
impl Review {
    pub fn from_result(mut out: Value, source: Value, locators: Vec<Locator>) -> Self {
        let progress = out["progress"].take();
        let mut title = string(&out["title"]);
        if title.is_empty() || (source.is_string() && title == "playlist") {
            title = local("Новый плейлист", "New playlist")
        }
        let slots = string(&progress["slots"]);
        if !slots.is_empty() {
            title = string(&progress["list"]["title"])
        }
        let filter = if slots.contains('?') {
            Filter::Pending
        } else {
            Filter::All
        };
        let title = title.chars().take(150).collect();
        let playlist = out["playlistIndex"].as_u64().unwrap_or_default() as usize;
        let playlists = list(&mut out["playlists"]);
        let mut review = Self {
            title,
            progress,
            locators,
            filter,
            playlist,
            number: (playlist + 1).to_string(),
            skipped: out["skipped"].as_u64().unwrap_or_default() as usize,
            archive: if playlists.len() > 1 {
                source
            } else {
                Value::Null
            },
            playlists,
            source_key: string(&out["sourceKey"]).into(),
            source_local: out["local"] == true,
            entries: list(&mut out["entries"]),
            ..Self::default()
        };
        if review.source_local {
            // The local path join above produces only resolved, unsaved
            // rows. Avoid another walk through 50,000 JSON objects.
            let n = review.entries.len();
            review.counts[Filter::Ready as usize] = n;
            review.counts[Filter::Pending as usize] = n;
            review.counts[Filter::All as usize] = n;
            review.visible = (0..n).collect();
        } else {
            review.recount();
        }
        review
    }
    pub fn count(&self, filter: Filter) -> usize {
        self.counts[filter as usize]
    }
    pub fn saved(&self) -> usize {
        if self.progress["slots"].is_string() {
            rows(&self.progress["list"]["tracks"]).len()
        } else {
            0
        }
    }
    pub fn recount(&mut self) {
        self.counts = [0; 6];
        self.visible.clear();
        self.can_query = false;
        self.counts[0] = self.entries.len();
        for (i, e) in self.entries.iter().enumerate() {
            let status = Filter::status(e);
            self.counts[status as usize] += 1;
            if e["saved"] != true && e["excluded"] != true {
                self.counts[Filter::Pending as usize] += 1
            }
            if status == Filter::Missing && !string(&e["row"]["query"]).is_empty() {
                self.can_query = true
            }
            if self.filter.accepts(e) {
                self.visible.push(i)
            }
        }
        self.page = self.page.min(self.visible.len().saturating_sub(1) / PAGE);
    }
    pub fn select(&mut self, filter: Filter) {
        self.filter = filter;
        self.page = 0;
        self.recount()
    }
    #[cfg(test)]
    pub fn slots(&self) -> String {
        self.entries
            .iter()
            .map(|e| match Filter::status(e) {
                Filter::Skip => '-',
                Filter::Ready => '+',
                _ => '?',
            })
            .collect()
    }
    pub fn item<'a>(&'a self, app: &'a Luma, track: &'a Value) -> Option<&'a Value> {
        if track.is_object() {
            Some(track)
        } else {
            let i = (track.as_u64()? as usize).checked_sub(1)?;
            if i >= self.locators.len() {
                self.fetched.get(i - self.locators.len())
            } else {
                self.locators.get(i)?.current(app)
            }
        }
    }
    pub fn pending(&self, missing_only: bool) -> Value {
        Value::Array(
            self.entries
                .iter()
                .map(|entry| {
                    let status = Filter::status(entry);
                    if status == Filter::Ready
                        || status == Filter::Skip
                        || (missing_only && status != Filter::Missing)
                    {
                        // Keep numeric positions so the displayed and resolved row numbers agree.
                        return if missing_only {
                            Value::Null
                        } else {
                            json!({"excluded":true})
                        };
                    }
                    json!({"row":{"query":entry["row"]["query"]},"attempt":entry["attempt"]})
                })
                .collect(),
        )
    }
}

#[derive(Default)]
pub(super) struct Editor {
    pub index: usize,
    pub query: String,
    pub results: Vec<Value>,
    pub remote: bool,
}

#[derive(Default)]
pub(super) struct Batch {
    pub manual: bool,
    pub groups: Vec<Value>,
    pub next: usize,
    pub failed: usize,
    pub matched: usize,
    pub at: Option<Instant>,
    pub account: String,
}
impl Batch {
    pub fn running(&self) -> bool {
        self.at.is_some()
    }
}

#[derive(Default)]
pub(crate) struct Transfer {
    pub(super) initialized: bool,
    pub(super) view: View,
    pub(super) draft: Draft,
    pub(super) export: Export,
    pub(super) review: Review,
    pub(super) editor: Editor,
    pub(super) batch: Batch,
    pub(super) request: Option<(u64, Phase)>,
    pub(super) build: Option<Build>,
    pub(super) commit: Option<super::save::Commit>,
    pub(super) confirm: Value,
    pub(super) unmatched: String,
    pub(super) status: String,
    pub(super) error: String,
    pub(super) focus: bool,
    pub(super) last_query: Option<Instant>,
}

impl Transfer {
    pub(super) fn show(&mut self, view: View) {
        self.view = view;
        self.error.clear();
        self.status.clear();
        self.focus = true;
    }
    pub(super) fn busy(&self) -> Option<Phase> {
        self.request
            .map(|(_, phase)| phase)
            .or_else(|| self.build.as_ref().map(Build::phase))
            .or_else(|| self.commit.is_some().then_some(Phase::Check))
            .or_else(|| self.export.work.is_some().then_some(Phase::Preview))
            .or_else(|| self.batch.running().then_some(Phase::Lookup))
    }
    pub fn back(&mut self) {
        if self.busy().is_some() {
            return;
        }
        let view = match self.view {
            View::Consent => {
                let manual = self.batch.manual;
                self.batch = Batch::default();
                if manual { View::Edit } else { View::Review }
            }
            View::Unmatched => {
                self.unmatched.clear();
                View::Review
            }
            View::Confirm => {
                self.confirm = Value::Null;
                View::Review
            }
            View::Edit => {
                self.editor = Editor::default();
                View::Review
            }
            View::Review => {
                self.review = Review::default();
                View::Source
            }
            View::Source | View::Export => return,
        };
        self.show(view)
    }
}
