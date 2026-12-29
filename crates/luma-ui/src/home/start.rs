use super::*;
use crate::transfer::widgets::{button, card, heading, note};

const RELEASE: [(&str, &str, &str); 5] = [
    ("discover", "Открытия", "Compass"),
    ("queue", "Порядок и повторы", "ListMusic"),
    ("look", "Интерфейс", "Paintbrush"),
    ("audio", "Звук", "Headphones"),
    ("data", "Обновления", "Download"),
];

impl Luma {
    pub(super) fn release_link(&mut self, key: &str) {
        self.temp["newRelease"] = Value::Bool(false);
        match key {
            "queue" => self.drawer("queue"),
            "discover" => self.navigate("discover"),
            "look" | "audio" | "data" => {
                self.nav.prefs = key.to_owned();
                self.navigate("settings");
            }
            _ => {}
        }
    }

    fn home_release(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        let p = ui.painter().clone();
        let headline = format!("{} · {}", tr("Что нового"), env!("CARGO_PKG_VERSION"));
        let head_width = width(&p, &headline, 13., true);
        let full_width = RELEASE
            .iter()
            .map(|(_, label, _)| width(&p, tr(label), 13., true) + 38.)
            .sum::<f32>();
        let stacked = w < head_width + 5. * 38. + 75.;
        let compact = stacked || w < head_width + full_width + 94.;
        let r = section(
            ui,
            if stacked {
                87.
            } else if w > 760. {
                88.
            } else {
                67.
            },
        );
        panel(&p, r, 20.);
        let hx = r.left() + 17.;
        let hy = if stacked { r.top() + 21. } else { r.center().y };
        line(
            &p,
            rect(hx, hy - 13., w - 76., 26.),
            &headline,
            13.,
            true,
            WHITE,
        );
        let mut x = if stacked { hx } else { hx + head_width + 15. };
        let cy = if stacked { r.bottom() - 27. } else { hy };
        for (key, name, symbol) in RELEASE {
            let id = Id::new(("release", key));
            let hit = if compact {
                let target = center(pos2(x + 16., cy), 32., 32.);
                x += 38.;
                tool(ui, target, id, symbol, name, false).clicked()
            } else {
                let d = width(&p, tr(name), 13., true) + 26.;
                let hit = btn(ui, rect(x, cy - 17., d, 34.), id, "", name, false).clicked();
                x += d + 12.;
                hit
            };
            if hit {
                self.release_link(key);
            }
        }
        let close = center(pos2(r.right() - 28., hy), 32., 32.);
        if tool(ui, close, Id::new("dismiss-release"), "X", "Закрыть", false).clicked() {
            self.release_link("close");
        }
        ui.add_space(6.);
    }

    pub(super) fn home_intro(&self) -> bool {
        self.nav.welcome
            && self.remote["account"].is_null()
            && rows(&self.data["files"]).is_empty()
            && rows(&self.data["lists"]).is_empty()
            && !rows(&self.data["history"])
                .iter()
                .any(|t| t["failed"] != true)
    }

    pub(super) fn welcome_select(&mut self, destination: &str) {
        self.nav.welcome = false;
        self.temp["welcomeDismissed"] = json!(true);
        match destination {
            "local" => self.navigate("files"),
            "account" => {
                self.nav.prefs = "account".into();
                self.navigate("settings");
            }
            _ => self
                .context
                .memory_mut(|m| m.request_focus(Id::new("customize-home"))),
        }
    }

    fn home_welcome(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            heading(
                ui,
                local("С чего начнём?", "Where would you like to start?"),
            );
            note(
                ui,
                local(
                    "Слушайте свои файлы без регистрации или войдите в Яндекс Музыку по коду.",
                    "Play files without signing in or use a code to sign in to Yandex Music.",
                ),
            );
            ui.horizontal_wrapped(|ui| {
                for (key, name, symbol) in [
                    ("local", "Мои файлы", "FolderOpen"),
                    ("account", "Яндекс Музыка", "UserRound"),
                    ("skip", "Пропустить", ""),
                ] {
                    if button(ui, symbol, tr(name), key == "local", true) {
                        self.welcome_select(key);
                    }
                }
            });
        });
        ui.add_space(6.);
    }

    pub(super) fn home_header(&mut self, ui: &mut Ui) {
        self.appearance_offer(ui);
        let intro = self.home_intro();
        let editing = self.nav.drawer == "home";
        let p = ui.painter().clone();
        if self.temp["newRelease"] == true {
            self.home_release(ui);
        }
        let r = section(ui, 44.);
        let x = r.right() - 121.;
        line(
            &p,
            rect(r.left(), r.top(), r.width() - 132., r.height()),
            tr("Главная"),
            31.,
            true,
            WHITE,
        );
        if !intro
            && self.remote["account"].is_null()
            && rows(&self.data["files"]).is_empty()
            && rows(&self.data["history"]).is_empty()
        {
            if r.width() > 560. {
                if btn(
                    ui,
                    rect(x - 164., r.center().y - 17., 148., 34.),
                    Id::new("import-start"),
                    "FolderPlus",
                    "Добавить файлы",
                    false,
                )
                .clicked()
                {
                    self.add_files();
                }
            } else if r.width() > 330.
                && tool(
                    ui,
                    center(pos2(x - 24., r.center().y), 34., 34.),
                    Id::new("import-start"),
                    "FolderPlus",
                    "Добавить файлы",
                    false,
                )
                .clicked()
            {
                self.add_files();
            }
        }
        let button = rect(x, r.center().y - 18., 121., 36.);
        let resp = hit(
            ui,
            button,
            Id::new("customize-home"),
            if editing {
                "Готово"
            } else {
                "Настроить главную"
            },
            Sense::click(),
        );
        glass(
            &p,
            button,
            18.,
            anim(ui.ctx(), resp.id.with("on"), resp.hovered(), 0.13),
            false,
        );
        icon(
            &p,
            "SlidersHorizontal",
            button.left_center() + vec2(24., 0.),
            16.,
            WHITE,
        );
        label(
            &p,
            rect(x + 39., button.top(), 78., button.height()),
            if editing {
                "Готово"
            } else {
                "Настроить"
            },
            13.,
            true,
            WHITE,
        );
        if resp.clicked() {
            if editing {
                if self.temp["homeTransfer"].is_null() {
                    self.finish_layout();
                }
            } else {
                self.begin_layout();
            }
        }
        ui.add_space(7.);
        if intro && !editing {
            self.home_welcome(ui);
        }
    }

    pub(super) fn home_footer(&mut self, ui: &mut Ui) {
        if self.nav.welcome
            || self.temp["welcomeDismissed"] == true
            || !self.remote["account"].is_null()
            || !rows(&self.data["files"]).is_empty()
            || self.nav.drawer == "home"
        {
            return;
        }
        card(ui, |ui| {
            heading(ui, local("Своя музыка в Luma", "Your music in Luma"));
            note(
                ui,
                local(
                    "Локальные файлы доступны без входа. Для каталога войдите в Яндекс Музыку.",
                    "Play files without signing in. Sign in to Yandex Music to browse the catalog.",
                ),
            );
            if button(
                ui,
                "UserRound",
                local("Войти через Яндекс", "Sign in with Yandex"),
                false,
                true,
            ) {
                self.begin_login();
            }
        });
    }
}
