//! The installed MSI owns the bytes and verifies the hand-off. UI jobs are
//! profile-scoped. Only a status read may be retried after a lost response.
use crate::{Luma, kit::*, string};
use eframe::egui::{ProgressBar, Ui};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const REPO: &str = "kyomi-ml/Luma";
const START: Duration = Duration::from_secs(4);
const DAY: Duration = Duration::from_secs(86400);

fn automatic(settings: &Value) -> bool {
    settings["updates"] == true
        && [REPO, "kyomi-ml/noctlume"]
            .iter()
            .any(|v| v.eq_ignore_ascii_case(string(&settings["repo"])))
}
fn working(phase: &str) -> bool {
    matches!(phase, "checking" | "downloading" | "verifying")
}
fn explanation(key: &str) -> &'static str {
    match key {
        "unsupported" => "Обновление в плеере доступно после установки через MSI.",
        "version" => "Версия изменилась. Проверьте обновления ещё раз.",
        "network" => "Не удалось скачать обновление. Проверьте соединение и повторите попытку.",
        "rateLimited" => "Сервис GitHub временно ограничил запросы. Проверьте обновления позже.",
        "metadata" => "Не удалось подтвердить версию установщика.",
        "integrity" => "Проверка SHA-256 не пройдена. Установка отменена.",
        "storage" => "Не удалось записать MSI. Проверьте свободное место.",
        "cleanup" => "Не удалось удалить MSI. Закройте файл и повторите удаление.",
        "handoff" => {
            "Не удалось установить обновление. Закройте другие окна плеера и повторите попытку."
        }
        "previous" => "Обновление не завершилось. Прежняя версия осталась на компьютере.",
        "cancelledPrevious" => "Установка отменена. Прежняя версия осталась на компьютере.",
        "installer" => "Не удалось проверить, какая версия осталась после установки.",
        "installCancelled" => "Установка отменена. Прежнюю версию не удалось проверить.",
        "reboot" => "Чтобы завершить обновление, перезагрузите компьютер.",
        "restart" => "После установки плеер не смог запуститься автоматически.",
        _ => "Служба обновлений занята. Повторите попытку.",
    }
}
#[derive(Default)]
pub(super) struct State {
    status: Value,
    release: Value,
    generation: u64,
    request: Option<(Instant, bool)>,
    poll: Option<Instant>,
    retries: u8,
    initial: bool,
    unavailable: bool,
    checking: bool,
    error: String,
    next: Option<Instant>,
    restart: bool,
    cancel_requested: bool,
}
impl State {
    fn phase(&self) -> &str {
        string(&self.status["phase"])
    }
    fn locked(&self) -> bool {
        self.checking || self.request.is_some() || self.unavailable
    }
    fn allow_check(&self) -> bool {
        !self.status.is_null()
            && !self.locked()
            && !working(self.phase())
            && !matches!(
                self.phase(),
                "ready" | "cleanup" | "installing" | "confirming"
            )
    }
    fn auto_install(&self, settings: &Value) -> bool {
        self.status["supported"] == true && automatic(settings) && settings["autoInstall"] == true
    }
    fn failed_read(&mut self, now: Instant) {
        self.generation += 1;
        self.request = None;
        self.poll = [500, 1400]
            .get(self.retries as usize)
            .map(|&ms| now + Duration::from_millis(ms));
        if self.poll.is_none() {
            self.error = explanation("busy").into();
            self.unavailable = true;
        }
        self.retries = self.retries.saturating_add(1);
    }
}
impl Luma {
    pub(super) fn updates_init(&mut self) {
        self.updates = State {
            initial: true,
            ..Default::default()
        };
        self.update_command("updateStatus");
    }
    fn update_command(&mut self, name: &'static str) {
        let now = Instant::now();
        let state = &mut self.updates;
        if state.request.is_some() || self.storage.pending_close {
            return;
        }
        // An exit can overtake the cancel response. The user's intent takes
        // precedence even when that response is lost.
        if name == "updateCancel" {
            state.cancel_requested = true;
            state.restart = false;
        } else if name == "updateDownload" {
            state.cancel_requested = false;
        }
        state.generation += 1;
        let rev = state.generation;
        let read = name == "updateStatus";
        state.request = Some((now, read));
        state.poll = None;
        state.error.clear();
        state.unavailable = false;
        let args = match name {
            "updateDownload" => json!([state.release["latest"]]),
            "updateStatus" if state.initial => json!(["profileReady"]),
            _ => json!([]),
        };
        self.call(name, args, move |app, response| {
            let state = &mut app.updates;
            if state.generation != rev {
                return;
            }
            let current = Instant::now();
            let Ok(result) = response else {
                if read {
                    state.failed_read(current)
                } else {
                    state.request = None;
                    state.unavailable = true;
                    state.error = explanation("busy").into();
                }
                return;
            };
            let first = state.initial;
            let old = state.phase().to_string();
            state.status = result;
            state.retries = 0;
            state.request = None;
            state.initial = false;
            if working(state.phase()) {
                state.poll = Some(current + Duration::from_millis(500));
            }
            if first && automatic(app.settings()) {
                let delay = if app.updates.phase() == "error" {
                    DAY
                } else {
                    START
                };
                app.updates.next = Some(current + delay);
            }
            let state = &app.updates;
            if old != state.phase() {
                let version = string(&state.status["version"]);
                match state.phase() {
                    "ready" => app.notice(format!("{} · {version}", tr("Обновление готово"))),
                    "updated" => app.notice(format!("{} {version}", tr("Установлена версия"))),
                    "error" | "cleanup" => app.notice(explanation(string(&state.status["error"]))),
                    _ => {}
                }
            }
        });
    }
    pub(super) fn updates_tick(&mut self) {
        if self.storage.exit || self.storage.reload || self.storage.pending_close {
            return;
        }
        let now = Instant::now();
        if let Some((started, true)) = self.updates.request
            && now.saturating_duration_since(started) >= Duration::from_secs(5)
        {
            self.updates.failed_read(now);
        }
        if let Some(poll) = self.updates.poll {
            if now >= poll {
                self.update_command("updateStatus")
            } else {
                crate::motion::repaint_in(&self.context, poll - now)
            }
        }
        if let Some(next) = self.updates.next {
            if now >= next && automatic(self.settings()) {
                self.updates.next = Some(now + DAY);
                self.check_update(true);
            } else if next > now {
                crate::motion::repaint_in(&self.context, next - now)
            }
        }
    }
    fn check_update(&mut self, background: bool) {
        if !self.updates.allow_check() {
            return;
        }
        self.updates.checking = true;
        self.updates.release = Value::Null;
        self.updates.error.clear();
        self.call("checkVersion", json!([]), move |app, result| {
            app.updates.checking = false;
            if app.storage.exit || app.storage.reload || (background && !automatic(app.settings()))
            {
                return;
            }
            match result {
                Err(error) => app.updates.error = error,
                Ok(info) => {
                    app.updates.release = info;
                    if app.updates.release["update"] != true {
                        return;
                    }
                    if background {
                        app.notice(format!(
                            "{} {} {}",
                            tr("Доступна версия"),
                            string(&app.updates.release["latest"]),
                            tr("· Настройки → Хранилище")
                        ));
                    }
                    if app.updates.auto_install(app.settings())
                        && app.updates.release["sha256"].is_string()
                    {
                        app.update_command("updateDownload");
                    }
                }
            }
        });
    }
    // Called only when the last write (including the current position) succeeded.
    // Re-read progress at this boundary. A download can finish between two polls.
    pub(super) fn exit_after_flush(&mut self) {
        self.storage.pending_close = true;
        let restart = std::mem::take(&mut self.updates.restart);
        self.updates.generation += 1;
        if !restart
            && (self.updates.cancel_requested || !self.updates.auto_install(self.settings()))
        {
            self.fire("exitAfterSave", json!([]));
            return;
        }
        self.call("updateStatus", json!([]), move |app, response| {
            if let Ok(status) = response
                && status["phase"] == "ready"
                && status["version"].is_string()
            {
                app.call(
                    "updateInstall",
                    json!([status["version"], restart]),
                    |app, response| match response {
                        Ok(status) if status["phase"] == "installing" => {
                            app.fire("exitAfterSave", json!([]))
                        }
                        result => app.failed_install(result.ok()),
                    },
                );
            } else if restart {
                app.failed_install(None)
            } else {
                app.fire("exitAfterSave", json!([]))
            }
        });
    }
    fn failed_install(&mut self, status: Option<Value>) {
        self.storage.pending_close = false;
        self.storage.exit = false;
        self.updates.request = None;
        self.updates.poll = None;
        self.updates.status =
            status.unwrap_or_else(|| json!({"supported":true,"phase":"error","error":"handoff"}));
        self.notice(explanation(string(&self.updates.status["error"])));
        self.fire("showSaveError", json!([]));
    }
    pub(super) fn reset_install(&mut self) {
        self.updates.restart = false;
    }
    pub(super) fn update_view(&mut self, ui: &mut Ui) {
        ui.heading(format!("Luma {}", env!("CARGO_PKG_VERSION")));
        let mut enabled = automatic(self.settings());
        let mut auto = enabled && self.settings()["autoInstall"] == true;
        if check(
            ui,
            "Проверять обновления при запуске и раз в сутки",
            &mut enabled,
        ) {
            self.set("updates", json!(enabled));
            self.set("repo", json!(REPO));
            if !enabled {
                auto = false;
                self.set("autoInstall", json!(false));
            }
            self.updates.next = enabled.then(|| Instant::now() + START);
        }
        let status = self.updates.status.clone();
        let supported = status["supported"] == true;
        if supported
            && check(
                ui,
                "Загружать автоматически и устанавливать при выходе",
                &mut auto,
            )
        {
            self.set("updates", json!(true));
            self.set("repo", json!(REPO));
            self.set("autoInstall", json!(auto));
            self.updates.next = Some(Instant::now() + START);
        }
        if !status.is_null() {
            message(
                ui,
                if supported {
                    "Новые версии скачиваются с GitHub. Перед установкой плеер сверит SHA-256 и сохранит вашу очередь."
                } else {
                    explanation("unsupported")
                },
            );
        }
        let release = self.updates.release.clone();
        let available = release["update"] == true;
        let phase = string(&status["phase"]);
        let busy = working(phase);
        let ready = phase == "ready";
        ui.horizontal_wrapped(|ui| {
            if self.updates.unavailable {
                if action(ui, "Повторить") {
                    self.updates.retries = 0;
                    self.update_command("updateStatus");
                }
            } else if ui
                .add_enabled_ui(self.updates.allow_check(), |ui| {
                    action(ui, "Проверить обновления")
                })
                .inner
            {
                self.check_update(false);
            }
            if action(ui, "Релиз на GitHub") {
                self.action("openLink", json!(["releases", release["latest"]]));
            }
        });
        if !self.updates.error.is_empty() {
            message(ui, &self.updates.error)
        } else if matches!(phase, "error" | "cleanup") {
            let error = string(&status["error"]);
            message(ui, explanation(error));
            if matches!(
                error,
                "installer" | "installCancelled" | "handoff" | "previous"
            ) {
                message(
                    ui,
                    "Откройте релиз на GitHub и повторно запустите установщик MSI.",
                );
            }
        }
        if self.updates.checking {
            message(ui, "Проверяю обновления…");
        } else if ready {
            message(
                ui,
                &format!(
                    "{} · {} · {}",
                    tr("Обновление готово"),
                    string(&status["version"]),
                    tr("SHA-256 совпадает")
                ),
            );
            if auto {
                message(
                    ui,
                    "Обновление установится при выходе из плеера. Сворачивание в трей не завершает работу.",
                )
            }
        } else if phase == "installing" || self.storage.pending_close {
            message(ui, "Устанавливаю обновление…");
        } else if busy {
            match phase {
                "checking" => message(ui, "Проверяю установщик…"),
                "verifying" => message(ui, "Проверяю SHA-256…"),
                _ => {
                    let total = status["total"].as_u64().unwrap_or_default().max(1);
                    let done = status["received"].as_u64().unwrap_or_default().min(total);
                    message(ui, "Загрузка MSI");
                    ui.add(ProgressBar::new(done as f32 / total as f32).show_percentage());
                }
            }
        } else if available {
            message(
                ui,
                &format!("{} {}", tr("Доступна версия"), string(&release["latest"])),
            );
        } else if release["latest"].is_string() {
            message(ui, "Новых версий не найдено");
        }
        if phase == "updated" {
            if status["restartFailed"] == true {
                message(ui, explanation("restart"));
            }
            if status["profileVerified"] == true {
                message(ui, "Профиль и медиатека открылись успешно.");
            }
        } else if phase == "cancelled" {
            message(ui, "Загрузка отменена");
        }
        ui.add_enabled_ui(!self.updates.locked() && !self.storage.exit, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ready && action(ui, "Установить и перезапустить") {
                    self.updates.restart = true;
                    self.close();
                }
                if (ready || busy || phase == "cleanup")
                    && action(
                        ui,
                        if ready || phase == "cleanup" {
                            "Удалить загрузку"
                        } else {
                            "Отменить загрузку"
                        },
                    )
                {
                    self.update_command("updateCancel")
                }
                if self.updates.allow_check()
                    && release["sha256"].is_string()
                    && (!supported || available)
                {
                    if action(
                        ui,
                        if supported {
                            "Скачать обновление"
                        } else {
                            "Скачать MSI x64"
                        },
                    ) {
                        if supported {
                            self.update_command("updateDownload")
                        } else {
                            self.action("openLink", json!(["msi", release["latest"]]))
                        }
                    }
                    message(
                        ui,
                        &format!(
                            "Luma {} · {} {}",
                            string(&release["latest"]),
                            release["size"]
                                .as_u64()
                                .unwrap_or_default()
                                .div_ceil(1048576),
                            tr("МБ")
                        ),
                    );
                }
            });
        });
        let hash = if busy || ready {
            string(&status["sha256"])
        } else {
            string(&release["sha256"])
        };
        if !hash.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if action(ui, "Скопировать SHA-256") {
                    ui.ctx().copy_text(hash.into());
                }
                ui.monospace(hash);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, Request};
    fn app() -> Luma {
        let mut a = Luma::with_context(Default::default(), Default::default());
        a.epoch = 5;
        a.ready = true;
        a
    }
    fn pop(a: &mut Luma, op: &str) -> Request {
        let mut requests = a.requests();
        assert_eq!(requests.iter().filter(|v| v.name == op).count(), 1, "{op}");
        requests.remove(requests.iter().position(|v| v.name == op).unwrap())
    }
    fn answer(a: &mut Luma, req: Request, v: Value) {
        a.receive(Event::Result(req.id, Ok(v)))
    }
    #[test]
    fn stored_failure_delays_but_does_not_disable_daily_checks() {
        let mut a = app();
        a.updates_init();
        let req = pop(&mut a, "updateStatus");
        let before = Instant::now();
        answer(
            &mut a,
            req,
            json!({"supported":true,"phase":"error","error":"network"}),
        );
        assert!(a.updates.next.unwrap() >= before + DAY);
        a.updates.next = Some(before);
        a.updates_tick();
        a.updates_tick();
        pop(&mut a, "checkVersion");
    }
    #[test]
    fn exit_does_not_arm_an_update_while_cancellation_is_pending() {
        let mut a = app();
        a.data["settings"]["autoInstall"] = json!(true);
        a.updates.status = json!({"supported":true,"phase":"ready","version":"4.0.5"});
        a.update_command("updateCancel");
        let cancel = pop(&mut a, "updateCancel");
        a.close();
        let sent = a.requests();
        assert!(sent.iter().any(|r| r.name == "exitAfterSave"));
        assert!(
            !sent
                .iter()
                .any(|r| matches!(r.name.as_str(), "updateStatus" | "updateInstall"))
        );
        answer(&mut a, cancel, json!({"phase":"cancelled"}));
        assert!(!a.requests().iter().any(|r| r.name == "updateInstall"));
    }
    #[test]
    fn opt_out_and_upgrade_compatibility() {
        for (repo, enabled) in [
            ("", false),
            ("other/Luma", false),
            ("KYOMI-ML/Noctlume", true),
            (REPO, true),
        ] {
            assert_eq!(automatic(&json!({"updates":true,"repo":repo})), enabled);
            assert!(!automatic(&json!({"updates":false,"repo":repo})));
        }
        let mut a = app();
        a.data["settings"]["repo"] = json!("");
        a.updates_init();
        let req = pop(&mut a, "updateStatus");
        assert_eq!(req.args, json!(["profileReady"]));
        answer(&mut a, req, json!({"supported":true,"phase":"idle"}));
        assert!(a.updates.next.is_none());
        a.check_update(false);
        pop(&mut a, "checkVersion");
    }
    #[test]
    fn no_side_effects_for_late_or_duplicate_results() {
        let mut a = app();
        a.data["settings"]["autoInstall"] = json!(true);
        a.updates_init();
        let req = pop(&mut a, "updateStatus");
        answer(&mut a, req, json!({"supported":true,"phase":"idle"}));
        a.updates.next = Some(Instant::now());
        a.updates_tick();
        a.check_update(false);
        let req = pop(&mut a, "checkVersion");
        a.data["settings"]["updates"] = json!(false);
        answer(
            &mut a,
            req,
            json!({"update":true,"latest":"4.0.1","sha256":"abc"}),
        );
        assert!(a.requests().is_empty());
        a.data["settings"]["updates"] = json!(true);
        a.check_update(false);
        let req = pop(&mut a, "checkVersion");
        answer(
            &mut a,
            req,
            json!({"update":true,"latest":"4.0.1","sha256":"abc"}),
        );
        let req = pop(&mut a, "updateDownload");
        assert_eq!(req.args, json!(["4.0.1"]));
        a.receive(Event::Result(req.id, Err("response lost".into())));
        a.updates_tick();
        assert!(a.updates.unavailable && a.requests().is_empty());
    }
    #[test]
    fn bounded_status_reads_ignore_late_result() {
        let mut a = app();
        a.updates_init();
        let late = pop(&mut a, "updateStatus");
        a.updates.request = Some((Instant::now() - Duration::from_secs(8), true));
        a.updates_tick();
        answer(&mut a, late, json!({"phase":"ready"}));
        assert!(a.updates.status.is_null());
        for _ in 0..2 {
            a.updates.poll = Some(Instant::now());
            a.updates_tick();
            let req = pop(&mut a, "updateStatus");
            a.receive(Event::Result(req.id, Err("busy".into())));
        }
        assert!(a.updates.unavailable && a.updates.poll.is_none());
    }
    #[test]
    fn update_waits_for_profile_write_and_checks_ready_at_exit() {
        let mut a = app();
        a.data["settings"]["autoInstall"] = json!(true);
        a.updates.status = json!({"supported":true,"phase":"verifying"});
        a.changed("settings");
        a.close();
        assert!(
            !a.channel
                .outgoing
                .iter()
                .any(|r| r.name == "exitAfterSave" || r.name == "updateInstall")
        );
        let req = pop(&mut a, "storageWrite");
        answer(&mut a, req, json!(true));
        let req = pop(&mut a, "updateStatus");
        answer(
            &mut a,
            req,
            json!({"supported":true,"phase":"ready","version":"4.0.1"}),
        );
        let req = pop(&mut a, "updateInstall");
        assert_eq!(req.args, json!(["4.0.1", false]));
        answer(&mut a, req, json!({"phase":"installing"}));
        pop(&mut a, "exitAfterSave");
    }
    #[test]
    fn failed_install_allows_user_to_retry() {
        let mut a = app();
        a.updates.restart = true;
        a.close();
        let req = pop(&mut a, "updateStatus");
        answer(&mut a, req, json!({"phase":"ready","version":"4.0.1"}));
        let req = pop(&mut a, "updateInstall");
        assert_eq!(req.args, json!(["4.0.1", true]));
        answer(
            &mut a,
            req,
            json!({"supported":true,"phase":"error","error":"integrity"}),
        );
        assert!(!a.storage.exit && !a.storage.pending_close);
        assert!(a.updates.allow_check());
        assert!(!a.requests().iter().any(|r| r.name == "exitAfterSave"));
    }
}
