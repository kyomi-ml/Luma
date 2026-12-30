use super::*;

fn reason(key: &str) -> &'static str {
    match key {
        "artist" => say("Знакомый исполнитель", "An artist you know"),
        "genre" => say("Похожий жанр", "Similar genre"),
        "seed" => say("Похожая запись", "Similar track"),
        "wave" => say("Моя волна", "My wave"),
        "chart" => say("По мотивам чарта", "Based on the chart"),
        _ => say("Из ваших файлов", "From your files"),
    }
}
fn phase(key: &str) -> &'static str {
    match key {
        "loading" => say("Подготовка звука", "Preparing audio"),
        "playing" => say("Играет", "Playing"),
        "finished" => say("Фрагмент завершён", "Preview ended"),
        "offline" => say("Не удалось открыть запись", "Could not open track"),
        _ => say("Пауза", "Paused"),
    }
}
fn gestures(ui: &mut Ui, area: Rect, state: &mut Value) -> i64 {
    if ui.rect_contains_pointer(area) && ui.input(|i| !i.modifiers.ctrl && !i.modifiers.command) {
        let wheel = ui.input_mut(|input| {
            let d = input.raw_scroll_delta;
            input.smooth_scroll_delta = Vec2::ZERO;
            if d.x.abs() > d.y.abs() { -d.x } else { -d.y }
        });
        if wheel != 0. {
            let mut action = planning::wheel_gesture(
                &state["gesture"],
                wheel as f64,
                ui.input(|s| s.time * 1000.),
            );
            state["gesture"] = action["state"].take();
            return action["step"].as_i64().unwrap_or_default();
        }
    }
    0
}

impl Luma {
    pub(super) fn deck_card(&mut self, ui: &mut Ui) {
        let area = ui.available_width();
        let narrow = area < 540.;
        let art_size = if narrow {
            (area - 62.).clamp(124., 240.)
        } else {
            (area * 0.36).clamp(167., 338.)
        };
        let height = if narrow {
            art_size + 230.
        } else {
            art_size.max(205.) + 90.
        };
        let (r, out) = ui.allocate_exact_size(vec2(area, height), Sense::hover());
        let root = out.id;
        let p = ui.painter().clone();
        panel(&p, r, 23.);
        let name = say("Открытия", "Discover");
        let page = &self.temp[STATE][PAGE];
        let index = current(page);
        let entry = row(page);
        let track = entry["track"].clone();
        let available = rows(&page["items"]).len();
        let has_next = index + 1 < available || page["complete"] != true;
        let busy = self.temp[STATE]["busy"] == true;
        let stage = &self.temp[STATE]["stage"];
        let active = playable(stage);
        let status = if let Some(error) = self.temp[STATE]["error"].as_str() {
            error.to_owned()
        } else if busy && (self.temp[STATE]["wantsNext"] == true || track.is_null()) {
            say("Подбираю записи…", "Finding tracks…").to_owned()
        } else if track.is_null() {
            say(
                "Нет записей по этим условиям",
                "No tracks match these filters",
            )
            .to_owned()
        } else {
            format!(
                "{}  ·  {}",
                reason(string(&entry["reason"])),
                phase(string(stage))
            )
        };
        let prefix = width(&p, name, 19., true) + 18.;
        line(
            &p,
            rect(r.left() + 19., r.top() + 12., prefix, 32.),
            name,
            19.,
            true,
            WHITE,
        );
        if !narrow {
            line(
                &p,
                rect(
                    r.left() + 19. + prefix,
                    r.top() + 13.,
                    area - prefix - 124.,
                    32.,
                ),
                &status,
                13.,
                false,
                MUTED,
            );
        }
        let toggle = tool(
            ui,
            center(r.right_top() + vec2(-68., 28.), 34., 34.),
            root.with("tune"),
            "SlidersVertical",
            say("Настроить открытия", "Tune discovery"),
            self.temp[STATE]["tune"] == true,
        );
        if toggle.clicked() {
            self.temp[STATE]["tune"] = json!(self.temp[STATE]["tune"] != true);
        }
        if tool(
            ui,
            center(r.right_top() + vec2(-28., 28.), 34., 34.),
            root.with("exit"),
            "X",
            say("Выйти из открытий", "Exit discovery"),
            false,
        )
        .clicked()
        {
            self.deck_exit();
            return;
        }
        let mut step = 0;
        if self.deck_open() && !self.shortcuts_blocked(ui.ctx()) {
            step = gestures(ui, r, &mut self.temp[STATE]);
            let key = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if !modifiers.ctrl && !modifiers.alt && !modifiers.command => Some(*key),
                    _ => None,
                })
            });
            match key {
                Some(Key::Escape) => {
                    self.deck_exit();
                    return;
                }
                Some(Key::ArrowLeft | Key::ArrowUp) => step = -1,
                Some(Key::ArrowRight | Key::ArrowDown) => step = 1,
                Some(Key::Space) if track.is_object() && !ui.ctx().wants_keyboard_input() => {
                    self.deck_toggle()
                }
                _ => {}
            }
        }
        if !track.is_object() {
            line(
                &p,
                center(r.center(), r.width() - 48., 50.),
                &status,
                15.,
                true,
                WHITE,
            );
            if !busy {
                let b = center(r.center() + vec2(0., 54.), (area - 46.).min(215.), 34.);
                if btn(
                    ui,
                    b,
                    root.with("empty-tune"),
                    "Settings2",
                    say("Изменить условия", "Change filters"),
                    false,
                )
                .clicked()
                {
                    self.temp[STATE]["tune"] = json!(true);
                }
            }
            return;
        }
        let moved = self.temp[STATE]["moved"].as_u64().unwrap_or_default();
        let t = if motion() {
            (millis().saturating_sub(moved) as f32 / 245.).min(1.)
        } else {
            1.
        };
        let offset = 24. * (1. - t).powi(3) * num(&self.temp[STATE]["direction"], 1.) as f32;
        if t < 1. {
            ui.ctx().request_repaint();
        }
        let art = if narrow {
            center(
                pos2(r.center().x, r.top() + 57. + art_size / 2.),
                art_size,
                art_size,
            )
        } else {
            center(
                pos2(r.left() + 24. + art_size / 2., r.center().y + 14.),
                art_size,
                art_size,
            )
        };
        let toggle = if active {
            say("Приостановить фрагмент", "Pause preview")
        } else {
            say("Включить фрагмент", "Play preview")
        };
        let action = hit(ui, art, root.with("cover"), toggle, Sense::click_and_drag());
        let drag = if action.dragged() {
            action.drag_delta().x.clamp(-28., 28.)
        } else {
            0.
        };
        if action.drag_stopped() {
            let v = action.drag_delta();
            let d = if v.x.abs() > v.y.abs() { v.x } else { v.y };
            if d.abs() > 38. {
                step = if d > 0. { -1 } else { 1 };
            }
        }
        let visual = art.translate(vec2(offset * 0.44 + drag, 0.));
        shadow(&p, visual, 20., 24);
        self.cover(&p, visual, &track, 20.);
        let over = anim(
            ui.ctx(),
            root.with("art-hover"),
            action.hovered() || action.has_focus(),
            0.14,
        );
        if over > 0. {
            p.rect_filled(visual, 20., black((over * 78.) as u8));
            icon(
                &p,
                if active { "PauseFill" } else { "PlayFill" },
                visual.center(),
                36.,
                white((over * 255.) as u8),
            );
        }
        if action.clicked() {
            self.deck_toggle();
        }
        let left = if narrow {
            r.left() + 18.
        } else {
            art.right() + 32.
        };
        let w = (r.right() - left - 18.).max(60.);
        let base = if narrow {
            art.bottom() + 10.
        } else {
            r.center().y - 90.
        };
        let title = string(&track["title"]);
        let full_title = if let Some(edition) = track["version"].as_str().filter(|s| !s.is_empty())
        {
            format!("{title} · {edition}")
        } else {
            title.to_owned()
        };
        let title_r = rect(left, base, w, 39.);
        line(
            &p,
            title_r.translate(vec2(offset * 0.27, 0.)),
            &full_title,
            if w > 340. { 27. } else { 21. },
            true,
            WHITE,
        );
        ui.interact(title_r, root.with("name"), Sense::hover())
            .on_hover_text(&full_title);
        let artist = string(&track["artist"]);
        let artist_r = rect(left, base + 38., w, 24.);
        let interactive = track["file"].is_string() || !track["artistId"].is_null();
        let hover = if interactive {
            let artist_button = hit(ui, artist_r, root.with("artist"), artist, Sense::click());
            if artist_button.clicked() {
                self.deck_artist(&track);
                return;
            }
            artist_button.hovered() || artist_button.has_focus()
        } else {
            false
        };
        line(
            &p,
            artist_r,
            artist,
            15.,
            false,
            if hover { WHITE } else { MUTED },
        );
        let y = base + 92.;
        let prev = tool(
            ui,
            center(pos2(left + 16., y), 32., 34.),
            root.with("prev"),
            "ChevronLeft",
            say("Предыдущая карточка", "Previous card"),
            false,
        );
        if prev.clicked() && index > 0 {
            step = -1;
        }
        let play = center(pos2(left + 61., y), 45., 45.);
        let button = hit(ui, play, root.with("play"), toggle, Sense::click());
        glass(
            &p,
            play,
            22.,
            anim(ui.ctx(), button.id.with("active"), button.hovered(), 0.16),
            true,
        );
        icon(
            &p,
            if active { "PauseFill" } else { "PlayFill" },
            play.center(),
            19.,
            INK,
        );
        if button.clicked() {
            self.deck_toggle();
        }
        if tool(
            ui,
            center(pos2(left + 106., y), 32., 34.),
            root.with("next"),
            "ChevronRight",
            say("Следующая карточка", "Next card"),
            false,
        )
        .clicked()
            && has_next
        {
            step = 1;
        }
        let from_start = say("Слушать с начала", "Play from the start");
        if w > 267. {
            if btn(
                ui,
                rect(left + 132., y - 17., (w - 132.).min(178.), 34.),
                root.with("full"),
                "",
                from_start,
                false,
            )
            .clicked()
            {
                self.deck_preview(true);
            }
        } else if tool(
            ui,
            center(pos2(left + 148., y), 32., 34.),
            root.with("full"),
            "RotateCcw",
            from_start,
            false,
        )
        .clicked()
        {
            self.deck_preview(true);
        }
        let liked = self.liked(&track);
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("actions")
                .max_rect(rect(left, base + 124., w, 37.)),
            |ui| {
                ui.horizontal(|ui| {
                    if glyph(
                        ui,
                        if liked { "HeartFill" } else { "Heart" },
                        if liked {
                            say("Убрать лайк", "Unlike")
                        } else {
                            say("Нравится", "Like")
                        },
                        liked,
                    ) {
                        self.toggle_like(track.clone());
                    }
                    if glyph(ui, "ListMusic", say("В плейлист", "Add to playlist"), false)
                    {
                        self.temp["selected"] = track.clone();
                        self.modal("track");
                    }
                    if glyph(ui, "ListPlus", say("В очередь", "Add to queue"), false) {
                        self.enqueue(vec![track.clone()], false);
                    }
                    if glyph(
                        ui,
                        "CircleMinus",
                        say("Меньше такого", "Less like this"),
                        false,
                    ) {
                        self.deck_hide();
                    }
                });
            },
        );
        if narrow {
            line(
                &p,
                rect(left, base + 163., w, 21.),
                &status,
                12.,
                false,
                MUTED,
            );
        }
        if step != 0 {
            self.deck_move(step);
        }
        if !narrow {
            message(
                ui,
                say(
                    "Стрелки или колесо мыши меняют трек. Пробел ставит фрагмент на паузу.",
                    "Use arrow keys or the wheel to change tracks. Press Space to pause a preview.",
                ),
            );
        }
    }

    fn deck_seeds(&self, track: &Value, selected: &[Value], source: &str) -> Vec<Value> {
        let mut list = vec![track.clone(), self.player.active.clone()];
        if !self.discovery_private() {
            list.extend(rows(&self.data["history"]).iter().take(6).cloned());
        }
        list.extend(
            rows(&self.data["queue"])
                .iter()
                .skip(self.player.index)
                .take(8)
                .cloned(),
        );
        list.extend(rows(&self.remote["chart"]).iter().take(10).cloned());
        list.extend(rows(&self.data["files"]).iter().take(10).cloned());
        let keys = selected
            .iter()
            .map(planning::discovery_key)
            .collect::<std::collections::HashSet<_>>();
        planning::seed_options(&list)
            .into_iter()
            .filter(|t| {
                !keys.contains(&planning::discovery_key(t))
                    && (source != "files" || planning::on_device(t))
                    && (source != "catalog" || !t["file"].is_string())
            })
            .collect()
    }
    pub(super) fn deck_tuning(&mut self, ui: &mut Ui) {
        let page = &self.temp[STATE][PAGE];
        let current_track = row(page)["track"].clone();
        let mut opts = page["options"].clone();
        let mut seeds = page["selected"].clone();
        let mut reset = false;
        let mut choose = None;
        let mut restore = None;
        group(ui, |ui| {
            subtitle(ui, say("Источник открытий", "Discovery source"));
            choices(
                ui,
                &mut opts["source"],
                &[
                    ("all", say("Все источники", "All sources")),
                    ("files", say("На этом устройстве", "On this device")),
                    ("catalog", say("Яндекс Музыка", "Yandex Music")),
                ],
            );
            subtitle(ui, say("Длительность", "Duration"));
            duration_choices(ui, &mut opts["minutes"], &[0, 3, 5, 10]);
            ui.horizontal_wrapped(|ui| {
                if current_track.is_object()
                    && pill(
                        ui,
                        "Radio",
                        say("Начать с этой песни", "Start from this song"),
                        false,
                    )
                {
                    seeds = json!([current_track]);
                    reset = true;
                }
                if current_track.is_object()
                    && !rows(&self.data["queue"]).is_empty()
                    && pill(ui, "ListPlus", say("Радио в очередь", "Queue radio"), false)
                {
                    self.deck_radio();
                }
            });
            subtitle(
                ui,
                say("Выберите до четырёх записей", "Choose up to four tracks"),
            );
            if rows(&seeds).len() < 4 {
                let options =
                    self.deck_seeds(&current_track, rows(&seeds), string(&opts["source"]));
                if !options.is_empty()
                    && let Some(i) = crate::sound::widgets::choice_rows(
                        ui,
                        "seed",
                        say("Добавить ориентир", "Add seed track"),
                        None,
                        options.len(),
                        |i| {
                            format!(
                                "{} · {}",
                                string(&options[i]["artist"]),
                                string(&options[i]["title"])
                            )
                            .into()
                        },
                    )
                    && let Some(selected) = seeds.as_array_mut()
                    && let Some(track) = options.into_iter().nth(i)
                {
                    selected.push(track);
                    reset = true;
                }
            }
            if !rows(&seeds).is_empty() {
                ui.horizontal_wrapped(|ui| {
                    let mut remove = None;
                    for (i, t) in rows(&seeds).iter().enumerate() {
                        if pill(ui, "X", string(&t["title"]), false) {
                            remove = Some(i);
                        }
                    }
                    if let Some(i) = remove
                        && let Some(s) = seeds.as_array_mut()
                    {
                        s.remove(i);
                        reset = true;
                    }
                    if pill(
                        ui,
                        "RotateCcw",
                        say("Сбросить выбор", "Clear selection"),
                        false,
                    ) {
                        seeds = json!([]);
                        reset = true;
                    }
                });
                let page = &self.temp[STATE][PAGE];
                if !rows(&page["items"]).is_empty() {
                    subtitle(ui, say("Первые рекомендации", "First suggestions"));
                    ui.horizontal_wrapped(|ui| {
                        for (i, t) in rows(&page["items"]).iter().take(4).enumerate() {
                            if pill(ui, "", string(&t["track"]["title"]), i == current(page)) {
                                choose = Some(i);
                            }
                        }
                    });
                }
            }
            if self.discovery_private() {
                message(
                    ui,
                    say(
                        "Выбор действует только до выхода",
                        "Choices last until you exit",
                    ),
                );
            }
            let hidden = rows(&opts["hidden"]);
            if !hidden.is_empty() {
                ui.collapsing(
                    format!(
                        "{} · {}",
                        say("Скрыто по вашему выбору", "Hidden by you"),
                        hidden.len()
                    ),
                    |ui| {
                        for item in hidden {
                            if pill(ui, "Undo2", string(&item["name"]), false) {
                                restore = Some(item["key"].clone());
                            }
                        }
                    },
                );
            }
        });
        if let Some(key) = restore {
            self.deck_restore(&key);
        } else if let Some(i) = choose {
            self.deck_select(i);
        } else {
            let changed = opts != self.temp[STATE][PAGE]["options"];
            if changed || reset {
                self.deck_reset(&opts, &seeds, changed);
            }
        }
    }
}
