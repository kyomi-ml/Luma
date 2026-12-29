//! A confirmed Yandex UGC track may reuse the original recording on this PC.
//! The association lives beside manual recording choices, but cannot overwrite
//! them. Raw playlists keep the catalog ID, never a borrowed source file.
use super::checks::digest;
use super::*;

const LOCAL_FIELDS: [&str; 10] = [
    "file",
    "digest",
    "seconds",
    "format",
    "bitDepth",
    "sampleRate",
    "replayGain",
    "audio",
    "changed",
    "cover",
];
const ORIGINAL: &str = "_uploadedOriginal";

fn catalog_id(id: &str) -> bool {
    (1..=18).contains(&id.len()) && id.bytes().all(|v| v.is_ascii_digit())
        || id.len() == 36 && uuid::Uuid::parse_str(id).is_ok()
}

impl Luma {
    /// Bind receipts only after ownership, successful transfer and file
    /// identity all agree. A late reply cannot reinterpret a new recording.
    pub(super) fn bind_upload(&mut self, uid: &str, file: &str, receipt: &Value) -> bool {
        let id = key(&receipt["track"]);
        let content = string(&receipt["id"]);
        if !catalog_id(&id)
            || !digest(content)
            || uid.is_empty()
            || self.file_uid().as_deref() != Some(uid)
            || file.is_empty()
            || file.starts_with("cloud-")
            || receipt["localOnly"] == true
            || receipt["accepted"] == 0
            || self.data["edits"].get(&id).is_some()
        {
            return false;
        }
        let local = format!("local-{file}");
        let Some(slot) = self.temp["filesIndex"][&local].as_u64() else {
            return false;
        };
        let row = &self.data["files"][slot as usize];
        if row["file"] != file || row["digest"] != content || row["id"] != local {
            return false;
        }
        self.data["edits"][&id] = json!({
            "uploadedSource":true,"file":file,"digest":content,"localId":local,"uploader":uid,
        });
        true
    }

    pub(crate) fn apply_uploaded_source(&self, t: &mut Value, patch: &Value, choice: &Value) {
        let id = string(&patch["localId"]);
        let owner = key(&self.remote["account"]["uid"]);
        if !t.is_object()
            || t["file"].is_string()
            || t["pinned"] == true
            || matches!(string(choice), "original" | "catalog")
            || owner.is_empty()
            || patch["uploader"] != owner
            || !digest(string(&patch["digest"]))
            || !id.starts_with("local-")
        {
            return;
        }
        let Some(n) = self.temp["filesIndex"][id].as_u64() else {
            return;
        };
        let file = &self.data["files"][n as usize];
        if file["id"] != id
            || file["digest"] != patch["digest"]
            || file["file"] != patch["file"]
            || string(&file["file"]).is_empty()
            || string(&file["file"]).starts_with("cloud-")
        {
            return;
        }
        let mut original = json!({});
        for field in LOCAL_FIELDS {
            let value = match field {
                "changed" => json!(true),
                "audio" => Value::Null,
                "cover" if !string(&t["cover"]).is_empty() => continue,
                _ if file[field].is_null() || file[field] == "" => continue,
                _ => file[field].clone(),
            };
            original[field] = t[field].take();
            if value.is_null() {
                if let Some(fields) = t.as_object_mut() {
                    fields.remove(field);
                }
            } else {
                t[field] = value;
            }
        }
        t[ORIGINAL] = original;
        t["uploadedSource"] = true.into();
    }

    pub(super) fn strip_uploaded_source(track: &mut Value) {
        if track["uploadedSource"] != true {
            return;
        }
        let Some(row) = track.as_object_mut() else {
            return;
        };
        let Some(Value::Object(mut originals)) = row.remove(ORIGINAL) else {
            return;
        };
        row.remove("uploadedSource");
        for field in LOCAL_FIELDS {
            if let Some(value) = originals.remove(field) {
                if value.is_null() {
                    row.remove(field);
                } else {
                    row.insert(field.into(), value);
                }
            }
        }
    }
}
