//! One source of truth for the footer, queue and signal inspector.
//! Upstream messages and local file names never become a status label.
use crate::{Luma, kit::*, string};
use eframe::egui::*;
use serde_json::{Value, json};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Reading,
    Requesting,
    Output,
    Decoding,
    Retrying(u8),
    Waiting,
    Stalled,
    Missing,
    Offline,
    Timeout,
    Unavailable,
    Decode,
    Login,
    Device,
    Limit,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Action {
    Cancel,
    Locate,
    Resume,
    Outputs,
    Account,
    Retry,
}

fn local(ru: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { ru }
}

impl Stage {
    fn message(self) -> Cow<'static, str> {
        match self {
            Self::Reading => local("Открытие файла", "Opening file"),
            Self::Requesting => local("Получение потока", "Requesting stream"),
            Self::Output => local("Подключение аудиовыхода", "Connecting audio output"),
            Self::Decoding => local("Подготовка звука", "Preparing audio"),
            Self::Waiting => local("Поиск следующей записи", "Finding the next track"),
            Self::Retrying(n) => {
                return format!("{} · {n}/3", local("Восстановление связи", "Reconnecting")).into();
            }
            Self::Stalled => local("Загрузка приостановлена", "Playback stalled"),
            Self::Missing => local("Файл недоступен", "File unavailable"),
            Self::Offline => local("Нет связи", "Connection lost"),
            Self::Timeout => local("Нет ответа", "No response"),
            Self::Unavailable => local("Трек недоступен", "Track unavailable"),
            Self::Decode => local("Не удалось прочитать аудио", "Could not decode audio"),
            Self::Login => local("Проверьте вход в Яндекс", "Check Yandex sign-in"),
            Self::Device => local("Проверьте аудиовыход", "Check audio output"),
            Self::Limit => local("Очередь остановлена", "Queue paused"),
        }
        .into()
    }
    fn short(self) -> Cow<'static, str> {
        match self {
            Self::Reading => local("Файл…", "Opening…"),
            Self::Requesting => local("Поток…", "Stream…"),
            Self::Output => local("Выход…", "Output…"),
            Self::Decoding => local("Подготовка…", "Preparing…"),
            Self::Waiting => local("Поиск…", "Finding…"),
            Self::Retrying(n) => return format!("{} {n}/3", local("Связь", "Retry")).into(),
            Self::Stalled => local("Ожидание…", "Waiting…"),
            Self::Missing => local("Нет файла", "Missing file"),
            Self::Offline => local("Нет связи", "Offline"),
            Self::Timeout => local("Нет ответа", "Timeout"),
            Self::Unavailable => local("Недоступен", "Unavailable"),
            Self::Decode => local("Ошибка", "Audio error"),
            Self::Login => local("Войти", "Sign in"),
            Self::Device => local("Аудиовыход", "Output"),
            Self::Limit => local("Пауза", "Paused"),
        }
        .into()
    }
    fn action(self, app: &Luma) -> Action {
        match self {
            Self::Reading
            | Self::Requesting
            | Self::Output
            | Self::Decoding
            | Self::Waiting
            | Self::Retrying(_)
            | Self::Stalled => Action::Cancel,
            Self::Device if app.sound_device()["id"].is_string() => Action::Resume,
            Self::Device => Action::Outputs,
            Self::Login => Action::Account,
            Self::Missing => Action::Locate,
            _ => Action::Retry,
        }
    }
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Cancel => local("Отменить", "Cancel"),
            Self::Locate => local("Найти файл", "Locate file"),
            Self::Resume => local("Продолжить", "Resume"),
            Self::Outputs => local("Выбрать", "Choose"),
            Self::Account => local("Войти", "Sign in"),
            Self::Retry => local("Повторить", "Retry"),
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Self::Cancel => "X",
            Self::Locate => "FolderSearch",
            Self::Resume => "PlayFill",
            Self::Outputs | Self::Account => "Settings",
            Self::Retry => "RefreshCw",
        }
    }
    fn invoke(self, app: &mut Luma) {
        if !app.interactive() || app.storage.pending_close {
            return;
        }
        match self {
            Self::Cancel => {
                if app.player.continuation.take().is_none() {
                    app.control("pause");
                    app.player.transport = None;
                }
            }
            Self::Locate => app.locate_audio_file(),
            Self::Resume => app.control("play"),
            Self::Outputs | Self::Account => {
                app.nav.prefs = if self == Self::Account {
                    "account"
                } else {
                    "audio"
                }
                .to_owned();
                app.nav.search_settings.clear();
                app.nav.drawer.clear();
                if app.nav.page == "settings" {
                    app.settings_entry();
                } else {
                    app.navigate("settings");
                }
            }
            Self::Retry => {
                if let Some((index, at)) = app.retry_target() {
                    app.retry_slot(index, at);
                } else {
                    app.control("play");
                }
            }
        }
    }
}

impl Luma {
    pub(crate) fn transport_source_ready(&mut self) {
        if !self.player.started && matches!(self.player.transport, Some(Stage::Retrying(_))) {
            self.player.transport = None;
        }
    }
    pub(crate) fn transport_output_paused(&mut self) {
        if self.player.active.is_object() {
            self.player.transport = Some(Stage::Device);
        }
    }
    pub(super) fn resume_output(&mut self) {
        let serial = self.player.serial;
        self.player.loading = true;
        self.player.transport = Some(Stage::Output);
        self.call("resume", json!([]), move |app, result| {
            if app.player.serial == serial
                && app.player.transport == Some(Stage::Output)
                && result.is_err()
            {
                app.player.loading = false;
                app.transport_output_paused();
            }
        });
    }
    pub(super) fn present_failure(&mut self, msg: &str, reason: &str) {
        let kind = if reason.is_empty() {
            luma_queue::playback_failure(&json!(msg), &self.player.active, &Value::Null)
        } else {
            reason
        };
        let mut stage = match kind {
            "missing" => Stage::Missing,
            "timeout" => Stage::Timeout,
            "offline" => Stage::Offline,
            "decode" => Stage::Decode,
            "login" => Stage::Login,
            "deviceError" => Stage::Device,
            _ => Stage::Unavailable,
        };
        if self.settings()["skipUnavailable"] == true
            && !self.player.at_end
            && matches!(stage, Stage::Missing | Stage::Unavailable | Stage::Decode)
        {
            if self.player.consecutive >= 3 {
                stage = Stage::Limit;
            } else if let Some(next) = self.next_with_repeat(0, true)
                && next != self.player.index
            {
                self.notice(local(
                    "Трек недоступен, перехожу к следующему",
                    "Track unavailable, skipping to the next one",
                ));
                self.play_slot(next, 0., "next");
                return;
            }
        }
        self.player.transport = Some(stage);
        self.notice(stage.message());
    }
    fn transport_stage(&self) -> Option<Stage> {
        if self.player.continuation.is_some() {
            return Some(Stage::Waiting);
        }
        if let Some(stage) = self.player.transport {
            return Some(stage);
        }
        if !self.player.loading {
            return None;
        }
        Some(if self.player.started {
            Stage::Stalled
        } else if !self.remote["stream"].is_object() {
            if self.player.active["file"].is_string() {
                Stage::Reading
            } else {
                Stage::Requesting
            }
        } else if self.player.details["serial"] != self.player.serial {
            Stage::Output
        } else {
            Stage::Decoding
        })
    }

    pub(crate) fn transport_panel(&mut self, ui: &mut Ui) -> bool {
        let Some(stage) = self.transport_stage() else {
            return false;
        };
        let button = stage.action(self);
        ui.horizontal_wrapped(|ui| {
            raw_message(ui, &stage.message());
            if action(ui, button.label()) {
                button.invoke(self);
            }
        });
        true
    }

    pub(super) fn dock_transport(&mut self, ui: &mut Ui, r: Rect) -> bool {
        let Some(stage) = self.transport_stage() else {
            return false;
        };
        if !r.is_positive() {
            return true;
        }
        let button = stage.action(self);
        let full = stage.message();
        let action = button.label();
        let p = ui.painter().clone();
        let label = p
            .layout_no_wrap(action.into(), font(11., true), WHITE)
            .size()
            .x
            + 12.;
        let full_width = p
            .layout_no_wrap(full.to_string(), font(11., false), MUTED)
            .size()
            .x;
        let show_label = full_width + label + 6. <= r.width();
        let width = (if show_label { label } else { 24. }).min(r.width());
        let target = rect(r.right() - width, r.top(), width, r.height());
        let short = if full_width + width + 4. <= r.width() {
            full.clone()
        } else {
            stage.short()
        };
        let hint = if button == Action::Resume {
            format!(
                "{} · {} {}",
                full,
                local("Продолжить на", "Resume on"),
                string(&self.sound_device()["name"])
            )
        } else {
            format!("{full} · {action}")
        };
        let id = Id::new(("dock-transport", button, self.player.serial));
        let response = hit(ui, r, id, &hint, Sense::click());
        let hover = anim(ui.ctx(), id.with("hover"), response.hovered(), 0.12);
        let down = anim(
            ui.ctx(),
            id.with("press"),
            response.is_pointer_button_down_on(),
            0.08,
        );
        line(
            &p,
            rect(r.left(), r.top(), r.width() - width - 4., r.height()),
            &short,
            11.,
            false,
            MUTED,
        );
        p.rect_filled(target, 9., white((18. + hover * 18. + down * 14.) as u8));
        if show_label {
            text(
                &p,
                target.center(),
                Align2::CENTER_CENTER,
                action,
                11.,
                true,
                WHITE,
            );
        } else {
            icon(
                &p,
                button.icon(),
                target.center(),
                13. + hover - down,
                WHITE,
            );
        }
        if response.on_hover_text(hint).clicked() {
            button.invoke(self);
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event as HostEvent, Status, rows};

    fn session(file: bool) -> Luma {
        let mut a = Luma::with_context(Context::default(), Default::default());
        a.epoch = 42;
        a.ready = true;
        a.data["history"] = json!([]);
        a.data["journal"] = json!([]);
        let mut track =
            json!({"id":"42","title":"Synthetic recording","artist":"Example","seconds":103});
        if file {
            track["file"] = json!("fixture");
        }
        a.data["queue"] = json!([track]);
        a.restore_player();
        a.select_slot(0, 26.);
        a
    }
    fn state(a: &mut Luma, playing: bool, loading: bool) {
        a.status(Status{serial:a.player.serial,playing,loading,elapsed:26.,duration:103.,peak:[0.;2],spectrum:[0.;64],
            details:json!({"serial":a.player.serial,"device":{"id":"fixture","name":"Synthetic device"}})});
    }

    #[test]
    fn private_failure_retry_keeps_its_scope_even_if_the_setting_has_changed() {
        let mut a = session(false);
        a.set("privateMode", true.into());
        a.player_event(json!({"event":"failed","serial":a.player.serial,"reason":"timeout"}));
        a.set("privateMode", false.into());
        assert_eq!(a.transport_stage(), Some(Stage::Timeout));
        a.control("toggle");
        assert!(a.player.private);
        assert_eq!(a.player.elapsed, 26.);
        a.player_event(json!({"event":"started","serial":a.player.serial}));
        a.tick_player();
        assert!(rows(&a.data["history"]).is_empty());
        assert!(rows(&a.data["journal"]).is_empty());
        assert!(a.data["resume"].is_null());
        assert!(
            a.requests()
                .iter()
                .filter(|r| r.name == "mediaSync")
                .all(|r| r.args[0]["private"] == true)
        );
    }

    #[test]
    fn metadata_retry_opens_only_the_current_stream_and_can_be_cancelled() {
        let mut a = session(false);
        let first = a
            .requests()
            .into_iter()
            .find(|r| r.name == "playTrack")
            .unwrap();
        a.player_event(json!({"event":"retrying","serial":a.player.serial,"attempt":3}));
        assert_eq!(a.transport_stage(), Some(Stage::Retrying(3)));
        a.receive(HostEvent::Result(first.id, Ok(json!({"tag":"FLAC"}))));
        assert_eq!(a.transport_stage(), Some(Stage::Output));
        let old = a.player.serial;
        Action::Cancel.invoke(&mut a);
        a.player_event(json!({"event":"retrying","serial":old,"attempt":1}));
        assert!(a.transport_stage().is_none());
        assert_eq!(a.player.serial, 0);
        assert!(a.requests().iter().any(|r| r.name == "stop"));
    }

    #[test]
    fn opening_recovery_and_stall_follow_the_current_serial_and_clear_on_resume() {
        let mut a = session(false);
        assert_eq!(a.transport_stage(), Some(Stage::Requesting));
        let play = a
            .requests()
            .into_iter()
            .find(|r| r.name == "playTrack")
            .unwrap();
        a.receive(HostEvent::Result(play.id, Ok(json!({"tag":"MP3"}))));
        assert_eq!(a.transport_stage(), Some(Stage::Output));
        state(&mut a, false, true);
        assert_eq!(a.transport_stage(), Some(Stage::Decoding));
        a.player_event(json!({"event":"retrying","serial":a.player.serial,"attempt":2}));
        assert_eq!(a.transport_stage(), Some(Stage::Retrying(2)));
        assert!(a.transport_stage().unwrap().message().ends_with("2/3"));
        a.player_event(json!({"event":"started","serial":a.player.serial}));
        assert!(a.transport_stage().is_none());
        state(&mut a, false, true);
        assert_eq!(a.transport_stage(), Some(Stage::Stalled));
        a.transport_stage().unwrap().action(&a).invoke(&mut a);
        assert!(a.requests().iter().any(|r| r.name == "pause"));
        assert!(a.transport_stage().is_none());
        a.control("play");
        assert_eq!(a.transport_stage(), Some(Stage::Output));
        state(&mut a, true, false);
        assert!(a.transport_stage().is_none());
        assert_eq!(rows(&a.data["journal"]).len(), 1);
    }

    #[test]
    fn missing_file_opens_local_repair_and_decode_error_can_retry_its_position() {
        let mut a = session(true);
        assert_eq!(a.transport_stage(), Some(Stage::Reading));
        let serial = a.player.serial;
        a.player_event(
            json!({"event":"failed","serial":serial,"reason":"missing","message":"private-path"}),
        );
        let stage = a.transport_stage().unwrap();
        assert_eq!(stage, Stage::Missing);
        assert!(!a.notice.as_ref().unwrap().0.contains("private-path"));
        assert_eq!(stage.action(&a), Action::Locate);
        stage.action(&a).invoke(&mut a);
        assert_eq!(a.nav.page, "tools");
        assert_eq!(a.temp["locateAudioFile"], true);
        assert!(!a.requests().iter().any(|r| r.name == "pick"));
        let mut a = session(true);
        a.requests();
        a.player_event(json!({"event":"failed","serial":a.player.serial,"reason":"decode","message":"Cannot decode"}));
        let stage = a.transport_stage().unwrap();
        assert_eq!(stage, Stage::Decode);
        assert_eq!(stage.action(&a), Action::Retry);
        stage.action(&a).invoke(&mut a);
        let retry = a
            .requests()
            .into_iter()
            .find(|r| r.name == "playTrack")
            .unwrap();
        assert_eq!(retry.args[2], 26.);
        assert_eq!(a.transport_stage(), Some(Stage::Reading));
        a.player_event(json!({"event":"started","serial":a.player.serial}));
        assert!(a.transport_stage().is_none());
    }

    #[test]
    fn account_and_outputs_offer_the_right_recovery_without_launching_an_external_window() {
        for (cause, button, prefs) in [
            ("login", Action::Account, "account"),
            ("deviceError", Action::Outputs, "audio"),
        ] {
            let mut a = session(false);
            a.player_event(json!({"event":"failed","serial":a.player.serial,"reason":cause}));
            let action = a.transport_stage().unwrap().action(&a);
            assert_eq!(action, button);
            action.invoke(&mut a);
            assert_eq!(a.nav.page, "settings");
            assert_eq!(a.nav.prefs, prefs);
            assert!(!a.requests().iter().any(|r| r.name == "login"));
        }
        let mut a = session(true);
        a.player_event(json!({"event":"started","serial":a.player.serial}));
        a.requests();
        a.output_event(json!({"device":null,"paused":true}));
        assert_eq!(a.transport_stage().unwrap().action(&a), Action::Outputs);
        a.output_event(json!({"device":{"name":"Synthetic device","id":"fixture"},"paused":true}));
        let resume = a.transport_stage().unwrap().action(&a);
        assert_eq!(resume, Action::Resume);
        resume.invoke(&mut a);
        assert!(a.requests().iter().any(|r| r.name == "resume"));
        state(&mut a, true, false);
        assert!(a.transport_stage().is_none());
    }

    #[test]
    fn skip_stops_at_three_and_does_not_wrap_or_fetch_more_on_a_failed_last_row() {
        let mut a = session(false);
        a.data["settings"]["skipUnavailable"] = true.into();
        a.data["settings"]["autoplay"] = true.into();
        a.data["repeat"] = 1.into();
        a.requests();
        a.player_event(json!({"event":"failed","serial":a.player.serial,"reason":"unavailable"}));
        assert_eq!(a.transport_stage(), Some(Stage::Unavailable));
        assert!(
            !a.requests()
                .iter()
                .any(|r| matches!(r.name.as_str(), "playTrack" | "similar"))
        );
        a.play_rows(
            json!([{"id":"a"},{"id":"b"},{"id":"c"},{"id":"d"}]),
            0,
            false,
        );
        for slot in 0..3 {
            assert_eq!(a.player.index, slot);
            a.player_event(json!({"event":"failed","serial":a.player.serial,"reason":"missing"}));
        }
        assert_eq!(a.player.index, 2);
        assert_eq!(a.transport_stage(), Some(Stage::Limit));
        assert!(rows(&a.data["journal"]).is_empty());
    }

    #[test]
    fn waiting_for_suggestion_is_cancellable_without_stopping_the_playing_deck() {
        let mut a = session(false);
        a.data["settings"]["autoplay"] = true.into();
        a.player_event(json!({"event":"started","serial":a.player.serial}));
        a.control("next");
        let req = a
            .requests()
            .into_iter()
            .find(|r| r.name == "similar")
            .unwrap();
        assert_eq!(a.transport_stage(), Some(Stage::Waiting));
        a.transport_stage().unwrap().action(&a).invoke(&mut a);
        assert!(a.transport_stage().is_none());
        a.receive(HostEvent::Result(req.id, Ok(json!([{"id":"new"}]))));
        assert!(a.player.playing);
        assert!(
            !a.requests()
                .iter()
                .any(|r| matches!(r.name.as_str(), "playTrack" | "continuation" | "stop"))
        );
    }

    #[test]
    fn dock_pointer_cancels_only_loading_in_both_languages_and_all_supported_widths() {
        for en in [false, true] {
            crate::kit::appearance(en, false, false);
            for width in [846., 960., 1306., 1920.] {
                let mut a = session(false);
                let ctx = a.context.clone();
                let area = rect(0., 0., width, 88.);
                let at = pos2(134., 63.);
                for phase in [None, Some(true), Some(false)] {
                    let mut raw = RawInput {
                        screen_rect: Some(area),
                        ..Default::default()
                    };
                    raw.events.push(Event::PointerMoved(at));
                    if let Some(pressed) = phase {
                        raw.events.push(Event::PointerButton {
                            pos: at,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        });
                    }
                    let out = ctx.run(raw, |ctx| {
                        CentralPanel::default()
                            .frame(Frame::NONE)
                            .show(ctx, |ui| a.dock(ui, area));
                    });
                    assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
                }
                assert!(a.transport_stage().is_none(), "{width}, en={en}");
                assert!(a.nav.drawer.is_empty() && !a.nav.stage);
                let requests = a.requests();
                assert_eq!(requests.iter().filter(|r| r.name == "stop").count(), 1);
                let id = requests.iter().find(|r| r.name == "playTrack").unwrap().id;
                a.receive(HostEvent::Result(id, Ok(json!({"tag":"stale"}))));
                assert!(a.player.label.is_empty());
            }
        }
        crate::kit::appearance(false, true, false);
    }
}
