//! Queue mutations keep metadata in the owner's Vec and return a small
//! index mapping for the navigation state. No network request is made here.
use super::{QueueOrder, list, now, text, truth};
use luma_discovery::fingerprint;
use serde_json::{Value, json};
use std::collections::HashSet;

pub(crate) fn reasons() -> Value {
    json!({
        "similar":"Похоже на предыдущую запись",
        "wave":"Автопродолжение волны",
        "chart":"Из чарта · нет похожих записей",
        "library":"Из «Моих файлов»",
        "catalog":"Из чарта Яндекс Музыки"
    })
}

pub fn local_continuation(settings: &Value) -> &'static str {
    match text(&settings["localContinuation"]) {
        "stop" => "stop",
        "catalog" => "catalog",
        _ => "library",
    }
}

pub fn continuation_source(active: &Value, settings: &Value, wave: bool) -> &'static str {
    if !truth(&settings["autoplay"]) || !truth(active) {
        return "stop";
    }
    if truth(&active["file"]) || text(&active["id"]).starts_with("local-") {
        return local_continuation(settings);
    }
    if wave { "wave" } else { "similar" }
}

fn candidate(row: &Value) -> bool {
    truth(&row["id"]) && !truth(&row["unavailable"])
}

/// The caller resolves the optional network request and supplies its rows
/// in recommended. File continuation never reads the catalogue results.
pub fn plan_continuation(input: &Value) -> Value {
    plan_continuation_rows(
        input,
        list(&input["files"]),
        list(&input["queue"]),
        list(&input["journal"]),
    )
}

/// Read immutable profile snapshots directly. Only selected candidates are
/// copied into the response, even for a six-figure source collection.
pub fn plan_continuation_rows(
    input: &Value,
    files: &[Value],
    queue: &[Value],
    journal: &[Value],
) -> Value {
    let source = text(&input["source"]);
    let active = &input["active"];
    if !active.is_object() || !matches!(source, "library" | "catalog" | "wave" | "similar") {
        return json!({"reason":"stop","rows":[]});
    }
    let days = input["days"].as_f64().unwrap_or(0.);
    let at = input["now"].as_i64().unwrap_or_else(now);
    let cutoff = at as f64 - days * 86_400_000.;
    let recent: HashSet<_> = journal
        .iter()
        .filter(|t| {
            days > 0. && !truth(&t["failed"]) && t["at"].as_f64().is_some_and(|time| time > cutoff)
        })
        .map(fingerprint)
        .collect();
    let allowed = |row: &Value| {
        candidate(row)
            && row["id"] != active["id"]
            && (recent.is_empty() || !recent.contains(&fingerprint(row)))
    };
    if source == "library" {
        let queued: HashSet<_> = queue.iter().map(|t| &t["id"]).collect();
        let mut groups: [Vec<&Value>; 3] = Default::default();
        for row in files {
            let file = text(&row["file"]);
            if file.is_empty()
                || file.starts_with("cloud-")
                || queued.contains(&row["id"])
                || !allowed(row)
            {
                continue;
            }
            let group = if truth(&active["artist"]) && active["artist"] == row["artist"] {
                0
            } else if truth(&active["genre"]) && active["genre"] == row["genre"] {
                1
            } else {
                2
            };
            if groups[group].len() < 12 {
                groups[group].push(row);
            }
            if groups[0].len() == 12 {
                break;
            }
        }
        let rows: Vec<_> = groups.into_iter().flatten().take(12).collect();
        return json!({"reason":"library","rows":rows});
    }
    if matches!(source, "wave" | "similar") {
        let recommended = list(input.get("recommended").unwrap_or(&input["recommend"]));
        let rows: Vec<_> = recommended.iter().filter(|v| allowed(v)).collect();
        if !rows.is_empty() {
            return json!({"reason":source,"rows":rows});
        }
    }
    let mut chart: Vec<_> = list(&input["chart"])
        .iter()
        .filter(|v| allowed(v))
        .collect();
    // A partial Fisher-Yates draw gives uniformly distributed chart choices
    // without depending on an inconsistent random sort comparator.
    let mut seed = input["seed"].as_u64().unwrap_or(at as u64) as u32;
    seed = seed.max(1);
    for i in 0..chart.len().min(12) {
        let pick = i + super::order::draw(&mut seed) as usize % (chart.len() - i);
        chart.swap(i, pick);
    }
    chart.truncate(12);
    json!({"reason":if source=="catalog"{"catalog"}else{"chart"},"rows":chart})
}

#[derive(Clone, Debug)]
pub struct Edit {
    /// For continuations this is the position to play. For moves it is
    /// the current occurrence's new position.
    pub index: usize,
    /// Position of the current occurrence before selecting a continuation.
    pub previous_slot: Option<usize>,
    /// Half-open range of inserted rows.
    pub start: usize,
    pub end: usize,
    pub source: Vec<Option<usize>>,
}

impl Edit {
    pub fn rebase(&self, order: &mut QueueOrder, rows: &[Value]) {
        if !self.source.is_empty() {
            order.rebase(
                rows,
                self.previous_slot.unwrap_or(self.index),
                Some(&self.source),
            );
        }
    }

    pub(crate) fn as_response(&self, operation: &str, rows: Vec<Value>) -> Value {
        let mut result = json!({});
        result["queue"] = Value::Array(rows);
        if !self.source.is_empty() {
            let indices = self
                .source
                .iter()
                .map(|v| v.map_or(-1, |i| i as i64))
                .collect::<Vec<_>>();
            result["source"] = json!(indices);
        }
        if operation == "insertBatch" {
            result["start"] = json!(self.start);
            result["end"] = json!(self.end);
        } else {
            result["index"] = json!(self.index);
            if let Some(slot) = self.previous_slot {
                result["previousSlot"] = json!(slot);
            }
        }
        result
    }
}

fn manual(row: &mut Value) {
    if let Some(map) = row.as_object_mut() {
        map.insert("queuedByHand".into(), Value::Bool(true));
        map.remove("suggestion");
    }
}

pub fn add_manual(queue: &mut Vec<Value>, index: usize, item: &Value, next: bool) {
    if !item.is_object() {
        return;
    }
    let at = if next {
        index.saturating_add(1).min(queue.len())
    } else {
        queue.len()
    };
    let mut copy = item.clone();
    manual(&mut copy);
    queue.insert(at, copy);
}

pub fn insert_batch(
    queue: &mut Vec<Value>,
    index: usize,
    rows: &[Value],
    radio: bool,
    append: bool,
) -> Option<Edit> {
    insert_owned_batch(queue, index, rows.to_vec(), radio, append)
}

/// Moves a prepared block into the queue without cloning track metadata.
pub fn insert_owned_batch(
    queue: &mut Vec<Value>,
    index: usize,
    mut block: Vec<Value>,
    radio: bool,
    append: bool,
) -> Option<Edit> {
    block.retain_mut(|track| {
        if !candidate(track) {
            return false;
        }
        if radio {
            track["suggestion"] = json!("wave");
            track["queuedByHand"] = json!(false);
        } else {
            manual(track);
        }
        true
    });
    if block.is_empty() {
        return None;
    }
    let mut start = if append || queue.is_empty() {
        queue.len()
    } else {
        index.saturating_add(1).min(queue.len())
    };
    if radio {
        while queue.get(start).is_some_and(|v| truth(&v["queuedByHand"])) {
            start += 1;
        }
    }
    let end = start + block.len();
    let n = block.len();
    if queue.is_empty() {
        *queue = block;
    } else {
        queue.splice(start..start, block);
    }
    let source = (0..queue.len())
        .map(|i| {
            if i < start {
                Some(i)
            } else if i < end {
                None
            } else {
                Some(i - n)
            }
        })
        .collect();
    Some(Edit {
        index,
        previous_slot: None,
        start,
        end,
        source,
    })
}

pub fn move_queue(
    queue: &mut Vec<Value>,
    index: usize,
    from: usize,
    to: Option<usize>,
) -> Option<Edit> {
    if index >= queue.len()
        || from >= queue.len()
        || to.is_some_and(|i| i >= queue.len())
        || (from == index && to.is_none())
        || to == Some(from)
    {
        return None;
    }
    let mut item = queue.remove(from);
    if let Some(position) = to {
        manual(&mut item);
        queue.insert(position, item);
    }
    let after = index - usize::from(from < index);
    let index = if from == index {
        to?
    } else {
        after + usize::from(to.is_some_and(|i| i <= after))
    };
    let source = (0..queue.len())
        .map(|i| {
            if to == Some(i) {
                return Some(from);
            }
            let before = i - usize::from(to.is_some_and(|to| i > to));
            Some(before + usize::from(before >= from))
        })
        .collect();
    Some(Edit {
        index,
        previous_slot: None,
        start: 0,
        end: 0,
        source,
    })
}

/// Keep manual rows regardless of age. If the listener edited the list while
/// a recommendation was in flight, their new next entry wins.
pub fn continue_queue(
    queue: &mut Vec<Value>,
    index: usize,
    rows: &[Value],
    reason: &str,
    edited: bool,
) -> Option<Edit> {
    let active = queue.get(index)?;
    if edited && index + 1 < queue.len() {
        return Some(Edit {
            index: index + 1,
            previous_slot: None,
            start: 0,
            end: 0,
            source: vec![],
        });
    }
    let mut added = rows
        .iter()
        .find(|t| candidate(t) && t["id"] != active["id"])?
        .clone();
    added["suggestion"] = json!(reason);
    added["queuedByHand"] = json!(false);
    let n = queue.len();
    let mut source = Vec::with_capacity(n + 1);
    let mut previous_slot = None;
    let mut i = 0;
    queue.retain(|row| {
        let keep = n <= 200
            || i == index
            || i >= n.saturating_sub(160)
            || !truth(&row["suggestion"])
            || truth(&row["queuedByHand"]);
        if i == index {
            previous_slot = Some(source.len());
        }
        if keep {
            source.push(Some(i));
        }
        i += 1;
        keep
    });
    let start = queue.len();
    queue.push(added);
    source.push(None);
    Some(Edit {
        index: start,
        previous_slot,
        start,
        end: start + 1,
        source,
    })
}
