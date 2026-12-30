//! Local listening statistics. Calendar windows use the device timezone and
//! half-open boundaries. Export artwork accepts only numeric aggregates.
#![forbid(unsafe_code)]
mod csv;
mod poster;
use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, TimeZone, Timelike};
pub use csv::{csv_name, export};
use luma_discovery::{fingerprint, normalize};
pub use poster::png;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

fn date(ms: i64) -> Option<DateTime<Local>> {
    if !(0..=253402300799999).contains(&ms) {
        return None;
    }
    Local.timestamp_millis_opt(ms).single()
}
fn start(day: NaiveDate) -> Option<i64> {
    let time = day.and_hms_opt(0, 0, 0)?;
    // Some zones adjust clocks at midnight. Look up dates as wall time
    // instead of adding a fixed 86 400 seconds to the previous day.
    (0..=180)
        .find_map(|m| {
            Local
                .from_local_datetime(&(time + chrono::Duration::minutes(m)))
                .earliest()
        })
        .map(|d| d.timestamp_millis())
}
fn calendar(day: NaiveDate, en: bool) -> String {
    day.format(if en { "%m/%d/%Y" } else { "%d.%m.%Y" })
        .to_string()
}
fn month_name(day: NaiveDate, en: bool) -> String {
    let names = if en {
        [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ]
    } else {
        [
            "Январь",
            "Февраль",
            "Март",
            "Апрель",
            "Май",
            "Июнь",
            "Июль",
            "Август",
            "Сентябрь",
            "Октябрь",
            "Ноябрь",
            "Декабрь",
        ]
    };
    format!("{} {}", names[day.month0() as usize], day.year())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}
impl Range {
    fn contains(self, stamp: i64) -> bool {
        self.from <= stamp && stamp < self.to
    }
    pub fn json(self) -> Value {
        json!({"from":self.from,"to":self.to})
    }
}
#[derive(Debug)]
pub struct Period {
    pub current: Range,
    pub previous: Option<Range>,
    pub label: String,
    pub partial: bool,
    pub now: i64,
    pub en: bool,
}
impl Period {
    pub fn new(kind: &str, anchor: i64, now: i64, en: bool) -> Option<Self> {
        let local = date(now)?;
        let today = local.date_naive();
        let day = date(if anchor > 0 { anchor.min(now) } else { now })?.date_naive();
        let month = day.with_day(1)?;
        let year = month.with_month(1)?;
        let (begin, end, prev, label) = match kind {
            "day" => (day, day.succ_opt()?, day.pred_opt()?, calendar(day, en)),
            "week" => {
                let week = today.checked_sub_days(Days::new(6))?;
                (
                    week,
                    today.succ_opt()?,
                    week.checked_sub_days(Days::new(7))?,
                    format!("{} — {}", calendar(week, en), calendar(today, en)),
                )
            }
            "month" => (
                month,
                month.checked_add_months(Months::new(1))?,
                month.checked_sub_months(Months::new(1))?,
                month_name(month, en),
            ),
            "year" => (
                year,
                year.with_year(year.year() + 1)?,
                year.with_year(year.year() - 1)?,
                year.year().to_string(),
            ),
            "all" => {
                return Some(Self {
                    current: Range {
                        from: 0,
                        to: now + 1,
                    },
                    previous: None,
                    label: if en { "All time" } else { "Всё время" }.into(),
                    partial: false,
                    now,
                    en,
                });
            }
            _ => return None,
        };
        let from = start(begin)?.max(0);
        let end = start(end)?;
        let to = end.min(now + 1);
        let partial = to < end;
        let mut until = from;
        if partial {
            let offset = if kind == "year" { today.month0() } else { 0 };
            let before = if matches!(kind, "month" | "year") {
                prev.checked_add_months(Months::new(offset))?
            } else {
                prev
            };
            let span = if kind == "week" {
                6
            } else if kind == "day" {
                0
            } else {
                today.day0() as u64
            };
            let shifted = before.checked_add_days(Days::new(span))?;
            let counterpart = Local
                .from_local_datetime(&shifted.and_time(local.time()))
                .earliest()
                .map(|d| d.timestamp_millis() + 1)
                .unwrap_or(start(shifted.succ_opt()?)?);
            until = until.min(counterpart);
            if matches!(kind, "month" | "year") {
                until = until.min(start(before.checked_add_months(Months::new(1))?)?);
            }
        }
        let prior = start(prev)?;
        let previous = (prior >= 0 && prior < until).then_some(Range {
            from: prior,
            to: until,
        });
        (from < to).then_some(Self {
            current: Range { from, to },
            previous,
            label,
            partial,
            now,
            en,
        })
    }
    pub fn query(&self, epoch: u64) -> Value {
        let mut q = self.current.json();
        q["events"] = json!(true);
        q["epoch"] = json!(epoch);
        q["previous"] = self.previous.map(Range::json).unwrap_or_default();
        q
    }
}
#[derive(Default)]
struct Totals {
    starts: usize,
    days: BTreeSet<NaiveDate>,
    hours: [usize; 24],
    distinct: HashSet<String>,
    artists: HashSet<String>,
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("").trim()
}
fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
impl Totals {
    fn add(&mut self, row: &Value, at: DateTime<Local>) {
        self.starts += 1;
        self.days.insert(at.date_naive());
        self.hours[at.hour() as usize] += 1;
        self.distinct.insert(fingerprint(row));
        let name = text(&row["artist"]);
        if !name.is_empty() {
            self.artists.insert(normalize(name));
        }
    }
    fn value(&self, range: Range, ms: u64) -> Value {
        let (mut best, mut run, mut next) = (0, 0, None);
        for day in &self.days {
            run = if next == Some(*day) { run + 1 } else { 1 };
            best = best.max(run);
            next = day.succ_opt();
        }
        json!({"bounds":range.json(),"starts":self.starts,"distinct":self.distinct.len(),
        "artists":self.artists.len(),"days":self.days.len(),"hours":self.hours,"streak":best,"ms":ms})
    }
}

#[derive(Default)]
struct Ranks {
    songs: HashMap<String, Value>,
    artists: HashMap<String, Value>,
}
impl Ranks {
    fn add(&mut self, row: &Value, field: &str, amount: u64) {
        let artist = text(&row["artist"]);
        let title = text(&row["title"]);
        if !artist.is_empty() {
            let v = self
                .artists
                .entry(normalize(artist))
                .or_insert_with(|| json!({"artist":artist,"starts":0,"ms":0}));
            v[field] = json!(v[field].as_u64().unwrap_or_default().saturating_add(amount));
        }
        if !title.is_empty() {
            let v = self
                .songs
                .entry(fingerprint(row))
                .or_insert_with(|| json!({"artist":artist,"title":title,"starts":0,"ms":0}));
            v[field] = json!(v[field].as_u64().unwrap_or_default().saturating_add(amount));
        }
    }
}
fn sorted(items: HashMap<String, Value>) -> Vec<Value> {
    let mut list = items.into_values().collect::<Vec<_>>();
    list.sort_by(|a, b| {
        b["starts"]
            .as_u64()
            .cmp(&a["starts"].as_u64())
            .then(b["ms"].as_u64().cmp(&a["ms"].as_u64()))
            .then(text(&a["artist"]).cmp(text(&b["artist"])))
            .then(text(&a["title"]).cmp(text(&b["title"])))
    });
    list
}
#[derive(Debug)]
pub struct Card {
    label: String,
    ms: u64,
    starts: usize,
    days: usize,
    distinct: usize,
    streak: u64,
    hours: [usize; 24],
    limited: bool,
    en: bool,
}
pub struct Report {
    pub details: Value,
    pub card: Option<Card>,
}

pub fn report(journal: &[Value], period: &Period, measurement: &Value) -> Report {
    let mut current = Totals::default();
    let mut previous = Totals::default();
    let mut rank = Ranks::default();
    let mut ids = HashMap::new();
    let mut stamps = HashMap::new();
    let mut dates = BTreeMap::new();
    let mut months = BTreeSet::new();
    let mut weeks = [0usize; 7];
    if let Some(t) = date(period.now) {
        months.insert(t.date_naive().with_day(1).unwrap());
    }
    for row in journal.iter().take(12000) {
        let Some(at) = row["at"]
            .as_i64()
            .filter(|v| *v <= period.now && row["failed"] != true)
        else {
            continue;
        };
        let Some(local) = date(at) else { continue };
        *dates.entry(local.date_naive()).or_insert(0usize) += 1;
        months.insert(local.date_naive().with_day(1).unwrap());
        let id = text(&row["eventId"]);
        if !id.is_empty() {
            ids.entry(id).and_modify(|v| *v = None).or_insert(Some(row));
        }
        stamps
            .entry(at)
            .and_modify(|v| *v = None)
            .or_insert_with(|| id.is_empty().then_some(row));
        if period.current.contains(at) {
            current.add(row, local);
            rank.add(row, "starts", 1);
            weeks[local.weekday().num_days_from_sunday() as usize] += 1;
        } else if period.previous.is_some_and(|p| p.contains(at)) {
            previous.add(row, local);
        }
    }
    let ms = measurement["ms"].as_u64().unwrap_or_default();
    let events = rows(&measurement["events"]);
    let mut unique = HashMap::new();
    for event in events.iter().take(12000) {
        if let Some(at) = event["at"].as_i64() {
            *unique.entry(at).or_insert(0usize) += 1;
        }
    }
    let mut used = HashSet::new();
    let mut assigned = 0u64;
    let mut legacy = 0;
    for event in events.iter().take(12000) {
        let Some(length) = event["ms"]
            .as_u64()
            .filter(|n| *n > 0 && *n <= ms - assigned)
        else {
            continue;
        };
        let id = text(&event["id"]);
        if id.is_empty() || !used.insert(id) {
            continue;
        }
        let row = if let Some(r) = ids.get(id) {
            *r
        } else {
            event["at"]
                .as_i64()
                .filter(|at| unique.get(at) == Some(&1))
                .and_then(|at| stamps.get(&at).copied().flatten())
        };
        let Some(row) = row.filter(|v| !text(&v["title"]).is_empty()) else {
            continue;
        };
        legacy += usize::from(text(&row["eventId"]).is_empty());
        rank.add(row, "ms", length);
        assigned += length;
    }
    let mut at = date(period.now).map(|d| d.date_naive());
    let through = at.is_some_and(|d| dates.contains_key(&d));
    if !through {
        at = at.and_then(|d| d.pred_opt())
    }
    let mut streak = 0usize;
    while let Some(d) = at.filter(|d| dates.contains_key(d)) {
        streak += 1;
        at = d.pred_opt();
    }
    let mut selected = current.value(period.current, ms);
    selected["label"] = json!(period.label);
    let limited = journal.len() >= 12000 || measurement["limited"] == true;
    let card = (current.starts != 0 || ms != 0).then(|| Card {
        label: period.label.clone(),
        ms,
        starts: current.starts,
        days: current.days.len(),
        distinct: current.distinct.len(),
        streak: selected["streak"].as_u64().unwrap_or_default(),
        hours: current.hours,
        limited,
        en: period.en,
    });
    let months = months
        .into_iter()
        .rev()
        .map(|d| json!({"label":month_name(d,period.en),"year":d.year(),"at":start(d)}))
        .collect::<Vec<_>>();
    let calendar = dates
        .into_iter()
        .rev()
        .map(|(d, n)| {
            json!({"at":start(d),"year":d.year(),"month":d.month(),"day":d.day(),
        "weekday":d.weekday().num_days_from_monday(),"label":calendar(d,period.en),"starts":n})
        })
        .collect::<Vec<_>>();
    let details = json!({"current":selected,"previous":period.previous.map(|r|previous.value(r,measurement["previous"]["ms"].as_u64().unwrap_or_default())),
        "partial":period.partial,"limited":limited,"weekdays":weeks,"currentStreak":streak,"throughToday":through,"legacyMatches":legacy,
        "tracks":sorted(rank.songs),"artists":sorted(rank.artists),"unassignedMs":ms-assigned,"months":months,"calendar":calendar});
    Report { details, card }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(y: i32, m: u32, d: u32, h: u32) -> i64 {
        Local
            .with_ymd_and_hms(y, m, d, h, 0, 0)
            .earliest()
            .unwrap()
            .timestamp_millis()
    }
    #[test]
    fn month_and_year_clip_to_previous_calendar() {
        let day = at(2024, 2, 29, 17);
        let year = Period::new("year", 0, day, false).unwrap();
        assert_eq!(year.previous.unwrap().to, at(2023, 3, 1, 0));
        assert_eq!(year.current.from, at(2024, 1, 1, 0));
        let m = Period::new("month", 0, at(2024, 3, 31, 16), true).unwrap();
        assert_eq!(m.previous.unwrap().to, at(2024, 3, 1, 0));
        let w = Period::new("week", 0, at(2025, 1, 3, 12), true).unwrap();
        assert_eq!(w.current.from, at(2024, 12, 28, 0));
        assert_eq!(w.previous.unwrap().to, at(2024, 12, 27, 12) + 1);
    }
    #[test]
    fn listening_after_midnight_makes_a_card_without_an_extra_start() {
        let midnight = at(2026, 12, 15, 0);
        let p = Period::new("day", midnight, midnight + 300_000, false).unwrap();
        let journal = json!([{"eventId":"first","at":midnight-60_000,"title":"Track"}]);
        let data =
            json!({"ms":120_000,"events":[{"id":"first","at":midnight-60_000,"ms":120_000}]});
        let r = report(rows(&journal), &p, &data);
        assert_eq!(r.details["current"]["starts"], 0);
        assert_eq!(r.details["current"]["ms"], 120_000);
        assert_eq!(r.details["tracks"][0]["ms"], 120_000);
        let card = r.card.unwrap();
        assert_eq!(card.hours, [0; 24]);
        #[cfg(windows)]
        {
            let image = image::load_from_memory(&png(&card).unwrap()).unwrap();
            assert_eq!((image.width(), image.height()), (1080, 1350));
        }
        assert!(report(rows(&journal), &p, &json!({"ms":0})).card.is_none());
    }

    #[test]
    fn unique_events_require_exact_match_and_stats_have_no_names() {
        let now = at(2026, 12, 15, 12);
        let p = Period::new("month", 0, now, false).unwrap();
        let start = at(2026, 12, 14, 23);
        let events = json!([{"eventId":"first","at":start,"title":"PRIVATE","artist":"SENSITIVE"},
            {"at":start+2,"title":"PRIVATE","artist":"SENSITIVE"},{"at":now,"title":"Next"},{"at":now,"title":"Third"},
            {"at":now+1,"title":"Bad"},{"at":now-1,"failed":true,"title":"Invalid"}]);
        let db = json!({"ms":90000,"events":[{"id":"first","at":start,"ms":20000},{"id":"legacy","at":start+2,"ms":30000},
            {"id":"legacy2","at":now,"ms":40000},{"id":"first","at":start,"ms":20000}]});
        let r = report(rows(&events), &p, &db);
        assert_eq!(r.details["current"]["starts"], 4);
        assert_eq!(r.details["current"]["days"], 2);
        assert_eq!(r.details["currentStreak"], 2);
        assert_eq!(r.details["unassignedMs"], 40000);
        assert_eq!(r.details["tracks"][0]["ms"], 50000);
        assert_eq!(r.details["legacyMatches"], 1);
        assert!(!format!("{:?}", r.card).contains("PRIVATE"));
        assert!(
            !export(&r.details, false, false)
                .unwrap()
                .contains("SENSITIVE")
        );
        assert!(export(&r.details, true, true).unwrap().contains("PRIVATE"));
        assert!(report(&[], &p, &Value::Null).card.is_none());
    }
}
