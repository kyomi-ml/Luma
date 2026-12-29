//! Profile keys change independently. Sending 100,000 rows to the SQLite
//! worker must not deep-clone 100,000 JSON objects on the render thread.
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ops::{Index, IndexMut},
    sync::Arc,
};

pub type SharedFields = BTreeMap<String, Arc<Value>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ProfileData(SharedFields);
impl From<Value> for ProfileData {
    fn from(value: Value) -> Self {
        let Value::Object(map) = value else {
            return Self::default();
        };
        Self(
            map.into_iter()
                .map(|(key, value)| (key, Arc::new(value)))
                .collect(),
        )
    }
}
impl Index<&str> for ProfileData {
    type Output = Value;
    fn index(&self, key: &str) -> &Value {
        self.0.get(key).map(Arc::as_ref).unwrap_or(&Value::Null)
    }
}
impl IndexMut<&str> for ProfileData {
    fn index_mut(&mut self, key: &str) -> &mut Value {
        if !self.0.contains_key(key) {
            self.0.insert(key.to_owned(), Arc::new(Value::Null));
        }
        Arc::make_mut(self.0.get_mut(key).expect("profile key just inserted"))
    }
}
impl ProfileData {
    /// Keep a pending public checkpoint immutable across a private listening
    /// session. Share the queue until an edit, including on large libraries.
    pub fn playback_snapshot(&self) -> Self {
        Self(
            self.0
                .iter()
                .filter(|(k, _)| crate::playback_field(k))
                .map(|(k, v)| (k.clone(), Arc::clone(v)))
                .collect(),
        )
    }
    /// Share a read-only list between profile keys. Mutations split through IndexMut.
    pub fn share(&mut self, key: &str, value: Arc<Value>) {
        self.0.insert(key.to_owned(), value);
    }
    /// A weak guard observes replacement or COW without keeping the old data alive.
    pub fn guard(&self, key: &str) -> Option<std::sync::Weak<Value>> {
        self.0.get(key).map(Arc::downgrade)
    }
    pub fn replace(&mut self, key: &str, value: Value) {
        self.0.insert(key.to_owned(), Arc::new(value));
    }
    /// Keep small changes inline. Only the data columns, never profile
    /// control fields or commands, are eligible for shared snapshots.
    pub fn snapshot(&self, key: &str) -> Option<Arc<Value>> {
        let field = self.0.get(key)?;
        let share = match (key, field.as_ref()) {
            ("files" | "queue" | "likes" | "journal", Value::Array(a)) => a.len() >= 256,
            ("lists", Value::Array(a)) => {
                a.len() >= 64
                    || a.iter()
                        .filter_map(|row| row["tracks"].as_array())
                        .map(Vec::len)
                        .sum::<usize>()
                        >= 256
            }
            ("queueOrder", Value::Object(_)) => {
                self["queue"].as_array().is_some_and(|q| q.len() >= 256)
            }
            ("fileMatches", Value::Object(_)) => field["entries"]
                .as_object()
                .is_some_and(|map| map.len() >= 256),
            (
                "fileTags" | "albumEdits" | "edits" | "counts" | "following" | "soundAnalysis"
                | "trackEq" | "trackAppearance",
                Value::Object(map),
            ) => map.len() >= 256,
            _ => false,
        };
        share.then(|| Arc::clone(field))
    }
}
#[cfg(test)]
impl std::fmt::Display for ProfileData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let entries = self
            .0
            .iter()
            .map(|(k, v)| (k, v.as_ref()))
            .collect::<BTreeMap<_, _>>();
        write!(f, "{}", serde_json::to_string(&entries).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, Graphics, Luma};
    use eframe::egui::Context;
    use serde_json::json;

    #[test]
    fn large_queue_uses_immutable_snapshot_until_the_write_is_acknowledged() {
        let mut a = Luma::with_context(Context::default(), Graphics::default());
        a.epoch = 33;
        a.ready = true;
        a.data["queue"] = Value::Array((0..100_001_u64).map(Value::from).collect());
        a.data["position"] = json!(4);
        a.data["resume"] = json!({"id":4,"time":7});
        let start = std::time::Instant::now();
        a.changed("queue");
        a.after_save(|_| {});
        let r = a.requests().pop().unwrap();
        println!("100001 queue snapshot on UI thread: {:?}", start.elapsed());
        assert_eq!(r.args[0]["position"], 4);
        assert!(r.args[0].get("queue").is_none());
        let original = &r.fields["queue"];
        assert!(std::ptr::eq(original.as_ref(), &a.data["queue"]));
        // A later edit may not leak into the live transaction.
        a.data["queue"][0] = json!(777);
        a.changed("queue");
        assert_eq!(original[0], 0);
        a.receive(Event::Result(r.id, Ok(Value::Null)));
        a.after_save(|_| {});
        let second = a.requests().pop().unwrap();
        assert_eq!(second.fields["queue"][0], 777);
    }
    #[test]
    fn oversized_nested_playlist_and_key_level_copy_on_write() {
        let mut d = ProfileData::from(
            json!({"settings":{"language":"en"},"lists":[{"id":"a","tracks":vec![11;500]}]}),
        );
        let p = d.snapshot("lists").unwrap();
        d["settings"]["language"] = json!("ru");
        assert!(std::ptr::eq(p.as_ref(), &d["lists"]));
        assert!(d.snapshot("settings").is_none());
        d.replace("lists", json!([]));
        assert_eq!(p[0]["tracks"][444], 11);
        assert!(d.snapshot("lists").is_none());
    }
}
