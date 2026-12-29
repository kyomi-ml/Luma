//! Only the native picker may choose a new root. Private work descriptors
//! stay on the service side of the bridge, including after a restart.
use super::*;

pub(super) async fn run(window: Desktop<'_>, name: &str, mut req: Value) -> Reply {
    let mut args = json!({"epoch":req["epoch"],"id":req["id"]});
    match name {
        "libraryChoose" => {
            let mode = req["mode"]
                .as_str()
                .filter(|s| matches!(*s, "repair" | "add"))
                .ok_or("Неизвестный режим")?;
            let title = if mode == "repair" {
                "Найти перемещённые файлы"
            } else {
                "Добавить папку"
            };
            let Some(folder) = window.dialog().set_title(title).pick_folder().await else {
                return Ok(Value::Null);
            };
            args["root"] = json!(folder.path().to_str().ok_or("Путь к папке недоступен")?);
            args["mode"] = json!(mode);
            window.db("libraryBegin", args).await
        }
        "libraryStatus" => window.db(name, args).await,
        "libraryCancel" | "libraryPause" => {
            args["paused"] = json!(req["paused"] == true);
            let stop = name == "libraryCancel" || args["paused"] == true;
            let id = args["id"].clone();
            let result = window.db(name, args).await?;
            if stop {
                let _ = window.request("__cancelFolder", json!([id])).await;
            }
            Ok(result)
        }
        "libraryStep" | "libraryApply" => {
            if name == "libraryApply" {
                args["allow"] = req["allow"].take()
            }
            let mut work = window.db("libraryWork", args.clone()).await?;
            let stage = work["stage"].take();
            if (stage == "review") != (name == "libraryApply") {
                return Err("Проверка уже перешла к другому этапу.".into());
            }
            args["done"] = work["done"].take();
            if stage == "review" {
                // A moved library can be far larger than the per-request deadline.
                // Recheck the approved candidates in batches before committing anything.
                let Value::Array(rows) = work["proposed"].take() else {
                    return Err("Не удалось проверить файлы".into());
                };
                let limit = if work["mode"] == "repair" { 24 } else { 512 };
                for (i, batch) in rows.chunks(limit).enumerate() {
                    work["proposed"] = json!(batch);
                    window.request("__folder", json!(["check", work])).await?;
                    if rows.len() > limit {
                        window.notify(
                            "folder-checked",
                            json!({"id":args["id"], "done":i*limit+batch.len(), "total":rows.len()}),
                        );
                    }
                }
                let mut summary = window.db("libraryCommit", args.clone()).await?;
                let paths = window.db("mount", Value::Null).await?;
                summary["mounted"] = json!(
                    window
                        .request("__mount", Value::Array(vec![paths]))
                        .await
                        .is_ok()
                );
                summary["files"] = window.db("libraryFiles", args).await?;
                Ok(summary)
            } else {
                args["result"] = window
                    .request("__folder", Value::Array(vec![stage.clone(), work]))
                    .await?;
                args["stage"] = stage;
                window.db("libraryRecord", args).await
            }
        }
        _ => Err("Недоступно".into()),
    }
}
