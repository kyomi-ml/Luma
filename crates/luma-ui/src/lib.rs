//! Luma native desktop. All mutable view state belongs to this UI thread.
//! Slow operations have ids, and carry the profile epoch they started under.
//! The Windows host owns the open database, sound engine and integrations.
pub use eframe;
use eframe::egui::{ColorImage, Context};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    time::{Duration, Instant},
};

pub mod kit;
mod motion;
mod profile_data;
pub mod scene;
mod startup;
use profile_data::ProfileData;
pub use profile_data::SharedFields;
pub mod appearance;
mod artwork;
mod catalog;
mod chrome;
mod discover;
mod files;
mod home;
mod integrations;
mod lists;
mod localization;
pub mod lyrics;
mod playback;
mod settings;
mod sound;
mod statistics;
mod transfer;
mod updates;
mod views;
mod widgets;
use crate::kit::tr_status;
use artwork::Artwork;
use motion::Motion;
pub use motion::repaint_in;
use playback::Player;
pub use playback::Status;
use scene::Graphics;

pub type Reply = Result<Value, String>;

/// Logical actions only. The host resolves mounted keys and supplies the
/// Yandex file ownership context itself, including when restoring a profile.
pub struct Request {
    /// Zero for commands with no response callback. Never wake the UI to acknowledge those.
    pub id: u64,
    pub epoch: u64,
    pub name: String,
    pub args: Value,
    /// Immutable columns shared by persistence and playlist import tasks.
    pub fields: SharedFields,
}
pub enum Event {
    Result(u64, Reply),
    Notify(String, Value),
    Artwork(String, Option<ColorImage>),
}

pub fn string(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
pub fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn num(v: &Value, default: f64) -> f64 {
    v.as_f64().filter(|n| n.is_finite()).unwrap_or(default)
}
pub fn key(v: &Value) -> String {
    match v {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}
pub fn id_of(v: &Value) -> String {
    key(&v["id"])
}
pub fn millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn defaults() -> Value {
    json!({"gapless":true,"eco":false,"glass":100,"autoInstall":false,"autoplay":true,"motion":true,"backgroundMotion":true,
        "quality":"best","fade":0,"rate":1,"tray":false,"updates":true,"repo":"kyomi-ml/Luma",
        "silver":"graphite","frost":50,"shimmer":50,"grain":0,"density":"regular","uiScale":100,"language":"ru"})
}
pub fn merge(target: &mut Value, fields: Value) {
    if let Value::Object(map) = fields {
        if !target.is_object() {
            *target = json!({})
        }
        target.as_object_mut().unwrap().extend(map);
    }
}

type OnSave = Box<dyn FnOnce(&mut Luma)>;
enum ProfileDecision {
    Apply,
    Stay,
}
type OnProfileSave = Box<dyn FnOnce(&mut Luma, ProfileDecision)>;
type Callback = Box<dyn FnOnce(&mut Luma, Reply)>;
#[derive(Default)]
struct Channel {
    outgoing: Vec<Request>,
    pending: HashMap<u64, Callback>,
    next: u64,
}
#[derive(Default)]
struct Storage {
    after: Vec<OnSave>,
    pending_profile: Option<OnProfileSave>,
    dirty: BTreeSet<String>,
    public_checkpoint: Option<ProfileData>,
    private_queue_edit: bool,
    due: Option<Instant>,
    writing: bool,
    failed: Option<String>,
    exit: bool,
    reload: bool,
    switching: bool,
    pending_close: bool,
}
fn playback_field(key: &str) -> bool {
    matches!(key, "queue" | "queueOrder" | "position" | "resume")
}
#[derive(Default)]
struct Navigation {
    page: String,
    prefs: String,
    previous: Vec<views::search::Route>,
    future: Vec<views::search::Route>,
    target: String,
    drawer: String,
    modal: String,
    query: String,
    search_settings: String,
    search_focus: bool,
    filter: String,
    requested: Option<Instant>,
    welcome: bool,
    stage: bool,
    maximized: bool,
    fullscreen: bool,
    tray: bool,
    visible: bool,
    no_motion: bool,
    reduced_transparency: bool,
}
pub struct Luma {
    context: Context,
    graphics: Graphics,
    motion: Motion,
    nav: Navigation,
    channel: Channel,
    storage: Storage,
    updates: updates::State,
    connections: integrations::Connections,
    appearance: appearance::State,
    profile: Value,
    epoch: u64,
    data: ProfileData,
    remote: Value,
    temp: Value,
    player: Player,
    art: Artwork,
    spectrum_visible: bool,
    transfer: transfer::Transfer,
    files: files::FileTools,
    lists: lists::Lists,
    library_lyrics: lyrics::Library,
    catalog_state: catalog::State,
    search_state: views::search::State,
    notice: Option<(String, Instant)>,
    startup: startup::Progress,
    loading: bool,
    error: Option<String>,
    ready: bool,
}
impl Luma {
    fn with_context(ctx: Context, graphics: Graphics) -> Self {
        kit::configure(&ctx);
        Self {
            context: ctx,
            graphics,
            motion: Motion::default(),
            nav: Navigation {
                page: "home".into(),
                prefs: "account".into(),
                visible: true,
                ..Default::default()
            },
            channel: Channel::default(),
            storage: Storage::default(),
            updates: Default::default(),
            connections: Default::default(),
            appearance: Default::default(),
            profile: Value::Null,
            epoch: 0,
            data: json!({"settings":defaults()}).into(),
            remote: json!({}),
            temp: json!({}),
            player: Player::default(),
            art: Artwork::default(),
            spectrum_visible: false,
            transfer: Default::default(),
            files: Default::default(),
            lists: Default::default(),
            library_lyrics: Default::default(),
            catalog_state: Default::default(),
            search_state: Default::default(),
            notice: None,
            startup: Default::default(),
            loading: false,
            error: None,
            ready: false,
        }
    }
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::with_context(cc.egui_ctx.clone(), Graphics::warm(cc));
        app.load();
        app
    }
    pub fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.channel.outgoing)
    }
    pub fn is_ready(&self) -> bool {
        self.ready
    }
    #[cfg(feature = "qa")]
    pub fn test_dialog(&self) -> &str {
        &self.nav.modal
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn settings(&self) -> &Value {
        &self.data["settings"]
    }
    pub fn tray(&self) -> bool {
        self.settings()["tray"] == true && self.nav.tray
    }
    pub fn animations(&self) -> bool {
        !self.nav.no_motion && self.settings()["motion"] != false
    }
    pub fn spectrum_visible(&self) -> bool {
        self.nav.visible && self.spectrum_visible
    }
    pub fn playback_active(&self) -> bool {
        self.player.playing || self.player.loading || self.remote["preview"]["status"] == "playing"
    }
    /// Maximum time between transport checks while the root is hidden.
    pub fn heartbeat(&self) -> u32 {
        if self.player.loading
            || self.overlay_visible()
            || self.storage.pending_close
            || self.storage.exit
            || self.storage.reload
            || !self.is_ready()
            || (self.player.playing && self.player.duration - self.player.elapsed < 1.)
        {
            125
        } else if self.playback_active() {
            250
        } else {
            1500
        }
    }
    pub fn background_tick(&mut self, ctx: &Context) {
        self.art.park();
        self.appearance_tick(ctx);
        self.tick_save();
        if self.interactive() {
            self.tick_player();
            self.tick_views();
        }
        // The native host alone schedules minimized and hidden windows.
    }
    #[cfg(feature = "qa")]
    pub fn test_state(&self) -> Value {
        json!({"page":self.nav.page,"prefs":self.nav.prefs,"ready":self.ready,"error":self.error,"elapsed":self.player.elapsed,"index":self.player.index,"active":self.player.serial,"underruns":self.player.details["underruns"],"bufferedMs":self.player.details["buffered_ms"],"playing":self.player.playing,"duration":self.player.duration,"started":self.player.started,"loading":self.player.loading,"queue":rows(&self.data["queue"]).len(),"resume":self.data["resume"],"settings":self.data["settings"],"storage":self.storage.failed,"notice":self.notice.as_ref().map(|n|n.0.clone())})
    }
    pub fn controls(&mut self, active: bool, maximized: bool, fullscreen: bool) {
        self.nav.visible = active;
        self.nav.maximized = maximized;
        self.nav.fullscreen = fullscreen;
    }
    fn send(&mut self, name: &str, args: Value, answer: Option<Callback>) {
        debug_assert!(args.is_array(), "arguments to {name} must be an array");
        self.channel.next += 1;
        let id = if let Some(cb) = answer {
            let id = self.channel.next;
            self.channel.pending.insert(id, cb);
            id
        } else {
            0
        };
        self.channel.outgoing.push(Request {
            id,
            epoch: self.epoch,
            name: name.into(),
            args,
            fields: SharedFields::new(),
        });
    }
    pub fn call(
        &mut self,
        name: &str,
        args: Value,
        answer: impl FnOnce(&mut Self, Reply) + 'static,
    ) {
        self.send(name, args, Some(Box::new(answer)));
    }
    pub fn fire(&mut self, name: &str, args: Value) {
        self.send(name, args, None)
    }
    pub fn action(&mut self, name: &str, args: Value) {
        self.call(name, args, |app, result| {
            if let Err(msg) = result {
                app.notice(msg)
            }
        });
    }
    pub fn fetch(&mut self, name: &str, args: Value, field: &str) {
        let key = field.to_string();
        let rev = self.channel.next + 1;
        self.temp["retrieving"][field] = json!(rev);
        self.temp["errors"][field] = Value::Null;
        self.call(name, args, move |app, reply| {
            if app.temp["retrieving"][&key] != rev {
                return;
            }
            app.temp["retrieving"][&key] = Value::Null;
            match reply {
                Ok(v) => {
                    app.remote[&key] = v;
                    if key == "devices" {
                        app.on_device();
                    } else if key == "versions" {
                        app.revise("versions");
                    }
                }
                Err(e) => app.temp["errors"][&key] = json!(e),
            }
        });
    }
    pub fn after_save(&mut self, cb: impl FnOnce(&mut Self) + 'static) {
        self.storage.after.push(Box::new(cb));
        self.storage.due = None;
        self.tick_save();
    }
    fn interactive(&self) -> bool {
        self.ready && !self.storage.exit && !self.storage.switching && !self.storage.reload
    }
    // Profile replacements wait for exactly one successful flush. Keeping
    // their continuation separate lets "Stay" discard that one operation
    // without losing ordinary playlist or settings acknowledgements.
    fn profile_after_save(&mut self, run: impl FnOnce(&mut Self, ProfileDecision) + 'static) {
        if !self.interactive() {
            return;
        }
        self.storage.switching = true;
        self.login_cancel();
        self.files_suspend();
        self.suspend();
        self.show_save_error();
        self.storage.pending_profile = Some(Box::new(run));
        self.storage.due = None;
        self.tick_save();
    }
    fn show_save_error(&mut self) {
        if self.storage.failed.is_some() {
            self.nav.modal = "save-error".into();
            self.fire("showSaveError", json!([]));
        }
    }
    fn stay_after_save_error(&mut self) {
        self.storage.exit = false;
        self.reset_install();
        if let Some(run) = self.storage.pending_profile.take() {
            self.storage.switching = false;
            run(self, ProfileDecision::Stay);
        }
    }
    fn switch_profile(&mut self, command: &'static str, args: Value) {
        self.profile_after_save(move |app, decision| {
            if matches!(decision, ProfileDecision::Stay) {
                return;
            }
            app.call(command, args, |app, result| match result {
                Ok(_) => {
                    if app.ready && !app.storage.reload {
                        app.reload()
                    }
                }
                Err(e) => {
                    app.storage.switching = false;
                    app.notice(e);
                }
            });
        });
    }
    fn tick_save(&mut self) {
        if !self.ready
            || self.storage.writing
            || self.storage.failed.is_some()
            || self.storage.pending_close
        {
            return;
        }
        if self.storage.dirty.is_empty() {
            for cb in std::mem::take(&mut self.storage.after) {
                cb(self);
            }
            if !self.storage.dirty.is_empty() || self.storage.writing || !self.ready {
                return;
            }
            if self.storage.exit {
                self.exit_after_flush();
            } else if self.storage.reload {
                self.load();
            } else if let Some(run) = self.storage.pending_profile.take() {
                run(self, ProfileDecision::Apply);
            }
            return;
        }
        if !self.storage.exit
            && !self.storage.reload
            && let Some(due) = self.storage.due
            && due > Instant::now()
        {
            crate::motion::repaint_in(&self.context, due.saturating_duration_since(Instant::now()));
            return;
        }
        let mut keys = std::mem::take(&mut self.storage.dirty);
        if ["queue", "position", "resume"]
            .iter()
            .any(|k| keys.contains(*k))
        {
            keys.insert("position".into());
            keys.insert("resume".into());
        }
        self.storage.due = None;
        let mut patch = json!({});
        let mut fields = SharedFields::new();
        for k in &keys {
            let source = if playback_field(k) {
                self.storage
                    .public_checkpoint
                    .as_ref()
                    .unwrap_or(&self.data)
            } else {
                &self.data
            };
            if let Some(value) = source.snapshot(k) {
                fields.insert(k.clone(), value);
            } else {
                patch[k] = source[k].clone();
            }
        }
        let times = patch["listening"].as_object().cloned().unwrap_or_default();
        self.storage.writing = true;
        self.call(
            "storageWrite",
            Value::Array(vec![patch]),
            move |app, result| {
                app.storage.writing = false;
                if result.is_ok()
                    && let Some(map) = app.data["listening"].as_object_mut()
                {
                    for (k, value) in times {
                        if map.get(&k) == Some(&value) {
                            map.remove(&k);
                        }
                    }
                }
                if let Err(message) = result {
                    app.storage.dirty.extend(keys);
                    app.storage.failed = Some(message);
                    app.show_save_error();
                } else if !app.storage.dirty.iter().any(|k| playback_field(k)) {
                    app.storage.public_checkpoint = None;
                }
                app.tick_save();
            },
        );
        if let Some(request) = self.channel.outgoing.last_mut() {
            debug_assert_eq!(request.name, "storageWrite");
            request.fields = fields;
        }
    }
    pub(crate) fn revise(&mut self, key: &str) {
        if matches!(key, "lists" | "queue" | "history") {
            let revision = format!("{key}Revision");
            self.temp[&revision] = json!(
                self.temp[&revision]
                    .as_u64()
                    .unwrap_or_default()
                    .wrapping_add(1)
            );
        }
        if matches!(
            key,
            "files"
                | "likes"
                | "lists"
                | "fileTags"
                | "fileMatches"
                | "trackAppearance"
                | "edits"
                | "albumEdits"
                | "choices"
                | "versions"
        ) {
            self.temp["catalogRevision"] = json!(
                self.temp["catalogRevision"]
                    .as_u64()
                    .unwrap_or_default()
                    .wrapping_add(1)
            );
        }
        if matches!(key, "files" | "likes" | "rules" | "lists" | "soundAnalysis") {
            self.temp["discoveryRevision"] = json!(
                self.temp["discoveryRevision"]
                    .as_u64()
                    .unwrap_or_default()
                    .wrapping_add(1)
            );
        }
    }
    /// A delayed write or failed write can still refer to the public queue
    /// when a private play replaces it. Freeze only those pending fields.
    fn pause_queue_writes(&mut self) {
        if !self.player.private
            && (self.storage.writing || self.storage.dirty.iter().any(|k| playback_field(k)))
        {
            self.storage.public_checkpoint = Some(self.data.playback_snapshot());
        }
    }
    pub fn changed(&mut self, key: &str) {
        self.revise(key);
        if !self.ready {
            return;
        }
        if key == "settings" && self.settings()["privateMode"] == true {
            self.pause_queue_writes();
        }
        if playback_field(key) {
            if self.player.private || self.settings()["privateMode"] == true {
                self.storage.private_queue_edit |= key == "queue";
                return;
            }
            self.storage.public_checkpoint = None;
            if std::mem::take(&mut self.storage.private_queue_edit) {
                self.storage.dirty.insert("queue".into());
            }
        }
        self.storage.dirty.insert(key.to_owned());
        self.storage
            .due
            .get_or_insert_with(|| Instant::now() + Duration::from_millis(125));
        crate::motion::repaint_in(&self.context, Duration::from_millis(125));
    }
    pub fn put(&mut self, key: &str, value: Value) {
        if self.data[key] != value {
            self.data.replace(key, value);
            self.changed(key);
            if key == "queue" {
                self.update_queue();
            }
        }
    }
    pub fn set(&mut self, field: &str, value: Value) {
        if self.data["settings"][field] == value {
            return;
        }
        self.data["settings"][field] = value;
        self.changed("settings");
        self.apply_settings(field);
    }
    pub fn notice(&mut self, message: impl Into<String>) {
        let value = message.into();
        self.notice = Some((
            tr_status(&value).into_owned(),
            Instant::now() + Duration::from_secs(4),
        ));
        crate::motion::repaint_in(&self.context, Duration::from_secs(4));
    }
    pub fn close(&mut self) {
        if self.storage.pending_close || self.storage.exit {
            self.show_save_error();
            return;
        }
        if !self.ready {
            self.fire("exitAfterSave", json!([]));
            self.storage.pending_close = true;
        } else {
            self.files_suspend();
            self.suspend();
            self.storage.exit = true;
            self.show_save_error();
            self.tick_save();
        }
    }
    fn reload(&mut self) {
        if self.storage.reload || !self.ready {
            return;
        }
        if !self.storage.switching {
            self.files_suspend();
            self.suspend();
        }
        self.storage.reload = true;
        self.show_save_error();
        self.tick_save();
    }
    fn load(&mut self) {
        self.startup = Default::default();
        self.loading = true;
        self.ready = false;
        self.error = None;
        self.channel.pending.clear();
        // A clean profile can be switched in the same frame as the stop.
        // Retire its player and externally visible state before opening the next one.
        self.channel.outgoing.retain(|r| {
            matches!(
                r.name.as_str(),
                "stop"
                    | "stopLogin"
                    | "revoke"
                    | "mediaSync"
                    | "cancelAvailability"
                    | "cancelFavorites"
                    | "cancelFolder"
            ) || (r.name == "yandexFiles" && r.args[0]["op"] == "cancel")
        });
        self.call("open", json!([]), |app, result| {
            app.loading = false;
            match result {
                Err(error) => app.error = Some(error),
                Ok(mut initial) => {
                    if let Err(message) = app.install(&mut initial) {
                        app.error = Some(message);
                        return;
                    }
                    // The initial identity lookup is time limited. Reconcile any event
                    // received while SQLite and the local library were being opened.
                    let version = app.temp["identityVersion"].clone();
                    app.call("account", json!([]), move |app, reply| {
                        if let Ok(value) = reply
                            && app.temp["identityVersion"] == version
                            && app.remote["account"] != value
                        {
                            app.notify("account", value);
                        }
                    });
                    app.refresh_library();
                    app.apply_settings("startup");
                    app.updates_init();
                }
            }
        });
    }
    fn install(&mut self, state: &mut Value) -> Result<(), String> {
        if !state["data"].is_object() || state["profile"]["epoch"].as_u64().unwrap_or_default() == 0
        {
            return Err("Не удалось прочитать профиль. Исходные данные сохранены.".into());
        }
        let profile = state["profile"].take();
        self.epoch = profile["epoch"].as_u64().unwrap();
        self.storage = Storage::default();
        self.notice = None;
        self.files = Default::default();
        self.connections = Default::default();
        self.remote = json!({"account":profile["account"]});
        self.temp = json!({"startupMs":state["startupMs"]});
        self.data = state["data"].take().into();
        self.profile = profile;
        let mut options = defaults();
        merge(&mut options, self.data["settings"].take());
        self.data["settings"] = options;
        for k in [
            "queue", "files", "lists", "history", "likes", "folders", "rules", "journal", "news",
        ] {
            if !self.data[k].is_array() {
                self.data[k] = json!([]);
            }
        }
        for k in [
            "choices",
            "edits",
            "trackAppearance",
            "albumEdits",
            "following",
            "counts",
            "trackEq",
        ] {
            if !self.data[k].is_object() {
                self.data[k] = json!({});
            }
        }
        self.temp["newRelease"] = json!(
            state["firstLaunch"] != true
                && self.settings()["releaseSeen"] != env!("CARGO_PKG_VERSION")
        );
        self.nav = Navigation {
            page: match string(&self.data["homeLayout"]["start"]) {
                "library" | "likes" | "files" | "history" | "browse" => {
                    string(&self.data["homeLayout"]["start"])
                }
                "lists" => "library",
                _ => "home",
            }
            .to_owned(),
            welcome: state["firstLaunch"] == true,
            prefs: "account".into(),
            visible: true,
            tray: state["tray"] == true,
            no_motion: state["reduced"] == true,
            reduced_transparency: state["solid"] == true,
            ..Default::default()
        };
        self.art = Artwork::default();
        self.transfer = Default::default();
        self.lists = Default::default();
        self.library_lyrics = Default::default();
        self.catalog_state = Default::default();
        self.search_state = Default::default();
        self.player = Player::default();
        self.ready = true;
        self.appearance_init();
        self.restore_player_with_index(state["filesIndex"].take());
        self.startup
            .enumerating(self.temp["retrieving"]["devices"].as_u64());
        self.files_ready();
        self.legacy_offer();
        if let Some(warning) = self.profile["migrationWarning"].as_str().map(str::to_owned) {
            self.notice(warning);
        }
        self.set("releaseSeen", json!(env!("CARGO_PKG_VERSION")));
        Ok(())
    }
    fn refresh_library(&mut self) {
        self.fetch("chart", json!([]), "chart");
        self.fetch("versions", json!([]), "versions");
        self.fetch("savedCopies", json!([]), "copies");
        if !self.remote["account"].is_null() {
            self.refresh_yandex_library();
            self.fetch("avatar", json!([]), "avatar");
        }
    }
    pub fn receive(&mut self, event: Event) {
        match event {
            Event::Result(id, result) => {
                if let Some(callback) = self.channel.pending.remove(&id) {
                    callback(self, result)
                } else {
                    return;
                }
            }
            Event::Notify(topic, v) => self.notify(&topic, v),
            Event::Artwork(k, image) => self.art.deliver(&self.context, k, image),
        }
        if self.nav.visible {
            self.context.request_repaint();
        }
    }
    fn notify(&mut self, topic: &str, value: Value) {
        match topic {
            "startup-stage" if self.loading => self.startup.stage(string(&value)),
            "exit" => self.close(),
            "control" if self.interactive() => self.control(string(&value)),
            "tray-like"
                if self.interactive()
                    && value.is_string()
                    && value == self.temp["trayTicket"]
                    && self.media_current()
                    && !self.player.private
                    && self.settings()["privateMode"] != true =>
            {
                self.control("like")
            }
            "account" if self.ready => {
                self.login_complete();
                self.temp["identityVersion"] =
                    json!(self.temp["identityVersion"].as_u64().unwrap_or(0) + 1);
                if key(&self.profile["account"]["uid"]) != key(&value["uid"]) {
                    self.reload();
                } else {
                    let online =
                        self.remote["account"]["offline"] == true && value["offline"] != true;
                    self.profile["account"] = value.clone();
                    self.remote["account"] = value;
                    if online {
                        self.refresh_library();
                    }
                }
            }
            "authError" | "code" if self.interactive() => self.login_event(topic, value),
            "remoteExpired" => {
                self.notice("Срок работы пульта истёк");
                self.fetch("remoteStatus", json!([]), "remoteStatus");
            }
            "format" => {
                if value["url"] == self.remote["stream"]["url"] {
                    self.player.label = string(&value["label"]).into();
                }
            }
            "playback" => self.player_event(value),
            "media-control"
                if self.interactive()
                    && value["epoch"] == self.epoch
                    && self.media_current()
                    && value["serial"] == self.player.sequence =>
            {
                let act = string(&value["action"]);
                if act == "seek" {
                    self.position(num(&value["position"], 0.))
                } else {
                    self.control(act)
                }
            }
            "media-control" | "tray-like" => {}
            "deviceChanged" | "audioOutput" if self.interactive() => self.output_event(value),
            "devicesUpdated" => self.fetch("devices", json!([]), "devices"),
            "message" => self.notice(string(&value)),
            _ => self.remote[topic] = value,
        }
    }
    pub fn navigate(&mut self, page: &str) {
        if page == "stats" {
            self.replay("year", 0)
        } else {
            self.go(page, "")
        }
    }
    pub fn go(&mut self, page: &str, target: &str) {
        if self.nav.page == page && self.nav.target == target {
            return;
        }
        self.nav.previous.push(self.capture_route());
        self.nav.page = page.into();
        self.nav.target = target.into();
        if self.nav.previous.len() > 64 {
            self.nav.previous.remove(0);
        }
        self.nav.future.clear();
        self.arrive(1.);
    }
    fn history_go(&mut self, forward: bool) {
        let entry = if forward {
            self.nav.future.pop()
        } else {
            self.nav.previous.pop()
        };
        let Some(entry) = entry else { return };
        let current = self.capture_route();
        if forward {
            self.nav.previous.push(current)
        } else {
            self.nav.future.push(current)
        }
        self.revisit_route(entry, if forward { 1. } else { -1. });
    }
    fn arrive(&mut self, direction: f32) {
        self.nav.stage = false;
        self.nav.drawer.clear();
        self.nav.modal.clear();
        self.nav.filter.clear();
        self.nav.search_focus = self.nav.page == "browse";
        if self.nav.search_focus {
            self.nav.query.clear();
        }
        self.motion.change_page(direction);

        self.on_navigate();
        self.context.request_repaint();
    }
    pub fn drawer(&mut self, name: &str) {
        if name == "queue" {
            self.temp["queueFocus"] = Value::Null;
        }
        if self.nav.drawer == name {
            self.nav.drawer.clear()
        } else {
            self.nav.drawer = name.into()
        }
        self.context.request_repaint();
    }
    pub fn modal(&mut self, name: &str) {
        self.nav.modal = name.into();
        self.context.request_repaint();
    }
    pub fn toggle_stage(&mut self) {
        self.nav.stage = !self.nav.stage;
        self.context.request_repaint();
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    fn player() -> Luma {
        let mut a = Luma::with_context(Context::default(), Graphics::default());
        a.epoch = 12;
        a.ready = true;
        a.profile = json!({"name":"Local"});
        a
    }
    #[test]
    fn clean_switch_stops_audio_and_all_publications_before_remount() {
        let mut a = player();
        a.notify("account", json!({"uid":"42"}));
        let out = a.requests();
        assert_eq!(
            out.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["stop", "mediaSync", "revoke", "open"]
        );
        assert_eq!(out[1].args[0]["private"], true);
        assert!(out[1].args[0]["serial"].as_u64().unwrap() > 0);
        assert_eq!(out[1].args[0]["status"], "stopped");
        assert!(!a.ready);
    }
    #[test]
    fn same_account_reauth_clears_the_login_and_refreshes_once() {
        let mut a = player();
        a.profile["account"] = json!({"uid":"42","offline":true});
        a.remote["account"] = a.profile["account"].clone();
        a.nav.modal = "login".to_owned();
        a.notify("account", json!({"uid":42,"name":"fixture"}));
        assert_eq!(a.nav.modal, "");
        assert_eq!(a.profile["account"], a.remote["account"]);
        assert_eq!(a.epoch(), 12);
        assert!(a.requests().iter().any(|r| r.name == "avatar"));
        a.notify("account", json!({"uid":42,"name":"fixture"}));
        assert!(a.requests().is_empty());
    }
    #[test]
    fn tray_exit_reshows_save_failure_and_retries_the_pending_write() {
        let mut a = player();
        a.set("language", json!("en"));
        a.close();
        let write = a
            .requests()
            .into_iter()
            .find(|r| r.name == "storageWrite")
            .unwrap();
        a.receive(Event::Result(write.id, Err("fixture".into())));
        assert!(a.requests().iter().any(|r| r.name == "showSaveError"));
        a.stay_after_save_error();
        a.nav.modal.clear();
        a.nav.visible = false;
        a.notify("exit", Value::Null);
        assert_eq!(a.nav.modal, "save-error");
        let pending = a.requests();
        assert!(pending.iter().any(|r| r.name == "showSaveError"));
        assert!(!pending.iter().any(|r| r.name == "exitAfterSave"));
        a.storage.failed = None;
        a.tick_save();
        let retry = a
            .requests()
            .into_iter()
            .find(|r| r.name == "storageWrite")
            .unwrap();
        assert_eq!(retry.args, write.args);
        a.receive(Event::Result(retry.id, Ok(Value::Null)));
        assert!(a.requests().iter().any(|r| r.name == "exitAfterSave"));
    }
    #[test]
    fn local_switch_requires_a_successful_flush_and_rejects_repeated_clicks() {
        let mut a = player();
        a.changed("likes");
        a.switch_profile("chooseLocal", json!([3]));
        a.switch_profile("chooseLocal", json!([9]));
        let first = a.requests();
        assert!(!first.iter().any(|r| r.name == "chooseLocal"));
        let save = first.iter().find(|r| r.name == "storageWrite").unwrap().id;
        a.receive(Event::Result(save, Err("fixture".to_string())));
        assert_eq!(a.nav.modal, "save-error");
        assert!(a.requests().iter().all(|r| r.name != "chooseLocal"));
        a.storage.failed = None;
        a.tick_save();
        let retry = a
            .requests()
            .iter()
            .find(|r| r.name == "storageWrite")
            .unwrap()
            .id;
        a.receive(Event::Result(retry, Ok(Value::Null)));
        let mut chosen = a.requests();
        assert_eq!(chosen.len(), 1);
        let r = chosen.pop().unwrap();
        assert_eq!(r.name, "chooseLocal");
        assert_eq!(r.args[0], 3);
        a.receive(Event::Result(r.id, Ok(Value::Null)));
        assert_eq!(
            a.requests()
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["open"]
        );
    }
}
