//! Widget API v1 accepts only declarative content. A validated action is a
//! closed enum so a future navigation route cannot become a widget permission.
use crate::{rows, transfer::local};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

pub(super) const LIMIT: usize = 4;
const TYPE: &str = "noctlume.widget";
const FIELDS: [&str; 6] = ["type", "version", "id", "title", "text", "actions"];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Action {
    Files,
    Library,
    Lists,
    History,
    Queue,
}
impl Action {
    fn parse(value: &Value) -> Result<Self, Problem> {
        match value.as_str() {
            Some("files") => Ok(Self::Files),
            Some("library") => Ok(Self::Library),
            Some("lists") => Ok(Self::Lists),
            Some("history") => Ok(Self::History),
            Some("queue") => Ok(Self::Queue),
            _ => Err(Problem::Actions),
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Library => "library",
            Self::Lists => "lists",
            Self::History => "history",
            Self::Queue => "queue",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Files => local("Мои файлы", "My files"),
            Self::Library => local("Медиатека", "Library"),
            Self::Lists => local("Плейлисты", "Playlists"),
            Self::History => local("История", "History"),
            Self::Queue => local("Очередь", "Queue"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Problem {
    Schema,
    Id,
    Title,
    Text,
    Actions,
    Duplicate,
    Capacity,
    Read,
    Changed,
}
impl Problem {
    pub fn message(self) -> &'static str {
        match self {
            Self::Schema => local(
                "Выберите виджет Luma версии 1 без дополнительных полей.",
                "Choose a Luma version 1 widget with no extra fields.",
            ),
            Self::Id => local(
                "Проверьте идентификатор виджета. Допустимы 3–40 латинских букв в нижнем регистре, цифр и дефисов.",
                "Use 3 to 40 lowercase letters, digits and hyphens. Start the widget ID with a letter.",
            ),
            Self::Title | Self::Text => local(
                "Нужны заголовок до 48 знаков и текст до 160 знаков без разметки, ссылок и спецсимволов.",
                "Use a title up to 48 characters and text up to 160 characters without markup, links or special symbols.",
            ),
            Self::Actions => local(
                "Виджет может открыть только разрешённые разделы. Допускаются две разные кнопки или меньше.",
                "Only sections allowed for widgets can be opened. Use up to two different buttons.",
            ),
            Self::Duplicate => local(
                "Такой виджет уже есть. Для замены сначала удалите его.",
                "A widget with this ID already exists. Remove it first to replace it.",
            ),
            Self::Capacity => local(
                "Уже установлено четыре виджета. Освободите место для нового.",
                "This profile already has four widgets. Remove one before adding another.",
            ),
            Self::Read => local(
                "Не удалось прочитать виджет. Выберите файл JSON до 100 КБ.",
                "Unable to read the widget. Choose a JSON file up to 100 KB.",
            ),
            Self::Changed => local(
                "Виджет изменился. Откройте его заново.",
                "The widget has changed. Open it again.",
            ),
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(super) struct Widget {
    pub id: String,
    pub title: String,
    pub text: String,
    pub actions: Vec<Action>,
}
#[derive(Debug, Clone, Eq, PartialEq)]
pub(super) struct Record {
    pub widget: Widget,
    pub enabled: bool,
}

fn exact(value: &Value, fields: &[&str]) -> bool {
    value.as_object().is_some_and(|obj| {
        obj.len() == fields.len() && fields.iter().all(|&key| obj.contains_key(key))
    })
}

fn plain(v: &Value, limit: usize) -> Option<&str> {
    static CONTENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[\p{L}\p{M}\p{N} ,.!?«»()'—–-]+$").expect("plain Unicode text")
    });
    static REQUIRED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]").expect("letter or number"));
    static FORBIDDEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\.[^ ]|\p{Default_Ignorable_Code_Point}").expect("hidden formatting")
    });
    let s = v.as_str()?;
    // UTF-8 needs at most four bytes per scalar. Avoid normalizing a huge
    // malformed field in a restored profile before applying its text limit.
    (s.len() <= limit * 4
        && s.chars().count() <= limit
        && s.trim() == s
        && s.nfkc().eq(s.chars())
        && CONTENT.is_match(s)
        && REQUIRED.is_match(s)
        && !FORBIDDEN.is_match(s))
    .then_some(s)
}

impl Widget {
    pub fn parse(raw: &Value) -> Result<Self, Problem> {
        if !exact(raw, &FIELDS) || raw["type"] != TYPE || raw["version"].as_f64() != Some(1.) {
            return Err(Problem::Schema);
        }
        let id = raw["id"].as_str().ok_or(Problem::Id)?;
        if !(3..=40).contains(&id.len())
            || !id.as_bytes()[0].is_ascii_lowercase()
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(Problem::Id);
        }
        let title = plain(&raw["title"], 48).ok_or(Problem::Title)?;
        let text = plain(&raw["text"], 160).ok_or(Problem::Text)?;
        let input = raw["actions"]
            .as_array()
            .filter(|v| v.len() <= 2)
            .ok_or(Problem::Actions)?;
        let mut actions = Vec::with_capacity(input.len());
        for v in input {
            let action = Action::parse(v)?;
            if actions.contains(&action) {
                return Err(Problem::Actions);
            }
            actions.push(action);
        }
        Ok(Self {
            id: id.into(),
            title: title.into(),
            text: text.into(),
            actions,
        })
    }

    pub fn as_json(&self) -> Value {
        let actions = self.actions.iter().map(|a| a.key()).collect::<Vec<_>>();
        json!({"type":TYPE,"version":1,"id":self.id,"title":self.title,"text":self.text,"actions":actions})
    }

    pub fn candidate(raw: &Value, current: &[Record]) -> Result<Self, Problem> {
        let parsed = Self::parse(raw)?;
        if current.iter().any(|r| r.widget.id == parsed.id) {
            return Err(Problem::Duplicate);
        }
        if current.len() >= LIMIT {
            return Err(Problem::Capacity);
        }
        Ok(parsed)
    }
}

pub(super) fn read(raw: &Value) -> Vec<Record> {
    let mut valid = Vec::new();
    for row in rows(raw).iter().take(LIMIT) {
        if !exact(row, &["enabled", "widget"]) {
            continue;
        }
        let (Ok(widget), Some(enabled)) = (
            Widget::candidate(&row["widget"], &valid),
            row["enabled"].as_bool(),
        ) else {
            continue;
        };
        valid.push(Record { widget, enabled });
    }
    valid
}

pub(super) fn save(records: &[Record]) -> Value {
    Value::Array(
        records
            .iter()
            .take(LIMIT)
            .map(|row| json!({"widget":row.widget.as_json(),"enabled":row.enabled}))
            .collect(),
    )
}
