use super::*;

pub(super) struct Preview {
    source: Value,
    pub value: Value,
    step: Step,
    layout_mode: &'static str,
    trigger: Option<Id>,
    focus: bool,
}
#[derive(PartialEq, Eq, Clone, Copy)]
enum Step {
    Palette,
    Home,
    Import,
}
impl Preview {
    fn choices(&self) -> [(&'static str, &'static str); 3] {
        if self.step == Step::Palette {
            [
                ("black", say("Чёрный", "Black")),
                ("graphite", say("Графит", "Graphite")),
                ("silver", say("Серебро", "Silver")),
            ]
        } else {
            [
                ("current", say("Как сейчас", "Current")),
                ("discover", say("Открытия", "Discover")),
                ("library", say("Медиатека", "Library")),
            ]
        }
    }
    fn select(&mut self, choice: &'static str) {
        match self.step {
            Step::Palette => self.value["look"]["silver"] = json!(choice),
            Step::Home => {
                self.layout_mode = choice;
                self.value["home"] = theme::preset(&self.source["home"], choice);
            }
            Step::Import => return,
        }
        self.focus = true;
    }
    fn cards(&mut self, ui: &mut Ui) -> bool {
        let choices = self.choices();
        let active = if self.step == Step::Palette {
            string(&self.value["look"]["silver"])
        } else {
            self.layout_mode
        };
        let index = choices
            .iter()
            .position(|(id, _)| *id == active)
            .unwrap_or(0);
        let id = ui.make_persistent_id("theme-cards");
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 49.), Sense::hover());
        let w = (r.width() - 16.) / 3.;
        let mut selected = None;
        let mut confirm = false;
        for (i, (key, name)) in choices.iter().copied().enumerate() {
            let slot = rect(r.left() + i as f32 * (w + 8.), r.top(), w, r.height());
            let response = ui
                .interact(slot, id.with(i), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if self.focus && index == i {
                response.request_focus();
                self.focus = false;
            }
            response.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::RadioButton,
                    response.enabled(),
                    i == index,
                    name,
                )
            });
            let hover = anim(ui.ctx(), response.id.with("over"), response.hovered(), 0.14);
            let p = ui.painter();
            glass(p, slot, 15., hover, false);
            if i == index {
                p.rect_filled(slot, 15., white(24));
                border(p, slot, 15., white(94));
            }
            if response.has_focus() && !response.hovered() {
                border(p, slot.expand(1.), 16., WHITE);
            }
            let chip = self.step == Step::Palette;
            let pad = if chip { 41. } else { 13. };
            if chip {
                let c = slot.left_center() + vec2(23., 0.);
                let color = match key {
                    "black" => 8,
                    "graphite" => 82,
                    _ => 222,
                };
                gradient(
                    p,
                    center(c, 22., 22.),
                    11.,
                    Color32::from_gray(color + 28),
                    Color32::from_gray(color),
                );
                p.circle_stroke(c, 11., Stroke::new(1.0_f32, white(50)));
            }
            if i == index {
                icon(p, "Check", slot.right_center() - vec2(18., 0.), 13., WHITE);
            }
            line(
                p,
                rect(
                    slot.left() + pad,
                    slot.top(),
                    (w - pad - 30.).max(35.),
                    slot.height(),
                ),
                name,
                13.,
                true,
                WHITE,
            );
            if response.clicked() {
                selected = Some(i);
            }
            if response.has_focus() {
                let key = ui.input(|s| {
                    s.events.iter().find_map(|e| match e {
                        Event::Key {
                            key,
                            pressed: true,
                            modifiers,
                            repeat: false,
                            ..
                        } if !modifiers.ctrl && !modifiers.alt && !modifiers.command => Some(*key),
                        _ => None,
                    })
                });
                match key {
                    Some(Key::ArrowRight | Key::ArrowDown) => selected = Some((i + 1) % 3),
                    Some(Key::ArrowLeft | Key::ArrowUp) => selected = Some((i + 2) % 3),
                    Some(Key::Home) => selected = Some(0),
                    Some(Key::End) => selected = Some(2),
                    Some(Key::Enter) => confirm = true,
                    _ => {}
                }
            }
        }
        if let Some(i) = selected {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
            self.select(choices[i].0);
        }
        confirm
    }
    fn sample(&self, ui: &mut Ui, spare: f32) {
        let home = &self.value["home"];
        let look = &self.value["look"];
        let size = vec2(ui.available_width(), spare.clamp(126., 235.));
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        let light = match string(&look["silver"]) {
            "black" => 25,
            "silver" => 97,
            _ => 54,
        };
        gradient(
            &p,
            r,
            18.,
            Color32::from_gray(light),
            Color32::from_gray(light / 5),
        );
        border(&p, r, 18., white(34));
        let area = r.shrink(16.);
        let heading = rect(area.left(), area.top(), area.width(), 25.);
        label(&p, heading, "Главная", 18., true, WHITE);
        let item_height = match string(&look["density"]) {
            "compact" => 31.,
            "relaxed" => 46.,
            _ => 38.,
        };
        let mut y = heading.bottom() + 8.;
        let mut empty = true;
        for key in rows(&home["order"]) {
            if rows(&home["hidden"]).contains(key) {
                continue;
            }
            if y + item_height > r.bottom() - 5. {
                break;
            }
            let Some((_, name)) = BLOCKS.iter().find(|(k, _)| key == *k) else {
                continue;
            };
            let row = rect(area.left(), y, area.width(), item_height);
            let alpha = (num(&look["glass"], 100.) * 0.19).round() as u8;
            gradient(&p, row, 12., white(13 + alpha), white(7));
            border(&p, row, 12., white(24));
            let symbol = match string(key) {
                "resume" | "wave" => "PlayFill",
                "files" => "FolderOpen",
                "lists" => "ListMusic",
                "sense" => "AudioLines",
                "recent" => "History",
                "replay" => "ChartNoAxesColumn",
                _ => "Disc3",
            };
            icon(&p, symbol, row.left_center() + vec2(21., 0.), 16., WHITE);
            label(
                &p,
                rect(row.left() + 41., row.top(), row.width() - 46., row.height()),
                name,
                13.,
                true,
                WHITE,
            );
            y = row.bottom() + 8.;
            empty = false;
        }
        if empty {
            label(
                &p,
                area,
                say("Все блоки скрыты", "All sections are hidden"),
                13.,
                false,
                MUTED,
            );
        }
    }
}

impl Luma {
    pub(crate) fn appearance_dialog_open(&self) -> bool {
        self.appearance.theme.preview.is_some()
    }

    pub(super) fn preview_theme(&mut self, import: Option<Value>) {
        let source = self.theme_snapshot();
        let step = if import.is_some() {
            Step::Import
        } else {
            Step::Palette
        };
        self.appearance.theme.preview = Some(Preview {
            value: import.unwrap_or_else(|| source.clone()),
            source,
            step,
            layout_mode: "current",
            trigger: self.context.memory(|m| m.focused()),
            focus: true,
        });
        self.context.request_repaint();
    }

    pub(crate) fn theme_dialog(&mut self, ctx: &Context) {
        if !self.nav.modal.is_empty() {
            return;
        }
        let Some(mut pending) = self.appearance.theme.preview.take() else {
            return;
        };
        let mut back = false;
        let mut next = false;
        let mut close = false;
        let size = ctx.content_rect().size();
        let modal=Modal::new(Id::new("appearance-dialog")).frame(Frame::window(&ctx.style()).inner_margin(20)).show(ctx,|ui|{
            let full=(size.x-88.).clamp(345.,680.);
            ui.set_width(full);
            ui.spacing_mut().item_spacing.y=13.;
            let title=match pending.step{
                Step::Palette=>say("Выберите оттенок","Choose a palette"),
                Step::Home=>say("Настройте главную","Set up Home"),
                Step::Import=>say("Предпросмотр темы","Theme preview"),
            };
            ui.horizontal(|ui|{
                ui.heading(title);
                if pending.step!=Step::Import{caption(ui,if pending.step==Step::Palette{"1 / 2"}else{"2 / 2"});}
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                    let (r,_)=ui.allocate_exact_size(Vec2::splat(35.),Sense::hover());
                    close=tool(ui,r,Id::new("appearance-close"),"X","Закрыть",false).clicked();
                });
            });
            if pending.step==Step::Import{
                caption(ui,say("Проверьте оформление и порядок блоков главной. До подтверждения ничего не сохранится.",
                    "Review the appearance and home layout. Changes are saved only after confirmation."));
            }else{next=pending.cards(ui);}
            pending.sample(ui,size.y-297.);
            let (r,_)=ui.allocate_exact_size(vec2(full,39.),Sense::hover());
            let prev=if pending.step==Step::Home{say("Назад","Back")}else{say("Отмена","Cancel")};
            let proceed=if pending.step==Step::Palette{say("Далее","Next")}else{say("Применить","Apply")};
            back=btn(ui,rect(r.left(),r.top(),114.,r.height()),Id::new("look-back"),"",prev,false).clicked();
            let primary=btn(ui,rect(r.right()-145.,r.top(),145.,r.height()),Id::new("look-next"),"",proceed,true);
            if pending.step==Step::Import && pending.focus{primary.request_focus();pending.focus=false;}
            next|=primary.clicked();
        });
        back |= modal.should_close();
        if close || back && pending.step != Step::Home || next && pending.step != Step::Palette {
            if !close && !back && next {
                self.apply_theme(&pending.value, false);
            }
            if let Some(id) = pending.trigger {
                ctx.memory_mut(|m| m.request_focus(id));
            }
        } else {
            if back || next {
                pending.step = if back { Step::Palette } else { Step::Home };
                pending.focus = true;
            }
            self.appearance.theme.preview = Some(pending);
        }
    }

    pub(crate) fn appearance_offer(&mut self, ui: &mut Ui) {
        let safe = self.safe_background();
        if !safe && !self.appearance.theme.offer {
            return;
        }
        Frame::NONE
            .fill(white(12))
            .corner_radius(17)
            .inner_margin(Margin::symmetric(14, 11))
            .show(ui, |ui| {
                if safe {
                    caption(
                        ui,
                        say(
                            "После двух неудачных запусков движение фона приостановлено.",
                            "Background motion has paused after two failed starts.",
                        ),
                    );
                    ui.horizontal_wrapped(|ui| {
                        if action(ui, say("Оставить без движения", "Keep still"))
                        {
                            self.set("backgroundMotion", json!(false));
                            self.retry_background(false);
                        }
                        if action(ui, say("Попробовать снова", "Try again")) {
                            self.retry_background(true);
                        }
                    });
                } else {
                    caption(
                        ui,
                        say(
                            "Выберите оттенок стекла и порядок блоков на главной.",
                            "Choose a glass shade and set up Home.",
                        ),
                    );
                    ui.horizontal_wrapped(|ui| {
                        if action(ui, say("Настроить", "Set up")) {
                            self.preview_theme(None);
                        }
                        if action(ui, say("Позже", "Later")) {
                            self.appearance.theme.offer = false;
                        }
                    });
                }
            });
        ui.add_space(8.);
    }
}
