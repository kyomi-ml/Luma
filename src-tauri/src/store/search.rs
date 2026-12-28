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

// Cancel only the search associated with this view and profile. Never
// interrupt unrelated writes, backup work or a newer request on the shared DB.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
#[derive(Default)]
struct Queue {
    epoch: u64,
    newest: u64,
    running: Option<(u64, Arc<AtomicBool>)>,
}

impl Queue {
    fn stop(&mut self) {
        if let Some((_, flag)) = self.running.take() {
            flag.store(true, Ordering::Release);
        }
    }
}

#[derive(Default)]
pub(crate) struct SearchJobs(Mutex<Queue>);
impl SearchJobs {
    pub(crate) fn reset(&self, epoch: u64) {
        if let Ok(mut queue) = self.0.lock() {
            queue.stop();
            queue.epoch = epoch;
            queue.newest = 0;
        }
    }

    pub(crate) fn receive(&self, request: &Value) -> Result<Option<Arc<AtomicBool>>> {
        let epoch = request["epoch"].as_u64().ok_or("missing profile")?;
        let mut queue = self.0.lock().map_err(|_| "search closed")?;
        if epoch == 0 || epoch != queue.epoch {
            return Err("obsolete reader".into());
        }
        let number = |value: &Value| value.as_u64().filter(|v| *v > 0).ok_or("invalid search ID");
        if let Some(value) = request.get("cancel") {
            let id = number(value)?;
            // A cancellation can beat the original IPC request to this lock.
            queue.newest = queue.newest.max(id);
            if queue.running.as_ref().is_some_and(|job| job.0 == id) {
                queue.stop();
            }
            return Ok(None);
        }
        let id = request
            .get("requestId")
            .map(number)
            .transpose()?
            .unwrap_or(0);
        if id > 0 && id <= queue.newest {
            return Ok(None);
        }
        queue.newest = queue.newest.max(id);
        queue.stop();
        let stopped = Arc::new(AtomicBool::new(false));
        queue.running = Some((id, stopped.clone()));
        Ok(Some(stopped))
    }
}

impl super::Hub {
    pub(crate) fn search_local(&mut self, request: &Value, stopped: &AtomicBool) -> Result<Value> {
        if request["epoch"].as_u64() != Some(self.epoch) {
            return Err("obsolete reader".into());
        }
        let tx = self.db.as_mut().ok_or("profile is closed")?.transaction()?;
        let found = find_with(&tx, request, || stopped.load(Ordering::Acquire))?;
        tx.commit()?;
        Ok(found)
    }
}

// Same spelling as the quick-search worker. Only store an extra FTS value
// for rows with Cyrillic letters. ASCII-only libraries keep a single copy.
fn romanize(text: &str) -> Option<String> {
    const LATIN: [&str; 32] = [
        "a", "b", "v", "g", "d", "e", "zh", "z", "i", "y", "k", "l", "m", "n", "o", "p", "r", "s",
        "t", "u", "f", "kh", "ts", "ch", "sh", "shch", "", "y", "", "e", "yu", "ya",
    ];
    if text.is_ascii() || !text.chars().any(|c| matches!(c, 'ё' | 'а'..='я')) {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'а'..='я' => out.push_str(LATIN[c as usize - 'а' as usize]),
            'ё' => out.push('e'),
            _ => out.push(c),
        }
    }
    Some(out)
}

const ROMAN: usize = 128;
const LAYOUT: usize = 256;
struct Variant {
    query: String,
    cost: usize,
}

impl Variant {
    fn expression(&self) -> Option<String> {
        let terms = self
            .query
            .split_whitespace()
            .filter(|s| s.chars().count() >= 3)
            .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
            .collect::<Vec<_>>();
        (!terms.is_empty()).then(|| format!("({})", terms.join(" AND ")))
    }

    fn rank(&self, words: &str, title: &str, artist: &str, ranked: bool) -> Option<usize> {
        let mut first = usize::MAX;
        let mut last = 0;
        for term in self.query.split_whitespace() {
            let at = words.find(term)?;
            first = first.min(at);
            last = last.max(at);
        }
        let query = self.query.as_str();
        let rank = if !ranked || title == query {
            0
        } else if artist == query {
            1
        } else if title.starts_with(query) {
            2
        } else if artist.starts_with(query) {
            3
        } else if title.contains(query) {
            4
        } else if words.contains(query) {
            5
        } else {
            6 + words[first..last].chars().take(100).count()
        };
        Some(self.cost + rank)
    }
}

fn query_variants(request: &Value, ranked: bool) -> Result<Vec<Variant>> {
    let parse = |s: &Value| {
        s.as_str()
            .filter(|s| s.len() <= 1024 && !s.contains('\0') && s.split_whitespace().count() <= 32)
            .map(normalized)
            .ok_or("invalid text")
    };
    let query = parse(&request["text"])?;
    let mut variants = vec![Variant { query, cost: 0 }];
    if variants[0].expression().is_none() {
        return Err("short query".into());
    }
    if ranked && request["spelling"] == true {
        let latin = romanize(&variants[0].query).unwrap_or_else(|| variants[0].query.clone());
        let roman = Variant {
            query: latin,
            cost: ROMAN,
        };
        if roman.expression().is_some() {
            variants.push(roman);
        }
        if let Some(value) = request.get("layout") {
            let layout = Variant {
                query: parse(value)?,
                cost: LAYOUT,
            };
            if layout.query != variants[0].query && layout.expression().is_some() {
                variants.push(layout);
            }
        }
    }
    Ok(variants)
}

fn find_with(c: &Connection, request: &Value, cancelled: impl Fn() -> bool) -> Result<Value> {
    let check = || {
        if cancelled() {
            Err("cancelled search")
        } else {
            Ok(())
        }
    };
    check()?;
    let ranked = request["ranked"].as_bool().unwrap_or_default();
    let variants = query_variants(request, ranked)?;
    let mut clauses: Vec<_> = variants.iter().filter_map(Variant::expression).collect();
    clauses.dedup();
    let expression = clauses.join(" OR ");
    if !c
        .prepare("SELECT 1 FROM sqlite_temp_master WHERE name='local_tracks'")?
        .exists([])?
    {
        let snapshot = device_value(c, "files")?;
        let tracks = snapshot.as_array().ok_or("no library")?;
        check()?;
        // Never publish an incomplete index. On cancellation the outer
        // transaction rolls back the virtual table along with its rows.
        c.execute_batch("CREATE VIRTUAL TABLE temp.local_tracks USING fts5(words,latin,title UNINDEXED,artist UNINDEXED,tokenize='trigram case_sensitive 1')")?;
        let mut insert = c.prepare(
            "INSERT INTO temp.local_tracks(rowid,words,latin,title,artist) VALUES(?1,?2,?3,?4,?5)",
        )?;
        for (index, track) in tracks.iter().enumerate() {
            if index % 64 == 0 {
                check()?;
            }
            let words = ["title", "album", "artist", "albumArtist", "year"]
                .iter()
                .filter_map(|&key| match &track[key] {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ");
            let words = normalized(&words);
            insert.execute((
                index as i64 + 1,
                &words,
                romanize(&words),
                normalized(track["title"].as_str().unwrap_or_default()),
                normalized(track["artist"].as_str().unwrap_or_default()),
            ))?;
        }
    }
    check()?;
    let mut statement = c.prepare(
        "SELECT rowid,words,latin,title,artist FROM temp.local_tracks WHERE local_tracks MATCH ? ORDER BY rowid",
    )?;
    let mut rows = statement.query([expression])?;
    let mut matches = Vec::new();
    while let Some(row) = rows.next()? {
        check()?;
        let words = row.get_ref(1)?.as_str()?;
        let latin = row.get_ref(2)?.as_str_or_null()?;
        let title = row.get_ref(3)?.as_str()?;
        let artist = row.get_ref(4)?.as_str()?;
        for variant in &variants {
            let score = if let Some(spelling) = latin.filter(|_| variant.cost == ROMAN) {
                variant.rank(
                    spelling,
                    romanize(title).as_deref().unwrap_or(title),
                    romanize(artist).as_deref().unwrap_or(artist),
                    true,
                )
            } else {
                variant.rank(words, title, artist, ranked)
            };
            if let Some(score) = score {
                matches.push((score, row.get::<_, i64>(0)? - 1));
                break;
            }
        }
    }
    if ranked {
        matches.sort_unstable();
    }
    check()?;
    Ok(json!(
        matches.into_iter().map(|(_, i)| i).collect::<Vec<_>>()
    ))
}

#[cfg(test)]
fn find(c: &Connection, request: &Value) -> Result<Value> {
    find_with(c, request, || false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::profiles::put;
    #[test]
    #[ignore = "Explicit large-library SQLite search benchmark with synthetic titles"]
    fn large_ranked_library() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        c.execute_batch("ATTACH ':memory:' AS device; CREATE TABLE device.device_values(key TEXT PRIMARY KEY, data TEXT NOT NULL)")?;
        let mut records: Vec<_> = (0..100_000).map(|id| json!({
            "title":format!("Трек {id}"),"artist":format!("Артист {}", id%1400),"album":format!("Альбом {}",id%2000)
        })).collect();
        records.push(json!({"title":"Кино", "artist":"Тест","album":"Лето"}));
        put(&c, "files", &Value::Array(records))?;
        for (text, layout, expected) in [
            ("кино", "", 100000),
            ("rbyj", "кино", 100000),
            ("kino", "", 100000),
            ("trek 99563", "", 99563),
            ("Трек 1234", "", 1234),
            ("Артист 735", "", 735),
        ] {
            let started = std::time::Instant::now();
            let tx = c.transaction()?;
            let rows = find(
                &tx,
                &json!({"text":text, "ranked":true, "spelling":true, "layout":layout}),
            )?;
            tx.commit()?;
            assert_eq!(rows[0], expected);
            eprintln!(
                "{text}: {:?}, {} matches",
                started.elapsed(),
                rows.as_array().unwrap().len()
            );
        }
        Ok(())
    }

    #[test]
    fn late_cancel_never_stops_a_new_profile_or_query() -> Result<()> {
        let jobs = SearchJobs::default();
        jobs.reset(1);
        let a = jobs.receive(&json!({"epoch":1, "requestId":1}))?.unwrap();
        let b = jobs.receive(&json!({"epoch":1, "requestId":2}))?.unwrap();
        assert!(a.load(Ordering::Acquire));
        jobs.receive(&json!({"epoch":1,"cancel":1}))?;
        assert!(jobs.receive(&json!({"epoch":1,"requestId":1}))?.is_none());
        assert!(!b.load(Ordering::Acquire));
        jobs.receive(&json!({"epoch":1,"cancel":2}))?;
        assert!(b.load(Ordering::Acquire));
        jobs.reset(2);
        let c = jobs.receive(&json!({"epoch":2,"requestId":1}))?.unwrap();
        assert!(jobs.receive(&json!({"epoch":1,"cancel":1})).is_err());
        assert!(jobs.receive(&json!({"epoch":3,"requestId":1})).is_err());
        assert!(!c.load(Ordering::Acquire));
        jobs.reset(3);
        assert!(c.load(Ordering::Acquire));
        assert!(jobs.receive(&json!({"epoch":3,"cancel":0})).is_err());
        jobs.receive(&json!({"epoch":3,"cancel":7}))?;
        assert!(jobs.receive(&json!({"epoch":3,"requestId":7}))?.is_none());
        assert!(jobs.receive(&json!({"epoch":3,"requestId":8}))?.is_some());
        Ok(())
    }

    #[test]
    fn cancelled_index_build_and_result_scan_are_recoverable() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        c.execute_batch("ATTACH ':memory:' AS device; CREATE TABLE device.device_values(key TEXT PRIMARY KEY, data TEXT NOT NULL)")?;
        let records = vec![json!({"title":"Кино"}); 250];
        put(&c, "files", &json!(records))?;
        let q = json!({"text":"kino", "ranked":true, "spelling":true});
        for limit in [4, 25] {
            let count = std::cell::Cell::new(0);
            let tx = c.transaction()?;
            let error = find_with(&tx, &q, || {
                count.set(count.get() + 1);
                count.get() >= limit
            })
            .unwrap_err();
            assert_eq!(error.to_string(), "cancelled search");
            tx.rollback()?;
            if limit == 4 {
                assert!(
                    !c.prepare("SELECT 1 FROM sqlite_temp_master WHERE name='local_tracks'")?
                        .exists([])?
                );
            }
            assert_eq!(find(&c, &q)?.as_array().unwrap().len(), 250);
        }
        Ok(())
    }
    #[test]
    fn spelling_variants_rank_after_native_matches() -> Result<()> {
        let c = Connection::open_in_memory()?;
        c.execute_batch("ATTACH ':memory:' AS device; CREATE TABLE device.device_values(key TEXT PRIMARY KEY, data TEXT NOT NULL)")?;
        put(
            &c,
            "files",
            &json!([
                {"album":"Кино"}, {"title":"Группа крови", "artist":"Кино"},
                {"title":"Кино"}, {"title":"Kino"}, {"title":"Rbyj"},
                {"title":"Щука", "artist":"Ёж"}, {"title":"Акт", "artist":"Свет"},
                {"title":"Акт очень далеко", "artist":"Свет"}
            ]),
        )?;
        let query = |q: &str, layout: &str| {
            find(
                &c,
                &json!({"text":q, "layout":layout, "ranked":true, "spelling":true}),
            )
        };
        assert_eq!(query("kino", "")?, json!([3, 2, 1, 0]));
        assert_eq!(query("rbyj", "кино")?, json!([4, 2, 1, 0]));
        assert_eq!(query("кино", "")?, json!([2, 1, 0, 3]));
        assert_eq!(query("ezh shchuka", "")?, json!([5]));
        assert_eq!(query("svet akt", "")?, json!([6, 7]));
        assert_eq!(find(&c, &json!({"text":"kino"}))?, json!([3]));
        assert!(query("kino", &"a".repeat(1025)).is_err());
        Ok(())
    }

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
