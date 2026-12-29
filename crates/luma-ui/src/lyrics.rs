//! Profile-local text and timing. A recording key identifies each source, and
//! imported text, annotations and drafts stay outside the provider cache.
use crate::{Luma, id_of, kit::*, num, rows, string};
use eframe::egui::*;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, mpsc};
use std::time::Duration;

mod editing;
mod editor;
mod sheet;
#[cfg(test)]
mod tests;
mod timing;
mod workspace;
use editor::Editor;
use timing::{Document, MAX_BYTES, Problem};

fn say<'a>(ru: &'a str, en: &'a str) -> &'a str {
    if english() { en } else { ru }
}
fn heading(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label).font(font(14., true)).color(WHITE));
}
fn button(ui: &mut Ui, symbol: &str, label: &str, primary: bool) -> bool {
    let w = (width(ui.painter(), tr(label), 13., true) + if symbol.is_empty() { 25. } else { 46. })
        .min(ui.max_rect().width())
        .max(32.);
    let (r, out) = ui.allocate_exact_size(vec2(w, 33.), Sense::hover());
    btn(
        ui,
        r,
        out.id.with(("lyrics", symbol, label)),
        symbol,
        label,
        primary,
    )
    .clicked()
}
fn tool_button(ui: &mut Ui, symbol: &str, label: &str, selected: bool) -> bool {
    let (r, out) = ui.allocate_exact_size(vec2(32., 32.), Sense::hover());
    tool(
        ui,
        r,
        out.id.with(("lyrics-tool", symbol)),
        symbol,
        label,
        selected,
    )
    .clicked()
}

fn revision(s: &str) -> String {
    // Deliberately mirrors the old non-security recording-key algorithm.
    // The unhashed source locator never goes into the persistent key.
    fn base36(mut n: u32) -> String {
        let mut out = Vec::new();
        loop {
            out.push(char::from_digit(n % 36, 36).unwrap_or('0'));
            n /= 36;
            if n == 0 {
                break;
            }
        }
        out.into_iter().rev().collect()
    }
    let (mut a, mut b) = (0x811c9dc5u32, 5381u32);
    for c in s.chars() {
        a = (a ^ u32::from(c)).wrapping_mul(16_777_619);
        b = b.wrapping_mul(33) ^ u32::from(c);
    }
    format!("{}-{}", base36(a), base36(b))
}
fn recording_key(t: &Value) -> String {
    let id = id_of(t);
    if id.is_empty() {
        return String::new();
    }
    let (source, version) = if let Some(file) = t["file"].as_str().filter(|v| !v.is_empty()) {
        (
            "file",
            t["digest"]
                .as_str()
                .filter(|v| !v.is_empty())
                .unwrap_or(file),
        )
    } else if let Some(audio) = t["audio"].as_str().filter(|v| !v.is_empty()) {
        (
            "original",
            audio.split(['?', '#']).next().unwrap_or_default(),
        )
    } else {
        ("catalog", "")
    };
    format!("{source}:{}:{}", revision(&id), revision(version))
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Source {
    #[default]
    Embedded,
    Imported,
    Personal,
    Original,
    Catalog,
}
impl Source {
    fn id(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::Imported => "imported",
            Self::Personal => "personal",
            Self::Original => "original",
            Self::Catalog => "catalog",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Embedded => say("В файле", "Embedded"),
            Self::Imported => say("Из LRC", "Imported LRC"),
            Self::Personal => say("Моя разметка", "My timing"),
            Self::Original => say("Для оригинала", "Original recording"),
            Self::Catalog => say("Яндекс Музыка", "Yandex Music"),
        }
    }
    fn remote(self) -> bool {
        matches!(self, Self::Catalog | Self::Original)
    }
    fn personal(self) -> bool {
        matches!(self, Self::Personal | Self::Imported)
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Phase {
    #[default]
    Idle,
    Loading,
    Ready,
    Missing,
    Forgotten,
    Offline,
    Private,
}

#[derive(Default)]
struct Current {
    key: String,
    cache_key: String,
    source: Source,
    sources: Vec<Source>,
    correction: i64,
    file_revision: Value,
    serial: u64,
    private: bool,
    duration: f64,
    phase: Phase,
    text: Arc<str>,
    display: Parsed,
}

struct Parse {
    text: Arc<str>,
    duration: f64,
    shift: i64,
    scale: f64,
}
impl Parse {
    fn run(&self) -> Document {
        Document::parse(&self.text, self.duration, self.shift, self.scale)
    }
}

/// Large pasted files never block input. A pending parse may finish, but only
/// the latest request may update the view. Keep at most one waiting parse.
#[derive(Default)]
struct Parsed {
    doc: Arc<Document>,
    receiver: Option<mpsc::Receiver<Document>>,
    next: Option<Parse>,
    discard: bool,
}
impl Parsed {
    fn request(&mut self, ctx: &Context, job: Parse) {
        if self.receiver.is_some() {
            self.next = Some(job);
            self.discard = true;
            return;
        }
        self.discard = false;
        if job.text.len() < 12 * 1024 {
            self.doc = Arc::new(job.run());
            return;
        }
        self.doc = Arc::default();
        let (send, recv) = mpsc::sync_channel(1);
        let context = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("luma-lrc".into())
            .spawn(move || {
                if send.send(job.run()).is_ok() {
                    context.request_repaint();
                }
            });
        if spawned.is_ok() {
            self.receiver = Some(recv);
        } else {
            self.doc = Arc::new(Document::limit());
        }
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(rx) = &self.receiver else { return };
        let result = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Disconnected) => Document::limit(),
            Err(mpsc::TryRecvError::Empty) => return,
        };
        self.receiver = None;
        if !self.discard {
            self.doc = Arc::new(result);
        }
        if let Some(job) = self.next.take() {
            self.request(ctx, job);
        }
    }
    fn busy(&self) -> bool {
        self.receiver.is_some()
    }
}

#[derive(Default)]
struct Imported {
    text: Arc<str>,
    preview: Parsed,
}

#[derive(Default)]
pub(crate) struct Library {
    current: Current,
    cache: VecDeque<(String, Option<Arc<str>>)>,
    ticket: u64,
    overlay: bool,
    slow_preview: bool,
    editor: Option<Editor>,
    pending: Option<Imported>,
    chapters: Option<Vec<timing::Chapter>>,
}
impl Library {
    fn remember(&mut self, key: &str, text: Option<Arc<str>>) {
        self.cache.retain(|(k, _)| k != key);
        self.cache.push_front((key.to_owned(), text));
        let mut bytes = 0;
        self.cache.truncate(32);
        self.cache.retain(|(_, s)| {
            bytes += s.as_ref().map_or(0, |t| t.len());
            bytes <= 4 * MAX_BYTES
        });
    }
}
fn local_text(text: &str) -> &str {
    let prefix = text
        .trim_start()
        .chars()
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase();
    if prefix.starts_with("https://") || prefix.starts_with("http://") || text.len() > MAX_BYTES {
        ""
    } else {
        text
    }
}
fn valid_catalog_id(t: &Value) -> bool {
    t.as_str().is_some_and(|id| {
        !id.is_empty()
            && id.len() <= 18
            && !id.starts_with('0')
            && id.bytes().all(|c| c.is_ascii_digit())
    })
}
impl Luma {
    fn lyric_private(&self) -> bool {
        self.settings()["privateMode"] == true || self.player.private
    }
    fn lyric_external(&self) -> bool {
        !self.lyric_private()
            && (self.settings()["smoothLyrics"] == true
                || self.settings()["discordLyrics"] == true && self.settings()["discord"] == true
                || self.settings()["widgetLyrics"] == true && self.settings()["widgetNow"] == true)
    }
    fn lyric_wanted(&self) -> bool {
        self.nav.drawer == "lyrics"
            || self.nav.stage
            || self.library_lyrics.overlay
            || self.lyric_external()
    }
    fn lyric_record(&self) -> &Value {
        &self.data["lyricEdits"][&self.library_lyrics.current.key]
    }
    fn lyric_timeline(&self) -> &Value {
        &self.data["trackNotes"][&self.library_lyrics.current.key]
    }
    fn lyric_patch(&mut self, field: &str, patch: Value) {
        let key = &self.library_lyrics.current.key;
        if key.is_empty() {
            return;
        }
        let Some(changes) = patch.as_object() else {
            return;
        };
        if !self.data[field].is_object() {
            self.data[field] = json!({});
        }
        let record = &mut self.data[field][key];
        if !record.is_object() {
            *record = json!({});
        }
        if let Some(entries) = record.as_object_mut() {
            for (name, value) in changes {
                if value.is_null() {
                    entries.remove(name);
                } else {
                    entries.insert(name.clone(), value.clone());
                }
            }
            if entries.is_empty()
                && let Some(map) = self.data[field].as_object_mut()
            {
                map.remove(key);
            }
        }
        if field == "trackNotes" && changes.contains_key("chapters") {
            self.library_lyrics.chapters = None;
        }
        self.changed(field);
    }
    fn lyric_edit(&mut self, patch: Value) {
        self.lyric_patch("lyricEdits", patch);
    }
    fn lyric_duration(&self) -> f64 {
        if self.player.duration > 0. {
            self.player.duration
        } else {
            num(&self.player.active["seconds"], 0.)
        }
    }
    fn lyric_file_revision(&self) -> Value {
        let Some(file) = self.player.active["file"].as_str() else {
            return Value::Null;
        };
        let matched = &self.data["fileMatches"]["entries"][file];
        json!([
            self.settings()["autoFileMetadata"],
            self.remote["account"]["uid"],
            self.data["fileMatches"]["uid"],
            matched["revision"],
            matched["match"]["id"],
            self.temp["discoveryRevision"]
        ])
    }
    fn lyric_jump(&mut self, at: f64) {
        if self.player.loading || !at.is_finite() || at < 0. || self.player.active.is_null() {
            return;
        }
        if self.player.started {
            self.position(at);
        } else {
            self.select_slot(self.player.index, at);
        }
    }
    fn lyric_parse(&mut self, text: Arc<str>) {
        let c = &mut self.library_lyrics.current;
        c.phase = if text.trim().is_empty() {
            Phase::Missing
        } else {
            Phase::Ready
        };
        c.text = text.clone();
        c.display.request(
            &self.context,
            Parse {
                text,
                duration: c.duration,
                shift: c.correction,
                scale: 1.,
            },
        );
        self.context.request_repaint();
    }
    pub(crate) fn load_lyrics(&mut self, explicit: bool) {
        let private = self.lyric_private();
        let track = &self.player.active;
        let key = recording_key(track);
        if key.is_empty() {
            self.library_lyrics.current = Current::default();
            self.library_lyrics.editor = None;
            self.library_lyrics.pending = None;
            self.library_lyrics.chapters = None;
            self.temp["lyrics"] = Value::Null;
            return;
        }
        let file = track["file"].is_string();
        let file_revision = self.lyric_file_revision();
        let catalog = if !file {
            track["id"].clone()
        } else if !private && self.settings()["autoFileMetadata"] != false {
            let matched = self.file_lyric_catalog(track);
            if valid_catalog_id(&matched) {
                matched
            } else {
                Value::Null
            }
        } else {
            Value::Null
        };
        let built_in = if file {
            if !catalog.is_null() && string(&track["lyrics"]).trim().is_empty() {
                Source::Catalog
            } else {
                Source::Embedded
            }
        } else if !string(&track["audio"]).is_empty() {
            Source::Original
        } else {
            Source::Catalog
        };
        let mut sources = vec![built_in];
        if built_in == Source::Original || (built_in == Source::Embedded && !catalog.is_null()) {
            sources.push(Source::Catalog);
        }
        let record = &self.data["lyricEdits"][&key];
        for source in [Source::Imported, Source::Personal] {
            if !string(&record[source.id()]["text"]).is_empty() {
                sources.push(source);
            }
        }
        let source = sources
            .iter()
            .copied()
            .find(|source| record["source"] == source.id())
            .unwrap_or(built_in);
        let correction = record["offsets"][source.id()]
            .as_i64()
            .unwrap_or_default()
            .clamp(-120000, 120000);
        let cache_key = if source == Source::Catalog && file {
            format!("{key}/catalog/{}", crate::key(&catalog))
        } else {
            format!("{key}/{}", source.id())
        };
        let duration = self.lyric_duration();
        let current = &self.library_lyrics.current;
        let same_record = current.key == key;
        let same = same_record
            && current.cache_key == cache_key
            && current.private == private
            && current.phase != Phase::Idle;
        if same {
            let c = &mut self.library_lyrics.current;
            c.serial = self.player.serial;
            c.file_revision = file_revision;
            c.sources = sources;
            if c.correction != correction || (duration > 0. && (duration - c.duration).abs() > 0.05)
            {
                c.duration = duration;
                c.correction = correction;
                self.library_lyrics.chapters = None;
                if c.phase == Phase::Ready {
                    let text = c.text.clone();
                    self.lyric_parse(text);
                }
            }
            return;
        }
        let direct = if source.personal() {
            local_text(string(&record[source.id()]["text"]))
        } else if source == Source::Embedded {
            local_text(string(&track["lyrics"]))
        } else {
            ""
        };
        let direct = Arc::<str>::from(direct);
        let layer = &mut self.library_lyrics;
        layer.ticket = layer.ticket.wrapping_add(1);
        let ticket = layer.ticket;
        if !same_record {
            layer.editor = None;
            layer.pending = None;
            layer.chapters = None;
            self.temp["lyrics"] = Value::Null;
        }
        layer.current = Current {
            key,
            cache_key: cache_key.clone(),
            source,
            sources,
            correction,
            file_revision,
            serial: self.player.serial,
            private,
            duration,
            ..Current::default()
        };
        if !source.remote() {
            self.lyric_parse(direct);
            return;
        }
        if private {
            self.library_lyrics.current.phase = Phase::Private;
            return;
        }
        if !explicit && !self.lyric_wanted() {
            return;
        }
        if let Some((_, cached)) = self
            .library_lyrics
            .cache
            .iter()
            .find(|(k, _)| k == &cache_key)
        {
            if let Some(text) = cached.clone() {
                self.library_lyrics.remember(&cache_key, Some(text.clone()));
                self.lyric_parse(text);
            } else {
                self.library_lyrics.current.phase = Phase::Forgotten;
            }
            return;
        }
        if catalog.is_null() {
            self.library_lyrics.current.phase = Phase::Missing;
            return;
        }
        self.library_lyrics.current.phase = Phase::Loading;
        self.call(
            "lyrics",
            json!([catalog, source == Source::Original]),
            move |app, response| {
                if app.library_lyrics.ticket != ticket
                    || app.lyric_private()
                    || app.library_lyrics.current.cache_key != cache_key
                    || app.library_lyrics.current.key != recording_key(&app.player.active)
                {
                    return;
                }
                match response {
                    Ok(Value::String(text))
                        if !text.trim().is_empty() && text.len() <= MAX_BYTES =>
                    {
                        let value: Arc<str> = text.into();
                        app.library_lyrics.remember(&cache_key, Some(value.clone()));
                        app.lyric_parse(value);
                    }
                    Ok(_) => app.library_lyrics.current.phase = Phase::Missing,
                    Err(_) => app.library_lyrics.current.phase = Phase::Offline,
                }
            },
        );
    }
    fn lyric_refresh(&mut self, forget: bool) {
        let key = self.library_lyrics.current.cache_key.clone();
        self.library_lyrics.cache.retain(|(k, _)| k != &key);
        if forget {
            self.library_lyrics.remember(&key, None);
        }
        self.library_lyrics.current.phase = Phase::Idle;
        self.load_lyrics(true);
    }
    /// Publishing is stricter than the optional on-screen overlay. Personal
    /// imports, edits and private sessions never enter Discord/SMTC/OBS.
    pub(crate) fn current_line(&self) -> String {
        let c = &self.library_lyrics.current;
        if self.lyric_private()
            || c.private
            || c.source.personal()
            || c.phase != Phase::Ready
            || c.display.busy()
            || c.serial != self.player.serial
            || c.key != recording_key(&self.player.active)
        {
            return String::new();
        }
        let doc = &c.display.doc;
        let active = doc.moment(self.player.elapsed);
        if active.count != 0 {
            return String::new();
        }
        active
            .row
            .and_then(|i| doc.rows.get(i))
            .map(|r| r.text.trim().chars().take(512).collect())
            .unwrap_or_default()
    }
    pub(crate) fn lyrics_tick(&mut self) {
        if self.library_lyrics.slow_preview
            && (self.nav.drawer != "lyrics"
                || self.temp["lyrics"]["tab"] != "editor"
                || self.library_lyrics.current.serial != self.player.serial
                || self.player.active.is_null())
        {
            self.library_lyrics.slow_preview = false;
            self.configure();
        }
        if self.player.active.is_null() {
            if !self.library_lyrics.current.key.is_empty() {
                self.load_lyrics(false);
            }
            return;
        }
        let c = &self.library_lyrics.current;
        let wanted = self.lyric_wanted();
        if self.player.serial != c.serial
            || c.private != self.lyric_private()
            || wanted
                && (c.phase == Phase::Idle
                    || c.key != recording_key(&self.player.active)
                    || (c.duration <= 0. && self.player.duration > 0.)
                    || self.player.active["file"].is_string()
                        && c.file_revision != self.lyric_file_revision())
        {
            self.load_lyrics(false);
        }
        let c = &mut self.library_lyrics.current;
        c.display.poll(&self.context);
        if let Some(pending) = self.library_lyrics.pending.as_mut() {
            pending.preview.poll(&self.context);
        }
        if wanted
            && self.player.playing
            && !self.player.loading
            && c.phase == Phase::Ready
            && !c.display.busy()
        {
            let moment = c.display.doc.moment(self.player.elapsed);
            if moment.update.is_finite() {
                let wait = ((moment.update - self.player.elapsed)
                    / luma_discovery::play_rate(self.settings()))
                .clamp(0.012, 604800.);
                crate::motion::repaint_in(&self.context, Duration::from_secs_f64(wait));
            }
        }
    }
    pub fn overlay_visible(&self) -> bool {
        self.library_lyrics.overlay
    }
    pub fn set_overlay_visible(&mut self, visible: bool) {
        self.library_lyrics.overlay = visible;
        if visible {
            self.load_lyrics(true);
        }
        self.context.request_repaint();
    }
}
