//! Thin adapter for the compatibility renderer. Native Windows and this
//! renderer run the same Rust services, including their cancellation scopes.
use crate::Reply;
use luma_runtime::Runtime;
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use tauri::{AppHandle, Emitter};

pub struct Service(Runtime);
impl Service {
    pub fn start(app: AppHandle, profile: &Path) -> std::io::Result<Self> {
        let notify = Arc::new(move |event: &str, data: Value| {
            let _ = app.emit_to("main", "music", json!({"event":event,"data":data}));
        });
        tauri::async_runtime::block_on(Runtime::start(profile, notify)).map(Self)
    }

    pub async fn stop(&self) {
        self.0.shutdown().await
    }
    pub async fn request(&self, name: &str, args: Value) -> Reply {
        self.0.request(name, args).await
    }
}
