//! Enhanced LRC in media seconds. Positive LRC offsets advance the text,
//! positive personal offsets delay it. Word times follow the same correction.
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub(super) const MAX_BYTES: usize = 1024 * 1024;
const MAX_ROWS: usize = 8192;
const MAX_WORDS: usize = 32768;
const MAX_SECONDS: f64 = 604800.;

macro_rules! pattern {
    ($name:ident,$s:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($s).expect("fixed LRC grammar"));
    };
}
pattern!(
    TIME,
    r"^(?:([0-9]{1,3}):)?([0-9]{1,5}):([0-5]?[0-9](?:[.,][0-9]{1,6})?)$"
);
pattern!(LINE, r"^\[([0-9]{1,5}:[0-5]?[0-9](?:[.,][0-9]{1,6})?)\]");
pattern!(WORD, r"<([0-9]{1,5}:[0-5]?[0-9](?:[.,][0-9]{1,6})?)>");
pattern!(
    SECTION,
    r"(?i)^\[(?:intro|verse|pre[- ]?chorus|chorus|hook|bridge|break(?:down)?|instrumental|interlude|refrain|outro|solo|drop|part|вступление|интро|куплет|предприпев|припев|бридж|проигрыш|переход|постприпев|соло|финал|аутро|часть)(?:[\s:.,#–—-][^\]]*)?\]$"
);
pattern!(
    META,
    r"(?i)^\[(?:ti|ar|al|au|by|re|ve|la|length|language|tool|id):[^\]]*\]$"
);
pattern!(OFFSET, r"(?i)^\[offset:\s*([+-]?[0-9]{1,8})\s*\]$");
pattern!(LENGTH, r"(?i)^\[length:([^\]]+)\]$");
pattern!(BROKEN, r"(?i)^\[(?:[0-9]+:|offset:)");
pattern!(BAD_WORD, r"<[0-9]+:");
pattern!(
    CUE_TAG,
    r"(?i)</?(?:c(?:\.[^ >]+)?|i|u|b|font|v|lang|ruby|rt)(?:\s+[^>]*)?>"
);
pattern!(
    CHAPTER,
    r"^(?:[-•*]\s*)?\[?([0-9]{1,5}:[0-9]{1,2}(?::[0-9]{2})?(?:[.,][0-9]{1,3})?)\]?(?:\s+[-–—:·]?\s*|[-–—:·]\s*)(.+)$"
);

pub(super) fn word_marks() -> &'static Regex {
    &WORD
}
/// User-selected SRT and WebVTT cues become ordinary local timing. Styling
/// and layout directives never reach the renderer. Preserve explicit ends
/// in gaps so the previous caption is not held over silence.
pub(super) fn import_text(input: &str) -> Result<String, Problem> {
    if input.len() > MAX_BYTES {
        return Err(Problem::Size);
    }
    if input
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(Problem::Invalid);
    }
    let content = input
        .strip_prefix('\u{feff}')
        .unwrap_or(input)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let has_header = content.trim_start().starts_with("WEBVTT");
    let cue = |line: &str| -> Option<(f64, f64)> {
        let (a, b) = line.trim().split_once("-->")?;
        let from = parse_time(a.trim())?;
        let end = parse_time(b.split_whitespace().next()?)?;
        (end > from).then_some((from, end))
    };
    if !has_header
        && !content
            .trim_start()
            .lines()
            .take(2)
            .any(|l| cue(l).is_some())
    {
        return Ok(content);
    }
    let mut cues = Vec::new();
    let mut lines = content.lines().peekable();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("WEBVTT")
            || line.starts_with("NOTE")
            || matches!(line, "STYLE" | "REGION")
        {
            while lines.next_if(|l| !l.trim().is_empty()).is_some() {}
            continue;
        }
        let pair = if line.contains("-->") {
            cue(line)
        } else {
            lines.next().and_then(cue)
        };
        let Some((from, to)) = pair else {
            return Err(Problem::Invalid);
        };
        let mut words = Vec::new();
        while let Some(s) = lines.next_if(|l| !l.trim().is_empty()) {
            let plain = CUE_TAG
                .replace_all(s.trim(), "")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&nbsp;", " ")
                .replace("&amp;", "&");
            if !plain.is_empty() {
                words.push(plain);
            }
        }
        if !words.is_empty() {
            cues.push((from, to, words.join(" / ")));
        }
        if cues.len() > MAX_ROWS {
            return Err(Problem::Size);
        }
    }
    if cues.is_empty() {
        return Err(Problem::Invalid);
    }
    let mut out = Vec::new();
    for (i, (from, end, text)) in cues.iter().enumerate() {
        out.push(format!("[{}]{text}", timestamp(*from)));
        if cues.get(i + 1).is_none_or(|next| next.0 > *end) {
            out.push(format!("[{}]", timestamp(*end)));
        }
    }
    let result = out.join("\n");
    if result.len() > MAX_BYTES || out.len() > MAX_ROWS {
        return Err(Problem::Size);
    }
    Ok(result)
}
pub(super) fn round(s: f64) -> f64 {
    (s * 1000. + 0.5).floor() / 1000.
}
pub(super) fn parse_time(s: &str) -> Option<f64> {
    let c = TIME.captures(s.trim())?;
    let hours = c
        .get(1)
        .map(|t| t.as_str())
        .unwrap_or("0")
        .parse::<u32>()
        .ok()?;
    let mins = c[2].parse::<u32>().ok()?;
    if c.get(1).is_some() && mins >= 60 {
        return None;
    }
    let value = f64::from(hours * 3600 + mins * 60) + c[3].replace(',', ".").parse::<f64>().ok()?;
    (value <= MAX_SECONDS).then(|| round(value))
}
pub(super) fn timestamp(seconds: f64) -> String {
    let ms = if seconds.is_finite() {
        (seconds.max(0.) * 1000.).round() as u64
    } else {
        0
    };
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}
fn prefixes(mut s: &str) -> (&str, Vec<f64>) {
    let mut times = Vec::new();
    while times.len() <= 64 {
        let Some(c) = LINE.captures(s) else { break };
        let Some(t) = parse_time(&c[1]) else { break };
        times.push(t);
        s = s[c[0].len()..].trim_start();
    }
    (s, times)
}
pub(super) fn editable(s: &str) -> Option<(&str, Vec<f64>)> {
    let s = s.trim();
    if s.is_empty() || META.is_match(s) || OFFSET.is_match(s) {
        return None;
    }
    let (body, times) = prefixes(s);
    (!body.is_empty() && !SECTION.is_match(body)).then_some((body, times))
}
#[derive(Clone, Debug)]
pub(super) struct Word {
    pub time: f64,
    pub text: String,
}
#[derive(Default, Clone, Debug)]
pub(super) struct Line {
    pub line: usize,
    pub text: String,
    pub section: bool,
    pub time: Option<f64>,
    pub jump: Option<f64>,
    pub words: Vec<Word>,
    order: f64,
}
impl Line {
    pub fn plain(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Problem {
    Size,
    Early,
    Late,
    Invalid,
    Order,
    WordOrder,
    Overlap,
}
impl Problem {
    pub fn label(self) -> &'static str {
        match self {
            Self::Size => super::say(
                "Слишком большой текст. Пределы · 1 МиБ, 8 192 строки, 32 768 меток слов.",
                "Lyrics too large. Limits are 1 MiB, 8,192 lines, 32,768 word marks.",
            ),
            Self::Early => super::say("Метка раньше начала записи", "Timestamp before start"),
            Self::Late => super::say("Метка за концом записи", "Timestamp beyond track duration"),
            Self::Invalid => super::say("Неверная временная метка", "Invalid timestamp"),
            Self::Order => super::say(
                "Строки идут в обратном порядке",
                "Lines are out of sequence",
            ),
            Self::WordOrder => super::say(
                "Нарушена последовательность слов",
                "Words are out of sequence",
            ),
            Self::Overlap => super::say(
                "Слово попадает на следующую строку",
                "Word overlaps the next line",
            ),
        }
    }
}
#[derive(Default, Debug)]
pub(super) struct Document {
    pub rows: Vec<Line>,
    pub timed: Vec<usize>,
    pub sections: Vec<usize>,
    pub issues: Vec<(usize, Problem)>,
    pub offset: i64,
    pub words: usize,
    pub length: f64,
}
#[derive(Debug)]
pub(super) struct Moment {
    pub row: Option<usize>,
    pub word: Option<usize>,
    pub count: u64,
    pub update: f64,
}
fn word_parts(s: &str) -> Vec<(Option<f64>, &str)> {
    let mut parts = Vec::new();
    let mut time = None;
    let mut start = 0;
    for c in WORD.captures_iter(s) {
        let Some(next) = parse_time(&c[1]) else {
            continue;
        };
        let Some(marker) = c.get(0) else { continue };
        let part = &s[start..marker.start()];
        if !part.is_empty() || time.is_some() {
            parts.push((time, part));
        }
        start = marker.end();
        time = Some(next);
    }
    if time.is_some() {
        parts.push((time, &s[start..]));
    }
    parts
}
impl Document {
    pub fn limited(&self) -> bool {
        self.issues
            .first()
            .is_some_and(|(_, p)| *p == Problem::Size)
    }
    pub(super) fn limit() -> Self {
        Self {
            issues: vec![(1, Problem::Size)],
            ..Self::default()
        }
    }
    fn issue(&mut self, line: usize, kind: Problem) {
        if self.issues.len() < 50 {
            self.issues.push((line, kind));
        }
    }
    pub fn parse(text: &str, duration: f64, shift: i64, scale: f64) -> Self {
        if text.is_empty() {
            return Self::default();
        }
        if text.len() > MAX_BYTES {
            return Self::limit();
        }
        let s = text
            .strip_prefix('\u{feff}')
            .unwrap_or(text)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let mut d = Self::default();
        for (i, s) in s.split('\n').enumerate() {
            if i >= MAX_ROWS || s.encode_utf16().count() > 65536 {
                return Self::limit();
            }
            let s = s.trim();
            if let Some(c) = OFFSET.captures(s) {
                d.offset = c[1].parse().unwrap_or_default();
            }
            if let Some(c) = LENGTH.captures(s) {
                d.length = parse_time(&c[1]).unwrap_or_default();
            }
        }
        let scale = if scale.is_finite() && scale > 0. {
            scale
        } else {
            1.
        };
        let offset = d.offset as f64 / 1000.;
        let adjust = |d: &mut Self, value: f64, line: usize| {
            let time = round((value - offset) * scale + shift as f64 / 1000.);
            if time < 0. {
                d.issue(line, Problem::Early);
            }
            if time > MAX_SECONDS || duration > 0. && time > duration + 0.001 {
                d.issue(line, Problem::Late);
            }
            time.max(0.)
        };
        let mut expanded = 0;
        let mut previous = -1.;
        for (i, raw) in s.split('\n').enumerate() {
            if d.rows.len() >= MAX_ROWS {
                return Self::limit();
            }
            let line = i + 1;
            let value = raw.trim();
            if META.is_match(value) || OFFSET.is_match(value) {
                continue;
            }
            let (body, times) = prefixes(value);
            if times.len() > 64 {
                return Self::limit();
            }
            if BROKEN.is_match(body) {
                d.issue(line, Problem::Invalid);
            }
            let section = SECTION.is_match(body);
            if times.is_empty() {
                if !value.is_empty() {
                    d.rows.push(Line {
                        line,
                        text: raw.into(),
                        section,
                        ..Line::default()
                    });
                }
                continue;
            }
            let parts = word_parts(body);
            let text = if parts.is_empty() {
                body.to_owned()
            } else {
                parts.iter().map(|(_, text)| *text).collect::<String>()
            };
            if BAD_WORD.is_match(&text) {
                d.issue(line, Problem::Invalid);
            }
            let first = times[0];
            if first < previous {
                d.issue(line, Problem::Order);
            }
            previous = first;
            expanded += times.len() * body.encode_utf16().count();
            d.words += times.len() * parts.len();
            if expanded > 2 * MAX_BYTES
                || d.rows.len() + times.len() > MAX_ROWS
                || d.words > MAX_WORDS
            {
                return Self::limit();
            }
            for t in times {
                let time = Some(adjust(&mut d, t, line));
                let mut last = t;
                let mut words = Vec::with_capacity(parts.len());
                for &(part, word) in &parts {
                    let start = part.map_or(t, |p| p + t - first);
                    if start + 0.0001 < last {
                        d.issue(line, Problem::WordOrder);
                    }
                    last = start;
                    words.push(Word {
                        time: adjust(&mut d, start, line),
                        text: word.into(),
                    });
                }
                d.rows.push(Line {
                    line,
                    time,
                    text: text.clone(),
                    section,
                    words,
                    ..Line::default()
                });
            }
        }
        let mut anchor = -1.;
        for row in &mut d.rows {
            if let Some(at) = row.time {
                anchor = at;
            }
            row.order = anchor;
        }
        let mut next = None;
        for row in d.rows.iter_mut().rev() {
            if row.section {
                row.jump = row.time.or(next);
                if let Some(t) = row.jump {
                    row.order = t;
                }
            } else if row.time.is_some() {
                next = row.time;
            }
        }
        d.rows.sort_by(|a, b| a.order.total_cmp(&b.order));
        for i in 0..d.rows.len() {
            let row = &d.rows[i];
            if row.section {
                d.sections.push(i);
            } else if let Some(time) = row.time {
                if let Some(&j) = d.timed.last()
                    && d.rows[j].words.last().is_some_and(|w| w.time > time)
                {
                    d.issue(d.rows[j].line, Problem::Overlap);
                }
                d.timed.push(i);
            }
        }
        d
    }
    pub fn moment(&self, position: f64) -> Moment {
        let at = if position.is_finite() {
            position.max(0.)
        } else {
            0.
        };
        let split = self
            .timed
            .partition_point(|&i| self.rows[i].time.is_some_and(|v| v <= at));
        let current = split
            .checked_sub(1)
            .and_then(|i| self.timed.get(i))
            .copied();
        let row = current.map(|i| &self.rows[i]);
        let next = self
            .timed
            .get(split)
            .and_then(|&i| self.rows[i].time)
            .unwrap_or(f64::INFINITY);
        let cursor = row.map_or(0, |t| t.words.partition_point(|p| p.time <= at));
        let word = cursor.checked_sub(1);
        let gap = row.map_or(0., |t| {
            t.words
                .last()
                .filter(|w| w.text.is_empty())
                .map_or(t.time.unwrap_or(0.) + 4., |w| w.time)
        });
        let countdown = next.is_finite() && next - gap >= 3.;
        let count = if countdown && at >= gap {
            (next - at).ceil() as u64
        } else {
            0
        };
        let boundary = if count > 0 {
            next - count as f64 + 1.
        } else if countdown && at < gap {
            gap
        } else {
            f64::INFINITY
        };
        let next_word = row
            .and_then(|t| t.words.get(cursor))
            .map_or(f64::INFINITY, |t| t.time);
        Moment {
            row: current,
            word,
            count,
            update: next.min(next_word).min(boundary),
        }
    }
    pub fn serialize(&self, enhanced: bool) -> String {
        self.rows
            .iter()
            .map(|r| {
                let Some(t) = r.time else {
                    return r.text.clone();
                };
                let mut out = format!("[{}]", timestamp(t));
                if enhanced && !r.words.is_empty() {
                    for w in &r.words {
                        out.push_str(&format!("<{}>{}", timestamp(w.time), w.text));
                    }
                } else {
                    out.push_str(&r.text);
                }
                out
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
#[derive(Debug, Clone)]
pub(super) struct Chapter {
    pub time: f64,
    pub title: String,
}
pub(super) fn chapters(text: &str, duration: f64) -> Vec<Chapter> {
    let mut seen = std::collections::HashSet::new();
    let mut list = Vec::new();
    for line in text.chars().take(65536).collect::<String>().lines() {
        let Some(pair) = CHAPTER.captures(line.trim()) else {
            continue;
        };
        let Some(time) = parse_time(&pair[1]) else {
            continue;
        };
        let title = pair[2].trim().chars().take(180).collect::<String>();
        if title.is_empty()
            || duration > 0. && time >= duration
            || !seen.insert((time * 1000.).round() as u64)
        {
            continue;
        }
        list.push(Chapter { time, title });
        if list.len() >= 512 {
            break;
        }
    }
    list.sort_by(|a, b| a.time.total_cmp(&b.time));
    list
}
pub(super) fn track_chapters(track: &Value, custom: &Value, duration: f64) -> Vec<Chapter> {
    if let Some(value) = custom.as_str() {
        return chapters(value, duration);
    }
    let mut lines = Vec::new();
    if let Some(items) = track["chapters"].as_array() {
        for item in items.iter().take(8192) {
            if let Some(time) = ["time", "startTime", "start"]
                .iter()
                .find_map(|k| item[*k].as_f64())
                .filter(|n| *n >= 0.)
            {
                lines.push(format!(
                    "{} {}",
                    timestamp(time),
                    item["title"].as_str().unwrap_or_default()
                ));
            }
        }
    } else if let Some(value) = track["chapters"].as_str() {
        lines.push(value.into());
    }
    for v in [
        &track["description"],
        &track["comment"],
        &track["tags"]["chapters"],
    ] {
        if let Some(text) = v.as_str() {
            lines.push(text.chars().take(65536).collect());
        }
    }
    chapters(&lines.join("\n"), duration)
}
