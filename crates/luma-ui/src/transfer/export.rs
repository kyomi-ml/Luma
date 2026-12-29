//! Exports never send a profile snapshot to the document worker. A weak
//! column guard is invalidated even if a playlist is edited in place.
use super::*;
use std::sync::Weak;

pub(super) struct Snapshot {
    epoch: u64,
    lists: Weak<Value>,
    slot: usize,
    format: Format,
}
impl Snapshot {
    fn new(app: &Luma) -> Option<Self> {
        Some(Self {
            epoch: app.epoch,
            lists: app.data.guard("lists")?,
            slot: app.transfer.export.position(rows(&app.data["lists"]))?,
            format: app.transfer.export.format,
        })
    }

    fn current<'a>(&self, app: &'a Luma) -> Option<&'a Value> {
        let lists = &app.data["lists"];
        if self.epoch != app.epoch
            || self.format != app.transfer.export.format
            || !std::ptr::eq(self.lists.as_ptr(), lists)
        {
            return None;
        }
        let list = rows(lists).get(self.slot)?;
        (id_of(list) == app.transfer.export.selected).then_some(list)
    }
}

impl Export {
    pub(super) fn position(&self, lists: &[Value]) -> Option<usize> {
        let matches = |list: &Value| {
            if let Some(id) = list["id"].as_str() {
                id == self.selected
            } else {
                id_of(list) == self.selected
            }
        };
        if lists.get(self.slot).is_some_and(matches) {
            Some(self.slot)
        } else {
            lists.iter().position(matches)
        }
    }
}

/// Most local tracks resolve in one lookup. A legacy playlist can use an old
/// ID and a still valid file key, so build a fallback only for those cases.
/// All input, including that fallback, advances on the same limited budget.
#[derive(Default)]
pub(super) struct Mounted {
    cursor: usize,
    keys: HashSet<String>,
}
impl Mounted {
    pub(super) fn check(&mut self, app: &Luma, track: &Value, steps: &mut usize) -> Option<bool> {
        let Some(key) = track["file"].as_str().filter(|s| !s.is_empty()) else {
            return Some(false);
        };
        let files = rows(&app.data["files"]);
        if self.cursor == 0
            && let Some(n) = app.temp["filesIndex"][id_of(track)].as_u64()
            && let Some(row) = files.get(n as usize)
            && row["file"] == key
        {
            return Some(true);
        }
        if self.cursor == 0 && !files.is_empty() {
            self.keys.reserve(files.len().min(4096));
        }
        while self.cursor < files.len() && *steps > 0 {
            if let Some(value) = files[self.cursor]["file"]
                .as_str()
                .filter(|s| !s.is_empty())
            {
                self.keys.insert(value.to_owned());
            }
            self.cursor += 1;
            *steps -= 1;
        }
        (self.cursor == files.len()).then(|| self.keys.contains(key))
    }
    pub(super) fn processed(&self) -> usize {
        self.cursor
    }
}

pub(super) struct Prep {
    snapshot: Snapshot,
    revision: u64,
    cursor: usize,
    mounted: Mounted,
    projected: Vec<Value>,
}

impl Prep {
    pub(super) fn processed(&self) -> usize {
        self.cursor + self.mounted.processed()
    }

    fn step(&mut self, app: &Luma) -> Result<bool, &'static str> {
        let list = self.snapshot.current(app).ok_or("changed")?;
        let tracks = rows(&list["tracks"]);
        let portable = self.snapshot.format.portable();
        if !portable && self.revision != app.files_revision() {
            return Err("changedFiles");
        }
        let start = Instant::now();
        for _ in 0..8 {
            let mut steps = 32;
            while steps > 0 && self.cursor < tracks.len() {
                let t = &tracks[self.cursor];
                if portable {
                    self.projected.push(luma_import::document_row(t));
                } else if let Some(file) = t["file"].as_str().filter(|s| !s.is_empty()) {
                    match self.mounted.check(app, t, &mut steps) {
                        None => break,
                        Some(true) => self.projected.push(file.into()),
                        Some(false) => {}
                    }
                }
                if self.projected.len() > luma_import::MAX_ROWS {
                    return Err("IMPORT_TOO_MANY_ROWS");
                }
                self.cursor += 1;
                steps = steps.saturating_sub(1);
            }
            if self.cursor == tracks.len() {
                return Ok(true);
            }
            if start.elapsed() >= Duration::from_millis(2) {
                break;
            }
        }
        Ok(false)
    }

    fn submit(self, app: &mut Luma) {
        let format = self.snapshot.format;
        if format.portable() {
            let mut source = luma_import::document_header(&app.data["lists"][self.snapshot.slot]);
            source["tracks"] = Value::Array(self.projected);
            let mut job = json!({"format":format.id()});
            job["source"] = source;
            let snapshot = self.snapshot;
            app.transfer_job(Phase::Preview, "transferJob", vec![job], move |app, out| {
                if snapshot.current(app).is_none() {
                    app.transfer.fail("changed");
                    return;
                }
                app.transfer.export.snapshot = Some(snapshot);
                app.transfer.export.report = out;
            })
        } else if self.projected.is_empty() {
            app.transfer.fail("noFiles")
        } else {
            let mut object = json!({"format":format.id()});
            object["keys"] = Value::Array(self.projected);
            app.transfer_export_write("playlistExport", object, self.cursor)
        }
    }
}

impl Luma {
    pub(super) fn transfer_preview(&mut self) {
        if self.transfer.busy().is_some() {
            return;
        }
        self.transfer.export.report = Value::Null;
        self.transfer.export.snapshot = None;
        self.transfer.error.clear();
        self.transfer.status.clear();
        if self.transfer.export.format.portable() {
            self.transfer_export_start()
        }
    }

    fn transfer_export_start(&mut self) {
        let Some(snapshot) = Snapshot::new(self) else {
            self.transfer.fail("changed");
            return;
        };
        let count = rows(&self.data["lists"][snapshot.slot]["tracks"]).len();
        if snapshot.format.portable() && count > luma_import::MAX_ROWS {
            self.transfer.fail("IMPORT_TOO_MANY_ROWS");
            return;
        }
        self.transfer.export.work = Some(Prep {
            snapshot,
            revision: self.files_revision(),
            cursor: 0,
            mounted: Mounted::default(),
            projected: Vec::with_capacity(count.min(luma_import::MAX_ROWS)),
        });
        self.transfer_export_step()
    }

    pub(super) fn transfer_export_step(&mut self) {
        if let Some(mut work) = self.transfer.export.work.take() {
            match work.step(self) {
                Err(code) => self.transfer.fail(code),
                Ok(true) => work.submit(self),
                Ok(false) => {
                    self.transfer.export.work = Some(work);
                    self.context.request_repaint();
                }
            }
        }
    }

    pub(super) fn transfer_export(&mut self) {
        if self.transfer.busy().is_some() {
            return;
        }
        let format = self.transfer.export.format;
        if !format.portable() {
            self.transfer_export_start();
            return;
        }
        let report = &self.transfer.export.report;
        let Some(list) = self
            .transfer
            .export
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.current(self))
            .filter(|_| report["text"].is_string())
        else {
            self.transfer.fail("changed");
            return;
        };
        let total = rows(&list["tracks"]).len();
        self.transfer_export_write(
            "saveDocument",
            json!({"kind":format.id(),"text":report["text"]}),
            total,
        )
    }

    fn transfer_export_write(&mut self, command: &str, payload: Value, total: usize) {
        let format = self.transfer.export.format;
        let expected = self.transfer.export.report["count"]
            .as_u64()
            .unwrap_or_default();
        let args = Value::Array(vec![payload]);
        self.transfer_request(Phase::Save, command, args, move |app, reply| {
            let count = match reply {
                Ok(Value::Null | Value::Bool(false)) => return,
                Ok(Value::Bool(true)) if format.portable() => expected,
                Ok(out) if out["count"].is_u64() => out["count"].as_u64().unwrap_or_default(),
                _ => {
                    app.transfer.fail("save");
                    return;
                }
            };
            app.transfer.status = if english() {
                format!("Saved {count} of {total} tracks")
            } else {
                format!("Сохранено треков {count} из {total}")
            };
            app.notice(app.transfer.status.clone());
        })
    }
}
