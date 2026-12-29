//! Profile-bound access to local recordings and private Yandex destinations.
mod export;
mod local;

use crate::{
    Api, BUSY, CHANGED, Result,
    http::{Music, yandex_url},
    model::{compact, id, id_text, owner, present, text, track_id},
    receipts::{Ledger, Receipt, UNCERTAIN},
};
use local::Source;
use serde_json::{Value, json};
use std::path::Path;
use tokio_util::sync::CancellationToken;

const OWNER: &str = "Файл не принадлежит этому профилю.";
const CHANGED_FILE: &str = "Запись изменилась. Пересканируйте папку.";
const PROFILE: &str = "Сменился профиль. Откройте настройки заново.";
const PARAMS: &str = "Проверьте параметры передачи.";
const PERMISSION: &str = "Проверьте профиль и разрешение на загрузку в Яндекс Музыку.";
const PRIVATE: &str = "Проверьте приватность плейлиста «Luma · Мои файлы» в Яндекс Музыке.";
const FAILED: &str = "Не удалось загрузить файл в Яндекс Музыку. Проверьте подключение и плейлист.";
const TARGET: &str = "Яндекс отклонил загрузку файла";
const STOPPED: &str = "Передача отменена";

struct ReceiptWrite<'a> {
    ledger: &'a Ledger,
    prior: Option<&'a str>,
}
fn metadata(item: &Value) -> Value {
    let field = |key: &str| {
        item[key]
            .as_str()
            .map(|value| value.chars().take(512).collect::<String>())
    };
    compact(json!({"title":field("title"),"artist":field("artist")}))
}
fn public_filename(meta: &Value, path: &Path) -> String {
    let title = [text(&meta["artist"]), text(&meta["title"])]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" - ");
    let sanitized: String = title
        .chars()
        .take(120)
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    format!(
        "{}.{extension}",
        if sanitized.trim().is_empty() {
            "Luma"
        } else {
            &sanitized
        }
    )
}
fn private_kind(list: &Value, uid: &str) -> Result<String> {
    if id_text(owner(list)) != uid || list["visibility"] != "private" {
        return Err(PRIVATE.into());
    }
    id(&list["kind"]).map_err(|_| PRIVATE.into())
}

impl Api<'_> {
    pub async fn files(&self, context: &Value, q: &Value) -> Result<Value> {
        let uid = self.session.uid().map_err(|_| PROFILE)?;
        if context["uid"] != uid {
            return Err(PROFILE.into());
        }
        match text(&q["op"]) {
            "files" => {
                if q["destination"] != "yandex" {
                    return Err(PARAMS.into());
                }
                Ledger::new(&self.core.data, &uid)
                    .inventory(q["automatic"] == true)
                    .await
            }
            "owned" => {
                if q["sizes"] != true {
                    if !context["keys"].is_array() {
                        return Err(PARAMS.into());
                    }
                    return Ok(context["keys"].clone());
                }
                let active = self.core.transfer.start(Value::Null, false, BUSY)?;
                let stop = &active.job.stop;
                tokio::select! {
                    biased;
                    _=stop.cancelled()=>Err(STOPPED.into()),
                    value=self.sizes(context,q,stop.clone())=>value,
                }
            }
            "cancel" => {
                // Stale notifications must not cancel the next recording.
                self.core
                    .transfer
                    .cancel(q.get("uploadKey").filter(|k| k.is_string()));
                Ok(Value::Null)
            }
            "upload" => {
                if q["destination"] != "yandex" {
                    return Err(PERMISSION.into());
                }
                let active = self.core.transfer.start(q["key"].clone(), false, BUSY)?;
                let stop = &active.job.stop;
                tokio::select! {
                    biased;
                    _=stop.cancelled()=>Err(STOPPED.into()),
                    result=self.upload_one(&uid,&context["source"],q,stop.clone())=>result,
                }
            }
            _ => Err("Нет команды".into()),
        }
    }

    fn current(&self, key: &str, path: &Path) -> Result<()> {
        if self.session.stop.is_cancelled() {
            return Err(CHANGED.into());
        }
        if self.path(key).as_deref() != Some(path) {
            return Err(OWNER.into());
        }
        Ok(())
    }

    async fn upload_one(
        &self,
        uid: &str,
        binding: &Value,
        q: &Value,
        stop: CancellationToken,
    ) -> Result<Value> {
        let key = q["key"].as_str().filter(|s| !s.is_empty()).ok_or(OWNER)?;
        let path = self.path(key).ok_or(OWNER)?;
        let trusted = binding["path"].as_str().ok_or(OWNER)?;
        if binding["key"] != key
            || path.as_os_str() != std::ffi::OsStr::new(trusted)
            || !local::allowed(&path)
        {
            return Err(OWNER.into());
        }
        let automatic = q["automatic"] == true;
        if automatic && !present(&q["digest"]) {
            return Err(PERMISSION.into());
        }
        let source = self.source(key, path, true, stop).await?;
        if [&q["digest"], &binding["digest"]]
            .iter()
            .any(|digest| present(digest) && **digest != source.digest)
            || q.get("expectedSize")
                .is_some_and(|v| v.as_u64() != Some(source.size))
            || q.get("modified").is_some_and(|v| {
                !v.as_f64()
                    .is_some_and(|t| (t - source.modified).abs() <= 0.0005)
            })
        {
            return Err(CHANGED_FILE.into());
        }
        self.current(&source.key, &source.path)?;
        let ledger = Ledger::new(&self.core.data, uid);
        let digest = source.digest.clone();
        let (receipt, destination) = ledger.lookup(&digest).await?;
        let prior = match receipt {
            Receipt::Accepted(track) => {
                if !crate::model::valid_track(&track) {
                    return Err(UNCERTAIN.into());
                }
                return Ok(json!({"id":digest,"track":track,"existing":true}));
            }
            Receipt::Pending(_) if automatic || q["retryUnconfirmed"] != true => {
                return Err(UNCERTAIN.into());
            }
            Receipt::Pending(track) => Some(track),
            Receipt::Absent => None,
        };
        let mut existing = None;
        if let Some(kind) = destination {
            let lists = self
                .music(Music::get(&format!("/users/{uid}/playlists/list")))
                .await?;
            let lists = lists.as_array().ok_or(FAILED)?;
            if let Some(row) = lists.iter().find(|row| id_text(&row["kind"]) == kind)
                && row["trackCount"].as_u64().unwrap_or_default() < 10_000
            {
                existing = Some(private_kind(row, uid)?);
            }
        }
        self.current(&source.key, &source.path)?;
        let kind = match existing {
            Some(kind) => kind,
            None => self.create_private(uid, "Luma · Мои файлы").await?,
        };
        self.current(&source.key, &source.path)?;
        ledger.destination(&kind).await?;
        let track = self
            .send_file(
                uid,
                &kind,
                q,
                source,
                Some(ReceiptWrite {
                    ledger: &ledger,
                    prior: prior.as_deref(),
                }),
            )
            .await?;
        Ok(json!({"id":digest,"track":track}))
    }

    async fn create_private(&self, uid: &str, title: &str) -> Result<String> {
        let created = self
            .music(
                Music::get(&format!("/users/{uid}/playlists/create"))
                    .form(&[("title", title), ("visibility", "private")]),
            )
            .await?;
        if !created.is_object() {
            return Err("Плейлист не создан".into());
        }
        private_kind(&created, uid)
    }

    async fn send_file(
        &self,
        uid: &str,
        kind: &str,
        item: &Value,
        source: Source,
        receipt: Option<ReceiptWrite<'_>>,
    ) -> Result<String> {
        self.current(&source.key, &source.path)?;
        let meta = metadata(item);
        let name = public_filename(&meta, &source.path);
        let target = self
            .music(Music::get("/loader/upload-url").post().query(&[
                ("uid", uid),
                ("playlist-id", &format!("{uid}:{kind}")),
                ("path", &name),
            ]))
            .await?;
        let track = track_id(&target["ugc-track-id"]).map_err(|_| TARGET)?;
        let url = yandex_url(text(&target["post-target"]))
            .map_err(|_| "Неподдерживаемый адрес загрузки")?;
        self.current(&source.key, &source.path)?;
        if let Some(write) = &receipt {
            write
                .ledger
                .sending(&source.digest, kind, &track, write.prior)
                .await?;
        }
        self.current(&source.key, &source.path)?;
        self.core
            .http
            .upload(url, name, source.file, source.size)
            .await?;
        if let Some(write) = receipt {
            write.ledger.accepted(&source.digest, &track).await?;
        }
        self.current(&source.key, &source.path)?;
        // The bytes were accepted already. A tag failure must not replay them.
        let _ = self
            .music(Music::get(&format!("/ugc/tracks/{track}/change")).json(&meta))
            .await;
        Ok(track)
    }
}
