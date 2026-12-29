//! Native background materials and anonymous performance diagnostics.
//!
//! The selector belongs to the native host. Profile epochs and the SQLite
//! owner, never client-supplied paths, determine the active material folder.
use super::Core;
use crate::{Desktop, Reply};
use luma_runtime::Notify;
use luma_ui::{appearance::Wallpaper, eframe::egui::ColorImage};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Semaphore;

mod measure;
mod probe;
mod storage;
#[cfg(test)]
mod tests;
mod video;
pub(super) use measure::{input_delays, input_message};
pub(crate) use storage::migration::migrate_background;

const STALE: &str = "Профиль изменён.";
const FAILURE: &str = "Не удалось обработать фон. Повторите выбор файла.";

struct Slot {
    asset: Arc<storage::Asset>,
    frame: Option<ColorImage>,
}
impl From<storage::Loaded> for Slot {
    fn from(v: storage::Loaded) -> Self {
        Self {
            asset: v.asset,
            frame: Some(v.frame),
        }
    }
}
impl Slot {
    fn take(&mut self, epoch: u64, preview: bool) -> Option<Wallpaper> {
        let image = self.frame.take()?;
        Some(Wallpaper {
            epoch,
            preview,
            id: self.asset.id.clone(),
            video: self.asset.video,
            image,
        })
    }
}
struct Stop {
    id: String,
    cancelled: Arc<AtomicBool>,
}
impl Drop for Stop {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}
#[derive(Default)]
struct Session {
    epoch: u64,
    active: Option<Slot>,
    preview: Option<Slot>,
    sequence: u64,
    stream: Option<Stop>,
}
impl Session {
    fn slot(&mut self, id: &str) -> Option<&mut Slot> {
        if self.preview.as_ref().is_some_and(|s| s.asset.id == id) {
            return self.preview.as_mut();
        }
        self.active.as_mut().filter(|s| s.asset.id == id)
    }
    fn stop(&mut self, id: &str) {
        if self.stream.as_ref().is_some_and(|s| s.id == id) {
            self.stream = None;
        }
    }
    fn discard(&mut self, id: &str) {
        if self.preview.as_ref().is_some_and(|s| s.asset.id == id) {
            self.stop(id);
            self.preview = None;
        }
    }
    fn apply(&mut self, id: &str) -> Result<(), String> {
        if self.preview.as_ref().is_none_or(|s| s.asset.id != id) {
            return Err(FAILURE.into());
        }
        if self.stream.as_ref().is_some_and(|s| s.id != id) {
            self.stream = None;
        }
        let Some(slot) = self.preview.take() else {
            return Err(FAILURE.into());
        };
        slot.asset.commit();
        self.active = Some(slot);
        Ok(())
    }
    fn motion(
        &mut self,
        id: &str,
        sequence: u64,
    ) -> Option<(Arc<storage::Asset>, Arc<AtomicBool>)> {
        if sequence <= self.sequence {
            return None;
        }
        self.sequence = sequence;
        self.stream = None;
        let asset = self.slot(id).filter(|s| s.asset.video)?.asset.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.stream = Some(Stop {
            id: id.into(),
            cancelled: cancelled.clone(),
        });
        Some((asset, cancelled))
    }
}
pub(super) struct State {
    generation: AtomicU64,
    session: Arc<Mutex<Session>>,
    probe: Arc<Mutex<probe::Probe>>,
    decoder: Arc<Semaphore>,
    video_slot: Arc<Semaphore>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            generation: AtomicU64::default(),
            session: Default::default(),
            probe: Default::default(),
            decoder: Arc::new(Semaphore::new(1)),
            video_slot: Arc::new(Semaphore::new(1)),
        }
    }
}
impl State {
    pub fn reset(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut session) = self.session.lock() {
            *session = Session::default();
        }
        if let Ok(mut probe) = self.probe.lock() {
            *probe = probe::Probe::default();
        }
    }
    pub fn take_frame(&self) -> Option<Wallpaper> {
        let mut session = self.session.try_lock().ok()?;
        let epoch = session.epoch;
        if let Some(frame) = session.preview.as_mut().and_then(|s| s.take(epoch, true)) {
            return Some(frame);
        }
        session.active.as_mut()?.take(epoch, false)
    }
    fn current(
        &self,
        epoch: u64,
        generation: u64,
    ) -> Result<std::sync::MutexGuard<'_, Session>, String> {
        let mut session = self.session.lock().map_err(|_| FAILURE)?;
        if self.generation.load(Ordering::Acquire) != generation
            || (session.epoch != 0 && session.epoch != epoch)
        {
            return Err(STALE.into());
        }
        session.epoch = epoch;
        Ok(session)
    }
    fn start(&self, asset: Arc<storage::Asset>, cancel: Arc<AtomicBool>, notify: Notify) {
        let session = Arc::downgrade(&self.session);
        let video_slot = self.video_slot.clone();
        tokio::spawn(async move {
            let Ok(permit) = video_slot.acquire_owned().await else {
                return;
            };
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let fallback = notify.clone();
            let id = asset.id.clone();
            if std::thread::Builder::new()
                .name("luma-background".into())
                .spawn(move || {
                    let _permit = permit;
                    let output = video::play(&asset.path, &cancel, |image| {
                        if cancel.load(Ordering::Acquire) {
                            return false;
                        }
                        queue_frame(&session, &asset.id, image, &notify)
                    });
                    if output.is_err() && !cancel.load(Ordering::Acquire) {
                        notify("wallpaperError", json!(asset.id));
                    }
                })
                .is_err()
            {
                fallback("wallpaperError", json!(id));
            }
        });
    }
}
fn queue_frame(
    session: &Weak<Mutex<Session>>,
    id: &str,
    image: ColorImage,
    notify: &Notify,
) -> bool {
    let Some(state) = session.upgrade() else {
        return false;
    };
    let Ok(mut session) = state.lock() else {
        return false;
    };
    if session.stream.as_ref().is_none_or(|s| s.id != id) {
        return false;
    }
    let Some(slot) = session.slot(id) else {
        return false;
    };
    let wake = slot.frame.replace(image).is_none();
    drop(session);
    if wake {
        notify("wallpaperFrame", Value::Null);
    }
    true
}

impl Core {
    pub async fn appearance(&self, epoch: u64, name: &str, args: Value) -> Reply {
        let state = &self.appearance;
        let generation = state.generation.load(Ordering::Acquire);
        let root = self.profile.with_file_name("v6");
        let id = args[0].as_str().unwrap_or_default().to_owned();
        if self.epoch.load(Ordering::Acquire) != epoch || epoch == 0 {
            return Err(STALE.into());
        }
        match name {
            "appearance.memory" => return Ok(measure::memory()),
            "appearance.import" | "appearance.preferences" => {
                return import_json(self, name == "appearance.preferences").await;
            }
            "appearance.probe" => {
                let guard = state.probe.clone();
                return tokio::task::spawn_blocking(move || {
                    let mut probe = guard.lock().map_err(|_| FAILURE.to_owned())?;
                    Ok(json!(probe.run(&root, &id)))
                })
                .await
                .map_err(|_| FAILURE)?;
            }
            "appearance.motion" => {
                let sequence = args[1].as_u64().unwrap_or_default();
                if let Some((asset, token)) =
                    state.current(epoch, generation)?.motion(&id, sequence)
                {
                    state.start(asset, token, self.notify.clone());
                }
                return Ok(Value::Null);
            }
            "appearance.apply" => {
                state.current(epoch, generation)?.apply(&id)?;
                return Ok(Value::Null);
            }
            "appearance.discard" => {
                state.current(epoch, generation)?.discard(&id);
                return Ok(Value::Null);
            }
            "appearance.pick" | "appearance.load" | "appearance.forget" => {}
            _ => return Err("Неизвестная настройка оформления.".into()),
        }
        let profile = self.db("profileInfo", Value::Null).await?;
        let owner = profile["owner"].as_i64().filter(|&v| v > 0).ok_or(STALE)?;
        if profile["epoch"] != epoch || self.epoch.load(Ordering::Acquire) != epoch {
            return Err(STALE.into());
        }
        if name == "appearance.forget" {
            {
                let mut session = state.current(epoch, generation)?;
                if session.active.as_ref().is_some_and(|s| s.asset.id == id) {
                    session.stop(&id);
                    if let Some(slot) = session.active.take() {
                        slot.asset.discard();
                    }
                    return Ok(Value::Null);
                }
            }
            tokio::task::spawn_blocking(move || storage::forget(&root, owner, &id))
                .await
                .map_err(|_| FAILURE)??;
            return Ok(Value::Null);
        }
        let picking = name == "appearance.pick";
        let input = if picking {
            let file = Desktop::Native(self)
                .dialog()
                .add_filter("Фон Luma", &["png", "jpg", "jpeg", "webp", "mp4", "webm"])
                .pick_file()
                .await;
            let Some(file) = file else {
                return Ok(Value::Null);
            };
            Some(file.path().to_path_buf())
        } else {
            None
        };
        let permit = state
            .decoder
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| FAILURE)?;
        if state.generation.load(Ordering::Acquire) != generation
            || self.epoch.load(Ordering::Acquire) != epoch
        {
            return Err(STALE.into());
        }
        if input.is_none() && storage::needs_upgrade(&root, owner, &id) {
            self.import_v3_background(epoch, owner, &id).await;
            if self.epoch.load(Ordering::Acquire) != epoch
                || state.generation.load(Ordering::Acquire) != generation
            {
                return Err(STALE.into());
            }
        }
        let loading = tokio::task::spawn_blocking(move || {
            let _slot = permit;
            match input {
                Some(file) => storage::prepare(&root, owner, &file),
                None => storage::load(&root, owner, &id),
            }
        });
        let result = tokio::time::timeout(Duration::from_secs(15), loading)
            .await
            .map_err(|_| "Файл открывается слишком долго. Выберите другой фон.")?
            .map_err(|_| FAILURE)??;
        if self.epoch.load(Ordering::Acquire) != epoch {
            return Err(STALE.into());
        }
        let id = result.asset.id.clone();
        let mut session = state.current(epoch, generation)?;
        if picking {
            if let Some(previous) = session.preview.take() {
                session.stop(&previous.asset.id);
            }
            session.preview = Some(result.into());
        } else {
            if let Some(previous) = session.active.take() {
                session.stop(&previous.asset.id);
            }
            session.active = Some(result.into());
        }
        Ok(json!(id))
    }
}
async fn import_json(core: &Core, settings: bool) -> Reply {
    use tokio::io::AsyncReadExt;
    let (label, limit, invalid) = if settings {
        (
            "Настройки Luma",
            100_000u64,
            "Выберите небольшой JSON настроек Luma.",
        )
    } else {
        (
            "Тема Luma",
            65_536u64,
            "Выберите JSON с темой Luma до 64 КиБ.",
        )
    };
    let Some(selected) = Desktop::Native(core)
        .dialog()
        .add_filter(label, &["json"])
        .pick_file()
        .await
    else {
        return Ok(Value::Null);
    };
    let path: PathBuf = selected.path().to_path_buf();
    if path
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("json"))
    {
        return Err(invalid.into());
    }
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|_| "Не удалось открыть выбранный файл.")?;
    if !file
        .metadata()
        .await
        .is_ok_and(|m| m.is_file() && (1..=limit).contains(&m.len()))
    {
        return Err(invalid.into());
    }
    let mut raw = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut raw)
        .await
        .map_err(|_| "Не удалось прочитать выбранный файл.")?;
    if raw.len() as u64 > limit {
        return Err(invalid.into());
    }
    let bytes = raw.strip_prefix(&[239, 187, 191]).unwrap_or(&raw);
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| invalid.into())
}
