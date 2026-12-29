//! Picture payloads stay inside this profile's SQLite database. A pending
//! thumbnail lives only on the current connection until the matching title /
//! picture edit commits. Backups include committed images automatically.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use luma_ui::Luma;
use sha2::{Digest, Sha256};
use std::fmt::Write;

const LIMIT: usize = 6 * 1024 * 1024;
const STAGE: &str = "CREATE TEMP TABLE IF NOT EXISTS pending_cover(
    slot INTEGER PRIMARY KEY CHECK(slot=1), key TEXT NOT NULL, value TEXT NOT NULL);";

fn key(bytes: &[u8]) -> String {
    let mut name = String::with_capacity(70);
    name.push_str("cover:");
    for byte in Sha256::digest(bytes) {
        let _ = write!(&mut name, "{byte:02x}");
    }
    name
}

impl Hub {
    fn cover_db(&self, epoch: u64) -> Result<&Connection> {
        if epoch == 0 || epoch != self.epoch {
            return Err("obsolete cover request".into());
        }
        self.db.as_ref().ok_or_else(|| "profile is closed".into())
    }

    pub(crate) fn stage_cover(&self, epoch: u64, bytes: &[u8]) -> Result<String> {
        if bytes.is_empty() || bytes.len() > LIMIT {
            return Err("bad thumbnail size".into());
        }
        let c = self.cover_db(epoch)?;
        c.execute_batch(STAGE)?;
        let name = key(bytes);
        c.execute(
            "INSERT OR REPLACE INTO temp.pending_cover(slot,key,value) VALUES(1,?,json_quote(?))",
            params![name, STANDARD.encode(bytes)],
        )?;
        Ok(name)
    }

    pub(crate) fn cover_bytes(&self, epoch: u64, name: &str) -> Result<Vec<u8>> {
        if !Luma::is_personal_cover(name) {
            return Err("bad thumbnail key".into());
        }
        let c = self.cover_db(epoch)?;
        c.execute_batch(STAGE)?;
        let encoded: String = c.query_row(
            "SELECT value FROM profile_values WHERE key=?1 AND length(CAST(value AS BLOB))<=?2
             UNION ALL SELECT value FROM temp.pending_cover WHERE key=?1 LIMIT 1",
            params![name, (LIMIT * 4 / 3 + 2) as i64],
            |r| r.get(0),
        )?;
        let data = STANDARD.decode(serde_json::from_str::<String>(&encoded)?)?;
        if data.is_empty() || data.len() > LIMIT || key(&data) != name {
            return Err("invalid thumbnail data".into());
        }
        Ok(data)
    }
}

/// Called in the same transaction as the profile patch. No image is removed
/// on a failed write, or while any other track references the same image.
pub(super) fn commit(c: &Connection, value: &Value) -> Result<()> {
    let records = value.as_object().ok_or("invalid appearance map")?;
    let mut required = std::collections::BTreeSet::new();
    for row in records.values() {
        let Some(cover) = row.get("cover") else {
            continue;
        };
        let name = cover
            .as_str()
            .filter(|k| Luma::is_personal_cover(k))
            .ok_or("invalid thumbnail key")?;
        required.insert(name);
    }
    c.execute_batch(STAGE)?;
    if let Some(name) = c
        .query_row("SELECT key FROM temp.pending_cover", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()?
        && required.contains(name.as_str())
    {
        c.execute(
            "INSERT OR REPLACE INTO profile_values(key,value) SELECT key,value FROM temp.pending_cover",
            [],
        )?;
        c.execute("DELETE FROM temp.pending_cover", [])?;
    }
    let mut stale = Vec::new();
    let mut existing = c.prepare("SELECT key FROM profile_values WHERE key GLOB 'cover:*'")?;
    for record in existing.query_map([], |r| r.get::<_, String>(0))? {
        let name = record?;
        if Luma::is_personal_cover(&name) && !required.remove(name.as_str()) {
            stale.push(name);
        }
    }
    if !required.is_empty() {
        return Err("picture no longer staged".into());
    }
    let mut remove = c.prepare_cached("DELETE FROM profile_values WHERE key=?")?;
    for name in stale {
        remove.execute([name])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("luma-art-{}", uuid::Uuid::new_v4())))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            if self.0.parent().is_some_and(|p| p == std::env::temp_dir())
                && self
                    .0
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("luma-art-")
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn picture_is_private_persistent_and_included_in_profile_backup() -> Result<()> {
        let root = Fixture::new();
        let dir = root.0.join("v5");
        let mut hub = Hub::default();
        let e = hub.run(&dir, "profileOpen", json!({"snapshot":{}}))?["epoch"]
            .as_u64()
            .unwrap();
        let bytes = b"synthetic encoded image";
        let key = hub.stage_cover(e, bytes)?;
        assert_eq!(hub.cover_bytes(e, &key)?, bytes);
        assert!(hub.stage_cover(e + 1, bytes).is_err());
        assert!(hub.cover_bytes(e, "cover:../escape").is_err());
        let refs = json!({"42":{"title":"Private","cover":key},"local-one":{"cover":key}});
        hub.run(
            &dir,
            "storageWrite",
            json!({"epoch":e, "value":{"trackAppearance":refs}}),
        )?;
        let backup = hub.run(&dir, "backupCreate", json!({"epoch":e}))?;
        let other = hub.run(&dir, "profileOpen", json!({"account":{"uid":123}}))?;
        assert!(hub.cover_bytes(e, &key).is_err());
        assert!(
            hub.cover_bytes(other["epoch"].as_u64().unwrap(), &key)
                .is_err()
        );
        assert!(hub.run(&dir, "storageRead", Value::Null)?["trackAppearance"].is_null());
        let e = hub.run(&dir, "profileOpen", json!({}))?["epoch"]
            .as_u64()
            .unwrap();
        let saved = hub.run(&dir, "storageRead", Value::Null)?;
        assert_eq!(saved["trackAppearance"], refs);
        assert!(saved.get(&key).is_none());
        let fields = luma_ui::SharedFields::from([(
            "trackAppearance".into(),
            std::sync::Arc::new(json!({"local-one":{"cover":key}})),
        )]);
        hub.write_snapshot(e, json!({}), &fields)?;
        assert_eq!(hub.cover_bytes(e, &key)?, bytes);
        hub.run(
            &dir,
            "storageWrite",
            json!({"epoch":e,"value":{"trackAppearance":{}}}),
        )?;
        assert!(hub.cover_bytes(e, &key).is_err());
        hub.run(&dir, "backupRestore", json!({"epoch":e,"id":backup["id"]}))?;
        let e = hub.run(&dir, "profileOpen", json!({}))?["epoch"]
            .as_u64()
            .unwrap();
        assert_eq!(
            hub.run(&dir, "storageRead", Value::Null)?["trackAppearance"],
            refs
        );
        assert_eq!(hub.cover_bytes(e, &key)?, bytes);
        Ok(())
    }

    #[test]
    fn invalid_or_abandoned_previews_do_not_replace_existing_pictures() -> Result<()> {
        let root = Fixture::new();
        let dir = root.0.join("v5");
        let mut hub = Hub::default();
        let e = hub.run(&dir, "profileOpen", json!({"snapshot":{}}))?["epoch"]
            .as_u64()
            .unwrap();
        let first = hub.stage_cover(e, b"saved")?;
        let refs = json!({"7":{"cover":first}});
        hub.write_snapshot(e, json!({"trackAppearance":refs}), &Default::default())?;
        let draft = hub.stage_cover(e, b"cancelled")?;
        let unknown = key(b"missing");
        for bad in [
            json!({"7":{"cover":unknown}}),
            json!({"7":{"cover":"/path"}}),
            json!([]),
        ] {
            assert!(
                hub.write_snapshot(e, json!({"trackAppearance":bad}), &Default::default())
                    .is_err()
            );
            assert_eq!(
                hub.run(&dir, "storageRead", Value::Null)?["trackAppearance"],
                refs
            );
            assert_eq!(hub.cover_bytes(e, &first)?, b"saved");
        }
        let e = hub.run(&dir, "profileOpen", json!({}))?["epoch"]
            .as_u64()
            .unwrap();
        assert!(hub.cover_bytes(e, &draft).is_err());
        assert_eq!(hub.cover_bytes(e, &first)?, b"saved");
        Ok(())
    }
}
