//! Two deliberately different matchers. Quick suggestions permit one typo.
//! Submitted searches retain punctuation, so "C++" and "AC/DC" remain exact.
use super::*;
use unicode_normalization::UnicodeNormalization;

pub(super) fn other_layout(input: &str) -> Option<String> {
    const LATIN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.";
    const RUSSIAN: &str = "йцукенгшщзхъфывапролджэячсмитьбю";
    if !(3..=120).contains(&input.encode_utf16().count()) {
        return None;
    }
    let s = input.to_lowercase();
    let latin = s.chars().any(|ch| ch.is_ascii_alphabetic());
    let russian = s.chars().any(|ch| matches!(ch, 'а'..='я' | 'ё'));
    if latin == russian {
        return None;
    }
    let (a, b) = if latin {
        (LATIN, RUSSIAN)
    } else {
        (RUSSIAN, LATIN)
    };
    Some(
        s.chars()
            .map(|ch| {
                a.chars()
                    .position(|v| ch == v)
                    .and_then(|i| b.chars().nth(i))
                    .unwrap_or(ch)
            })
            .collect(),
    )
}

fn fold(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut gap = false;
    for ch in input.nfkc().flat_map(char::to_lowercase) {
        if ch.is_alphanumeric() {
            if gap {
                out.push(' ');
                gap = false
            }
            out.push(if ch == 'ё' { 'е' } else { ch });
        } else if !out.is_empty() {
            gap = true
        }
    }
    out
}
fn normal(input: &str) -> String {
    input
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace('ё', "е")
}

fn latin(s: &str) -> String {
    const TABLE: [&str; 32] = [
        "a", "b", "v", "g", "d", "e", "zh", "z", "i", "y", "k", "l", "m", "n", "o", "p", "r", "s",
        "t", "u", "f", "kh", "ts", "ch", "sh", "shch", "", "y", "", "e", "yu", "ya",
    ];
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if ('а'..='я').contains(&c) {
            out.push_str(TABLE[c as usize - 'а' as usize]);
        } else {
            out.push(c);
        }
    }
    out
}

fn one_typo(word: &str, candidate: &str) -> bool {
    let n = word.encode_utf16().count();
    let m = candidate.encode_utf16().count();
    if !(4..=48).contains(&n) || m < 3 || m.abs_diff(n) > 1 || word == candidate {
        return false;
    }
    let a: Vec<_> = word.encode_utf16().collect();
    let b: Vec<_> = candidate.encode_utf16().collect();
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if n > m {
        return a[same + 1..] == b[same..];
    }
    if m > n {
        return a[same..] == b[same + 1..];
    }
    a[same + 1..] == b[same + 1..]
        || (same + 1 < n
            && a[same] == b[same + 1]
            && a[same + 1] == b[same]
            && a[same + 2..] == b[same + 2..])
}

fn typo_possible(all: &str, word: &str) -> bool {
    let n = word.chars().count();
    let first = word.chars().take(2).collect::<String>();
    let last = word.chars().skip(n.saturating_sub(2)).collect::<String>();
    all.contains(&first)
        || all.contains(&last)
        || (n == 4 && all.contains(&word.chars().step_by(2).collect::<String>()))
}

#[derive(Default)]
pub(super) struct Terms {
    terms: Vec<Term>,
}
struct Term {
    value: String,
    parts: Vec<String>,
    cost: usize,
}
impl Term {
    fn new(value: String, cost: usize) -> Self {
        let parts = value
            .split_whitespace()
            .take(16)
            .map(str::to_owned)
            .collect();
        Self { value, parts, cost }
    }
}
const NO_MATCH: usize = usize::MAX;
impl Terms {
    pub(super) fn new(input: &str) -> Self {
        let value = fold(&input.trim().chars().take(160).collect::<String>());
        let translated = latin(&value);
        let mut terms = Vec::new();
        if !value.is_empty() {
            terms.push(Term::new(value.clone(), 0));
        }
        if !translated.is_empty() {
            terms.push(Term::new(translated, 120));
        }
        if let Some(layout) = other_layout(input.trim()) {
            let layout = fold(&layout);
            if !layout.is_empty() && layout != value {
                terms.push(Term::new(layout, 240));
            }
        }
        Self { terms }
    }
    pub(super) fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub(super) fn score(
        &self,
        title: &str,
        artist: &str,
        album: &str,
        ceiling: usize,
    ) -> Option<usize> {
        if self.terms.is_empty() || ceiling == 0 {
            return None;
        }
        let (title, artist, album) = (fold(title), fold(artist), fold(album));
        let all = format!("{title} {artist} {album}");
        let all = all.trim();
        let mut best = ceiling;
        for term in &self.terms {
            if term.cost >= best {
                continue;
            }
            let fuzzy = best > term.cost + 400 && term.cost < 240;
            let scored = if term.cost == 120 {
                if self.terms[0].value == term.value
                    && !all.chars().any(|ch| ('а'..='я').contains(&ch))
                {
                    continue;
                }
                quick_score(
                    &latin(&title),
                    &latin(&artist),
                    &latin(&album),
                    &latin(all),
                    term,
                    fuzzy,
                )
            } else {
                quick_score(&title, &artist, &album, all, term, fuzzy)
            };
            if let Some(v) = scored {
                best = best.min(v + term.cost);
            }
        }
        (best < ceiling).then_some(best)
    }
    pub(super) fn track(&self, row: &Value, ceiling: usize) -> Option<usize> {
        self.score(
            string(&row["title"]),
            string(&row["artist"]),
            string(&row["album"]),
            ceiling,
        )
    }
}
fn quick_score(
    title: &str,
    artist: &str,
    album: &str,
    all: &str,
    term: &Term,
    fuzzy: bool,
) -> Option<usize> {
    let s = term.value.as_str();
    if title == s {
        return Some(0);
    }
    if artist == s {
        return Some(4);
    }
    if album == s {
        return Some(7);
    }
    if title.starts_with(s) {
        return Some(10);
    }
    if artist.starts_with(s) {
        return Some(12);
    }
    if let Some(at) = all.find(s) {
        return Some(14 + all[..at].encode_utf16().take(24).count());
    }
    let (mut first, mut last) = (usize::MAX, 0);
    let mut missing = None;
    for word in &term.parts {
        if let Some(at) = all.find(word) {
            first = first.min(at);
            last = last.max(at);
        } else if !fuzzy
            || missing.is_some()
            || !(4..=48).contains(&word.encode_utf16().count())
            || word.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        } else {
            missing = Some(word);
        }
    }
    if let Some(word) = missing {
        return (typo_possible(all, word) && all.split(' ').any(|part| one_typo(word, part)))
            .then_some(400);
    }
    (first <= last).then(|| 42 + all[first..last].encode_utf16().take(42).count())
}

#[derive(Default)]
pub(super) struct Top {
    pub(super) hits: Vec<(usize, usize)>,
}
impl Top {
    pub(super) fn collect(&mut self, terms: &Terms, index: usize, row: &Value, limit: usize) {
        let ceiling = if self.hits.len() >= limit {
            self.hits.last().map_or(0, |t| t.0)
        } else {
            NO_MATCH
        };
        if let Some(score) = terms.track(row, ceiling) {
            let insert = self.hits.partition_point(|(s, _)| *s <= score);
            self.hits.insert(insert, (score, index));
            self.hits.truncate(limit);
        }
    }
}

pub(super) struct Exact {
    text: String,
    latin: Option<String>,
    layout: Option<String>,
    ranked: bool,
}
impl Exact {
    pub(super) fn new(query: &str) -> Self {
        let full: String = query.nfkc().collect();
        let text = normal(&full);
        let trigram = |s: &str| s.split_whitespace().any(|part| part.chars().count() >= 3);
        let ranked = full.encode_utf16().count() <= 256
            && text.split_whitespace().count() <= 32
            && trigram(&text);
        let layout = other_layout(&full)
            .map(|s| normal(&s))
            .filter(|s| s != &text && trigram(s));
        let latin = Some(latin(&text)).filter(|s| trigram(s));
        Self {
            text,
            latin,
            layout,
            ranked,
        }
    }
    pub(super) fn sqlite_request(&self, id: u64) -> Option<Value> {
        if !self.ranked || self.text.len() > 1024 {
            return None;
        }
        let mut request = json!({"text":self.text,"ranked":true,"spelling":true,"requestId":id});
        if let Some(layout) = &self.layout {
            request["layout"] = json!(layout);
        }
        Some(request)
    }

    pub(super) fn rank(&self, row: &Value) -> Option<usize> {
        if self.text.is_empty() {
            return None;
        }
        let words = ["title", "album", "artist", "albumArtist", "year"]
            .iter()
            .filter_map(|field| {
                let v = &row[*field];
                if v.is_string() || v.is_number() {
                    Some(crate::key(v))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let words = normal(&words);
        if !self.ranked {
            return self
                .text
                .split_whitespace()
                .all(|part| words.contains(part))
                .then_some(0);
        }
        let title = normal(string(&row["title"]));
        let artist = normal(string(&row["artist"]));
        if let Some(score) = exact_score(&words, &title, &artist, &self.text) {
            return Some(score);
        }
        if let Some(translated) = &self.latin
            && (translated != &self.text || words.chars().any(|ch| ('а'..='я').contains(&ch)))
            && let Some(score) =
                exact_score(&latin(&words), &latin(&title), &latin(&artist), translated)
        {
            return Some(128 + score);
        }
        let layout = self.layout.as_deref()?;
        exact_score(&words, &title, &artist, layout).map(|s| 256 + s)
    }
}
fn exact_score(words: &str, title: &str, artist: &str, s: &str) -> Option<usize> {
    if title == s {
        return Some(0);
    }
    if artist == s {
        return Some(1);
    }
    if title.starts_with(s) {
        return Some(2);
    }
    if artist.starts_with(s) {
        return Some(3);
    }
    if title.contains(s) {
        return Some(4);
    }
    if words.contains(s) {
        return Some(5);
    }
    let (mut first, mut last) = (usize::MAX, 0);
    for term in s.split_whitespace() {
        let at = words.find(term)?;
        first = first.min(at);
        last = last.max(at);
    }
    (first <= last).then(|| 6 + words[first..last].chars().take(100).count())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_search_preserves_punctuation_while_preview_handles_typos() {
        let original = json!({"title":"Кино"});
        assert_eq!(Terms::new("книо").track(&original, NO_MATCH), Some(400));
        assert_eq!(Terms::new("кинно").track(&original, NO_MATCH), Some(400));
        assert_eq!(Terms::new("kino").track(&original, NO_MATCH), Some(120));
        assert_eq!(Terms::new("rbyj").track(&original, NO_MATCH), Some(240));
        assert_eq!(Exact::new("книо").rank(&original), None);
        assert!(
            Exact::new("C++")
                .rank(&json!({"title":"C Guide"}))
                .is_none()
        );
        assert_eq!(
            Exact::new("C++").rank(&json!({"title":"C++ Guide"})),
            Some(2)
        );
        assert_eq!(Exact::new("AC/DC").rank(&json!({"title":"AC DC"})), None);
        assert!(Exact::new("я").sqlite_request(3).is_none());
        assert!(Exact::new("track").sqlite_request(3).is_some());
        assert!(other_layout("mix трек").is_none());
        assert!(other_layout("mix ё").is_none());
        assert_eq!(other_layout("руддщ").as_deref(), Some("hello"));
    }
    #[test]
    fn ranking_agrees_with_legacy_local_catalog() {
        let tracks = json!([{"title":"42","album":"Кино"},{"title":"Кинотеатр"},{"title":"Кино"},{"title":"Группа","artist":"Кино"},{"title":"Про кино"},{"title":"Фильм","artist":"Киностудия"}]);
        for q in ["кино", "kino", "rbyj"] {
            let matcher = Exact::new(q);
            let mut rows: Vec<_> = crate::rows(&tracks)
                .iter()
                .enumerate()
                .map(|(i, t)| (matcher.rank(t).unwrap(), i))
                .collect();
            rows.sort_unstable();
            assert_eq!(
                rows.iter().map(|(_, i)| *i).collect::<Vec<_>>(),
                [2, 3, 1, 5, 4, 0]
            );
        }
    }
}
