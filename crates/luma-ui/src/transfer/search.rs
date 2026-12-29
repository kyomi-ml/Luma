//! Search is opt-in. The exact strings to send are shown on a dedicated
//! confirmation page. The next request is scheduled by the render clock,
//! never by sleeping in an event callback.
use super::*;

const GAP: Duration = Duration::from_secs(1);

fn safe(text: &str) -> String {
    let value =
        luma_import::call("importQuery", &[json!({"title":text,"artist":""})]).unwrap_or_default();
    string(&value).to_owned()
}

impl Luma {
    pub(super) fn transfer_consent(&mut self, manual: bool) {
        if self.transfer.busy().is_some() {
            return;
        }
        let Some(account) = self.transfer_uid() else {
            self.transfer.fail("offline");
            return;
        };
        if manual {
            let query = safe(self.transfer.editor.query.trim());
            if query.is_empty() {
                self.transfer.fail("query");
                return;
            }
            self.transfer.batch = Batch {
                manual: true,
                groups: vec![json!({"query":query})],
                account,
                ..Batch::default()
            };
            self.transfer.show(View::Consent);
        } else {
            let entries = self.transfer.review.pending(true);
            self.transfer_job(
                Phase::Preview,
                "planBatch",
                vec![entries],
                move |app, mut out| {
                    let Some(groups) = out["groups"].as_array_mut().filter(|a| !a.is_empty())
                    else {
                        app.transfer.fail("query");
                        return;
                    };
                    if app.transfer_uid().as_deref() != Some(&account) {
                        app.transfer.fail("offline");
                        return;
                    }
                    app.transfer.batch = Batch {
                        account,
                        groups: std::mem::take(groups),
                        ..Batch::default()
                    };
                    app.transfer.show(View::Consent);
                },
            );
        }
    }

    pub(super) fn transfer_send(&mut self) {
        if self.transfer.view != View::Consent || self.transfer.busy().is_some() {
            return;
        }
        if self.transfer_uid().as_deref() != Some(&self.transfer.batch.account) {
            self.transfer.back();
            self.transfer.fail("offline");
            return;
        }
        let manual = self.transfer.batch.manual;
        self.transfer
            .show(if manual { View::Edit } else { View::Review });
        self.transfer.batch.at = Some(
            self.transfer
                .last_query
                .map(|t| t + GAP)
                .unwrap_or_else(Instant::now),
        );
        self.context.request_repaint();
    }

    pub(super) fn transfer_search_tick(&mut self) {
        let account = self.transfer_uid();
        if self.transfer.view == View::Consent
            && account.as_deref() != Some(&self.transfer.batch.account)
        {
            self.transfer.back();
            self.transfer.fail("offline");
            return;
        }
        if self.transfer.busy() == Some(Phase::Link) && account.is_none() {
            self.transfer_cancel();
            self.transfer.fail("offline");
            return;
        }
        if self.transfer.busy() != Some(Phase::Lookup) {
            return;
        }
        if account.as_deref() != Some(&self.transfer.batch.account) {
            self.transfer_cancel();
            self.transfer.fail("offline");
            return;
        }
        if self.transfer.request.is_some() {
            return;
        }
        let Some(when) = self.transfer.batch.at else {
            return;
        };
        let now = Instant::now();
        if when > now {
            crate::motion::repaint_in(&self.context, when - now);
            return;
        }
        let b = &self.transfer.batch;
        let Some(item) = b.groups.get(b.next) else {
            self.transfer_cancel();
            return;
        };
        let query = string(&item["query"]);
        if query.is_empty() || b.groups.len() > 20 {
            self.transfer_cancel();
            self.transfer.fail("query");
            return;
        }
        let args = json!([query, 0]);
        self.transfer.last_query = Some(now);
        self.transfer.batch.at = None;
        self.transfer_request(Phase::Lookup, "search", args, |app, result| {
            let found = result
                .ok()
                .and_then(|v| luma_import::call("searchCatalog", &[v]).ok());
            let tracks = match found {
                Some(Value::Array(rows)) => Some(rows),
                _ => None,
            };
            if app.transfer.batch.manual {
                app.transfer.batch = Batch::default();
                if let Some(tracks) = tracks {
                    app.transfer.editor.results = tracks;
                    app.transfer.editor.remote = true;
                } else {
                    app.transfer.fail("search")
                }
                return;
            }
            if let Some(tracks) = tracks {
                let b = &app.transfer.batch;
                let rows_to_match = rows(&b.groups[b.next]["indices"])
                    .iter()
                    .filter_map(|n| {
                        let entry = app.transfer.review.entries.get(n.as_u64()? as usize)?;
                        Some(entry["row"].clone())
                    })
                    .collect();
                // Store each remote result once, including for repeated titles.
                let args = vec![
                    Value::Array(tracks.clone()),
                    Value::Array(rows_to_match),
                    true.into(),
                ];
                app.transfer_job(Phase::Lookup, "matchPlaylist", args, move |app, matches| {
                    app.transfer_batch_result(Some((tracks, matches)))
                })
            } else {
                app.transfer_batch_result(None)
            }
        })
    }

    fn transfer_batch_result(&mut self, result: Option<(Vec<Value>, Value)>) {
        let b = &mut self.transfer.batch;
        let review = &mut self.transfer.review;
        let indices = rows(&b.groups[b.next]["indices"]);
        let offset = review.locators.len() + review.fetched.len() + 1;
        let matches = if let Some((tracks, matches)) = result {
            review.fetched.extend(tracks);
            matches
        } else {
            b.failed += 1;
            Value::Null
        };
        let index = |v: &Value| {
            v.as_u64()
                .map(|n| Value::from(offset + n as usize))
                .unwrap_or_default()
        };
        review.attempt += 1;
        for (i, n) in indices.iter().enumerate() {
            let Some(entry) = n.as_u64().and_then(|n| review.entries.get_mut(n as usize)) else {
                continue;
            };
            if Filter::status(entry) != Filter::Missing {
                continue;
            }
            entry["attempt"] = Value::from(review.attempt);
            entry["failed"] = Value::Bool(!matches[i].is_object());
            if matches[i].is_object() {
                entry["track"] = index(&matches[i]["track"]);
                entry["candidates"] =
                    Value::Array(rows(&matches[i]["candidates"]).iter().map(index).collect());
                if !entry["track"].is_null() {
                    b.matched += 1
                }
            }
        }
        b.next += 1;
        if b.next < b.groups.len() {
            let when = self.transfer.last_query.unwrap_or_else(Instant::now) + GAP;
            b.at = Some(when);
            crate::motion::repaint_in(
                &self.context,
                when.saturating_duration_since(Instant::now()),
            );
        } else {
            review.recount();
            self.transfer.status = if english() {
                format!(
                    "Matched {} tracks · Failed requests {}",
                    b.matched, b.failed
                )
            } else {
                format!(
                    "Подобрано треков {} · Ошибок поиска {}",
                    b.matched, b.failed
                )
            };
            self.transfer.batch = Batch::default();
        }
    }
}
