//! First launch can expose a locally imported v5 snapshot. Its categories
//! and file ownership are independent, and skip never mutates the source.
use super::*;
use crate::sound::widgets::choice;
use std::collections::BTreeSet;

const GROUPS: [(&str, &str); 6] = [
    ("queue", "Очередь и позиция"),
    ("history", "История"),
    ("statistics", "Статистика"),
    ("collections", "Коллекции и подписки"),
    ("versions", "Мои версии"),
    ("preferences", "Звук и настройки"),
];
const STEP: usize = 1024;

#[derive(Default)]
pub(super) struct Offer {
    epoch: u64,
    revision: u64,
    group_count: usize,
    selected: BTreeSet<&'static str>,
    queue_exists: bool,
    queue_revision: Value,
    mode: Value,
    // Only keys with a current recording are eligible for assignment, not
    // old covers, removed files or private saved copies from another account.
    keys: HashSet<String>,
    key_cursor: usize,
    file_cursor: usize,
    eligible: Vec<usize>,
    ready: bool,
    selected_files: BTreeSet<usize>,
    search: String,
    page: usize,
    filter: String,
    cursor: usize,
    matches: Vec<usize>,
    pending: bool,
    choosing: bool,
    error: bool,
}

impl Offer {
    fn new(app: &Luma) -> Option<Self> {
        let p = &app.profile;
        if p["deferred"] == true || app.epoch == 0 {
            return None;
        }
        let queue_exists = !rows(&app.data["queue"]).is_empty();
        let mut selected = BTreeSet::new();
        let mut group_count = 0;
        for (group, _) in GROUPS {
            if p["groups"][group].as_u64().unwrap_or_default() > 0 {
                group_count += 1;
                if group != "queue" || !queue_exists {
                    selected.insert(group);
                }
            }
        }
        let no_files = rows(&app.data["files"]).is_empty() || rows(&p["unowned"]).is_empty();
        if group_count == 0 && no_files {
            return None;
        }
        Some(Self {
            epoch: app.epoch,
            revision: app.files_revision(),
            group_count,
            selected,
            queue_revision: app.temp["queueRevision"].clone(),
            queue_exists,
            ready: no_files,
            mode: "later".into(),
            ..Self::default()
        })
    }

    fn advance(&mut self, keys: &[Value], files: &[Value]) {
        if self.ready {
            return;
        }
        let until = Instant::now() + Duration::from_millis(2);
        let mut steps = 0;
        while self.key_cursor < keys.len() {
            if let Some(key) = keys[self.key_cursor]
                .as_str()
                .filter(|s| !s.is_empty() && !s.starts_with("cloud-"))
            {
                self.keys.insert(key.to_owned());
            }
            self.key_cursor += 1;
            steps += 1;
            if steps == STEP || (steps % 32 == 0 && Instant::now() >= until) {
                return;
            }
        }
        while self.file_cursor < files.len() && !self.keys.is_empty() {
            let row = &files[self.file_cursor];
            if self.keys.remove(string(&row["file"])) {
                self.eligible.push(self.file_cursor);
            }
            self.file_cursor += 1;
            steps += 1;
            if steps == STEP || (steps % 32 == 0 && Instant::now() >= until) {
                return;
            }
        }
        self.keys = HashSet::new();
        self.ready = true;
    }

    fn apply_filter(&mut self, files: &[Value]) -> bool {
        let term = self.search.trim().to_lowercase();
        if self.filter != term {
            self.filter = term;
            self.cursor = 0;
            self.page = 0;
            self.matches.clear();
        }
        if self.filter.is_empty() {
            return false;
        }
        let until = Instant::now() + Duration::from_millis(2);
        let end = (self.cursor + STEP).min(self.eligible.len());
        while self.cursor < end {
            let i = self.eligible[self.cursor];
            if let Some(t) = files.get(i)
                && format!("{} {}", string(&t["title"]), string(&t["artist"]))
                    .to_lowercase()
                    .contains(&self.filter)
            {
                self.matches.push(i);
            }
            self.cursor += 1;
            if self.cursor.is_multiple_of(32) && Instant::now() >= until {
                break;
            }
        }
        self.cursor < self.eligible.len()
    }
    fn count(&self) -> usize {
        match string(&self.mode) {
            "all" => self.eligible.len(),
            "some" => self.selected_files.len(),
            _ => 0,
        }
    }
    fn available(&self) -> bool {
        self.ready && !self.pending && (!self.selected.is_empty() || self.count() > 0)
    }
    fn request(&self, app: &Luma) -> Option<Value> {
        if !self.available()
            || self.epoch != app.epoch
            || self.revision != app.files_revision()
            || self.selected.contains("queue")
                && (self.queue_exists == rows(&app.data["queue"]).is_empty()
                    || self.queue_revision != app.temp["queueRevision"])
        {
            return None;
        }
        let mut req = json!({"groups":self.selected,"replace":self.queue_exists&&self.selected.contains("queue")});
        if self.mode == "all"
            && !self.eligible.is_empty()
            && self.eligible.len() == rows(&app.profile["unowned"]).len()
        {
            req["files"] = true.into();
        } else if self.count() > 0 {
            let mut keys = Vec::with_capacity(self.count());
            for &i in &self.eligible {
                if self.mode == "all" || self.selected_files.contains(&i) {
                    let k = app.data["files"][i]["file"].as_str()?;
                    keys.push(Value::from(k));
                }
            }
            if keys.len() != self.count() {
                return None;
            }
            req["files"] = Value::Array(keys);
        } else {
            req["files"] = false.into();
        }
        Some(req)
    }
}
impl Luma {
    pub(crate) fn legacy_offer(&mut self) {
        self.files.legacy = Offer::new(self);
        self.legacy_tick();
    }
    pub(super) fn legacy_tick(&mut self) {
        let Some(current) = self.files.legacy.as_ref() else {
            return;
        };
        if current.epoch != self.epoch || self.profile["deferred"] == true {
            self.files.legacy = None;
            if self.nav.modal == "legacy" {
                self.nav.modal.clear();
            }
            return;
        }
        if current.pending || !self.interactive() {
            return;
        }
        if current.revision != self.files_revision() {
            self.files.legacy = Offer::new(self);
        }
        let Some(offer) = self.files.legacy.as_mut() else {
            if self.nav.modal == "legacy" {
                self.nav.modal.clear();
            }
            return;
        };
        if offer.choosing && self.nav.page == "settings" && self.nav.prefs == "account" {
            return;
        }
        offer.choosing = false;
        let queue_exists = !rows(&self.data["queue"]).is_empty();
        if offer.queue_exists != queue_exists || offer.queue_revision != self.temp["queueRevision"]
        {
            offer.queue_exists = queue_exists;
            offer.queue_revision = self.temp["queueRevision"].clone();
            if queue_exists {
                offer.selected.remove("queue");
            }
        }
        offer.advance(rows(&self.profile["unowned"]), rows(&self.data["files"]));
        if !offer.ready {
            self.context.request_repaint();
        } else if offer.group_count == 0 && offer.eligible.is_empty() {
            self.files.legacy = None;
            if self.nav.modal == "legacy" {
                self.nav.modal.clear();
            }
            return;
        }
        if self.nav.modal.is_empty() && (offer.group_count != 0 || !offer.eligible.is_empty()) {
            self.nav.modal = "legacy".into();
            self.context.request_repaint();
        }
    }

    pub(crate) fn legacy_later(&mut self) {
        if self.nav.modal != "legacy" || !self.interactive() {
            return;
        }
        let Some(offer) = self.files.legacy.as_mut() else {
            self.nav.modal.clear();
            return;
        };
        if offer.pending || offer.epoch != self.epoch {
            return;
        }
        offer.pending = true;
        offer.error = false;
        let epoch = self.epoch;
        self.call("deferImport", json!([]), move |app, result| {
            if epoch != app.epoch {
                return;
            }
            let Some(state) = app.files.legacy.as_mut() else {
                return;
            };
            state.pending = false;
            if result.is_err() {
                state.error = true;
                return;
            }
            app.files.legacy = None;
            app.profile["deferred"] = true.into();
            if app.nav.modal == "legacy" {
                app.modal("");
            }
        });
    }

    fn legacy_apply(&mut self) {
        if self.nav.modal != "legacy" || !self.interactive() {
            return;
        }
        let Some(req) = self
            .files
            .legacy
            .as_ref()
            .and_then(|offer| offer.request(self))
        else {
            return;
        };
        self.switch_profile("importSelected", Value::Array(vec![req]));
    }

    pub(crate) fn legacy_dialog(&mut self, ui: &mut Ui) {
        let enabled = self.interactive();
        let Some(state) = self.files.legacy.as_mut() else {
            return;
        };
        if state.epoch != self.epoch {
            return;
        }
        let name = string(&self.profile["name"]);
        let items = rows(&self.data["files"]);
        let busy = state.pending || !enabled;
        let mut change_profile = false;
        let mut submit = false;
        let mut later = false;
        let room = (ui.ctx().content_rect().height() - 224.).clamp(115., 530.);
        ui.add_enabled_ui(!busy,|ui|{
            egui::ScrollArea::vertical().id_salt(("profile-migration",state.epoch))
                .max_height(room).auto_shrink([false,true]).show(ui,|ui|{
                ui.set_width((ui.available_width()-5.).max(60.));
                ui.horizontal_wrapped(|ui|{
                    ui.strong(format!("{} · {name}",local("В профиль","To profile")));
                    if action(ui,"Сменить профиль"){change_profile=true;}
                });
                note(ui,local(
                    "Выберите данные из предыдущей библиотеки. Исходная копия сохранится на этом компьютере.",
                    "Choose what to bring over from the previous library. The source copy stays on this computer.",
                ));
                for (id,title) in GROUPS {
                    let Some(count)=self.profile["groups"][id].as_u64().filter(|n|*n>0) else{continue;};
                    let mut active=state.selected.contains(id);
                    let heading=if id=="queue"&&state.queue_exists{tr("Заменить текущую очередь и позицию")}else{tr(title)};
                    let caption=format!("{heading} · {count}");
                    if ui.checkbox(&mut active,caption).changed(){
                        if active{state.selected.insert(id);}else{state.selected.remove(id);}
                    }
                }
                if !state.ready {
                    note(ui,local("Проверяем файлы на этом компьютере…","Checking files on this computer…"));
                }else if !state.eligible.is_empty(){
                    ui.add_space(5.);
                    let title=format!("{} · {}",local("Файлы","Files"),state.eligible.len());
                    let options=[
                        ("Оставить без владельца",Value::from("later")),
                        ("Назначить все мне",Value::from("all")),
                        ("Выбрать файлы",Value::from("some")),
                    ];
                    if let Some(value)=choice(ui,"import-owner",&title,&state.mode,&options){
                        state.mode=value;
                    }
                    if state.mode=="some"{
                        state.show_files(ui,items);
                    }
                    if state.mode!="later" {
                        note(ui,&format!("{} · {name} · {}",local("Владелец","Owner"),state.count()));
                    }
                    note(ui,local(
                        "Файлы останутся доступны всем профилям на этом компьютере. Только владелец может отправлять их в Яндекс Музыку.",
                        "Files remain accessible to all profiles on this computer. Only the owner can upload them to Yandex Music.",
                    ));
                }
            });
        });
        if state.error {
            note(
                ui,
                local(
                    "Выбор не сохранён. Проверьте свободное место и повторите.",
                    "Selection not saved. Check free space and retry.",
                ),
            );
        }
        if busy {
            note(ui, local("Сохранение…", "Saving…"));
        }
        ui.horizontal_wrapped(|ui| {
            if button(ui, "", tr("Решить позже"), false, !busy) {
                later = true;
            }
            if button(
                ui,
                "",
                tr("Перенести выбранное"),
                true,
                !busy && state.available(),
            ) {
                submit = true;
            }
        });
        if change_profile {
            state.choosing = true;
            self.nav.modal.clear();
            self.nav.prefs = "account".into();
            self.navigate("settings");
        } else if later {
            self.legacy_later();
        } else if submit {
            self.legacy_apply();
        }
    }
}

impl Offer {
    fn show_files(&mut self, ui: &mut Ui, files: &[Value]) {
        field(ui, &mut self.search, tr("Найти трек"), 160, &mut false);
        if self.apply_filter(files) {
            ui.ctx().request_repaint();
        }
        let available = if self.filter.is_empty() {
            &self.eligible
        } else {
            &self.matches
        };
        paginate(ui, &mut self.page, available.len(), 12);
        for &idx in available.iter().skip(self.page * 12).take(12) {
            let Some(t) = files.get(idx) else {
                continue;
            };
            let mut selected = self.selected_files.contains(&idx);
            let name = format!("{} · {}", string(&t["title"]), string(&t["artist"]));
            if ui
                .push_id(idx, |ui| ui.checkbox(&mut selected, name))
                .inner
                .changed()
            {
                if selected {
                    self.selected_files.insert(idx);
                } else {
                    self.selected_files.remove(&idx);
                }
            }
        }
        if available.is_empty() && self.cursor >= self.eligible.len() {
            note(ui, local("Совпадений нет", "No matches"));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, request};
    use super::*;
    use crate::Event;
    fn legacy() -> Luma {
        let mut app = fixture();
        app.profile = json!({"name":"Nova","epoch":42,"owner":2,"deferred":false,
          "groups":{"queue":2,"history":31,"statistics":70,"versions":1},
          "unowned":["one","two","missing","cloud-private"]});
        app.data["queue"] = json!([{"id":"current"}]);
        app.legacy_offer();
        app
    }

    #[test]
    fn first_run_dialog_exposes_both_choices_and_escape_defers_without_import() {
        for language in [true, false] {
            appearance(language, true, false);
            let mut app = legacy();
            let context = app.context.clone();
            context.enable_accesskit();
            let mut frame = |width: f32, events: Vec<egui::Event>| {
                context
                    .run(
                        egui::RawInput {
                            screen_rect: Some(rect(0., 0., width, 640.)),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |_| {});
                            app.dialog(ctx);
                        },
                    )
                    .platform_output
                    .accesskit_update
                    .expect("dialog tree")
                    .nodes
                    .into_iter()
                    .filter_map(|(_, node)| node.label().map(str::to_owned))
                    .collect::<Vec<_>>()
            };
            for width in [410., 780.] {
                frame(width, vec![]);
                let labels = frame(width, vec![]);
                for label in [tr("Решить позже"), tr("Перенести выбранное")]
                {
                    assert!(
                        labels.iter().any(|s| s == label),
                        "{label} missing at {width} in {labels:?}"
                    );
                }
            }
            frame(
                780.,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            let requests = app.requests();
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0].name, "deferImport");
            assert_eq!(app.nav.modal, "legacy");
            app.receive(Event::Result(requests[0].id, Ok(Value::Null)));
            assert!(app.nav.modal.is_empty());
            assert!(app.profile["deferred"] == true);
            assert_eq!(app.data["queue"][0]["id"], "current");
        }
    }
    #[test]
    fn only_a_real_pending_snapshot_opens_once_and_later_is_acknowledged() {
        let mut app = fixture();
        app.profile = json!({"groups":{},"unowned":["missing","cloud-private"]});
        app.legacy_offer();
        assert!(app.nav.modal.is_empty() && app.files.legacy.is_none());
        let mut app = legacy();
        assert_eq!(app.nav.modal, "legacy");
        app.legacy_later();
        app.legacy_later();
        let defer = request(&mut app, "deferImport");
        assert_eq!(defer.args, json!([]));
        app.receive(Event::Result(defer.id, Err("fixture".into())));
        assert!(app.files.legacy.as_ref().unwrap().error);
        assert_eq!(app.nav.modal, "legacy");
        app.legacy_later();
        let retry = request(&mut app, "deferImport");
        app.receive(Event::Result(retry.id, Ok(Value::Null)));
        assert!(app.nav.modal.is_empty() && app.files.legacy.is_none());
        app.legacy_offer();
        assert!(app.nav.modal.is_empty());
    }
    #[test]
    fn import_waits_for_previous_writes_and_never_implicitly_replaces_the_queue() {
        let mut app = legacy();
        let state = app.files.legacy.as_ref().unwrap();
        let request_data = state.request(&app).unwrap();
        assert_eq!(
            request_data,
            json!({"groups":["history","statistics","versions"],"files":false,"replace":false})
        );
        app.changed("homeLayout");
        app.legacy_apply();
        app.legacy_apply();
        let writes = app.requests();
        assert!(writes.iter().all(|r| r.name != "importSelected"));
        let save = writes.iter().find(|r| r.name == "storageWrite").unwrap().id;
        app.receive(Event::Result(save, Ok(Value::Null)));
        let import = request(&mut app, "importSelected");
        assert_eq!(import.args[0], request_data);
        app.receive(Event::Result(import.id, Ok(Value::Null)));
        let _ = request(&mut app, "open");
    }
    #[test]
    fn file_assignment_is_explicit_filtered_and_revalidated_when_device_rows_change() {
        let mut app = legacy();
        let state = app.files.legacy.as_mut().unwrap();
        assert_eq!(state.eligible, vec![0, 1]);
        state.mode = "some".into();
        state.search = "NoVa".to_owned();
        assert!(!state.apply_filter(rows(&app.data["files"])));
        assert_eq!(state.matches, [1]);
        state.selected_files.insert(1);
        state.selected.insert("queue");
        let req = app.files.legacy.as_ref().unwrap().request(&app).unwrap();
        assert_eq!(req["files"], json!(["two"]));
        assert_eq!(req["replace"], true);
        app.files.legacy.as_mut().unwrap().mode = "all".into();
        let req = app.files.legacy.as_ref().unwrap().request(&app).unwrap();
        assert_eq!(req["files"], json!(["one", "two"]));
        app.revise("queue");
        assert!(app.files.legacy.as_ref().unwrap().request(&app).is_none());
        app.legacy_tick();
        assert!(
            !app.files
                .legacy
                .as_ref()
                .unwrap()
                .selected
                .contains("queue")
        );
        app.files.revision += 1;
        app.data["files"].as_array_mut().unwrap().swap(0, 1);
        assert!(app.files.legacy.as_ref().unwrap().request(&app).is_none());
        app.legacy_tick();
        let next = app.files.legacy.as_ref().unwrap();
        assert_eq!(next.mode, "later");
        assert!(next.selected_files.is_empty());
    }

    #[test]
    fn migration_for_a_large_profile_yields_between_batches_and_never_selects_unknown_keys() {
        let mut app = fixture();
        let n = STEP * 3 + 12;
        app.data["files"] = Value::Array((0..n).map(|k| json!({"file":format!("f{k}")})).collect());
        app.profile =
            json!({"unowned":(0..n).map(|k|format!("f{k}")).collect::<Vec<_>>(),"groups":{}});
        app.legacy_offer();
        assert!(app.nav.modal.is_empty());
        assert!(!app.files.legacy.as_ref().unwrap().ready);
        for _ in 0..n {
            app.legacy_tick();
            if app.files.legacy.as_ref().unwrap().ready {
                break;
            }
        }
        let state = app.files.legacy.as_mut().unwrap();
        assert_eq!(state.eligible.len(), n);
        assert_eq!(app.nav.modal, "legacy");
        assert!(!state.available());
        state.mode = "all".into();
        let req = app.files.legacy.as_ref().unwrap().request(&app).unwrap();
        assert_eq!(req["files"], true);
        assert!(app.requests().is_empty());
    }
}
