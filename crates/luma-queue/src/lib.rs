#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
mod order;
mod plan;
mod reports;
mod transport;

pub use order::QueueOrder;
pub use plan::{
    Edit, add_manual, continuation_source, continue_queue, insert_batch, insert_owned_batch,
    local_continuation, move_queue, plan_continuation, plan_continuation_rows,
};
pub use reports::{listen_report, receipt, report_document, report_period};
pub use transport::{RETRY_DELAYS, failure_action, playback_failure, share_moment};

use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Reply = Result<Value, String>;

fn number(v: &Value) -> Option<usize> {
    v.as_u64().and_then(|v| v.try_into().ok())
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Adapter for callers retaining the JavaScript operation names. Large active
/// queues should use the typed in-place operations to avoid copying metadata.
pub fn call(name: &str, args: &[Value]) -> Reply {
    let arg = |i: usize| args.get(i).unwrap_or(&Value::Null);
    let at = |i| number(arg(i)).ok_or_else(|| "Нужен индекс записи".to_owned());
    let bool_at = |i| arg(i) == true;
    let queue = || {
        arg(0)
            .as_array()
            .cloned()
            .ok_or_else(|| "Нужна очередь записей".to_owned())
    };
    let result = match name {
        "reasons" => plan::reasons(),
        "localContinuation" => json!(local_continuation(arg(0))),
        "continuationSource" => json!(continuation_source(arg(0), arg(1), bool_at(2))),
        "planContinuation" => plan_continuation(arg(0)),
        "addManual" => {
            let mut rows = queue()?;
            add_manual(&mut rows, at(1)?, arg(2), bool_at(3));
            Value::Array(rows)
        }
        "moveQueue" | "insertBatch" | "continueQueue" => {
            let mut rows = queue()?;
            let edit = match name {
                "moveQueue" => move_queue(
                    &mut rows,
                    at(1)?,
                    at(2)?,
                    if arg(3).is_null() { None } else { Some(at(3)?) },
                ),
                "insertBatch" => insert_batch(
                    &mut rows,
                    at(1)?,
                    list(arg(2)),
                    arg(3)["radio"] == true,
                    arg(3)["append"] == true,
                ),
                _ => continue_queue(
                    &mut rows,
                    at(1)?,
                    list(arg(2)),
                    text(arg(3)),
                    arg(4) != false,
                ),
            };
            edit.map_or(Value::Null, |e| e.as_response(name, rows))
        }
        "playbackFailure" => json!(playback_failure(arg(0), arg(1), arg(2))),
        "failureAction" => json!(failure_action(text(arg(0)), at(1)?, at(2)?, bool_at(3))),
        "retryDelays" => json!(RETRY_DELAYS),
        "shareMoment" => share_moment(arg(0), arg(1).as_f64().unwrap_or(0.), text(arg(2))),
        "reportPeriod" => report_period(arg(0).as_i64().unwrap_or_else(now)),
        "listenReport" => {
            let events = arg(1).as_array().ok_or("Нужна история прослушивания")?;
            return listen_report(text(arg(0)), events, arg(2), arg(3));
        }
        "reportDocument" => Value::String(report_document(arg(0))?),
        "receipt" => {
            let mut journal = queue()?;
            receipt(&mut journal, arg(1));
            Value::Array(journal)
        }
        _ => return Err("Неизвестная операция очереди".into()),
    };
    Ok(result)
}
