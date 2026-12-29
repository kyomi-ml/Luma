//! Selection state for explicit online lookup. The host owns transport,
// consent, inter-request delay and cancellation of already dispatched work.
use crate::{INVALID, Result, array, limited, matcher, string, truthy};
use indexmap::{IndexMap, IndexSet};
use serde_json::{Value, json};

const MAX_QUERIES: usize = 20;

pub fn group(entry: &Value) -> &'static str {
    if truthy(&entry["excluded"]) {
        "skip"
    } else if truthy(&entry["track"]) {
        "ready"
    } else if entry["candidates"]
        .as_array()
        .is_some_and(|v| !v.is_empty())
    {
        "review"
    } else {
        "missing"
    }
}

pub fn plan(entries: &[Value]) -> Result<Value> {
    let entries = limited(entries)?;
    let mut fresh = IndexSet::new();
    let mut retry = IndexMap::new();
    let mut attempted = false;
    for entry in entries {
        let query = string(&entry["row"]["query"]);
        let previous = entry["attempt"].as_u64().unwrap_or_default();
        attempted |= previous > 0;
        if query.is_empty() || group(entry) != "missing" || !matcher::safe_query(query) {
            continue;
        }
        if previous > 0 {
            retry.insert(query, previous);
        } else {
            fresh.insert(query);
        }
        if fresh.len() == MAX_QUERIES {
            break;
        }
    }
    let label = if fresh.is_empty() {
        "retry"
    } else if attempted {
        "nextBatch"
    } else {
        "online"
    };
    if fresh.is_empty() {
        retry.sort_by(|_, a, _, b| a.cmp(b));
        fresh.extend(retry.into_keys().take(MAX_QUERIES));
    }
    let mut grouped: IndexMap<_, Vec<usize>> = fresh.into_iter().map(|q| (q, Vec::new())).collect();
    if !grouped.is_empty() {
        for (i, entry) in entries.iter().enumerate() {
            if group(entry) == "missing"
                && let Some(bucket) = grouped.get_mut(string(&entry["row"]["query"]))
            {
                bucket.push(i);
            }
        }
    }
    let mut result = json!({"label":label});
    result["groups"] = Value::Array(
        grouped
            .into_iter()
            .map(|(query, indices)| json!({"query":query,"indices":indices}))
            .collect(),
    );
    Ok(result)
}

pub fn unmatched(entries: &[Value], missing: &str) -> Result<Value> {
    let mut output = String::new();
    for (i, entry) in limited(entries)?.iter().enumerate() {
        if truthy(&entry["excluded"]) || truthy(&entry["track"]) {
            continue;
        }
        let text = string(&entry["row"]["query"]);
        let text = if matcher::safe_query(text) {
            text
        } else {
            missing
        };
        if !output.is_empty() {
            output.push('\n');
        }
        // Numeric prefixes keep spreadsheet paste inert even for formula-like titles.
        output.push_str(&format!("{}. {}", i + 1, text.replace(['\r', '\n'], " ")));
        if output.len() > crate::MAX_BYTES {
            return Err(crate::TOO_LARGE);
        }
    }
    Ok(Value::String(output))
}

pub fn resolve(
    entries: &[Value],
    indices: &[Value],
    tracks: &Value,
    attempt: &Value,
) -> Result<Value> {
    let entries = limited(entries)?;
    let indices = limited(indices)?
        .iter()
        .map(|v| {
            crate::index(Some(v)).and_then(|i| {
                if i < entries.len() {
                    Ok(i)
                } else {
                    Err(INVALID)
                }
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let attempt = attempt.as_u64().ok_or(INVALID)?;
    let matches = if tracks.is_null() {
        None
    } else {
        let tracks = array(tracks)?;
        let rows: Vec<_> = indices.iter().map(|&i| &entries[i]["row"]).collect();
        Some(if rows.len() > 10 {
            matcher::selected(tracks, rows)
        } else {
            rows.into_iter()
                .map(|row| matcher::candidates(row, tracks, false))
                .collect()
        })
    };
    let mut next = entries.to_vec();
    let mut resolved = matches.map(Vec::into_iter);
    for i in indices {
        let entry = next[i].as_object_mut().ok_or(INVALID)?;
        if let Some(matches) = resolved.as_mut() {
            let Value::Object(choice) = matches.next().ok_or(INVALID)? else {
                return Err(INVALID);
            };
            entry.extend(choice);
        }
        entry.insert("attempt".into(), Value::from(attempt));
        entry.insert("failed".into(), Value::from(tracks.is_null()));
    }
    Ok(Value::Array(next))
}

pub fn catalog(result: &Value) -> Value {
    let Some(tracks) = result["tracks"].as_array() else {
        return Value::Null;
    };
    Value::Array(
        tracks
            .iter()
            .filter(|t| truthy(&t["id"]) && truthy(&t["title"]) && !truthy(&t["unavailable"]))
            .take(30)
            .cloned()
            .collect(),
    )
}
