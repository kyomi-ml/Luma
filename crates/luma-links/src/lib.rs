//! Network and file publications share the same redaction policy. None are
//! started by opening a profile. Owners must explicitly enable each target.
mod discord;
pub mod http;
pub mod media;
mod obs;
mod phone;
mod widget;

use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
pub type Notify = Arc<dyn Fn(&str, Value) + Send + Sync>;
pub type Reply = Result<Value, String>;

pub struct Links {
    presence: discord::Presence,
    obs: obs::Overlay,
    remote: phone::Remote,
    widget: widget::Widget,
}

impl Links {
    pub fn new(data: &Path, notify: Notify) -> Self {
        Self {
            presence: discord::Presence::start(notify.clone()),
            remote: phone::Remote::new(notify),
            obs: obs::Overlay::default(),
            widget: widget::Widget::new(data),
        }
    }

    pub async fn call(&self, name: &str, args: &[Value]) -> Reply {
        let first = args.first().unwrap_or(&Value::Null);
        let second = args.get(1).unwrap_or(&Value::Null);
        match name {
            "presence" => self.presence.publish(first, second).await,
            "__queuePresence" => {
                // Native Discord status is delivered by the actor's
                // discord-status events. Admission alone is not an ACK.
                drop(self.presence.enqueue(first, second).await?);
                Ok(json!("queued"))
            }
            "obsStart" => self.obs.start(first).await,
            "obsStop" => Ok(json!(self.obs.stop(first))),
            "obsUpdate" => Ok(json!(self.obs.update(
                first,
                second,
                args.get(2).unwrap_or(&Value::Null)
            ))),
            "widgetNow" => self.widget.update(first).await,
            "remote" => self.remote.open(first).await,
            "remoteStatus" => self.remote.status().await,
            _ => Err("Действие недоступно".into()),
        }
    }

    pub async fn revoke(&self) {
        self.obs.stop(&Value::Null);
        self.remote.stop();
        let _ = tokio::join!(
            self.presence.publish(&Value::Null, &Value::Null),
            self.widget.update(&Value::Null)
        );
    }
}
