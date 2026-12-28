//! Derived index on the current connection. No schema change for older clients.
//! The device files snapshot is shared by the device's profiles, like "Мои файлы".
use super::{Connection, Result, Value, device_value, json};

fn normalized(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace('ё', "е")
}

pub(super) fn invalidate(c: &Connection) -> Result<()> {
    c.execute_batch(
        "DROP TABLE IF EXISTS temp.local_tracks;
         DROP TABLE IF EXISTS temp.library_files;",
    )?;
    Ok(())
}

// Paths also include covers and old bindings that still work in saved
// playlists. Index only the live library, once per revision on this connection.
// Ownership is always checked separately against the current locations row.
pub(super) fn index_files(c: &Connection) -> Result<()> {
    if !c
        .prepare("SELECT 1 FROM sqlite_temp_master WHERE name='library_files'")?
        .exists([])?
    {
        c.execute_batch(
            "CREATE TEMP TABLE library_files(key TEXT PRIMARY KEY, digest TEXT) WITHOUT ROWID;
             INSERT OR IGNORE INTO temp.library_files(key,digest)
             SELECT json_extract(entry.value,'$.file'),
                    CASE WHEN json_type(entry.value,'$.digest')='text'
                         THEN json_extract(entry.value,'$.digest') END
             FROM json_each((SELECT data FROM device.device_values WHERE key='files')) AS entry
             WHERE entry.type='object' AND json_type(entry.value,'$.file')='text'
                   AND json_extract(entry.value,'$.file')<>'';",
        )?;
    }
    Ok(())
}

pub(super) fn find(c: &Connection, request: &Value) -> Result<Value> {
    let query = request["text"]
        .as_str()
        .filter(|s| s.len() <= 1024 && !s.contains('\0'))
        .ok_or("invalid text")?;
    let query = normalized(query);
    let terms: Vec<_> = query.split_whitespace().collect();
    if terms.is_empty() || terms.len() > 32 {
        return Err("unsupported query".into());
    }
    let expression = terms
        .iter()
        .filter(|term| term.chars().count() >= 3)
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" AND ");
    if expression.is_empty() {
        return Err("short query".into());
    }
    if !c
        .prepare("SELECT 1 FROM sqlite_temp_master WHERE name='local_tracks'")?
        .exists([])?
    {
        let snapshot = device_value(c, "files")?;
        let tracks = snapshot.as_array().ok_or("no library")?;
        // Temporary table creation and inserts share the caller's transaction.
        c.execute_batch("CREATE VIRTUAL TABLE temp.local_tracks USING fts5(words,title UNINDEXED,artist UNINDEXED,tokenize='trigram case_sensitive 1')")?;
        let mut insert = c.prepare(
            "INSERT INTO temp.local_tracks(rowid,words,title,artist) VALUES(?1,?2,?3,?4)",
        )?;
        for (index, track) in tracks.iter().enumerate() {
            let words = ["title", "album", "artist", "albumArtist", "year"]
                .iter()
                .filter_map(|&key| match &track[key] {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ");
            insert.execute((
                index as i64 + 1,
                normalized(&words),
                normalized(track["title"].as_str().unwrap_or_default()),
                normalized(track["artist"].as_str().unwrap_or_default()),
            ))?;
        }
    }
    let mut statement = c.prepare(
        "SELECT rowid,words,title,artist FROM temp.local_tracks WHERE local_tracks MATCH ? ORDER BY rowid",
    )?;
    let mut rows = statement.query([expression])?;
    let ranked = request["ranked"].as_bool().unwrap_or_default();
    let mut matches = Vec::new();
    while let Some(row) = rows.next()? {
        let words = row.get_ref(1)?.as_str()?;
        let mut first = usize::MAX;
        let mut last = 0;
        if terms.iter().all(|term| {
            if let Some(position) = words.find(term) {
                first = first.min(position);
                last = last.max(position);
                true
            } else {
                false
            }
        }) {
            let score = if ranked {
                let title = row.get_ref(2)?.as_str()?;
                let artist = row.get_ref(3)?.as_str()?;
                if title == query {
                    0
                } else if artist == query {
                    1
                } else if title.starts_with(&query) {
                    2
                } else if artist.starts_with(&query) {
                    3
                } else if title.contains(&query) {
                    4
                } else if words.contains(&query) {
                    5
                } else {
                    6 + last - first
                }
            } else {
                0
            };
            matches.push((score, row.get::<_, i64>(0)? - 1));
        }
    }
    if ranked {
        matches.sort_unstable();
    }
    Ok(json!(
        matches.into_iter().map(|(_, i)| i).collect::<Vec<_>>()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::profiles::put;
    #[test]
    fn ranking_is_opt_in_and_stable() -> Result<()> {
        let c = Connection::open_in_memory()?;
        c.execute_batch("ATTACH ':memory:' AS device; CREATE TABLE device.device_values(key TEXT PRIMARY KEY, data TEXT NOT NULL)")?;
        put(
            &c,
            "files",
            &json!([{"album":"Кино"},{"title":"Кино 2"},{"artist":"Кино"},{"title":"Кино"},{"title":"кино"}]),
        )?;
        assert_eq!(find(&c, &json!({"text":"КИНО"}))?, json!([0, 1, 2, 3, 4]));
        assert_eq!(
            find(&c, &json!({"text":"кино","ranked":true}))?,
            json!([3, 4, 2, 1, 0])
        );
        Ok(())
    }
    #[test]
    fn search_index_tracks_the_committed_snapshot() -> Result<()> {
        let c = Connection::open_in_memory()?;
        c.execute_batch("ATTACH ':memory:' AS device; CREATE TABLE device.device_values(key TEXT PRIMARY KEY, data TEXT NOT NULL)")?;
        let tracks = json!([{"title":"Всё в порядке","artist":"Иван Петров","year":2024},{"title":"порядок"},{"title":"ПОРЯДКЕ","artist":"Иван"}]);
        put(&c, "files", &tracks)?;
        let search = |q: &str| find(&c, &json!({"text":q}));
        assert_eq!(search("  все  в ПОРЯДКЕ ")?, json!([0]));
        assert_eq!(search("ива оряд")?, json!([0, 2]));
        assert_eq!(search("пор 24")?, json!([0]));
        assert_eq!(search("ива OR 2024")?, json!([]));
        assert_eq!(search("\"порядке\"")?, json!([]));
        assert!(search("по").is_err());
        c.execute_batch("BEGIN")?;
        put(&c, "files", &json!([]))?;
        assert_eq!(search("ива")?, json!([]));
        c.execute_batch("ROLLBACK")?;
        assert_eq!(search("ива")?, json!([0, 2]));
        put(&c, "files", &json!([{"albumArtist":"Другой"}]))?;
        assert_eq!(search("ива")?, json!([]));
        assert_eq!(search("РУГО")?, json!([0]));
        Ok(())
    }
}
