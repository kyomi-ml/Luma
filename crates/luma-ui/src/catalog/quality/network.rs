use super::*;

const SPACING: Duration = Duration::from_millis(300);

fn alternatives(reply: &Value, source: &Value) -> Vec<Value> {
    let target = fingerprint(source);
    let Some(duration) = source["seconds"].as_f64().filter(|n| *n > 0.) else {
        return vec![];
    };
    let mut seen = HashSet::from([id_of(source)]);
    rows(&reply["tracks"])
        .iter()
        .filter(|t| {
            let Some(id) = remote_id(t) else { return false };
            t["unavailable"] != true
                && t["seconds"]
                    .as_f64()
                    .is_some_and(|s| s > 0. && (s - duration).abs() < 5.)
                && fingerprint(t) == target
                && seen.insert(id)
        })
        .take(6)
        .cloned()
        .collect()
}
enum Request {
    Search(usize, String),
    Format(String, Option<Value>),
}
impl Luma {
    pub(super) fn quality_stop(&mut self) {
        let q = &mut self.catalog_state.quality;
        if let Some(Work {
            next: Kind::Save(items),
            ..
        }) = q.work.take()
        {
            self.catalog_state.worker.retire(items.len(), items);
        }
        q.alternate = None;
        q.report = Some(say("Остановлено", "Stopped").into());
    }
    fn quality_start(&mut self, job: Kind) {
        if !self.quality_valid() {
            return;
        }
        let q = &mut self.catalog_state.quality;
        if q.saving || q.work.is_some() || q.stamp.as_ref().is_none_or(|s| s.duplicates) {
            return;
        }
        if !matches!(job, Kind::Save(_)) && !q.stamp.as_ref().is_some_and(|s| s.authority) {
            return;
        }
        if !matches!(job, Kind::Search(_)) {
            q.alternate = None;
        }
        q.report = None;
        q.work = Some(Work {
            request: None,
            due: Instant::now(),
            i: 0,
            failed: 0,
            next: job,
        });
        self.quality_step();
    }

    pub(super) fn quality_scan(&mut self) {
        if !self.catalog_state.quality.result.provider.is_empty() {
            self.quality_start(Kind::Catalog);
        }
    }

    pub(super) fn find_flac(&mut self, slot: usize) {
        let q = &self.catalog_state.quality;
        if !self.quality_valid()
            || q.work.is_some()
            || q.saving
            || !q
                .stamp
                .as_ref()
                .is_some_and(|s| s.authority && !s.duplicates)
        {
            return;
        }
        let t = self.library_track(slot);
        let Some(id) = remote_id(t) else { return };
        let tag = format(self, t);
        if tag.is_empty() || tag.contains("FLAC") {
            return;
        }
        let title = string(&t["title"]);
        let artist = string(&t["artist"]);
        let term = format!("{title} {artist}");
        if title.trim().is_empty()
            || artist.trim().is_empty()
            || !crate::views::search::safe_catalog_query(&term)
        {
            self.notice(say(
                "Нужны название и артист без личных адресов.",
                "A title and artist without private addresses are required.",
            ));
            return;
        }
        self.catalog_state.quality.alternate = Some(Alternate {
            slot,
            title: title.to_owned(),
            id,
            found: vec![],
        });
        self.quality_start(Kind::Search(term));
    }

    pub(super) fn quality_save(&mut self) {
        let n = self.catalog_state.quality.result.lossless;
        if n > 0 {
            self.quality_start(Kind::Save(Vec::with_capacity(n)));
        }
    }
    pub(super) fn quality_save_alternatives(&mut self) {
        let q = &self.catalog_state.quality;
        if self.quality_valid()
            && q.work.is_none()
            && !q.saving
            && let Some(a) = &q.alternate
            && !a.found.is_empty()
        {
            self.quality_store(&format!("{} · FLAC", a.title), a.found.clone());
        }
    }
    fn quality_store(&mut self, title: &str, items: Vec<Value>) {
        if items.is_empty() {
            return;
        }
        if self.create_playlist(title, items) {
            self.catalog_state.quality.saving = true;
            self.after_save(|app| app.catalog_state.quality.saving = false);
        } else {
            self.notice(say(
                "Не удалось создать плейлист.",
                "Could not create playlist.",
            ));
        }
    }
    fn quality_save_step(&mut self, mut work: Work) {
        let Kind::Save(out) = &mut work.next else {
            return;
        };
        let index = &self.catalog_state.quality.result;
        let start = Instant::now();
        for row in &index.flat[work.i..] {
            if let Row::Track(slot) = *row {
                let track = self.library_track(slot);
                if lossless(format(self, track)) {
                    out.push(pin(track.clone()));
                }
            }
            work.i += 1;
            if work.i.is_multiple_of(32) && start.elapsed() >= BUDGET {
                break;
            }
        }
        if work.i == index.flat.len() {
            self.quality_store("Lossless", std::mem::take(out));
        } else {
            self.catalog_state.quality.work = Some(work);
            self.context.request_repaint();
        }
    }

    pub(super) fn quality_step(&mut self) {
        let Some(mut work) = self.catalog_state.quality.work.take() else {
            return;
        };
        if work.request.is_some() {
            self.catalog_state.quality.work = Some(work);
            return;
        }
        let remain = work.due.saturating_duration_since(Instant::now());
        if !remain.is_zero() {
            self.catalog_state.quality.work = Some(work);
            crate::motion::repaint_in(&self.context, remain);
            return;
        }
        let q = &self.catalog_state.quality;
        let request = match &work.next {
            Kind::Save(_) => {
                self.quality_save_step(work);
                return;
            }
            Kind::Search(term) => {
                let Some(a) = q.alternate.as_ref() else {
                    return;
                };
                if id_of(self.library_track(a.slot)) != a.id {
                    return;
                }
                Request::Search(a.slot, term.clone())
            }
            Kind::Catalog => {
                let Some(&slot) = q.result.provider.get(work.i) else {
                    return;
                };
                let Some(id) = remote_id(self.library_track(slot)) else {
                    return;
                };
                Request::Format(id, None)
            }
            Kind::Alternatives(items) => {
                let Some(t) = items.get(work.i) else { return };
                Request::Format(id_of(t), Some(t.clone()))
            }
        };
        let ticket = self.channel.next + 1;
        work.request = Some(ticket);
        self.catalog_state.quality.work = Some(work);
        let (command, args) = match &request {
            Request::Search(_, term) => ("search", json!([term, 0])),
            Request::Format(id, _) => ("scanQuality", json!([id, "native"])),
        };
        self.call(command, args, move |app, response| {
            app.quality_reply(ticket, request, response.ok())
        });
    }

    fn quality_reply(&mut self, ticket: u64, requested: Request, response: Option<Value>) {
        if !self.quality_valid()
            || self
                .catalog_state
                .quality
                .work
                .as_ref()
                .and_then(|w| w.request)
                != Some(ticket)
        {
            return;
        }
        let Some(mut work) = self.catalog_state.quality.work.take() else {
            return;
        };
        work.request = None;
        work.due = Instant::now() + SPACING;
        match requested {
            Request::Search(slot, _) => {
                let candidates = response
                    .as_ref()
                    .filter(|r| r["tracks"].is_array())
                    .map(|r| alternatives(r, self.library_track(slot)));
                work.failed += usize::from(candidates.is_none());
                work.next = Kind::Alternatives(candidates.unwrap_or_default());
            }
            Request::Format(id, item) => {
                let tag = response.as_ref().and_then(Value::as_str).filter(|s| {
                    !s.is_empty()
                        && s.len() <= 256
                        && !s.contains("://")
                        && !s.chars().any(char::is_control)
                });
                work.i += 1;
                work.failed += usize::from(tag.is_none());
                if let Some(t) = item {
                    if tag.is_some_and(|s| s.contains("FLAC"))
                        && let Some(a) = &mut self.catalog_state.quality.alternate
                    {
                        a.found.push(pin(t));
                    }
                } else {
                    let before = string(&self.remote["formats"][&id]);
                    let verified = tag.is_some();
                    let tag = tag.unwrap_or(if before.is_empty() {
                        "Недоступно"
                    } else {
                        before
                    });
                    let old = usize::from(lossless(before));
                    let new = usize::from(lossless(tag));
                    let index = &mut self.catalog_state.quality.result;
                    index.lossless = index.lossless.saturating_sub(old) + new;
                    if tag != before {
                        let value = Value::String(tag.to_owned());
                        self.remote["formats"][&id] = value;
                        self.temp["formatsRevision"] = json!(
                            self.temp["formatsRevision"]
                                .as_u64()
                                .unwrap_or_default()
                                .wrapping_add(1)
                        );
                    }
                    if verified {
                        self.remote["verifiedFormats"][&id] = Value::Bool(true);
                    }
                }
            }
        }
        let q = &mut self.catalog_state.quality;
        let done = match &work.next {
            Kind::Catalog => work.i >= q.result.provider.len(),
            Kind::Alternatives(candidates) => work.i >= candidates.len(),
            _ => true,
        };
        if done {
            if matches!(work.next, Kind::Catalog) {
                let mut note = format!(
                    "{} · {} / {}",
                    say("Проверено", "Checked"),
                    work.i - work.failed,
                    work.i
                );
                if work.failed > 0 {
                    note.push_str(&format!(
                        " · {} {}",
                        say("не удалось", "failed"),
                        work.failed
                    ));
                }
                q.report = Some(note);
            } else if work.failed > 0 {
                q.report = Some(
                    say(
                        "Часть изданий недоступна. Попробуйте ещё раз.",
                        "Some editions were unavailable. Try again.",
                    )
                    .into(),
                );
            } else if q.alternate.as_ref().is_none_or(|a| a.found.is_empty()) {
                q.report = Some(
                    say(
                        "Других подходящих изданий в FLAC не найдено",
                        "No other matching FLAC editions found",
                    )
                    .into(),
                );
            }
        } else {
            q.work = Some(work);
            crate::motion::repaint_in(&self.context, SPACING);
        }
    }
}
