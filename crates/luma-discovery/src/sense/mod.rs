//! Plan an explainable, local-only mix from the bilingual Sense grammar.
mod parser;
use crate::{
    Result,
    audio::{Clip, Timing, seconds_left},
    fingerprint, normalize,
    util::*,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::AtomicBool,
};

type Scene = (&'static str, &'static str, &'static str, Option<[i32; 3]>);
const SCENES: [Scene; 5] = [
    (
        "personal",
        "Для меня",
        "Личные отметки и разнообразие",
        None,
    ),
    ("focus", "Работа", "Ровный темп", Some([88, 98, 90])),
    ("road", "Дорога", "Плавный разгон", Some([92, 111, 126])),
    (
        "train",
        "Тренировка",
        "Разминка, пик и заминка",
        Some([100, 146, 98]),
    ),
    (
        "evening",
        "Вечер",
        "Постепенное замедление",
        Some([104, 85, 68]),
    ),
];
fn scene(name: &str) -> Scene {
    SCENES
        .iter()
        .find(|row| row.0 == name)
        .copied()
        .unwrap_or(SCENES[0])
}
pub fn scenes() -> Value {
    let mut result = json!({});
    for (name, title, hint, arc) in SCENES {
        result[name] = json!({"title":title,"hint":hint});
        if let Some(arc) = arc {
            result[name]["arc"] = json!(arc);
        }
    }
    result
}
pub fn initial_sense() -> Value {
    json!({"scene":"personal","minutes":30,"query":"","liked":false})
}
fn local(track: &Value) -> bool {
    is_local_id(text(&track["id"]))
        && track["file"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && !s.starts_with("cloud-"))
        && !truth(&track["unavailable"])
}
pub fn remember_sense(settings: &Value, items: &[Value]) -> Value {
    if truth(&settings["privateMode"])
        || !(1..=300).contains(&items.len())
        || !items.iter().all(local)
    {
        return Value::Null;
    }
    Value::Array(items.iter().map(|t| t["id"].clone()).collect())
}
pub fn restore_sense(settings: &Value, indexed: &Value, analyses: &Value) -> Value {
    let ids = rows(&settings["senseLast"]);
    if truth(&settings["privateMode"])
        || !(1..=300).contains(&ids.len())
        || !ids.iter().all(|id| is_local_id(text(id)))
    {
        return Value::Null;
    }
    let by_id: HashMap<_, _> = rows(indexed).iter().map(|t| (text(&t["id"]), t)).collect();
    let items = ids
        .iter()
        .filter_map(|id| {
            indexed
                .get(text(id))
                .or_else(|| by_id.get(text(id)).copied())
        })
        .filter(|t| local(t))
        .cloned()
        .collect::<Vec<_>>();
    let seconds = seconds_left(&items, settings, analyses, 0., 0.);
    let mut result = json!({"missing":ids.len()-items.len(),"seconds":number(seconds)});
    result["rows"] = Value::Array(items);
    result
}
fn valid_preset(row: &Value) -> bool {
    SCENES.iter().any(|scene| row["scene"] == scene.0)
        && integer(&row["minutes"]).is_some_and(|v| (1..=360).contains(&v))
        && row["liked"].is_boolean()
        && row["query"].as_str().is_some_and(|s| within(s, 180))
        && row["name"]
            .as_str()
            .is_some_and(|s| within(s, 48) && !s.trim().is_empty())
}
pub fn sense_presets(settings: &Value) -> Vec<Value> {
    if truth(&settings["privateMode"]) {
        return Vec::new();
    }
    rows(&settings["sensePresets"])
        .iter()
        .filter(|v| valid_preset(v))
        .take(40)
        .cloned()
        .collect()
}
pub fn save_scenario(settings: &Value, name: &Value, input: &Value) -> Result<Vec<Value>> {
    if truth(&settings["privateMode"]) {
        return Err("В приватном режиме сценарии не сохраняются.".into());
    }
    let name = clean(name);
    let mut saved = sense_presets(settings);
    if saved
        .iter()
        .any(|s| text(&s["name"]).to_lowercase() == name.to_lowercase())
    {
        return Err("Сценарий с таким названием уже есть.".into());
    }
    if saved.len() >= 40 {
        return Err("Сохранено 40 сценариев. Удалите ненужный.".into());
    }
    let row = json!({"name":name,"query":clean(&input["query"]),"scene":input["scene"],"minutes":number(num(&input["minutes"])),"liked":truth(&input["liked"])});
    if !valid_preset(&row) {
        return Err("Проверьте название и длительность.".into());
    }
    saved.insert(0, row);
    Ok(saved)
}

#[derive(Default, Clone)]
struct Spec {
    scene: &'static str,
    minutes: f64,
    liked: bool,
    days: f64,
    include: Vec<&'static str>,
    exclude: Vec<&'static str>,
    terms: Vec<String>,
    min: i64,
    max: i64,
    end: Option<i64>,
}
impl Spec {
    fn value(&self) -> Value {
        let mut spec = json!({"scene":self.scene,"minutes":number(self.minutes),"liked":self.liked,
            "days":number(self.days),"include":self.include,"exclude":self.exclude,"terms":self.terms,
            "min":self.min,"max":self.max});
        if let Some(end) = self.end {
            spec["end"] = json!(end);
        }
        spec
    }
    fn matches(&self, t: &Value) -> bool {
        if self.terms.is_empty() && self.include.is_empty() && self.exclude.is_empty() {
            return true;
        }
        let tags = normalize(&joined(t, &["genre", "genres", "mood"], " "));
        for (label, re) in parser::STYLES.iter() {
            if self.include.contains(label) && !re.is_match(&tags)
                || self.exclude.contains(label) && re.is_match(&tags)
            {
                return false;
            }
        }
        if self.terms.is_empty() {
            return true;
        }
        let mut haystack = normalize(&joined(
            t,
            &["title", "artist", "album", "albumArtist"],
            " ",
        ));
        haystack.push(' ');
        haystack.push_str(&tags);
        self.terms.iter().all(|term| haystack.contains(term))
    }
}
pub fn parse_sense(input: &Value, settings: &Value, now: i64) -> Result<Value> {
    Ok(parser::parse(input, settings, now)?.value())
}

#[derive(Default, Clone, Copy)]
struct Stat {
    n: u32,
    skips: u32,
    last: i64,
}
fn history_of(journal: &[Value], now: i64, stop: &AtomicBool) -> Result<HashMap<String, Stat>> {
    let mut stats = HashMap::<String, Stat>::new();
    add_history(&mut stats, journal, now, stop)?;
    Ok(stats)
}
fn add_history(
    stats: &mut HashMap<String, Stat>,
    journal: &[Value],
    now: i64,
    stop: &AtomicBool,
) -> Result<()> {
    for (i, t) in journal.iter().enumerate() {
        if i % 1024 == 0 {
            check(stop)?;
        }
        if truth(&t["failed"]) || !truth(&t["title"]) {
            continue;
        }
        let Some(at) = integer(&t["at"]).filter(|n| *n <= now) else {
            continue;
        };
        let stat = stats.entry(fingerprint(t)).or_default();
        stat.last = stat.last.max(at);
        stat.n += 1;
        if truth(&t["skipped"]) {
            stat.skips += 1;
        }
    }
    Ok(())
}
fn target(arc: [i32; 3], progress: f64) -> f64 {
    let n = usize::from(progress >= 0.5);
    f64::from(arc[n]) + f64::from(arc[n + 1] - arc[n]) * (progress * 2. - n as f64)
}
#[derive(Clone)]
struct Candidate {
    index: usize,
    seconds: f64,
    start: f64,
    end: f64,
    bpm: f64,
    key: String,
    id: String,
    liked: bool,
    stat: Option<Stat>,
    rank: f64,
}
impl Candidate {
    fn clip<'a>(&self, files: &'a [Value]) -> Result<Clip<'a>> {
        let row = files
            .get(self.index)
            .ok_or("Медиатека изменилась. Соберите подборку снова.")?;
        Ok(Clip {
            row,
            seconds: self.seconds,
            start: self.start,
            end: self.end,
            bpm: self.bpm,
        })
    }
    fn explain(&self, spec: &Spec, row: &Value) -> String {
        let mut notes = Vec::new();
        if self.liked {
            notes.push("В любимых".to_owned());
        }
        if let Some(stat) = self.stat {
            notes.push(format!("Запусков в журнале · {}", stat.n));
            if stat.skips > 0 {
                notes.push(format!("Пропусков · {}", stat.skips));
            }
        }
        if !spec.include.is_empty() {
            notes.push(format!("Теги · {}", spec.include.join(", ")));
        }
        if self.bpm != 0. {
            let origin = if truth(&row["bpm"]) {
                "тег"
            } else {
                "оценка по аудио"
            };
            notes.push(format!("{} BPM · {origin}", self.bpm));
        }
        if !spec.terms.is_empty() {
            notes.push(format!("Совпадение · {}", spec.terms.join(", ")));
        }
        if notes.is_empty() {
            notes.push("Из ваших файлов · подходит по длительности".to_owned());
        }
        notes.join(" / ")
    }
}
fn trim(pool: &mut Vec<Candidate>) {
    pool.sort_by(|a, b| b.rank.total_cmp(&a.rank));
    pool.truncate(768);
}
#[derive(Default, Clone)]
struct Rejected {
    unknown_length: usize,
    recent: usize,
    missing_bpm: usize,
    too_long: usize,
}

/// Incremental ranker for a borrowed profile. Only candidate metadata and
/// selected tracks survive between frames. A host must discard the session
/// when the profile or its library revision changes.
#[derive(Clone)]
pub struct SenseScan {
    settings: Value,
    now: i64,
    spec: Spec,
    rng: Random,
    liked_ids: HashSet<String>,
    stats: HashMap<String, Stat>,
    rejected: Rejected,
    matches: usize,
    pool: Vec<Candidate>,
    position: usize,
    ranked: bool,
    output: Vec<Value>,
    points: Vec<Value>,
    ids: HashSet<String>,
    keys: HashSet<String>,
    total: f64,
    previous: Option<Candidate>,
    done: bool,
}

impl SenseScan {
    pub fn begin(request: &Value, journal: &[Value], stop: &AtomicBool) -> Result<Self> {
        check(stop)?;
        let settings = &request["settings"];
        let now = now(&request["now"]);
        let spec = parser::parse(&request["input"], settings, now)?;
        let liked_ids = rows(&request["likedIds"]).iter().map(key).collect();
        let stats = if truth(&settings["privateMode"]) {
            HashMap::new()
        } else {
            history_of(journal, now, stop)?
        };
        Ok(Self {
            settings: settings.clone(),
            now,
            spec,
            rng: Random::from(request),
            liked_ids,
            stats,
            rejected: Rejected::default(),
            matches: 0,
            pool: Vec::new(),
            position: 0,
            ranked: false,
            output: Vec::new(),
            points: Vec::new(),
            ids: HashSet::new(),
            keys: HashSet::new(),
            total: 0.,
            previous: None,
            done: false,
        })
    }
    pub fn scanned(&self) -> usize {
        self.position
    }
    pub fn retained(&self) -> usize {
        self.pool.len()
    }

    /// Optional staged input for the UI. Must precede the first scan.
    pub fn history(&mut self, rows: &[Value], stop: &AtomicBool) -> Result<()> {
        if self.position > 0 || self.ranked {
            return Err("Подборка уже запущена.".into());
        }
        if !truth(&self.settings["privateMode"]) {
            add_history(&mut self.stats, rows, self.now, stop)?;
        }
        Ok(())
    }
    pub fn favorites(&mut self, tracks: &[Value]) -> Result<()> {
        if self.position > 0 || self.ranked {
            return Err("Подборка уже запущена.".into());
        }
        self.liked_ids.extend(tracks.iter().map(|t| key(&t["id"])));
        Ok(())
    }

    /// Preserve stable ties and RNG order independently of the batch size.
    /// No source data is copied for rejected candidates. At most 1,536
    /// positions are held while ranking; the final shortlist has 768 entries.
    pub fn advance(
        &mut self,
        files: &[Value],
        analyses: &Value,
        scan_limit: usize,
        choice_limit: usize,
        stop: &AtomicBool,
    ) -> Result<Option<Value>> {
        check(stop)?;
        if self.done {
            return Err("Подборка уже готова.".into());
        }
        let timing = Timing::new(&self.settings, analyses);
        let spec = &self.spec;
        let now = self.now;
        let arc = scene(spec.scene).3;
        let limit = spec.minutes * 60.;
        let end = self
            .position
            .saturating_add(scan_limit.max(1))
            .min(files.len());
        while self.position < end {
            let index = self.position;
            if index.is_multiple_of(512) {
                check(stop)?;
            }
            self.position += 1;
            let t = &files[index];
            if !truth(&t["file"])
                || !truth(&t["id"])
                || truth(&t["unavailable"])
                || text(&t["file"]).starts_with("cloud-")
            {
                continue;
            }
            let id = key(&t["id"]);
            let liked = self.liked_ids.contains(&id);
            if spec.liked && !liked || !spec.matches(t) {
                continue;
            }
            let part = timing.clip(t);
            if part.seconds == 0. {
                self.rejected.unknown_length += 1;
                continue;
            }
            if part.seconds > limit + 8. {
                self.rejected.too_long += 1;
                continue;
            }
            let bpm = part.bpm;
            if (spec.min != 0 || spec.max != 0) && bpm == 0. {
                self.rejected.missing_bpm += 1;
                continue;
            }
            if (spec.min != 0 && bpm < spec.min as f64) || (spec.max != 0 && bpm > spec.max as f64)
            {
                continue;
            }
            let key = fingerprint(t);
            let stat = self.stats.get(&key).copied();
            if spec.days != 0.
                && stat
                    .is_some_and(|v| (now.saturating_sub(v.last) as f64) < spec.days * DAY as f64)
            {
                self.rejected.recent += 1;
                continue;
            }
            let familiarity = stat.map_or(0., |s| {
                f64::from(s.n.min(3))
                    - f64::from(s.skips.min(3) * 3)
                    - if now.saturating_sub(s.last) < DAY {
                        4.
                    } else {
                        0.
                    }
            });
            let fit = arc.filter(|_| bpm > 0.).map_or(0., |points| {
                let nearest = points
                    .iter()
                    .map(|n| (bpm - f64::from(*n)).abs())
                    .fold(f64::INFINITY, f64::min);
                (6. - nearest / 5.).max(0.)
            });
            let rank = if liked { 5. } else { 0. } + familiarity + fit + self.rng.draw() * 5.;
            self.pool.push(Candidate {
                index,
                seconds: part.seconds,
                start: part.start,
                end: part.end,
                bpm,
                key,
                id,
                liked,
                stat,
                rank,
            });
            self.matches += 1;
            if self.pool.len() >= 1536 {
                trim(&mut self.pool);
            }
        }
        if self.position < files.len() {
            return Ok(None);
        }
        if !self.ranked {
            trim(&mut self.pool);
            self.ranked = true;
        }
        let mut choices = 0;
        while !self.pool.is_empty() && self.output.len() < 300 && self.total < limit {
            check(stop)?;
            if choices >= choice_limit.max(1) {
                return Ok(None);
            }
            choices += 1;
            let total = self.total;
            let previous = self.previous.as_ref().map(|t| t.clip(files)).transpose()?;
            let mut best = None;
            let mut max = f64::NEG_INFINITY;
            for (i, candidate) in self.pool.iter().enumerate() {
                if self.ids.contains(&candidate.id) || self.keys.contains(&candidate.key) {
                    continue;
                }
                let part = candidate.clip(files)?;
                let overlap = total.min(timing.overlap(previous, part));
                let length = part.seconds - overlap;
                let left = limit - total - length;
                if length <= 0. || left < -0.00001 {
                    continue;
                }
                let proximity = arc.filter(|_| part.bpm > 0.).map_or(0., |a| {
                    let desired = target(a, (total + length / 2.) / limit);
                    10. - ((part.bpm - desired).abs() / 3.).min(20.)
                });
                let repeat = if previous.is_some_and(|p| {
                    truth(&p.row["artist"]) && p.row["artist"] == part.row["artist"]
                }) {
                    7.
                } else {
                    0.
                };
                let finish = if limit - total < 330. {
                    (left / 18.).min(8.)
                } else {
                    0.
                };
                let score = candidate.rank + proximity - repeat - finish;
                if score > max {
                    max = score;
                    best = Some((i, total - overlap));
                }
            }
            let Some((i, start)) = best else {
                break;
            };
            let chosen = self.pool.remove(i);
            let part = chosen.clip(files)?;
            self.output.push(part.row.clone());
            self.points.push(json!({"at":number(start),"bpm":(part.bpm>0.).then(||number(part.bpm)),"reason":chosen.explain(spec,part.row)}));
            self.ids.insert(chosen.id.clone());
            self.keys.insert(chosen.key.clone());
            self.total = start + part.seconds;
            self.previous = Some(chosen);
        }
        self.done = true;
        let rejected = &self.rejected;
        let mut result = json!({"seconds":number(self.total),"spec":spec.value(),"matches":self.matches,"rejected":{
            "unknownLength":rejected.unknown_length,"recent":rejected.recent,"missingBpm":rejected.missing_bpm,"tooLong":rejected.too_long}});
        result["rows"] = Value::Array(std::mem::take(&mut self.output));
        result["points"] = Value::Array(std::mem::take(&mut self.points));
        Ok(Some(result))
    }
}
pub fn plan_sense(request: &Value, stop: &AtomicBool) -> Result<Value> {
    let mut job = SenseScan::begin(request, rows(&request["journal"]), stop)?;
    job.advance(
        rows(&request["files"]),
        &request["analyses"],
        usize::MAX,
        usize::MAX,
        stop,
    )?
    .ok_or_else(|| "Подборка не завершена.".into())
}
