//! Windows and classic web use the same device authorization service. Native
//! requests additionally carry an attempt ID to reject late codes and errors.
use super::*;

#[derive(Default)]
pub(super) struct Login {
    sequence: Option<u64>,
    state: Phase,
    copying: bool,
    copied: bool,
    opening: bool,
}
#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Waiting(Instant),
    Code {
        code: String,
        until: Instant,
        deadline: u64,
    },
    Failed(String),
}
fn remaining(until: Instant, deadline: u64) -> Duration {
    until
        .saturating_duration_since(Instant::now())
        .min(Duration::from_millis(deadline.saturating_sub(millis())))
}
fn retry_message() -> &'static str {
    say(
        "Код больше не действует. Запросите новый код.",
        "The code has expired. Request a new one.",
    )
}
fn attempts(id: u64) -> Value {
    json!([{"requestId":id}])
}

impl Luma {
    pub(crate) fn begin_login(&mut self) {
        if let Some(previous) = self.catalog_state.login.sequence {
            if matches!(self.catalog_state.login.state, Phase::Waiting(_)) {
                return;
            }
            self.fire("stopLogin", attempts(previous));
        }
        if self.nav.modal != "login" {
            self.modal("login");
        }
        let id = self.channel.next + 1;
        self.catalog_state.login = Login {
            sequence: Some(id),
            state: Phase::Waiting(Instant::now()),
            ..Default::default()
        };
        self.remote["code"] = Value::Null;
        self.call("login", attempts(id), move |app, response| {
            if app.catalog_state.login.sequence == Some(id)
                && let Err(error) = response
            {
                app.catalog_state.login.state = Phase::Failed(error);
            }
        });
    }
    pub(crate) fn login_event(&mut self, topic: &str, value: Value) {
        let Some(id) = self.catalog_state.login.sequence else {
            return;
        };
        if self.nav.modal != "login"
            || value["requestId"]
                .as_u64()
                .is_some_and(|request| request != id)
        {
            return;
        }
        let state = &mut self.catalog_state.login.state;
        match topic {
            "code" if matches!(state, Phase::Waiting(_)) => {
                let code = string(&value["code"]).trim();
                let expires = value["expires"].as_u64().unwrap_or_default();
                if code.is_empty()
                    || code.chars().any(char::is_control)
                    || code.len() > 128
                    || !(1..=2_147_483).contains(&expires)
                {
                    *state = Phase::Failed(retry_message().to_owned());
                    self.fire("stopLogin", attempts(id));
                    return;
                }
                *state = Phase::Code {
                    code: code.into(),
                    until: Instant::now() + Duration::from_secs(expires),
                    deadline: millis().saturating_add(expires * 1000),
                };
            }
            "authError" => {
                let message = value["error"]
                    .as_str()
                    .or_else(|| value.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| retry_message());
                *state = Phase::Failed(message.to_owned());
            }
            _ => {}
        }
    }

    /// The caller closes the modal after Cancel. Success may arrive after an
    /// unrelated dialog opens, so only dismiss the matching login surface.
    pub(crate) fn login_cancel(&mut self) {
        if let Some(id) = self.catalog_state.login.sequence.take() {
            self.fire("stopLogin", attempts(id));
        }
        self.catalog_state.login = Default::default();
        self.remote["code"] = Value::Null;
    }
    pub(crate) fn login_complete(&mut self) {
        self.catalog_state.login = Default::default();
        self.remote["code"] = Value::Null;
        if self.nav.modal == "login" {
            self.modal("");
        }
    }
    pub(super) fn tick_login(&mut self) {
        let Some(id) = self.catalog_state.login.sequence else {
            return;
        };
        if self.nav.modal != "login" {
            self.login_cancel();
            return;
        }
        let wait = match &self.catalog_state.login.state {
            Phase::Code {
                until, deadline, ..
            } => remaining(*until, *deadline).min(Duration::from_secs(1)),
            Phase::Waiting(started) => Duration::from_secs(35).saturating_sub(started.elapsed()),
            _ => return,
        };
        if wait.is_zero() {
            self.catalog_state.login.state = Phase::Failed(retry_message().to_owned());
            self.fire("stopLogin", attempts(id));
        } else {
            crate::motion::repaint_in(&self.context, wait);
        }
    }

    fn perform_login_action(&mut self, copy: bool) {
        let login = &mut self.catalog_state.login;
        let Some(id) = login.sequence else { return };
        let Phase::Code {
            code,
            until,
            deadline,
        } = &login.state
        else {
            return;
        };
        if remaining(*until, *deadline).is_zero() {
            return;
        }
        let (command, args) = if copy {
            if login.copying {
                return;
            }
            login.copying = true;
            ("copyCode", json!([code]))
        } else {
            if login.opening {
                return;
            }
            login.opening = true;
            ("openLink", json!(["login"]))
        };
        self.call(command, args, move |app, response| {
            let login = &mut app.catalog_state.login;
            if login.sequence != Some(id) {
                return;
            }
            if copy {
                login.copying = false;
                login.copied = response.is_ok()
            } else {
                login.opening = false
            }
            if let Err(message) = response {
                app.notice(message);
            }
        });
    }
    pub(crate) fn login_view(&mut self, ui: &mut Ui) {
        self.tick_login();
        ui.spacing_mut().item_spacing = vec2(8., 11.);
        ui.add_space(5.);
        let mut retry = false;
        let mut copy = false;
        let mut open = false;
        let login = &self.catalog_state.login;
        match &login.state {
            Phase::Waiting(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    message(ui, say("Получаем код…", "Requesting a code…"));
                });
            }
            Phase::Code {
                code,
                until,
                deadline,
            } => {
                message(
                    ui,
                    say(
                        "Откройте ya.ru/device и введите этот код. Подтвердите вход в своём аккаунте Яндекса.",
                        "Open ya.ru/device and enter this code. Confirm the sign-in with your Yandex account.",
                    ),
                );
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 86.), Sense::hover());
                let id = ui.make_persistent_id("yandex-login-copy");
                let hover = if login.copying {
                    false
                } else {
                    let name = say("Скопировать код", "Copy code");
                    let response = hit(ui, r, id, name, Sense::click()).on_hover_text(name);
                    copy = response.clicked();
                    response.hovered()
                };
                let glow = anim(ui.ctx(), id.with("hover"), hover, 0.14);
                let p = ui.painter();
                p.rect_filled(r, 16., white(13 + (glow * 12.) as u8));
                let size = if width(p, code, 31., true) < r.width() - 20. {
                    31.
                } else {
                    20.
                };
                let w = width(p, code, size, true).min(r.width() - 20.);
                line(
                    p,
                    center(r.center() - vec2(0., 11.), w + 1., 40.),
                    code,
                    size,
                    true,
                    WHITE,
                );
                let seconds = remaining(*until, *deadline).as_secs_f64().ceil();
                text(
                    p,
                    r.center() + vec2(0., 20.),
                    Align2::CENTER_CENTER,
                    &format!(
                        "{} · {}",
                        say("Код действует", "Code valid for"),
                        clock(seconds)
                    ),
                    13.,
                    false,
                    MUTED,
                );
                ui.horizontal_wrapped(|ui| {
                    copy |= ui
                        .add_enabled_ui(!login.copying, |ui| {
                            pill(
                                ui,
                                if login.copied { "Check" } else { "Copy" },
                                if login.copied {
                                    say("Код скопирован", "Code copied")
                                } else {
                                    say("Скопировать код", "Copy code")
                                },
                                false,
                            )
                        })
                        .inner;
                    open = ui
                        .add_enabled_ui(!login.opening, |ui| {
                            pill(
                                ui,
                                "ArrowUpLeft",
                                say("Открыть Яндекс", "Open Yandex"),
                                true,
                            )
                        })
                        .inner;
                });
                message(
                    ui,
                    say(
                        "Не передавайте код другим людям.",
                        "Do not share this code with anyone.",
                    ),
                );
            }
            Phase::Failed(error) => {
                message(ui, error);
                retry = pill(
                    ui,
                    "RefreshCw",
                    say("Запросить новый код", "Request a new code"),
                    true,
                );
            }
            Phase::Idle => retry = pill(ui, "UserRound", say("Получить код", "Get a code"), true),
        }
        if copy {
            self.perform_login_action(true)
        }
        if open {
            self.perform_login_action(false)
        }
        if retry {
            self.begin_login();
        }
        if pill(ui, "", say("Отмена", "Cancel"), false) {
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, ok, take};
    use super::*;
    #[test]
    fn classic_code_event_reaches_the_native_copy_target_once() {
        let mut app = fixture();
        app.ready = true;
        app.begin_login();
        let req = take(&mut app, "login");
        ok(&mut app, req.id, json!(true));
        app.receive(crate::Event::Notify(
            "code".into(),
            json!({"code":"TEST","expires":200}),
        ));
        assert!(matches!(app.catalog_state.login.state, Phase::Code { .. }));
        let ctx = app.context.clone();
        let frame = |app: &mut Luma, events| {
            let mut id = Id::NULL;
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 328., 440.)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        id = ui.make_persistent_id("yandex-login-copy");
                        app.login_view(ui);
                    });
                },
            );
            ctx.read_response(id).map(|response| response.rect.center())
        };
        let pos = frame(&mut app, Vec::new()).unwrap();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![Event::PointerMoved(pos), button(true)]);
        frame(&mut app, vec![button(false)]);
        app.perform_login_action(true);
        let pending = app.requests();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].name, "copyCode");
        assert_eq!(pending[0].args, json!(["TEST"]));
        app.login_cancel();
        ok(&mut app, pending[0].id, json!(true));
        assert!(!app.catalog_state.login.copied);
        app.receive(crate::Event::Notify("authError".into(), json!("Stale")));
        assert!(matches!(app.catalog_state.login.state, Phase::Idle));
    }

    #[test]
    fn native_login_ignores_late_code_and_error_then_retries() {
        let mut app = fixture();
        app.begin_login();
        app.begin_login();
        let initial = take(&mut app, "login");
        assert_eq!(initial.args, attempts(initial.id));
        app.login_cancel();
        app.modal("");
        assert_eq!(take(&mut app, "stopLogin").args, attempts(initial.id));
        app.login_event(
            "code",
            json!({"requestId":initial.id,"code":"TEST","expires":200}),
        );
        assert!(app.nav.modal.is_empty());
        app.begin_login();
        let current = take(&mut app, "login");
        app.login_event("authError", json!({"requestId":initial.id,"error":"Stale"}));
        assert!(matches!(app.catalog_state.login.state, Phase::Waiting(_)));
        app.login_event(
            "authError",
            json!({"requestId":current.id,"error":"Denied"}),
        );
        assert!(matches!(&app.catalog_state.login.state,Phase::Failed(s) if s=="Denied"));
        app.begin_login();
        let retry = take(&mut app, "login");
        app.login_event(
            "code",
            json!({"requestId":retry.id,"code":"TEST","expires":200}),
        );
        app.perform_login_action(false);
        assert_eq!(take(&mut app, "openLink").args, json!(["login"]));
        app.perform_login_action(true);
        let copy = take(&mut app, "copyCode");
        assert_eq!(copy.args, json!(["TEST"]));
        ok(&mut app, copy.id, json!(true));
        assert!(app.catalog_state.login.copied);
        app.login_complete();
        assert!(app.nav.modal.is_empty() && app.catalog_state.login.sequence.is_none());
        assert!(!app.data.to_string().contains("TEST"));
        assert!(!app.temp.to_string().contains("TEST"));
    }
    #[test]
    fn expired_code_never_reaches_clipboard() {
        let mut app = fixture();
        app.begin_login();
        let req = take(&mut app, "login");
        app.login_event(
            "code",
            json!({"requestId":req.id,"code":"TEST","expires":20}),
        );
        if let Phase::Code { deadline, .. } = &mut app.catalog_state.login.state {
            *deadline = 0;
        }
        app.perform_login_action(true);
        assert!(app.requests().is_empty());
        app.tick_login();
        assert!(matches!(app.catalog_state.login.state, Phase::Failed(_)));
        assert_eq!(take(&mut app, "stopLogin").args, attempts(req.id));
    }
}
