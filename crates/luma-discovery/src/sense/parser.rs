//! Bilingual, bounded scenario grammar. All patterns are fixed by the
//! application. The query is always data, never a regular expression.
use super::{Spec, scene};
use crate::{Result, deadline_at, normalize, util::*};
use fancy_regex::{Captures, Regex};
use serde_json::Value;
use std::sync::LazyLock;

const BAD: &str = "Проверьте запрос.";
const CLOCK: &str = "Проверьте время окончания.";
const LENGTH: &str = "Выберите от 1 минуты до 6 часов.";
const RANGE: &str = "Проверьте диапазон BPM.";
const BPM: &str = "Укажите темп от 30 до 300 BPM.";
const DAYS: &str = "Выберите срок без повторов от 1 до 365 дней.";
const WORDS: &str = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty thirty forty fifty sixty seventy eighty ninety";
const FILLER: &str = concat!(
    "на для из мои моих только мне в по и музыку музыка треки треков песен песни подбери собери включи хочу микс плейлист с под перед во время за жанр ",
    "a an the me for of to i want my only in on during and music tracks songs play make mix playlist with genre at by please"
);
const MOODS: &[(&str, &str)] = &[
    (
        "train",
        r"трениров\p{L}*|пробеж\p{L}*|бег\p{L}*|спорт\p{L}*|разминк\p{L}*|зал[ае]?|work ?out|training|running|run|sports?|gym|warm up|exercise",
    ),
    (
        "focus",
        r"работ\p{L}*|уч[её]б\p{L}*|концентрац\p{L}*|фокус\p{L}*|кодинг\p{L}*|work(?:ing)?|stud(?:y|ying)|concentrat(?:ion|e)|focused work|focus(?:ing|ed)?|coding",
    ),
    (
        "road",
        r"дорог\p{L}*|поездк\p{L}*|машин\p{L}*|рул[её]м|вождени\p{L}*|road(?: trip)?|trip|car|driv(?:e|ing)|commut(?:e|ing)",
    ),
    (
        "evening",
        r"вечер\p{L}*|сон|сна|сном|отдых\p{L}*|ноч\p{L}*|evening|sleep(?:ing)?|rest(?:ing)?|night|bedtime",
    ),
];
const TAGS: &[(&str, &str)] = &[
    ("джаз", r"джаз\p{L}*|jazz"),
    ("рок", "рок[ау]?|rock"),
    ("рэп", "рэп[ау]?|реп[ау]?|rap|hip ?hop|хип хоп"),
    ("поп", "попса|поп|pop"),
    ("эмбиент", r"эмбиент\p{L}*|ambient"),
    ("электроника", r"электрон\p{L}*|electron\p{L}*"),
    ("классика", r"классик\p{L}*|классическ\p{L}*|classical"),
    ("лоу-фай", "лоу? ?фай|lo ?fi"),
    ("инструментал", r"инструментал\p{L}*|instrumentals?"),
];
static SCENES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    MOODS
        .iter()
        .map(|(name, pattern)| {
            (
                *name,
                Regex::new(&format!(r"(?:^|\s)({pattern})(?=\s|$)")).unwrap(),
            )
        })
        .collect()
});
pub(super) static STYLES: LazyLock<Vec<(&str, regex::Regex)>> = LazyLock::new(|| {
    TAGS.iter()
        .map(|(name, pattern)| {
            (
                *name,
                regex::Regex::new(&format!(r"(?:^|\s)(?:{pattern})(?:\s|$)")).unwrap(),
            )
        })
        .collect()
});

macro_rules! rx {
    ($pattern:expr) => {{
        static PATTERN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($pattern).expect("checked scenario pattern"));
        &*PATTERN
    }};
}
fn sub(
    input: &str,
    pattern: &Regex,
    once: bool,
    mut replacement: impl FnMut(&Captures<'_, str>) -> Result<String>,
) -> Result<String> {
    let mut out = String::with_capacity(input.len());
    let mut prev = 0;
    for hit in pattern.captures_iter(input) {
        let c = hit.map_err(|_| BAD)?;
        let m = c.get(0).ok_or(BAD)?;
        out.push_str(&input[prev..m.start()]);
        out.push_str(&replacement(&c)?);
        prev = m.end();
        if once {
            break;
        }
    }
    out.push_str(&input[prev..]);
    Ok(out)
}
fn matches(pattern: &Regex, s: &str) -> Result<bool> {
    pattern.is_match(s).map_err(|_| BAD.into())
}
fn word(value: &str) -> Option<i64> {
    let pos = WORDS.split_ascii_whitespace().position(|v| v == value)? as i64 + 1;
    Some(if pos <= 20 { pos } else { 20 + (pos - 20) * 10 })
}
fn space() -> Result<String> {
    Ok(" ".to_owned())
}
fn deadline(spec: &mut Spec, now: i64, h: &str, m: &str, suffix: Option<&str>) -> Result<String> {
    let mut hour = h.parse::<u32>().map_err(|_| CLOCK)?;
    if spec.end.is_some() || (suffix.is_some() && !(1..=12).contains(&hour)) {
        return Err(CLOCK.into());
    }
    if let Some(half) = suffix {
        hour = hour % 12 + if half == "pm" { 12 } else { 0 };
    }
    spec.end = Some(deadline_at(&format!("{hour:02}:{m}"), now).ok_or(CLOCK)?);
    space()
}
fn timing(s: &str, spec: &mut Spec, now: i64) -> Result<String> {
    let s = sub(
        s,
        rx!(
            r"(?<!\p{L})(?:до|к|until|till|by|end at|finish at)\s*(\d{1,2}):(\d\d)(?:\s*(am|pm))?(?![\p{L}\d])"
        ),
        false,
        |c| deadline(spec, now, &c[1], &c[2], c.get(3).map(|v| v.as_str())),
    )?;
    let s = sub(
        &s,
        rx!(r"\b(?:until|till|by|end at|finish at)\s+(\d{1,2})\s*(am|pm)\b"),
        false,
        |c| deadline(spec, now, &c[1], "00", Some(&c[2])),
    )?;
    if matches(rx!(r"\d\s*:\s*\d"), &s)? {
        return Err(CLOCK.into());
    }
    let s = sub(
        &s,
        rx!(
            r"\b(twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety)[ -](one|two|three|four|five|six|seven|eight|nine)(?= (?:minutes?|mins?)\b)"
        ),
        false,
        |c| Ok((word(&c[1]).ok_or(LENGTH)? + word(&c[2]).ok_or(LENGTH)?).to_string()),
    )?;
    let s = sub(
        &s,
        rx!(r"\b([a-z]+)(?=(?: and a half)? (?:hours?|hrs?|minutes?|mins?)\b)"),
        false,
        |c| {
            Ok(word(&c[1])
                .map(|n| n.to_string())
                .unwrap_or_else(|| c[1].to_owned()))
        },
    )?;
    let s = sub(
        &s,
        rx!(r"\b(\d+) (?:and a half hours?|hours? and a half)\b"),
        false,
        |c| Ok(format!("{} hours 30 minutes", &c[1])),
    )?;
    let mut duration = 0.;
    let mut explicit = false;
    let s = sub(
        &s,
        rx!(
            r"(?<![\p{L}\d])(?:полтора часа|полчаса|(?<!\d )час|an? hour and a half|half (?:an? )?hour|an? hour)(?!\p{L})"
        ),
        false,
        |c| {
            explicit = true;
            let phrase = &c[0];
            duration += if phrase == "полтора часа" || phrase.ends_with("and a half") {
                90.
            } else if phrase == "полчаса" || phrase.starts_with("half ") {
                30.
            } else {
                60.
            };
            space()
        },
    )?;
    let s = sub(
        &s,
        rx!(
            r"(?<!\d)(-?\d+(?:[.,]\d+)?)[ -]*(час\p{L}*|ч|минут\p{L}*|мин|м|hours?|hrs?|h|minutes?|mins?|m)(?!\p{L})"
        ),
        false,
        |c| {
            let factor = if c[2].starts_with(['ч', 'h']) {
                60.
            } else {
                1.
            };
            let n = c[1].replace(',', ".").parse::<f64>().map_err(|_| LENGTH)? * factor;
            if !(0.0..=360.).contains(&n) || n.fract() != 0. {
                return Err(LENGTH.into());
            }
            explicit = true;
            duration += n;
            space()
        },
    )?;
    if spec.end.is_some() && explicit {
        return Err("Укажите длительность или время окончания.".into());
    }
    if explicit {
        spec.minutes = duration;
    }
    if let Some(end) = spec.end {
        spec.minutes = end.saturating_sub(now) as f64 / 60000.;
    }
    if !(1.0..=360.).contains(&spec.minutes) || (spec.end.is_none() && spec.minutes.fract() != 0.) {
        return Err(LENGTH.into());
    }
    Ok(s)
}
fn tempo_range(s: &str, spec: &mut Spec) -> Result<String> {
    let s = sub(
        s,
        rx!(
            r"(?<![\p{L}\d])(?:(?:от|from|between)\s*)?(\d+)\s*(?:-|–|—|до|to|and)\s*(\d+)\s*(?:bpm|ударов)(?!\p{L})"
        ),
        true,
        |c| {
            spec.min = c[1].parse().map_err(|_| RANGE)?;
            spec.max = c[2].parse().map_err(|_| RANGE)?;
            if spec.min < 30 || spec.max > 300 || spec.min > spec.max {
                return Err(RANGE.into());
            }
            space()
        },
    )?;
    let s = sub(
        &s,
        rx!(
            r"(?<![\p{L}\d])(до|от|около|up to|at most|at least|from|around|about|under|below|above|over)?\s*(\d+)\s*(?:bpm|ударов)(?!\p{L})"
        ),
        true,
        |c| {
            let bpm = c[2].parse::<i64>().map_err(|_| BPM)?;
            if spec.min != 0 || !(30..=300).contains(&bpm) {
                return Err(BPM.into());
            }
            let (min, max) = match c.get(1).map(|m| m.as_str()).unwrap_or("") {
                "около" | "around" | "about" => ((bpm - 5).max(30), (bpm + 5).min(300)),
                "under" | "below" if bpm == 30 => return Err(RANGE.into()),
                "above" | "over" if bpm == 300 => return Err(RANGE.into()),
                "under" | "below" => (0, bpm - 1),
                "above" | "over" => (bpm + 1, 0),
                "до" | "up to" | "at most" => (0, bpm),
                "от" | "at least" | "from" => (bpm, 0),
                _ => (bpm, bpm),
            };
            spec.min = min;
            spec.max = max;
            space()
        },
    )?;
    if matches(rx!(r"(?:^|\s)(?:bpm|ударов)(?=\s|$)"), &s)? {
        return Err(RANGE.into());
    }
    Ok(s)
}
fn genres_in(s: &str, spec: &mut Spec) -> Result<String> {
    let pattern = rx!(&format!(
        r"(?:^|\s)(?:(без|no|without|excluding|except|or|and|и|или)\s+)?({})(?=\s|$)",
        TAGS.iter()
            .map(|(_, pattern)| *pattern)
            .collect::<Vec<_>>()
            .join("|")
    ));
    let mut previous = None;
    sub(s, pattern, false, |c| {
        let m = c.get(0).ok_or(BAD)?;
        let prefix = c.get(1).map(|m| m.as_str()).unwrap_or("");
        let negative = matches!(prefix, "без" | "no" | "without" | "excluding" | "except")
            || (previous == Some(m.start()) && matches!(prefix, "and" | "or" | "и" | "или"));
        previous = negative.then_some(m.end());
        let label = STYLES
            .iter()
            .find(|(_, re)| re.is_match(&c[2]))
            .map(|(label, _)| *label)
            .ok_or(BAD)?;
        let (target, opposite) = if negative {
            (&mut spec.exclude, &spec.include)
        } else {
            (&mut spec.include, &spec.exclude)
        };
        if opposite.contains(&label) {
            return Err("Один и тот же жанр включён и исключён. Уточните запрос.".into());
        }
        if !target.contains(&label) {
            target.push(label);
        }
        space()
    })
}

pub(super) fn parse(input: &Value, settings: &Value, now: i64) -> Result<Spec> {
    let value = clean(&input["query"]).to_lowercase().replace('ё', "е");
    if !within(&value, 180) {
        return Err("Сократите запрос до 180 символов.".into());
    }
    let mut spec = Spec {
        scene: scene(text(&input["scene"])).0,
        minutes: numeric(&input["minutes"]).unwrap_or(f64::NAN),
        liked: truth(&input["liked"]),
        days: num(&settings["noRepeat"]),
        ..Spec::default()
    };
    let s = sub(&value, rx!(r#"[«“"]([^»”"]+)[»”"]"#), false, |c| {
        spec.terms.push(normalize(&c[1]));
        space()
    })?;
    let s = timing(&s, &mut spec, now)?;
    let s = normalize(&tempo_range(&s, &mut spec)?);
    let repeat = rx!(&format!(
        r"(?:^|\s)(?:без (?:повторов|недавних)|(?:no|without) (?:repeats?|repeating (?:tracks|songs)|recent(?: tracks| songs| plays)?))(?:(?: (?:за|for|in|from|within|over))?(?: the)?(?: last| past| previous)?(?: (\d+|a|{}))? (сутки|день|дня|дней|неделю|месяц|days?|weeks?|months?))?(?=\s|$)",
        WORDS.replace(' ', "|")
    ));
    let s = sub(&s, repeat, false, |c| {
        let count = match c.get(1).map(|m| m.as_str()) {
            None | Some("a") => 1,
            Some(s) => word(s).or_else(|| s.parse().ok()).ok_or(DAYS)?,
        };
        let term = c.get(2).map(|m| m.as_str()).unwrap_or("");
        let days = count.saturating_mul(if term == "месяц" || term.starts_with("month") {
            30
        } else if term == "неделю" || term.starts_with("week") {
            7
        } else {
            1
        });
        if !(1..=365).contains(&days) {
            return Err(DAYS.into());
        }
        spec.days = spec.days.max(days as f64);
        space()
    })?;
    if truth(&settings["privateMode"]) {
        spec.days = 0.;
    }
    let s = sub(
        &s,
        rx!(
            r"(?:^|\s)(?:без (?:слов|вокала)|(?:no|without) (?:vocals?|lyrics|words)(?: (?:or|and) (?:vocals?|lyrics|words))?)(?=\s|$)"
        ),
        false,
        |_| Ok(" инструментал".into()),
    )?;
    let s = sub(
        &s,
        rx!(r"(?:^|\s)(?:любим\p{L}*|понравивш\p{L}*|liked|favou?rites?)(?=\s|$)"),
        false,
        |_| {
            spec.liked = true;
            space()
        },
    )?;
    let mut s = sub(
        &s,
        rx!(r"(?:^|\s)(?:для меня|for me|personal)(?=\s|$)"),
        true,
        |_| {
            spec.scene = "personal";
            space()
        },
    )?;
    for (name, pattern) in SCENES.iter() {
        if matches(pattern, &s)? {
            spec.scene = name;
            s = sub(&s, pattern, true, |_| space())?;
            break;
        }
    }
    let s = sub(
        &s,
        rx!(
            r"(?:^|\s)(?:спокойн\p{L}*|медленн\p{L}*|расслаб\p{L}*|calm|slow|relax(?:ing)?|chill|quiet)(?=\s|$)"
        ),
        false,
        |_| {
            if spec.scene == "personal" {
                spec.scene = "evening";
            }
            space()
        },
    )?;
    let s = sub(
        &s,
        rx!(r"(?:^|\s)(?:бодр\p{L}*|энергич\p{L}*|быстр\p{L}*|energetic|upbeat|fast)(?=\s|$)"),
        false,
        |_| {
            if spec.scene == "personal" {
                spec.scene = "train";
            }
            space()
        },
    )?;
    let s = genres_in(&normalize(&s), &mut spec)?;
    spec.terms.extend(
        s.split_whitespace()
            .filter(|term| !FILLER.split_whitespace().any(|f| f == *term))
            .map(str::to_owned),
    );
    Ok(spec)
}
