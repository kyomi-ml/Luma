//! Editing preserves repeated timestamps, spacing, metadata and blank lines.
//! Only personal and embedded text may be passed to this module by the UI.
use super::timing::{MAX_BYTES, editable, parse_time, timestamp, word_marks};
use regex::Regex;
use std::collections::VecDeque;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Cursor {
    pub line: usize,
    pub word: usize,
}
#[derive(Clone, Default)]
pub(super) struct Revision {
    pub text: String,
    pub cursor: Cursor,
}
pub(super) struct Target {
    pub line: usize,
    pub word: usize,
    pub label: String,
    starts: Vec<f64>,
    body: String,
    words: Vec<(usize, usize)>,
}
pub(super) fn target(text: &str, cursor: Cursor, by_word: bool) -> Option<Target> {
    static WORDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\S+").expect("fixed word grammar"));
    for (line, raw) in text.split('\n').enumerate().skip(cursor.line) {
        let Some((body, starts)) = editable(raw) else {
            continue;
        };
        let word = if line == cursor.line { cursor.word } else { 0 };
        let words = WORDS
            .find_iter(body)
            .filter(|w| !word_marks().replace_all(w.as_str(), "").is_empty())
            .map(|w| (w.start(), w.end()))
            .collect::<Vec<_>>();
        if words.is_empty() || by_word && word >= words.len() {
            continue;
        }
        let caption = if by_word {
            &body[words[word].0..words[word].1]
        } else {
            body
        };
        return Some(Target {
            line,
            word,
            label: word_marks().replace_all(caption, "").into_owned(),
            starts,
            body: body.to_owned(),
            words,
        });
    }
    None
}
pub(super) fn stamp(
    text: &str,
    target: &Target,
    by_word: bool,
    elapsed: f64,
    offset: i64,
) -> Option<Revision> {
    if !elapsed.is_finite() {
        return None;
    }
    let mut lines = text.split('\n').collect::<Vec<_>>();
    let at = (elapsed + offset as f64 / 1000.).max(0.);
    let mut times = target.starts.clone();
    let mut cursor = Cursor {
        line: target.line + 1,
        word: 0,
    };
    let mut content = target.body.clone();
    if by_word {
        let &(a, b) = target.words.get(target.word)?;
        let word = &content[a..b];
        let replace = word_marks()
            .find(word)
            .filter(|m| m.start() == 0)
            .map(|m| m.len())
            .unwrap_or_default();
        content.replace_range(a..a + replace, &format!("<{}>", timestamp(at)));
        if target.word == 0 || times.is_empty() {
            if times.is_empty() {
                times.push(at);
            } else {
                times[0] = at;
            }
        }
        if target.word + 1 < target.words.len() {
            cursor = Cursor {
                line: target.line,
                word: target.word + 1,
            };
        }
    } else {
        if let Some(first) = times.first() {
            let delta = at - *first;
            content = word_marks()
                .replace_all(&content, |m: &regex::Captures<'_>| {
                    parse_time(&m[1])
                        .map(|v| format!("<{}>", timestamp(v + delta)))
                        .unwrap_or_else(|| m[0].to_owned())
                })
                .into_owned();
            times[0] = at;
        } else {
            times.push(at);
        }
    }
    let mut value = times
        .iter()
        .map(|t| format!("[{}]", timestamp(*t)))
        .collect::<String>();
    value.push_str(&content);
    *lines.get_mut(target.line)? = &value;
    Some(Revision {
        text: lines.join("\n"),
        cursor,
    })
}
#[derive(Default)]
pub(super) struct History {
    pub current: Revision,
    past: VecDeque<Revision>,
    future: VecDeque<Revision>,
}
fn append(rows: &mut VecDeque<Revision>, revision: Revision) {
    let mut length = revision.text.len();
    let keep = rows
        .iter()
        .rev()
        .take(49)
        .take_while(|r| {
            length += r.text.len();
            length <= 2_000_000
        })
        .count();
    rows.drain(..rows.len() - keep);
    rows.push_back(revision);
}
impl History {
    pub fn from(text: String) -> Self {
        Self {
            current: Revision {
                text,
                cursor: Cursor::default(),
            },
            ..Self::default()
        }
    }
    pub fn undoable(&self) -> bool {
        !self.past.is_empty()
    }
    pub fn redoable(&self) -> bool {
        !self.future.is_empty()
    }
    pub fn change(&mut self, revision: Revision) -> Result<(), ()> {
        if revision.text.len() > MAX_BYTES {
            return Err(());
        }
        let old = std::mem::replace(&mut self.current, revision);
        if self.current.text != old.text {
            append(&mut self.past, old);
        }
        self.future.clear();
        Ok(())
    }
    pub fn move_history(&mut self, back: bool) -> bool {
        let (from, to) = if back {
            (&mut self.past, &mut self.future)
        } else {
            (&mut self.future, &mut self.past)
        };
        let Some(next) = from.pop_back() else {
            return false;
        };
        append(to, std::mem::replace(&mut self.current, next));
        true
    }
}
