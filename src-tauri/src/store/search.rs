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
    c.execute_batch("DROP TABLE IF EXISTS temp.local_tracks")?;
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
        c.execute_batch("CREATE VIRTUAL TABLE temp.local_tracks USING fts5(words,tokenize='trigram case_sensitive 1')")?;
        let mut insert = c.prepare("INSERT INTO temp.local_tracks(rowid,words) VALUES(?1,?2)")?;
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
            insert.execute((index as i64 + 1, normalized(&words)))?;
        }
    }
    let mut statement = c.prepare(
        "SELECT rowid,words FROM temp.local_tracks WHERE local_tracks MATCH ? ORDER BY rowid",
    )?;
    let mut rows = statement.query([expression])?;
    let mut matches = Vec::new();
    while let Some(row) = rows.next()? {
        let words = row.get_ref(1)?.as_str()?;
        if terms.iter().all(|term| words.contains(term)) {
            matches.push(row.get::<_, i64>(0)? - 1);
        }
    }
    Ok(json!(matches))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::profiles::put;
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
