//! Delimited exports include multiline quoted cells, optional Excel separator
//! directives and older YouTube Takeout files with two independent tables.
use super::{Draft, Rows, duration, flag, lines};
use crate::{
    EMPTY, INDEX, INVALID, MAX_ROWS, Result, TOO_MANY, UNSUPPORTED,
    labels::{RefKind, fits, label, reference},
};
use indexmap::IndexSet;
use serde_json::Value;
use std::{borrow::Cow, collections::HashMap};

type Cells<'a> = Vec<Cow<'a, str>>;
type Columns = HashMap<&'static str, usize>;

const HEADERS: &[(&str, &str)] = &[
    (
        "playlist",
        "playlist playlistname playlisttitle плейлист названиеплейлиста имяплейлиста",
    ),
    (
        "title",
        "trackname tracktitle title song songname songtitle musicsongtitle videotitle track название названиетрека названиепесни названиекомпозиции названиевидео трек песня композиция заголовок",
    ),
    ("name", "name имя"),
    ("version", "trackversion version версиятрека версия"),
    (
        "explicit",
        "explicit isexplicit explicitlyrics ненормативнаялексика",
    ),
    ("rating", "contentwarning contentrating"),
    ("clean", "clean isclean"),
    ("live", "live islive концертнаяверсия"),
    ("studio", "studio студийнаяверсия"),
    (
        "artist",
        "artist artists artistname artistnames musicartistname trackartist performer author исполнитель исполнители исполнителии артист артисты автор авторы имяисполнителя",
    ),
    (
        "albumArtist",
        "albumartist albumartists исполнительальбома артистальбома",
    ),
    (
        "album",
        "album albumname albumtitle musicalbumtitle альбом названиеальбома",
    ),
    (
        "duration",
        "duration time length durationsec durationseconds durations trackduration время длительность длительностьсек длительностьс продолжительность продолжительностьсек",
    ),
    (
        "ms",
        "durationms trackdurationms lengthms totaltime durationmilliseconds длительностьмс продолжительностьмс времямс",
    ),
    (
        "link",
        "uri url trackurl trackuri link tracklink ссылка ссылканатрек адрес permalinkurl spotifyuri",
    ),
    (
        "video",
        "videoid youtubeid youtubevideoid идентификаторвидео idвидео",
    ),
    (
        "id",
        "trackid songid spotifyid isrc idтрека идентификатортрека",
    ),
];

fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| matches!(c,'a'..='z'|'а'..='я'|'ё'|'0'..='9'))
        .collect()
}

fn columns(header: &Cells<'_>) -> Columns {
    let keys: Vec<_> = header.iter().map(|s| normalize(s)).collect();
    let mut columns = Columns::new();
    for &(field, aliases) in HEADERS {
        if let Some(i) = aliases
            .split_ascii_whitespace()
            .find_map(|s| keys.iter().position(|key| key == s))
        {
            columns.insert(field, i);
        }
    }
    if !columns.contains_key("title")
        && let Some(&i) = columns.get("name")
        && ["artist", "album", "albumArtist"]
            .iter()
            .any(|k| columns.contains_key(k))
    {
        columns.insert("title", i);
    }
    columns
}

struct Records<'a> {
    text: &'a str,
    pos: usize,
    sep: u8,
}

impl<'a> Records<'a> {
    fn next_row(&mut self) -> Result<Option<Cells<'a>>> {
        let bytes = self.text.as_bytes();
        while self.pos < bytes.len() {
            let mut cells = Cells::new();
            loop {
                if cells.len() >= 512 {
                    return Err(INVALID);
                }
                if bytes.get(self.pos) == Some(&b'"') {
                    self.pos += 1;
                    let start = self.pos;
                    loop {
                        let next = self.text[self.pos..].find('"').ok_or(INVALID)?;
                        self.pos += next;
                        if self.pos - start > 65_536 * 4 {
                            return Err(INVALID);
                        }
                        if bytes.get(self.pos + 1) != Some(&b'"') {
                            break;
                        }
                        self.pos += 2;
                    }
                    let field = &self.text[start..self.pos];
                    if !fits(field, 65_536) {
                        return Err(INVALID);
                    }
                    cells.push(if field.contains("\"\"") {
                        Cow::Owned(field.replace("\"\"", "\""))
                    } else {
                        Cow::Borrowed(field)
                    });
                    self.pos += 1;
                    while bytes.get(self.pos) == Some(&b' ') {
                        self.pos += 1;
                    }
                } else {
                    let start = self.pos;
                    while self.pos < bytes.len()
                        && bytes[self.pos] != self.sep
                        && !matches!(bytes[self.pos], b'\r' | b'\n')
                    {
                        self.pos += 1;
                    }
                    let field = &self.text[start..self.pos];
                    if !fits(field, 65_536) {
                        return Err(INVALID);
                    }
                    cells.push(Cow::Borrowed(field.trim()));
                }
                let Some(&delimiter) = bytes.get(self.pos) else {
                    break;
                };
                self.pos += 1;
                if matches!(delimiter, b'\r' | b'\n') {
                    break;
                }
                if delimiter != self.sep {
                    return Err(INVALID);
                }
            }
            if cells.len() > 1 || !cells[0].is_empty() {
                return Ok(Some(cells));
            }
        }
        Ok(None)
    }
}

fn cell<'a>(row: &'a Cells<'_>, cols: &Columns, key: &str) -> &'a str {
    cols.get(key)
        .and_then(|i| row.get(*i))
        .map_or("", |s| s.as_ref())
}

fn row<'a>(record: &'a Cells<'_>, cols: &Columns) -> Draft<'a> {
    let get = |key| cell(record, cols, key);
    let artist = get("artist");
    Draft {
        title: get("title"),
        version: get("version"),
        artist: Cow::Borrowed(if artist.is_empty() {
            get("albumArtist")
        } else {
            artist
        }),
        album: get("album"),
        explicit: flag(get("explicit"), "explicit", "clean"),
        rating: flag(get("rating"), "explicit", "clean"),
        clean: flag(get("clean"), "clean", ""),
        live: flag(get("live"), "live", "studio"),
        studio: flag(get("studio"), "studio", ""),
        duration: duration(get("ms"), true).or_else(|| duration(get("duration"), false)),
        reference: reference(get("link"), RefKind::Url)
            .or_else(|| reference(get("video"), RefKind::Video))
            .or_else(|| reference(get("id"), RefKind::Id)),
    }
}

pub(super) fn parse(text: &str, txt: bool, fallback: &str, index: usize) -> Result<Option<Value>> {
    let directive = re!(r"(?i)^sep=([,;\t])(?:\r\n?|\n)").captures(text);
    let text = directive
        .as_ref()
        .and_then(|s| s.get(0))
        .map_or(text, |d| &text[d.end()..]);
    let first = lines(text).next().unwrap_or_default();
    if txt && directive.is_none() && !first.contains('\t')
        && !re!(r#"(?i)^"?(?:video ?id|идентификатор видео|id видео)"?(?:[,;]|$)"#).is_match(first)
        && !re!(r#"(?i)^"?(?:title|name|playlist(?: name| ?id)?|track\s*(?:name|title|uri)|artist(?: name(?:\(s\))?)?|исполнитель|название|плейлист|идентификатор плейлиста)"?[,;]"#).is_match(first)
    {return Ok(None);}
    if !fits(first, 65_536) {
        return Err(INVALID);
    }
    let mut quoted = false;
    let sep = directive
        .map(|d| d[1].as_bytes()[0])
        .or_else(|| {
            first.bytes().find(|&b| {
                if b == b'"' {
                    quoted = !quoted;
                }
                !quoted && matches!(b, b',' | b';' | b'\t')
            })
        })
        .unwrap_or(b',');
    let mut records = Records { text, pos: 0, sep };
    let Some(header) = records.next_row()? else {
        return Ok(None);
    };
    let mut cols = columns(&header);
    let has = |key| header.iter().any(|h| normalize(h) == key);
    let mut title = fallback.to_owned();
    if !cols.contains_key("video")
        && (has("playlistid") || has("идентификаторплейлиста"))
        && (has("channelid") || has("идентификаторканала"))
    {
        let summary = records.next_row()?.ok_or(EMPTY)?;
        let videos = records.next_row()?.ok_or(EMPTY)?;
        let selected = label(cell(
            &summary,
            &cols,
            if cols.contains_key("title") {
                "title"
            } else {
                "playlist"
            },
        ));
        if !selected.is_empty() {
            title = selected;
        }
        cols = columns(&videos);
        if !cols.contains_key("video") {
            return Err(EMPTY);
        }
    }
    let no_header = !["title", "video", "link", "id"]
        .iter()
        .any(|k| cols.contains_key(k));
    if no_header {
        if !txt
            || sep != b'\t'
            || header.len() != 2
            || header.iter().any(|s| {
                re!(r"(?i)cookie|auth|token|password|email|session|secret|пароль").is_match(s)
            })
        {
            return Err(UNSUPPORTED);
        }
        cols = HashMap::from([("artist", 0), ("title", 1)]);
    }
    let mut names = IndexSet::new();
    let mut rows = Rows::default();
    let mut count = 0;
    let mut append = |record: &Cells<'_>| -> Result<()> {
        count += 1;
        if count > MAX_ROWS {
            return Err(TOO_MANY);
        }
        let mut name = label(cell(record, &cols, "playlist"));
        if name.is_empty() {
            name.clone_from(&title);
        }
        let (group, _) = names.insert_full(name);
        if group == index {
            rows.add(row(record, &cols))?;
        }
        Ok(())
    };
    if no_header {
        append(&header)?;
    }
    while let Some(record) = records.next_row()? {
        append(&record)?;
    }
    if names.is_empty() {
        return Err(EMPTY);
    }
    let selected = names.get_index(index).ok_or(INDEX)?.clone();
    rows.finish(selected, names.into_iter().collect(), index)
        .map(Some)
}
