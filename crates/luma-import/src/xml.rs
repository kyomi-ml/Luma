//! Restricted event reader for iTunes property lists and Windows playlists.
//! No external entity, DTD, location, stylesheet or media URI is resolved.
use crate::{
    INVALID, MAX_BYTES, Result, TOO_LARGE, TOO_MANY, UNSUPPORTED,
    labels::{RefKind, fits, label, reference},
};
use indexmap::IndexMap;
use quick_xml::{Reader, events::Event};
use serde_json::{Value, json};
use std::borrow::Cow;

const UNSAFE_XML: &str = "IMPORT_UNSAFE_XML";

fn entity(s: &str) -> Result<char> {
    let numeric = match s {
        "amp" => return Ok('&'),
        "lt" => return Ok('<'),
        "gt" => return Ok('>'),
        "apos" => return Ok('\''),
        "quot" => return Ok('"'),
        _ if re!(r"^#[0-9]{1,7}$").is_match(s) => s[1..].parse::<u32>().ok(),
        _ if re!(r"^#x[0-9a-fA-F]{1,6}$").is_match(s) => u32::from_str_radix(&s[2..], 16).ok(),
        _ => return Err(UNSAFE_XML),
    };
    numeric
        .and_then(char::from_u32)
        .filter(|c| *c >= ' ' || matches!(c, '\t' | '\n' | '\r'))
        .ok_or(INVALID)
}

fn unescape(mut text: &str) -> Result<Cow<'_, str>> {
    if !text.contains('&') {
        return Ok(Cow::Borrowed(text));
    }
    if !fits(text, 65_536) {
        return Err(INVALID);
    }
    let mut output = String::new();
    while let Some((before, rest)) = text.split_once('&') {
        output.push_str(before);
        let (key, after) = rest.split_once(';').ok_or(UNSAFE_XML)?;
        output.push(entity(key)?);
        text = after;
    }
    output.push_str(text);
    Ok(Cow::Owned(output))
}

#[derive(Default)]
enum Atom {
    #[default]
    Empty,
    Text(String),
    Flag(bool),
    Array(Vec<Atom>),
    Dict(IndexMap<String, Atom>),
}

impl Atom {
    fn field(&self, name: &str) -> &Self {
        if let Self::Dict(fields) = self {
            fields.get(name).unwrap_or(&Self::Empty)
        } else {
            &Self::Empty
        }
    }
    fn text(&self) -> &str {
        if let Self::Text(s) = self { s } else { "" }
    }
}

#[derive(Default)]
struct Frame {
    name: String,
    text: String,
    key: Option<String>,
    value: Atom,
    media: IndexMap<String, String>,
}

fn finish_plist(node: Frame, parent: Option<&mut Frame>, limit: usize) -> Result<Option<Atom>> {
    if node.name == "plist" {
        return if parent.is_none() && matches!(node.value, Atom::Dict(_)) {
            Ok(Some(node.value))
        } else {
            Err(UNSUPPORTED)
        };
    }
    let parent = parent.ok_or(UNSUPPORTED)?;
    if node.name == "key" {
        if parent.name != "dict" || parent.key.is_some() || !fits(&node.text, 256) {
            return Err(INVALID);
        }
        parent.key = Some(node.text);
        return Ok(None);
    }
    let value = match node.name.as_str() {
        "dict" | "array" => {
            if node.key.is_some() || !node.text.trim().is_empty() {
                return Err(INVALID);
            }
            node.value
        }
        "string" | "integer" => Atom::Text(node.text),
        "true" => Atom::Flag(true),
        "false" => Atom::Flag(false),
        "date" | "real" | "data" => Atom::Empty,
        _ => return Err(UNSUPPORTED),
    };
    match &mut parent.value {
        Atom::Dict(fields) if parent.name == "dict" => {
            if fields.len() >= limit {
                return Err(TOO_MANY);
            }
            fields.insert(parent.key.take().ok_or(INVALID)?, value);
        }
        Atom::Array(values) if parent.name == "array" => {
            if values.len() >= limit {
                return Err(TOO_MANY);
            }
            values.push(value);
        }
        Atom::Empty if parent.name == "plist" => parent.value = value,
        _ => return Err(INVALID),
    }
    Ok(None)
}

fn apple(library: Atom, limit: usize, selected: Option<usize>) -> Result<Value> {
    let Atom::Dict(tracks) = library.field("Tracks") else {
        return Err(UNSUPPORTED);
    };
    if tracks.len() > limit {
        return Err(TOO_MANY);
    }
    let mut by_id = IndexMap::new();
    for (id, track) in tracks {
        if !matches!(track, Atom::Dict(_)) {
            continue;
        }
        let get = |k| track.field(k).text();
        let artist = if get("Artist").is_empty() {
            get("Album Artist")
        } else {
            get("Artist")
        };
        let mut row =
            json!({"title":label(get("Name")),"artist":label(artist),"album":label(get("Album"))});
        let time = get("Total Time");
        if re!(r"^[0-9]{1,10}$").is_match(time) {
            row["durationMs"] = Value::from(time);
        }
        by_id.insert(id.as_str(), row);
    }
    let mut lists = Vec::new();
    let mut expanded = 0;
    if let Atom::Array(playlists) = library.field("Playlists") {
        for playlist in playlists {
            if matches!(playlist.field("Folder"), Atom::Flag(true)) {
                continue;
            }
            let Atom::Array(refs) = playlist.field("Playlist Items") else {
                continue;
            };
            if lists.len() >= limit || refs.len() > limit {
                return Err(TOO_MANY);
            }
            let mut list = json!({"name":label(playlist.field("Name").text())});
            let mut items = Vec::new();
            if selected.is_none_or(|i| i == lists.len()) {
                for reference in refs {
                    let row = by_id
                        .get(reference.field("Track ID").text())
                        .unwrap_or(&Value::Null);
                    // Repeated references must not expand an 8 MiB dictionary
                    // into an arbitrarily large materialized result.
                    expanded += ["title", "artist", "album"]
                        .iter()
                        .map(|k| row[k].as_str().map_or(0, str::len))
                        .sum::<usize>();
                    if expanded > MAX_BYTES * 4 {
                        return Err(TOO_LARGE);
                    }
                    items.push(row.clone());
                }
            }
            list["items"] = Value::Array(items);
            lists.push(list);
        }
    }
    if lists.is_empty() {
        let mut list = json!({});
        list["items"] = Value::Array(by_id.into_values().collect());
        lists.push(list);
    }
    Ok(Value::Array(lists))
}

pub fn lists(text: &str, limit: usize, selected: Option<usize>) -> Result<Value> {
    if text.len() > MAX_BYTES && selected.is_none() {
        return Err(TOO_LARGE);
    }
    let mut reader = Reader::from_str(text);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = Vec::<Frame>::new();
    let mut root = String::new();
    let mut library = None;
    let mut count = 0;
    let mut title = String::new();
    let mut items = Vec::new();
    let mut text_units = 0;
    let mut has_entity = false;
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|_| {
            if text
                .get(start..)
                .is_some_and(|s| s.starts_with("<!") || s.starts_with("<?") || s.starts_with('&'))
            {
                UNSAFE_XML
            } else {
                INVALID
            }
        })?;
        if !matches!(event, Event::Text(_) | Event::GeneralRef(_)) {
            text_units = 0;
            has_entity = false;
        }
        match event {
            Event::Start(tag) => {
                let name = tag.name().into_inner();
                if !re!(r"^[a-zA-Z_:][a-zA-Z0-9_.:-]{0,79}$").is_match(name) {
                    return Err(INVALID);
                }
                if stack.is_empty() {
                    if !root.is_empty() {
                        return Err(INVALID);
                    }
                    if !matches!(name, "plist" | "smil") {
                        return Err(UNSUPPORTED);
                    }
                    root = name.into();
                }
                count += 1;
                if count > limit * 12 || stack.len() >= 40 {
                    return Err(INVALID);
                }
                let mut node = Frame {
                    name: name.into(),
                    value: match name {
                        "dict" => Atom::Dict(IndexMap::new()),
                        "array" => Atom::Array(Vec::new()),
                        _ => Atom::Empty,
                    },
                    ..Default::default()
                };
                for (i, attribute) in tag.attributes().enumerate() {
                    if i >= 32 {
                        return Err(INVALID);
                    }
                    let attribute = attribute.map_err(|_| INVALID)?;
                    let key = attribute.key.into_inner();
                    if !re!(r"^[a-zA-Z_:][a-zA-Z0-9_.:-]{0,79}$").is_match(key) {
                        return Err(INVALID);
                    }
                    let raw = attribute.value.as_ref();
                    if raw.contains('<') {
                        return Err(INVALID);
                    }
                    let value = unescape(raw)?;
                    if root == "smil" && name == "media" {
                        let key = key.to_ascii_lowercase();
                        if matches!(
                            key.as_str(),
                            "src" | "title" | "artist" | "author" | "album"
                        ) {
                            node.media.insert(key, value.into_owned());
                        }
                    }
                }
                stack.push(node);
            }
            Event::End(tag) => {
                let node = stack.pop().ok_or(INVALID)?;
                if node.name != tag.name().as_ref() {
                    return Err(INVALID);
                }
                if root == "plist" {
                    if let Some(value) = finish_plist(node, stack.last_mut(), limit)? {
                        library = Some(value);
                    }
                } else if node.name == "title" && stack.last().is_some_and(|p| p.name == "head") {
                    title = label(&node.text);
                } else if node.name == "media" {
                    if items.len() >= limit {
                        return Err(TOO_MANY);
                    }
                    let get = |name| node.media.get(name).map_or("", String::as_str);
                    let artist = if get("artist").is_empty() {
                        get("author")
                    } else {
                        get("artist")
                    };
                    let mut row = json!({"title":label(get("title")),"artist":label(artist),"album":label(get("album"))});
                    let src = get("src");
                    if let Some(hint) = reference(src, RefKind::Url) {
                        // Only the internal parser needs the original value.
                        if selected.is_some() {
                            row["url"] = Value::from(src);
                        } else {
                            row["reference"] = Value::from(hint);
                        }
                    }
                    items.push(row);
                }
            }
            Event::Text(bytes) => {
                let value = &*bytes;
                text_units += value.encode_utf16().count();
                if (has_entity && text_units > 65_536) || value.contains('&') {
                    return Err(INVALID);
                }
                if let Some(node) = stack.last_mut() {
                    node.text.push_str(value);
                } else if !value.trim().is_empty() {
                    return Err(INVALID);
                }
            }
            Event::GeneralRef(key) => {
                let key = &*key;
                has_entity = true;
                text_units += 2 + key.len();
                if text_units > 65_536 {
                    return Err(INVALID);
                }
                let c = entity(key)?;
                if let Some(node) = stack.last_mut() {
                    node.text.push(c);
                } else if !c.is_whitespace() {
                    return Err(INVALID);
                }
            }
            Event::CData(bytes) => stack.last_mut().ok_or(INVALID)?.text.push_str(&bytes),
            Event::DocType(_) | Event::Decl(_) | Event::PI(_) => {
                let end = reader.buffer_position() as usize;
                if !root.is_empty() || end - start > 1025 {
                    return Err(UNSAFE_XML);
                }
                let raw = text.get(start..end).ok_or(INVALID)?;
                let apple = re!(
                    r#"^<!DOCTYPE\s+plist\s+PUBLIC\s+"-//Apple(?: Computer)?//DTD PLIST 1\.0//EN"\s+"https?://www\.apple\.com/DTDs/PropertyList-1\.0\.dtd"\s*>$"#
                );
                if !apple.is_match(raw) && !re!(r"(?i)^<\?(?:xml|wpl)\s+[^<>]*\?>$").is_match(raw) {
                    return Err(UNSAFE_XML);
                }
            }
            Event::Comment(_) => {}
            Event::Empty(_) => return Err(INVALID),
            Event::Eof => break,
        }
    }
    if !stack.is_empty() || root.is_empty() {
        return Err(INVALID);
    }
    if root == "plist" {
        apple(library.ok_or(UNSUPPORTED)?, limit, selected)
    } else {
        let mut list = json!({"name":title});
        list["items"] = Value::Array(items);
        Ok(Value::Array(vec![list]))
    }
}
