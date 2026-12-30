use super::private_kind;
use crate::{
    Api, Notify, Result,
    http::Music,
    model::{compact, id_text, present, rows, text, track_id},
};
use serde_json::{Value, json};

const STALE: &str = "Список записей изменился. Откройте экспорт заново.";
const INTERRUPTED: &str =
    "Приватный плейлист создан. Загрузка прервалась, проверьте его состав в Яндексе.";

struct Progress<'a>(&'a Notify);
impl Drop for Progress<'_> {
    fn drop(&mut self) {
        (self.0)("progress", json!(""));
    }
}

impl Api<'_> {
    pub async fn export(&self, title: &Value, items: &Value, context: &Value) -> Result<Value> {
        let active = self
            .core
            .exporting
            .start(Value::Null, false, "Уже идёт экспорт плейлиста")?;
        let _progress = Progress(&self.core.notify);
        tokio::select! {
            biased;
            _ = active.job.stop.cancelled() => Err(crate::CANCELLED.into()),
            result = self.export_active(title, items, context, &active.job.stop) => result,
        }
    }

    async fn export_active(
        &self,
        title: &Value,
        items: &Value,
        context: &Value,
        stop: &tokio_util::sync::CancellationToken,
    ) -> Result<Value> {
        let uid = self.session.uid()?;
        let plan = self.plan(items, context).await?;
        let items = rows(items);
        if plan.ready.len() + plan.local.len() != items.len()
            || plan
                .local
                .iter()
                .any(|i| items[*i]["stamp"].as_str() != plan.stamps.get(i).map(String::as_str))
        {
            return Err(STALE.into());
        }
        let title = title
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or("Укажите название плейлиста")?;
        let title: String = title.chars().take(100).collect();
        let kind = self.create_private(&uid, &title).await?;
        self.fill(&uid, &kind, items, stop)
            .await
            .map_err(|_| INTERRUPTED.into())
    }

    async fn export_track(&self, uid: &str, kind: &str, item: &Value) -> Result<Value> {
        let key = text(&item["file"]);
        let path = self.path(key).ok_or(STALE)?;
        let source = self
            .source(key, path, true, self.session.stop.child_token())
            .await?;
        if item["stamp"] != source.stamp {
            return Err(STALE.into());
        }
        let digest = source.digest.clone();
        let id = self.send_file(uid, kind, item, source, None).await?;
        Ok(json!({"track":id,"id":digest,"key":key}))
    }

    async fn fill(
        &self,
        uid: &str,
        kind: &str,
        items: &[Value],
        stop: &tokio_util::sync::CancellationToken,
    ) -> Result<Value> {
        let mut entries = Vec::with_capacity(items.len());
        let mut uploaded = Vec::new();
        let mut skipped = 0;
        for (index, item) in items.iter().enumerate() {
            if stop.is_cancelled() {
                return Err(crate::CANCELLED.into());
            }
            if present(&item["file"]) {
                (self.core.notify)(
                    "progress",
                    json!(format!("Загрузка · {} из {}", index + 1, items.len())),
                );
                match self.export_track(uid, kind, item).await {
                    Ok(link) => {
                        // Only the provider ID belongs in the remote playlist.
                        entries.push(json!({"id":link["track"]}));
                        uploaded.push(link);
                    }
                    Err(_) => skipped += 1,
                }
            } else {
                entries.push(json!({"id":item["id"],"albumId":item["albumId"]}));
            }
        }
        let path = format!("/users/{uid}/playlists/{kind}");
        let saved = self.music(Music::get(&path)).await?;
        if private_kind(&saved, uid)? != kind {
            return Err(INTERRUPTED.into());
        }
        let old = saved["tracks"].as_array().ok_or(INTERRUPTED)?;
        let previous = old
            .iter()
            .map(|t| {
                Ok(compact(
                    json!({"id":track_id(&t["id"])?,"albumId":t["albumId"]}),
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let ids = |entry: &Value| id_text(&entry["id"]);
        if !entries.is_empty() && !previous.iter().map(ids).eq(entries.iter().map(ids)) {
            let mut revision = id_text(&saved["revision"]);
            for (batch, tracks) in entries.chunks(200).enumerate() {
                if revision.is_empty() {
                    return Err(INTERRUPTED.into());
                }
                let mut diff = Vec::new();
                if batch == 0 && !previous.is_empty() {
                    diff.push(
                        json!({"op":"delete","from":0,"to":previous.len(),"tracks":previous}),
                    );
                }
                diff.push(json!({"op":"insert","at":batch*200,"tracks":tracks}));
                let changes = Value::Array(diff).to_string();
                let result = self
                    .music(
                        Music::get(&format!("{path}/change-relative"))
                            .form(&[("revision", &revision), ("diff", &changes)]),
                    )
                    .await?;
                revision = id_text(&result["revision"]);
                if revision.is_empty() || revision == "0" {
                    return Err(INTERRUPTED.into());
                }
            }
        }
        Ok(json!({"added":entries.len(),"skipped":skipped,"uploaded":uploaded}))
    }
}
