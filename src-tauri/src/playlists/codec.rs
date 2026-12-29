//! Playlist entries are untrusted strings. No filesystem operations, URL requests or metadata lookups here.
use quick_xml::{
    escape::{escape, unescape},
    events::Event,
    name::{Namespace, ResolveResult},
    reader::NsReader,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};
use url::Url;

pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
pub(super) const MAX_ROWS: usize = 50_000;
const LIMIT: &str = "Выберите плейлист до 8 МиБ и 50 000 записей.";
const BAD_XML: &str = "Не удалось прочитать XSPF. Проверьте структуру XML.";
const UNSUPPORTED: &str = "Выберите локальный файл M3U, M3U8 или XSPF.";
const XSPF: &str = "http://xspf.org/ns/0/";
type Parsed<T> = Result<T, &'static str>;

// Windows drive paths only. Reject UNC, devices, ADS and paths above the drive root.
// Resolve '..' lexically: never canonicalize, open or probe a path from the playlist.
fn local(path: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    let Component::Prefix(prefix) = parts.next()? else {
        return None;
    };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
        return None;
    };
    if parts.next()? != Component::RootDir {
        return None;
    }
    let mut clean = PathBuf::from(format!("{}:\\", char::from(drive)));
    for part in parts {
        match part {
            Component::Normal(name) if !name.to_str()?.contains([':', '\n', '\r', '\0']) => {
                clean.push(name)
            }
            Component::CurDir => (),
            Component::ParentDir if clean.pop() => (),
            _ => return None,
        }
    }
    Some(clean)
}
pub(super) fn format(path: &Path) -> Parsed<String> {
    local(path).ok_or(UNSUPPORTED)?;
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .ok_or(UNSUPPORTED)?
        .to_ascii_lowercase();
    match ext.as_str() {
        "m3u" | "m3u8" | "xspf" => Ok(ext),
        _ => Err(UNSUPPORTED),
    }
}
fn audio(value: &Value) -> Option<PathBuf> {
    let path = local(Path::new(value.as_str()?))?;
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp3" | "m4a" | "aac" | "wav" | "ogg" | "opus" | "flac" | "webm" | "aif" | "aiff" => {
            Some(path)
        }
        _ => None,
    }
}
fn key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

struct Index<'a> {
    by_path: HashMap<String, &'a str>,
    base: Url,
    folder: &'a Path,
    keys: Vec<&'a str>,
    skipped: usize,
}
impl<'a> Index<'a> {
    fn find(&self, raw: &str, uri: bool) -> Option<&'a str> {
        let raw = raw.trim();
        if raw.is_empty() || raw.len() > 32768 || raw.chars().any(char::is_control) {
            return None;
        }
        let path = if uri
            || raw
                .get(..5)
                .is_some_and(|s| s.eq_ignore_ascii_case("file:"))
        {
            let url = self.base.join(raw).ok()?;
            if url.scheme() != "file"
                || url.host().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return None;
            }
            url.to_file_path().ok()?
        } else {
            let path = Path::new(raw);
            if path.has_root() && !path.is_absolute() {
                return None;
            }
            self.folder.join(path)
        };
        let name = local(&path)?.to_str()?.to_lowercase();
        self.by_path.get(&name).copied()
    }
    fn add(&mut self, found: Option<&'a str>) -> Parsed<()> {
        if self.keys.len() + self.skipped >= MAX_ROWS {
            return Err(LIMIT);
        }
        if let Some(key) = found {
            self.keys.push(key)
        } else {
            self.skipped += 1
        }
        Ok(())
    }
}

fn xspf(text: &str, index: &mut Index<'_>) -> Parsed<()> {
    #[derive(PartialEq, Copy, Clone)]
    enum Tag {
        Playlist,
        List,
        Track,
        Location,
        Other,
    }
    use Tag::*;
    let mut reader = NsReader::from_str(text);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = Vec::new();
    let mut root = false;
    let mut list = false;
    let mut location = String::new();
    let mut chosen = None;
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(|_| BAD_XML)?;
        let parent = stack.last().copied();
        match event {
            Event::DocType(_) => return Err(BAD_XML),
            Event::Start(node) => {
                if stack.len() >= 32 || parent == Some(Location) {
                    return Err(BAD_XML);
                }
                for attr in node.attributes() {
                    if attr.map_err(|_| BAD_XML)?.key.0 == "xml:base" {
                        return Err("XSPF с переопределённым базовым адресом не поддерживается.");
                    }
                }
                let known = matches!(
                    namespace,
                    ResolveResult::Unbound | ResolveResult::Bound(Namespace(XSPF))
                );
                let tag = match (parent, node.local_name().into_inner(), known) {
                    (None, "playlist", true) if !root => {
                        root = true;
                        Playlist
                    }
                    (None, _, _) => return Err(BAD_XML),
                    (Some(Playlist), "trackList", true) if !list => {
                        list = true;
                        List
                    }
                    (Some(Playlist), "trackList", true) => return Err(BAD_XML),
                    (Some(List), "track", true) => Track,
                    (Some(Track), "location", true) => {
                        location.clear();
                        Location
                    }
                    _ => Other,
                };
                stack.push(tag);
            }
            Event::Text(text) if parent == Some(Location) => {
                location.push_str(&text.xml10_content())
            }
            Event::CData(text) if parent == Some(Location) => {
                location.push_str(&text.xml10_content())
            }
            Event::GeneralRef(entity) => {
                let name = format!("&{};", entity.xml10_content());
                let token = unescape(&name).map_err(|_| BAD_XML)?;
                if parent == Some(Location) {
                    location.push_str(&token)
                }
            }
            Event::Text(text) if parent.is_none() && !text.xml10_content().trim().is_empty() => {
                return Err(BAD_XML);
            }
            Event::End(_) => match stack.pop().ok_or(BAD_XML)? {
                Location if chosen.is_none() => chosen = index.find(&location, true),
                Track => index.add(chosen.take())?,
                _ => (),
            },
            Event::Eof if stack.is_empty() && root && list => return Ok(()),
            Event::Eof => return Err(BAD_XML),
            _ => (),
        }
    }
}

pub(super) fn decode(path: &Path, bytes: &[u8], bindings: &Value) -> Parsed<Value> {
    if bytes.len() > MAX_BYTES {
        return Err(LIMIT);
    }
    let format = format(path)?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Сохраните плейлист в UTF-8 и повторите импорт.")?
        .trim_start_matches('\u{feff}');
    if text.contains('\0') {
        return Err("Проверьте кодировку плейлиста. Нужен UTF-8.");
    }
    let mut index = Index {
        by_path: HashMap::new(),
        base: Url::from_file_path(path).map_err(|_| UNSUPPORTED)?,
        folder: path.parent().ok_or(UNSUPPORTED)?,
        keys: Vec::new(),
        skipped: 0,
    };
    for (id, value) in bindings.as_object().ok_or(UNSUPPORTED)? {
        if key(id)
            && let Some(file) = audio(value)
            && let Some(text) = file.to_str()
        {
            index.by_path.entry(text.to_lowercase()).or_insert(id);
        }
    }
    if format == "xspf" {
        xspf(text, &mut index)?;
    } else {
        for line in text
            .split(['\n', '\r'])
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            index.add(index.find(line, false))?;
        }
    }
    // Never return playlist text, remote URLs, paths, or untrusted embedded display metadata.
    let title: String = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Плейлист")
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    Ok(json!({"title":title,"keys":index.keys,"skipped":index.skipped}))
}

fn relative(from: &Path, to: &Path) -> Option<String> {
    let left: Vec<_> = from.components().collect();
    let right: Vec<_> = to.components().collect();
    let shared = left.iter().zip(&right).take_while(|(a, b)| a == b).count();
    if shared < 2 {
        return None;
    }
    let mut path = PathBuf::new();
    for _ in shared..left.len() {
        path.push("..");
    }
    for part in &right[shared..] {
        path.push(part.as_os_str());
    }
    let mut text = path.to_str()?.replace('\\', "/");
    if text.starts_with('#') || text.starts_with(' ') {
        text.insert_str(0, "./")
    }
    Some(text)
}

pub(super) fn encode(path: &Path, keys: &[Value], bindings: &Value) -> Parsed<(String, usize)> {
    if keys.len() > MAX_ROWS {
        return Err(LIMIT);
    }
    let xml = format(path)? == "xspf";
    let base = Url::from_file_path(path).map_err(|_| UNSUPPORTED)?;
    let folder = path.parent().ok_or(UNSUPPORTED)?;
    let mut text = if xml {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<playlist version=\"1\" xmlns=\"{XSPF}\">\n  <trackList>\n"
        )
    } else {
        "\u{feff}#EXTM3U\r\n".to_owned()
    };
    let mut count = 0;
    for id in keys {
        let Some(id) = id.as_str().filter(|s| key(s)) else {
            continue;
        };
        let Some(file) = audio(&bindings[id]) else {
            continue;
        };
        let relative = relative(folder, &file);
        if xml {
            let url = Url::from_file_path(&file).map_err(|_| UNSUPPORTED)?;
            let location = relative
                .and_then(|_| base.make_relative(&url))
                .filter(|s| base.join(s).as_ref() == Ok(&url))
                .unwrap_or_else(|| url.to_string());
            text.push_str(&format!(
                "    <track><location>{}</location></track>\n",
                escape(location)
            ));
        } else {
            text.push_str(
                relative
                    .as_deref()
                    .unwrap_or(file.to_str().ok_or(UNSUPPORTED)?),
            );
            text.push_str("\r\n");
        }
        count += 1;
        if text.len() > MAX_BYTES {
            return Err(LIMIT);
        }
    }
    if xml {
        text.push_str("  </trackList>\n</playlist>\n");
    }
    if text.len() > MAX_BYTES {
        return Err(LIMIT);
    }
    if count == 0 {
        return Err("В плейлисте нет файлов из медиатеки.");
    }
    Ok((text, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn library() -> Value {
        json!({"a":r"D:\Музыка\A & B #1.mp3","b":r"D:\Списки\#песня 100%.flac","c":r"E:\other.wav","art":r"D:\cover.png", "net":r"\\server\share\sound.mp3"})
    }
    #[test]
    fn roundtrip_formats_order_and_duplicates() {
        for ext in ["m3u", "m3u8", "xspf"] {
            let path = PathBuf::from(format!("D:\\Списки\\Сборник.{ext}"));
            let input = json!(["a", "b", "a", "c", "unknown", "net", "art", "../../trick"]);
            let (text, count) = encode(&path, input.as_array().unwrap(), &library()).unwrap();
            assert_eq!(count, 4);
            assert!(!text.contains("unknown"));
            if ext == "xspf" {
                assert!(text.contains("&amp;"));
                assert!(text.contains("file:///E:/"));
                assert!(text.contains("%23"));
            } else {
                assert!(text.contains("../Музыка/"));
                assert!(text.contains("./#песня"));
            }
            assert_eq!(
                decode(&path, text.as_bytes(), &library()).unwrap(),
                json!({"title":"Сборник","keys":["a","b","a","c"],"skipped":0})
            );
        }
    }
    #[test]
    fn skip_unsafe_and_unmatched_references_without_basename_fallback() {
        let text = "\u{feff}#EXTM3U\r\n#EXTINF:42,Title\r\n..\\МУЗЫКА\\a & b #1.mp3\r\nfile:///E:/other.wav\nhttps://example.test/other.wav\n\\\\server\\share\\sound.mp3\nfile://server/share/x.mp3\nD:\\cover.png\nother.wav\n..\\..\\Музыка\\A & B #1.mp3\nE:\\other.wav:secret\n";
        let result = decode(
            Path::new(r"D:\Списки\items.M3U"),
            text.as_bytes(),
            &library(),
        )
        .unwrap();
        assert_eq!(
            result,
            json!({"keys":["a","c"],"skipped":7,"title":"items"})
        );
    }
    #[test]
    fn xml_alternatives_and_escaped_references() {
        let text = r#"<p:playlist xmlns:p="http://xspf.org/ns/0/"><p:trackList>
          <p:track><p:location>https://example.test/</p:location><p:location>../Музыка/A%20&amp;%20B%20%231.mp3</p:location><p:location>file:///E:/other.wav</p:location></p:track>
          <p:track><p:location><![CDATA[file:///E:/other.wav]]></p:location></p:track>
          <p:track/><p:track><p:location>file://remote/f.mp3</p:location></p:track>
          <p:track><p:extension><p:location>file:///E:/other.wav</p:location></p:extension></p:track>
        </p:trackList></p:playlist>"#;
        let result = decode(
            Path::new(r"D:\Списки\test.xspf"),
            text.as_bytes(),
            &library(),
        )
        .unwrap();
        assert_eq!(result, json!({"keys":["a","c"],"skipped":3,"title":"test"}));
    }
    #[test]
    fn reject_empty_export_malformed_xml_dtd_unicode_and_bounds() {
        let path = Path::new(r"D:\file.xspf");
        for bad in [
            "<playlist/>",
            "<playlist><trackList></playlist>",
            "<!DOCTYPE playlist SYSTEM 'file:///E:/other.wav'><playlist><trackList/></playlist>",
            "<playlist><trackList><track><location>&external;</location></track></trackList></playlist>",
            "<playlist xml:base='file:///E:/'><trackList/></playlist>",
            "<playlist><trackList/>",
        ] {
            assert!(decode(path, bad.as_bytes(), &library()).is_err());
        }
        assert!(encode(path, &[], &library()).is_err());
        assert!(decode(path, &[255, 254], &library()).is_err());
        assert!(decode(path, &vec![32; MAX_BYTES + 1], &library()).is_err());
        assert!(
            decode(
                Path::new(r"D:\file.m3u"),
                "x\n".repeat(MAX_ROWS + 1).as_bytes(),
                &library()
            )
            .is_err()
        );
        assert!(format(Path::new(r"\\server\folder\file.m3u")).is_err());
        assert!(format(Path::new(r"D:\file.m3u:entry")).is_err());
    }
}
