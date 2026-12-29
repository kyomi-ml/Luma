use super::Core;
use crate::{Desktop, Reply, replay};
use luma_replay::{Period, report};
use luma_ui::{millis, rows, string};
use serde_json::{Value, json};
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

#[derive(Default)]
pub(super) struct State {
    revision: AtomicU64,
    image: Mutex<Option<(String, Vec<u8>)>>,
    worker: tokio::sync::Mutex<()>,
}
impl State {
    pub fn reset(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.image.lock() {
            *guard = None;
        }
    }
    pub fn poster(&self, path: &str) -> Option<Vec<u8>> {
        let guard = self.image.lock().ok()?;
        guard
            .as_ref()
            .and_then(|(key, data)| (key == path).then(|| data.clone()))
    }
}

impl Core {
    pub async fn statistics(
        &self,
        epoch: u64,
        name: &str,
        mut args: Value,
        mut fields: luma_ui::SharedFields,
    ) -> Reply {
        if epoch == 0 || self.epoch.load(Ordering::Acquire) != epoch {
            return Err("Профиль изменён".into());
        }
        match name {
            "replayExport" | "replayCopy" => {
                let bytes = self
                    .statistics
                    .poster(string(&args[0]))
                    .ok_or("Карточка обновлена. Попробуйте ещё раз.")?;
                let outcome = if name == "replayCopy" {
                    replay::copy_bytes(bytes).await?
                } else {
                    replay::save_bytes(Desktop::Native(self), &bytes).await?
                };
                Ok(json!(outcome))
            }
            "replayCSV" => {
                let text = tokio::task::spawn_blocking(move || {
                    luma_replay::export(&args[0], args[1] == true, args[2] == true)
                })
                .await
                .map_err(|_| "Не удалось подготовить CSV")??;
                crate::documents::save(Desktop::Native(self), json!({"kind":"stats","text":text}))
                    .await
            }
            _ => {
                let revision = args[0].as_u64().ok_or("Недопустимый запрос")?;
                let period = Period::new(
                    string(&args[1]),
                    args[2].as_i64().unwrap_or_default(),
                    millis() as i64,
                    args[3] == true,
                )
                .ok_or("Проверьте выбранный период")?;
                let journal = fields.remove("journal").unwrap_or_else(|| {
                    std::sync::Arc::new(args.get_mut(4).map(Value::take).unwrap_or_default())
                });
                let state = &self.statistics;
                let token = state.revision.fetch_add(1, Ordering::AcqRel) + 1;
                let _lock = state.worker.lock().await;
                let active = || {
                    epoch == self.epoch.load(Ordering::Acquire)
                        && token == state.revision.load(Ordering::Acquire)
                };
                if !active() {
                    return Ok(Value::Null);
                }
                let measurement = self.db("listenSummary", period.query(epoch)).await?;
                let (mut output, card) = tokio::task::spawn_blocking(move || {
                    let stats = report(rows(&journal), &period, &measurement);
                    let card = stats.card.as_ref().map(luma_replay::png);
                    (stats.details, card)
                })
                .await
                .map_err(|_| "Не удалось получить статистику")?;
                if !active() {
                    return Ok(Value::Null);
                }
                let path = format!("replay:{epoch}:{revision}");
                let mut image = state.image.lock().map_err(|_| "Карточка недоступна")?;
                *image = None;
                match card {
                    Some(Ok(bytes)) => {
                        output["poster"] = json!(path);
                        *image = Some((path, bytes));
                    }
                    Some(Err(message)) => output["error"] = json!(message),
                    None => {}
                }
                Ok(output)
            }
        }
    }
}
