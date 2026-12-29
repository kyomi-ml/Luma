use crate::{Luma, kit::*};
use eframe::egui::*;
use serde_json::{Value, json};

impl Luma {
    pub(crate) fn side_panel(&mut self, ctx: &Context, r: Rect) {
        let page = self.nav.drawer.clone();
        let name = match page.as_str() {
            "home" => "Настроить главную",
            "queue" => "Очередь",
            "sound" => "Эквалайзер",
            "sleep" => "Таймер сна",
            "compare" => "Сравнить фрагмент",
            "wave" => "Настроить подборку",
            "mix" => "Микс на время",
            "lyrics" => "Текст песни",
            "signal" => "Путь сигнала",
            "more" => "Ещё",
            _ => "О треке",
        };
        let t = self.player.active.clone();
        Area::new(Id::new("drawer"))
            .order(Order::Middle)
            .fixed_pos(r.min)
            .movable(false)
            .show(ctx, |ui| {
                ui.set_min_size(r.size());
                ui.set_max_size(r.size());
                ui.set_clip_rect(r);
                let p = ui.painter();
                gradient(p, r, PANEL, gray(43, 224), gray(12, 219));
                border(p, r, PANEL, white(37));
                label(
                    p,
                    rect(r.left() + 18., r.top() + 12., r.width() - 80., 34.),
                    name,
                    18.,
                    true,
                    WHITE,
                );
                if tool(
                    ui,
                    center(r.right_top() + vec2(-27., 29.), 33., 33.),
                    Id::new("close-drawer"),
                    "X",
                    "Закрыть",
                    false,
                )
                .clicked()
                {
                    self.nav.drawer.clear();
                    return;
                }
                let inner = Rect::from_min_max(r.min + vec2(16., 62.), r.max - vec2(16., 13.));
                ui.scope_builder(
                    UiBuilder::new().id_salt(("drawer", &page)).max_rect(inner),
                    |ui| {
                        ui.set_clip_rect(inner);
                        if page == "queue" {
                            self.queue_drawer(ui);
                            return;
                        }
                        ScrollArea::vertical()
                            .id_salt(&page)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(inner.width() - 5.);
                                match page.as_str() {
                                    "home" => self.customize(ui),
                                    "more" => {
                                        for (key, n) in [
                                            ("lyrics", "Текст песни"),
                                            ("sleep", "Таймер сна"),
                                            ("info", "О треке"),
                                            ("compare", "Сравнить фрагмент"),
                                        ] {
                                            if action(ui, n) {
                                                self.drawer(key);
                                            }
                                        }
                                    }
                                    "sleep" => {
                                        for mins in [10, 15, 20, 30, 45, 60, 90, 120] {
                                            if action(ui, &format!("{} {}", mins, tr("мин"))) {
                                                let secs = mins * 60;
                                                self.player.sleep = Some(
                                                    std::time::Instant::now()
                                                        + std::time::Duration::from_secs(secs),
                                                );
                                                self.player.at_end = false;
                                                self.action("sleep", json!([secs]));
                                            }
                                        }
                                        if action(ui, "До конца трека") {
                                            self.player.at_end = true;
                                            self.player.sleep = None;
                                            self.action("sleep", json!(["track"]));
                                        }
                                        if self.player.at_end || self.player.sleep.is_some() {
                                            if let Some(end) = self.player.sleep {
                                                message(
                                                    ui,
                                                    &clock(
                                                        end.saturating_duration_since(
                                                            std::time::Instant::now(),
                                                        )
                                                        .as_secs_f64(),
                                                    ),
                                                );
                                            }
                                            if action(ui, "Отключить") {
                                                self.player.at_end = false;
                                                self.player.sleep = None;
                                                self.action("sleep", json!([null]));
                                            }
                                        }
                                    }
                                    "lyrics" => self.lyrics_view(ui),
                                    "sound" => self.sound_view(ui, "mini"),
                                    "signal" => self.sound_view(ui, "signal"),
                                    "compare" => self.sound_view(ui, "compare"),
                                    "wave" | "mix" => self.discovery_view(ui, &page),
                                    _ => self.track_sheet(ui, &t, true),
                                }
                            });
                    },
                );
            });
    }
    pub(crate) fn dialog(&mut self, ctx: &Context) {
        if matches!(
            self.nav.modal.as_str(),
            "track" | "track-edit" | "track-playlist"
        ) {
            self.track_modal(ctx);
            return;
        }
        if self.nav.modal == "replay" {
            self.replay_dialog(ctx);
            return;
        }
        let kind = self.nav.modal.clone();
        let result = Modal::new(Id::new(("dialog", &kind)))
            .frame(Frame::window(&ctx.style()).inner_margin(20))
            .show(ctx, |ui| {
                ui.set_width(420_f32.min(ctx.content_rect().width() - 86.));
                ui.horizontal(|ui| {
                    let title = match kind.as_str() {
                        "widget-approve" => "Разрешения виджета",
                        "widget-remove" => "Удалить виджет?",
                        "legacy" => "Перенос библиотеки",
                        "login" => "Войти через Яндекс",
                        "save-error" => "Не удалось сохранить данные",
                        "create" => "Создать плейлист",
                        "playlist-edit" => "Параметры плейлиста",
                        "import" => "Импорт",
                        _ => "Luma",
                    };
                    ui.heading(tr(title));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("×").on_hover_text(tr("Закрыть")).clicked() {
                            ui.close();
                        }
                    });
                });
                ui.separator();
                match kind.as_str() {
                    "widget-approve" | "widget-remove" => self.widget_dialog(ui),
                    "save-error" => {
                        message(ui, self.storage.failed.as_deref().unwrap_or_default());
                        if action(ui, "Повторить") {
                            self.storage.failed = None;
                            self.tick_save();
                            ui.close();
                        }
                        if action(ui, "Открыть папку профиля") {
                            self.action("showProfileFolder", json!([]));
                        }
                        if !self.storage.reload && action(ui, "Остаться в плеере") {
                            self.stay_after_save_error();
                            ui.close();
                        }
                    }
                    "legacy" => self.legacy_dialog(ui),
                    "login" => self.login_view(ui),
                    "create" => self.playlist_create_ui(ui),
                    "playlist-edit" => self.playlist_edit_ui(ui),
                    "import" if action(ui, "Открыть плейлист") => {
                        self.temp["transferMode"] = json!("local");
                        self.nav.modal.clear();
                        self.navigate("transfer");
                    }
                    _ => {}
                }
            });
        if result.should_close() && kind == self.nav.modal {
            if kind == "save-error" && self.storage.failed.is_some() && !self.interactive() {
                return;
            }
            if kind == "legacy" {
                self.legacy_later();
                return;
            }
            if kind == "login" {
                self.login_cancel();
            }
            if kind == "create" {
                self.temp["copyTracks"] = Value::Null;
                self.temp["attachTrack"] = Value::Null;
            }
            self.modal("");
        }
    }
}
