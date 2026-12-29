use super::*;
use crate::sound::widgets::choice_rows;
use egui::{Margin, TextEdit, Ui};

const SERVICES: [&str; 6] = ["spotify", "apple", "youtube", "vk", "yandex", "generic"];
fn service(id: &str) -> usize {
    SERVICES.iter().position(|v| *v == id).unwrap_or_default()
}
fn providers() -> [&'static str; 6] {
    [
        "Spotify",
        "Apple Music",
        "YouTube Music",
        "VK",
        local("Яндекс Музыка", "Yandex Music"),
        local("Другие приложения", "Other apps"),
    ]
}
fn guide(n: usize) -> &'static str {
    match n {
        0 => local(
            "Выберите экспорт Spotify в JSON или CSV с названиями треков и исполнителями.",
            "Choose a Spotify JSON or CSV export with track titles and artists.",
        ),
        1 => local(
            "Выберите XML медиатеки iTunes или текстовый экспорт со столбцами названия и исполнителя.",
            "Use an iTunes library XML or a text export with the title and artist columns.",
        ),
        2 => local(
            "Подойдёт CSV из Google Takeout. Если в нём только ID видео, потребуется найти записи вручную.",
            "Use a Google Takeout CSV. If it only contains video IDs, match those tracks manually.",
        ),
        3 => local(
            "Выберите сохранённый список VK в CSV или JSON с исполнителями и названиями либо вставьте текст.",
            "Choose a VK CSV or JSON with artists and titles, or paste a track list.",
        ),
        4 => local(
            "Откройте доступный плейлист по ссылке или выберите сохранённый список CSV или JSON.",
            "Open an accessible playlist by link, or choose a saved CSV or JSON list.",
        ),
        _ => local(
            "Вставьте список «Исполнитель — Название» или таблицу CSV с колонками Artist и Title.",
            "Paste an Artist — Title list or a CSV table with Artist and Title columns.",
        ),
    }
}

impl Luma {
    pub(super) fn transfer_enter(&mut self) {
        if self.transfer.initialized {
            return;
        }
        self.transfer.initialized = true;
        self.transfer.export.selected = key(&self.temp["transferListId"]);
        let mode = string(&self.temp["transferMode"]);
        if mode == "export" || !self.transfer.export.selected.is_empty() {
            self.transfer.view = View::Export;
        }
        if self.transfer.export.selected.is_empty() {
            self.transfer.export.selected = id_of(&self.data["lists"][0]);
        }
        self.transfer.draft.service = service(string(&self.temp["transferService"]));
        if let Some(link) = self.temp["transferLink"].as_str().filter(|s| !s.is_empty()) {
            self.transfer.draft.input = Input::Link;
            self.transfer.draft.link = link.chars().take(2048).collect();
            self.transfer.update_link();
        } else if mode == "local" {
            self.transfer.draft.input = Input::Local
        }
    }

    pub(super) fn transfer_source(&mut self, ui: &mut Ui) {
        let inputs = [Input::File, Input::Paste, Input::Link, Input::Local];
        let choices = [
            ("FileInput", local("Файл", "File")),
            ("NotebookPen", local("Текст", "Text")),
            ("Share2", local("Ссылка", "Link")),
            ("FolderOpen", local("Мои файлы", "My Files")),
        ];
        let current = inputs
            .iter()
            .position(|i| *i == self.transfer.draft.input)
            .unwrap_or_default();
        if let Some(n) = segmented(ui, "transfer-source", &choices, current) {
            self.transfer.draft.input = inputs[n];
            self.transfer.focus = true;
            self.transfer.status.clear();
            self.transfer.update_link();
        }
        card(ui, |ui| match self.transfer.draft.input {
            Input::File => {
                heading(
                    ui,
                    local("Перенос из других приложений", "Import from another app"),
                );
                note(ui, "CSV, TSV, TXT, JSON, XML, PLS, WPL, M3U, M3U8");
                note(
                    ui,
                    local(
                        "До 8 МиБ и 50 000 строк. Файл останется на этом компьютере.",
                        "Up to 8 MiB and 50,000 rows. The file stays on this computer.",
                    ),
                );
                if button(
                    ui,
                    "FileUp",
                    local("Выбрать файл", "Choose file"),
                    true,
                    true,
                ) {
                    self.transfer_pick(false)
                }
            }
            Input::Local => {
                heading(
                    ui,
                    local("Плейлисты с путями к музыке", "Playlists with local paths"),
                );
                note(
                    ui,
                    local(
                        "M3U, M3U8 и XSPF. Учитываются только записи из «Моих файлов». Сетевые ссылки и неизвестные пути пропускаются.",
                        "M3U, M3U8 and XSPF. Only tracks in My Files are included. Network URLs and unknown paths are skipped.",
                    ),
                );
                if button(
                    ui,
                    "FolderOpen",
                    local("Открыть плейлист", "Open playlist"),
                    true,
                    true,
                ) {
                    self.transfer_pick(true)
                }
            }
            Input::Paste => {
                heading(ui, local("Список треков", "Track list"));
                let response = egui::ScrollArea::vertical()
                    .id_salt("transfer-paste")
                    .max_height(190.)
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut self.transfer.draft.text)
                                .desired_rows(5)
                                .desired_width(ui.available_width())
                                .char_limit(luma_import::MAX_BYTES)
                                .font(font(14., false))
                                .margin(Margin::same(11))
                                .hint_text(local(
                                    "Исполнитель — Название\nИсполнитель — Другой трек",
                                    "Artist — Title\nArtist — Another track",
                                )),
                        )
                    })
                    .inner;
                if std::mem::take(&mut self.transfer.focus) {
                    response.request_focus()
                }
                if response.changed() {
                    self.transfer.update_link()
                }
                note(
                    ui,
                    local(
                        "Один трек в строке. Можно вставить столбцы из таблицы.",
                        "One track per line. You can paste columns from a spreadsheet.",
                    ),
                );
                if self.transfer.draft.supported.is_object() {
                    if button(
                        ui,
                        "Share2",
                        local("Проверить ссылку", "Review link"),
                        true,
                        true,
                    ) {
                        self.transfer.draft.link =
                            string(&self.transfer.draft.supported["url"]).to_owned();
                        self.transfer.draft.input = Input::Link;
                        self.transfer.update_link();
                    }
                } else if self.transfer.draft.hint.is_null()
                    && button(
                        ui,
                        "ListMusic",
                        local("Проверить список", "Review list"),
                        true,
                        !self.transfer.draft.text.trim().is_empty(),
                    )
                {
                    self.transfer_read(
                        Value::from(self.transfer.draft.text.as_str()),
                        0,
                        Value::Null,
                    )
                }
            }
            Input::Link => {
                heading(
                    ui,
                    local(
                        "Ссылка на плейлист Яндекс Музыки",
                        "Yandex Music playlist link",
                    ),
                );
                let response = field(
                    ui,
                    &mut self.transfer.draft.link,
                    "https://music.yandex.ru/users/123/playlists/456",
                    2048,
                    &mut self.transfer.focus,
                );
                if response.changed() {
                    self.transfer.update_link()
                }
                if self.transfer.draft.hint.is_null() {
                    let online = self.transfer_uid().is_some();
                    let hint = if !online {
                        local(
                            "Войдите в Яндекс Музыку и отключите приватный режим. Перенос из файлов и текста доступен без входа.",
                            "Sign in to Yandex Music and turn off private mode. Import from files or text is available offline.",
                        )
                    } else if self.transfer.draft.supported.is_null() {
                        local(
                            "Нужна ссылка HTTPS с числовыми идентификаторами владельца и плейлиста.",
                            "Use an HTTPS link with numeric owner and playlist IDs.",
                        )
                    } else {
                        local(
                            "Яндекс получит только идентификаторы владельца и плейлиста. Luma создаст локальную копию.",
                            "Only the owner and playlist IDs are sent to Yandex. Luma will create a local copy.",
                        )
                    };
                    note(ui, hint);
                    if button(
                        ui,
                        "ListMusic",
                        local("Получить список", "Fetch playlist"),
                        true,
                        online && self.transfer.draft.supported.is_object(),
                    ) {
                        self.transfer_link()
                    }
                }
            }
        });
        if matches!(self.transfer.draft.input, Input::Paste | Input::Link)
            && self.transfer.draft.hint.is_string()
        {
            let n = service(string(&self.transfer.draft.hint));
            card(ui, |ui| {
                heading(ui, providers()[n]);
                note(ui, guide(n));
                if button(
                    ui,
                    "FileInput",
                    local("Импорт из файла", "Import file"),
                    false,
                    true,
                ) {
                    self.transfer.draft.input = Input::File;
                    self.transfer.draft.service = n;
                    self.transfer.draft.hint = Value::Null;
                }
            });
        } else if matches!(self.transfer.draft.input, Input::File | Input::Paste) {
            card(ui, |ui| {
                heading(ui, local("Как подготовить список", "Preparing your list"));
                let names = providers();
                if let Some(n) = choice_rows(
                    ui,
                    "transfer-app",
                    local("Приложение", "App"),
                    Some(self.transfer.draft.service),
                    names.len(),
                    |i| names[i].into(),
                ) {
                    self.transfer.draft.service = n;
                }
                note(ui, guide(self.transfer.draft.service));
            })
        }
    }

    pub(super) fn transfer_export_view(&mut self, ui: &mut Ui) {
        let lists = rows(&self.data["lists"]);
        if lists.is_empty() {
            card(ui, |ui| {
                heading(ui, local("Плейлистов пока нет", "No playlists yet"));
                note(
                    ui,
                    local(
                        "Откройте «Импорт» или создайте плейлист в медиатеке.",
                        "Use Import or create a playlist in your library.",
                    ),
                );
                if button(ui, "Library", local("Медиатека", "Library"), false, true) {
                    self.navigate("library")
                }
            });
            return;
        }
        let mut changed = false;
        let selected = self.transfer.export.position(lists);
        self.transfer.export.slot = selected.unwrap_or_default();
        card(ui, |ui| {
            if let Some(n) = choice_rows(
                ui,
                "transfer-list",
                local("Плейлист", "Playlist"),
                selected,
                lists.len(),
                |i| title_of(&lists[i]).into(),
            ) && Some(n) != selected
            {
                self.transfer.export.selected = id_of(&lists[n]);
                self.transfer.export.slot = n;
                changed = true;
            }
            heading(ui, local("Формат", "Format"));
            let options = [
                (Format::M3u8, "M3U8"),
                (Format::M3u, "M3U"),
                (Format::Xspf, "XSPF"),
                (Format::Json, "JSON"),
                (Format::Csv, "CSV"),
            ];
            ui.horizontal_wrapped(|ui| {
                for (kind, name) in options {
                    if button(ui, "", name, self.transfer.export.format == kind, true)
                        && self.transfer.export.format != kind
                    {
                        self.transfer.export.format = kind;
                        changed = true;
                    }
                }
            });
            note(
                ui,
                if self.transfer.export.format.portable() {
                    local(
                        "Названия, исполнители и сведения об изданиях. Без путей, идентификаторов и обложек.",
                        "Titles, artists and edition information. No paths, identifiers or cover art.",
                    )
                } else {
                    local(
                        "Только записи из «Моих файлов». В документе будут пути к ним. Аудиофайлы не копируются.",
                        "Only tracks from My Files. The document includes local file paths. Audio files are not copied.",
                    )
                },
            );
        });
        if changed {
            self.transfer_preview();
            return;
        }
        let Some(n) = selected else { return };
        let count = rows(&lists[n]["tracks"]).len();
        let portable = self.transfer.export.format.portable();
        let report = &self.transfer.export.report;
        if portable && report["text"].is_string() {
            card(ui, |ui| {
                heading(ui, local("Предпросмотр", "Preview"));
                note(
                    ui,
                    &format!(
                        "{} / {}  ·  {} {}",
                        report["count"],
                        count,
                        report["bytes"],
                        local("байт", "bytes")
                    ),
                );
                for t in rows(&report["sample"]) {
                    let (r, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 43.),
                        egui::Sense::hover(),
                    );
                    track_text(ui, r, t, false);
                }
            });
        }
        let ready = !portable || report["text"].is_string();
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                "FileDown",
                local("Сохранить файл", "Save file"),
                true,
                ready && count > 0,
            ) {
                self.transfer_export()
            }
            if portable
                && button(
                    ui,
                    "RefreshCw",
                    local("Обновить просмотр", "Refresh preview"),
                    false,
                    true,
                )
            {
                self.transfer_preview()
            }
        });
    }
}
