use crate::{
    Result,
    audio::{Clip, Timing, tempo},
    normalize,
    util::*,
};
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::atomic::AtomicBool};

fn civil(target: NaiveDateTime) -> Option<DateTime<Local>> {
    if let Some(time) = Local.from_local_datetime(&target).earliest() {
        return Some(time);
    }
    // Match JS calendar semantics at a spring-forward gap. A nonexistent
    // wall time moves forward by the size of the offset change.
    let before = target.checked_sub_signed(chrono::Duration::days(1))?;
    let after = target.checked_add_signed(chrono::Duration::days(1))?;
    let offset = |t: &NaiveDateTime| {
        Local
            .offset_from_local_datetime(t)
            .earliest()
            .map(|d| d.local_minus_utc())
    };
    let gap = i64::from(offset(&after)? - offset(&before)?);
    let valid = target.checked_add_signed(chrono::Duration::seconds(gap))?;
    Local.from_local_datetime(&valid).earliest()
}
/// Use the same time zone for both the editable deadline and its display.
pub fn local_time(ms: i64, seconds: bool) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| {
            t.format(if seconds { "%H:%M:%S" } else { "%H:%M" })
                .to_string()
        })
        .unwrap_or_default()
}
pub fn different_day(a: i64, b: i64) -> bool {
    let day = |ms| {
        Local
            .timestamp_millis_opt(ms)
            .single()
            .map(|t| t.date_naive())
    };
    day(a) != day(b)
}
pub fn deadline_at(text: &str, now: i64) -> Option<i64> {
    let (h, m) = text.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let date = Local.timestamp_millis_opt(now).single()?.date_naive();
    let time = date.and_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)?;
    let target = civil(time)?;
    if target.timestamp_millis() > now {
        Some(target.timestamp_millis())
    } else {
        Some(civil(date.succ_opt()?.and_time(target.time()))?.timestamp_millis())
    }
}
pub fn genres(t: &Value) -> Vec<&str> {
    let mut result = Vec::new();
    for field in [&t["genre"], &t["genres"]] {
        let values = field
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(field));
        for value in values {
            result.extend(
                text(value)
                    .split([';', ','])
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            );
        }
    }
    result
}
fn mood_of(t: &Value, bpm: f64) -> &'static str {
    let hints = normalize(&joined(t, &["mood", "genre", "title", "album"], " "));
    let includes = |pattern: &str| pattern.split('|').any(|v| hints.contains(v));
    if includes(
        "спокой|медлен|тихи|чилл|релакс|эмбиент|ambient|chill|quiet|calm|lo fi|lofi|sleep|relax",
    ) {
        "Спокойное"
    } else if includes("энерг|бодр|танц|драйв|dance|workout|energetic|hardcore|party")
    {
        "Бодрое"
    } else if bpm > 0. {
        if bpm < 100. {
            "Спокойное"
        } else if bpm < 125. {
            "Ровное"
        } else {
            "Бодрое"
        }
    } else if includes("ровное|steady|neutral") {
        "Ровное"
    } else {
        ""
    }
}
fn playable(t: &Value) -> bool {
    truth(&t["id"]) && !truth(&t["unavailable"]) && t["seconds"].as_f64().is_some_and(|s| s >= 1.)
}
pub fn filter_mix(input: &[Value], opts: &Value, analyses: &Value) -> Value {
    let recent = rows(&opts["recent"])
        .iter()
        .map(key)
        .collect::<HashSet<_>>();
    let (min, max, minutes) = (
        num(&opts["minBpm"]),
        num(&opts["maxBpm"]),
        num(&opts["maxMinutes"]),
    );
    let (mood, genre) = (text(&opts["mood"]), text(&opts["genre"]));
    let mut output = Vec::new();
    let mut rejected: Vec<(&str, usize)> = Vec::new();
    for t in input.iter().filter(|t| playable(t)) {
        let mut reason = None;
        let mut multiple = false;
        let mut reject = |label| {
            if reason.is_some() {
                multiple = true;
            }
            reason = Some(label);
        };
        if !recent.is_empty() && recent.contains(&key(&t["id"])) {
            reject("разрешите недавние треки");
        }
        if !genre.is_empty() && !genres(t).contains(&genre) {
            reject("выберите любой жанр");
        }
        if minutes != 0. && num(&t["seconds"]) > minutes * 60. {
            reject("увеличьте длину одного трека");
        }
        if !mood.is_empty() || min != 0. || max != 0. {
            let bpm = tempo(t, analyses);
            if !mood.is_empty() && mood_of(t, bpm) != mood {
                reject("выберите любое настроение");
            }
            if (min != 0. || max != 0.) && (bpm == 0. || bpm < min || (max != 0. && bpm > max)) {
                reject("расширьте диапазон BPM");
            }
        }
        if multiple {
            continue;
        }
        if let Some(label) = reason {
            if let Some((_, n)) = rejected.iter_mut().find(|(k, _)| *k == label) {
                *n += 1;
            } else {
                rejected.push((label, 1));
            }
        } else {
            output.push(t.clone());
        }
    }
    rejected.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let hint = rejected
        .first()
        .map(|(label, n)| format!("{label} (+{n})"))
        .unwrap_or_else(|| "ослабьте фильтры или выберите другой источник".to_owned());
    let mut result = json!({"hint":hint});
    result["rows"] = Value::Array(output);
    result
}

struct Goal<'a> {
    limit: f64,
    nearest: bool,
    previous: Option<Clip<'a>>,
    left: f64,
}
struct Mix<'a> {
    tracks: Vec<Clip<'a>>,
    seconds: f64,
}
impl Mix<'_> {
    fn into_value(self) -> Value {
        let mut result = json!({"seconds":number(self.seconds)});
        result["rows"] = Value::Array(
            self.tracks
                .into_iter()
                .map(|part| part.row.clone())
                .collect(),
        );
        result
    }
}
fn choose<'a>(
    input: impl IntoIterator<Item = &'a Value>,
    timing: &Timing<'_>,
    goal: Goal<'a>,
    mut rng: Option<Random>,
    stop: &AtomicBool,
) -> Result<Mix<'a>> {
    let Goal {
        limit,
        nearest,
        previous,
        left: previous_left,
    } = goal;
    let mut pool = Vec::<Clip<'a>>::new();
    let mut selected = Vec::new();
    let mut one_artist = true;
    if !limit.is_finite() || limit <= 0. {
        return Ok(Mix {
            tracks: selected,
            seconds: 0.,
        });
    }
    let mut seen = HashSet::new();
    for (i, t) in input.into_iter().enumerate() {
        if i % 512 == 0 {
            check(stop)?;
        }
        if !playable(t) || !seen.insert(key(&t["id"])) {
            continue;
        }
        let part = timing.clip(t);
        if part.seconds > 0. && (nearest || part.seconds <= limit + 8.) {
            if pool
                .first()
                .is_some_and(|first| first.row["artist"] != t["artist"])
            {
                one_artist = false;
            }
            pool.push(part);
        }
    }
    drop(seen);
    if let Some(rng) = &mut rng {
        for i in (1..pool.len()).rev() {
            let j = (rng.draw() * (i + 1) as f64) as usize;
            pool.swap(i, j.min(i));
        }
    }
    let mut remaining = limit;
    while !pool.is_empty() && remaining > 0.001 && selected.len() < 300 {
        let before = selected.last().copied().or(previous);
        let mut best = None;
        let mut score = f64::INFINITY;
        let mut used = 0.;
        let cap = if selected.is_empty() {
            previous_left
        } else {
            f64::INFINITY
        };
        for (i, &part) in pool.iter().enumerate() {
            if i % 1024 == 0 {
                check(stop)?;
            }
            let length = part.seconds - cap.min(timing.overlap(before, part));
            let gap = remaining - length;
            if length <= 0.
                || (gap < -0.0001 && (!nearest || (-gap >= remaining && before.is_some())))
            {
                continue;
            }
            let same = !one_artist
                && before.is_some_and(|p| {
                    truth(&p.row["artist"]) && p.row["artist"] == part.row["artist"]
                });
            let penalty = if same {
                if nearest { 1. } else { limit }
            } else {
                0.
            };
            let value = if remaining < 330. || gap < 0. {
                gap.abs()
            } else {
                0.
            } + penalty;
            if value < score {
                score = value;
                best = Some(i);
                used = length;
            }
            if score == 0. {
                break;
            }
        }
        let Some(best) = best else {
            break;
        };
        selected.push(pool.swap_remove(best));
        remaining -= used;
    }
    if nearest && remaining.abs() > 0.5 && !selected.is_empty() && !pool.is_empty() {
        let tail = selected.split_off(selected.len().saturating_sub(2));
        let before = selected.last().copied().or(previous);
        let cap = if selected.is_empty() {
            previous_left
        } else {
            f64::INFINITY
        };
        let extra = |a, b: Clip<'a>, cap: f64| b.seconds - cap.min(timing.overlap(a, b));
        let target = remaining
            + extra(before, tail[0], cap)
            + tail
                .get(1)
                .map_or(0., |&second| extra(Some(tail[0]), second, f64::INFINITY));
        let alternatives = tail
            .iter()
            .copied()
            .chain(pool.iter().take(126).copied())
            .collect::<Vec<_>>();
        let mut ending = tail;
        for &a in &alternatives {
            check(stop)?;
            let after = target - extra(before, a, cap);
            if after.abs() < remaining.abs() {
                remaining = after;
                ending = vec![a];
            }
            if after > 0. {
                for &b in &alternatives {
                    if a.row["id"] == b.row["id"] {
                        continue;
                    }
                    let gap = after - extra(Some(a), b, f64::INFINITY);
                    if gap.abs() < remaining.abs() {
                        remaining = gap;
                        ending = vec![a, b];
                    }
                    if remaining.abs() < 0.01 {
                        break;
                    }
                }
            }
            if remaining.abs() < 0.01 {
                break;
            }
        }
        selected.extend(ending);
    }
    Ok(Mix {
        tracks: selected,
        seconds: limit - remaining,
    })
}

pub fn timed_mix(
    input: &[Value],
    minutes: f64,
    rng: Option<Random>,
    options: &Value,
    stop: &AtomicBool,
) -> Result<Value> {
    let timing = Timing::new(&options["settings"], &options["analyses"]);
    let goal = Goal {
        limit: minutes * 60.,
        nearest: truth(&options["nearest"]),
        previous: options["previous"]
            .is_object()
            .then(|| timing.clip(&options["previous"])),
        left: options["previousLeft"].as_f64().unwrap_or(f64::INFINITY),
    };
    Ok(choose(input, &timing, goal, rng, stop)?.into_value())
}
/// Filter, collect genres and assemble the preview without a second trip
/// through the UI. Only deadline mixes retain a reserve for re-planning.
pub fn build_mix(
    input: &[Value],
    filters: &Value,
    minutes: f64,
    options: &Value,
    stop: &AtomicBool,
) -> Result<Value> {
    check(stop)?;
    let mut genres_set = HashSet::new();
    for (i, t) in input.iter().enumerate() {
        if i % 512 == 0 {
            check(stop)?;
        }
        genres_set.extend(genres(t));
    }
    let mut genre_list = genres_set.into_iter().collect::<Vec<_>>();
    genre_list.sort_by_cached_key(|s| s.to_lowercase());
    let mut filtered = filter_mix(input, filters, &options["analyses"]);
    let mut mix = timed_mix(
        rows(&filtered["rows"]),
        minutes,
        Some(Random::from(options)),
        options,
        stop,
    )?;
    mix["genres"] = json!(genre_list);
    mix["hint"] = filtered["hint"].take();
    if truth(&options["nearest"]) {
        mix["pool"] = filtered["rows"].take();
    }
    Ok(mix)
}
pub struct Position {
    pub index: usize,
    pub elapsed: f64,
    pub duration: f64,
    pub now: i64,
}
pub fn replan(
    goal: &Value,
    queue: &[Value],
    pos: Position,
    settings: &Value,
    analyses: &Value,
    stop: &AtomicBool,
) -> Result<Value> {
    let Position {
        index,
        elapsed,
        duration,
        now,
    } = pos;
    let Some(current) = queue.get(index).filter(|_| truth(&goal["end"])) else {
        return Ok(Value::Array(queue.to_vec()));
    };
    let timing = Timing::new(settings, analyses);
    let left = timing.remaining(std::slice::from_ref(current), elapsed, duration);
    let target = (num(&goal["end"]) - now as f64) / 1000. - left;
    let used = queue[..=index]
        .iter()
        .map(|t| key(&t["id"]))
        .collect::<HashSet<_>>();
    let candidates = queue[index + 1..]
        .iter()
        .chain(rows(&goal["pool"]))
        .filter(|t| !used.contains(&key(&t["id"])));
    let plan = choose(
        candidates,
        &timing,
        Goal {
            limit: target,
            nearest: true,
            previous: Some(timing.clip(current)),
            left,
        },
        None,
        stop,
    )?;
    let existing = timing.remaining(&queue[index..], elapsed, duration) - left;
    if (existing - target).abs() <= (plan.seconds - target).abs() + 0.01 {
        return Ok(Value::Array(queue.to_vec()));
    }
    Ok(Value::Array(
        queue[..=index]
            .iter()
            .chain(plan.tracks.iter().map(|clip| clip.row))
            .cloned()
            .collect(),
    ))
}
