//! Write a new copy with the user's current tags. The source is never edited.
//! ID3v2.3 text is UTF-16LE with BOM. FLAC retains all non-comment metadata
//! blocks verbatim, including pictures (RFC 9639 §8.6).
use super::{BAD_SOURCE, FORMAT_COPY, SAVE};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

const META: usize = 16 * 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;
type Fields = Vec<(&'static str, &'static str, String)>;

pub(super) fn fields(source: &Value) -> Fields {
    [
        ("title", "TITLE", "TIT2"),
        ("artist", "ARTIST", "TPE1"),
        ("album", "ALBUM", "TALB"),
        ("albumArtist", "ALBUMARTIST", "TPE2"),
        ("genre", "GENRE", "TCON"),
        ("year", "DATE", "TYER"),
        ("discNumber", "DISCNUMBER", "TPOS"),
        ("trackNumber", "TRACKNUMBER", "TRCK"),
    ]
    .into_iter()
    .filter_map(|(name, vorbis, frame)| {
        let value = source["tags"].get(name).unwrap_or(&source["track"][name]);
        let text = match value {
            Value::String(s) => s
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(1024)
                .collect::<String>(),
            Value::Number(s) => s.to_string(),
            _ => return None,
        };
        (!text.is_empty()).then_some((vorbis, frame, text))
    })
    .collect()
}

fn append(out: &mut Vec<u8>, name: &str, data: &[u8]) {
    out.extend(name.as_bytes());
    out.extend((data.len() as u32).to_be_bytes());
    out.extend([0, 0]);
    out.extend(data);
}
pub(super) fn id3(source: &Value, fields: &Fields) -> Result<Vec<u8>> {
    let mut tag = b"ID3\x03\0\0\0\0\0\0".to_vec();
    for (_, frame, value) in fields {
        let mut data = vec![1, 255, 254];
        for u in value.encode_utf16() {
            data.extend(u.to_le_bytes())
        }
        append(&mut tag, frame, &data);
    }
    if let Some(art) = source["art"].as_str() {
        let mut bytes = Vec::new();
        File::open(art)
            .and_then(|f| f.take(12_000_001).read_to_end(&mut bytes))
            .map_err(|_| BAD_SOURCE)?;
        let key = source["track"]["cover"]
            .as_str()
            .and_then(|u| u.strip_prefix("nm://app/files/art-"))
            .ok_or(BAD_SOURCE)?;
        if bytes.len() > 12_000_000 || crate::hex(&Sha256::digest(&bytes)) != key {
            return Err(BAD_SOURCE);
        }
        let mime = if bytes.starts_with(b"\xff\xd8\xff") {
            "image/jpeg"
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else {
            return Err(BAD_SOURCE);
        };
        let mut data = vec![0];
        data.extend(mime.as_bytes());
        data.extend([0, 3, 0]);
        data.extend(bytes);
        append(&mut tag, "APIC", &data);
    }
    let size = tag.len() - 10;
    for (i, shift) in [21, 14, 7, 0].into_iter().enumerate() {
        tag[6 + i] = ((size >> shift) & 127) as u8
    }
    Ok(tag)
}

pub(super) fn mp3(input: &mut (impl Read + Seek), out: &mut impl Write, tag: &[u8]) -> Result<()> {
    let mut head = [0; 10];
    input.read_exact(&mut head).map_err(|_| FORMAT_COPY)?;
    let offset = if &head[..3] == b"ID3" {
        if !(2..=4).contains(&head[3]) || head[6..10].iter().any(|b| *b > 127) {
            return Err(FORMAT_COPY);
        }
        let len = head[6..10]
            .iter()
            .fold(0u64, |n, b| (n << 7) | u64::from(*b));
        if len > META as u64 {
            return Err(FORMAT_COPY);
        }
        10 + len
            + if head[3] == 4 && head[5] & 16 != 0 {
                10
            } else {
                0
            }
    } else {
        0
    };
    input
        .seek(SeekFrom::Start(offset))
        .map_err(|_| BAD_SOURCE)?;
    input.read_exact(&mut head).map_err(|_| FORMAT_COPY)?;
    if head[0] != 255
        || head[1] & 0xe6 != 0xe2
        || head[1] & 0x18 == 0x08
        || head[2] & 0xf0 == 0xf0
        || head[2] & 12 == 12
    {
        return Err(FORMAT_COPY);
    }
    let mut end = input.seek(SeekFrom::End(0)).map_err(|_| BAD_SOURCE)?;
    if end >= offset + 138 {
        input.seek(SeekFrom::End(-128)).map_err(|_| BAD_SOURCE)?;
        input.read_exact(&mut head).map_err(|_| BAD_SOURCE)?;
        if head.starts_with(b"TAG") {
            end -= 128
        }
    }
    input
        .seek(SeekFrom::Start(offset))
        .map_err(|_| BAD_SOURCE)?;
    out.write_all(tag).map_err(|_| SAVE)?;
    let n = io::copy(&mut input.take(end - offset), out).map_err(|_| SAVE)?;
    if n != end - offset {
        return Err(BAD_SOURCE);
    }
    Ok(())
}

fn count(bytes: &mut &[u8]) -> Result<usize> {
    let value = bytes.split_off(..4).ok_or(FORMAT_COPY)?;
    Ok(u32::from_le_bytes(value.try_into().map_err(|_| FORMAT_COPY)?) as usize)
}
fn field<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = count(bytes)?;
    bytes.split_off(..n).ok_or(FORMAT_COPY)
}
fn push(buf: &mut Vec<u8>, value: &[u8]) {
    buf.extend((value.len() as u32).to_le_bytes());
    buf.extend(value);
}
fn vorbis(old: Option<&[u8]>, fields: &Fields) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    push(&mut out, b"noctlume");
    let offset = out.len();
    let mut n = 0u32;
    out.extend([0u8; 4]);
    if let Some(mut bytes) = old {
        field(&mut bytes)?;
        let length = count(&mut bytes)?;
        if length > 100_000 {
            return Err(FORMAT_COPY);
        }
        for _ in 0..length {
            let value = field(&mut bytes)?;
            let key = value.split(|b| *b == b'=').next().ok_or(FORMAT_COPY)?;
            if !fields.iter().any(|(s, _, _)| {
                key.eq_ignore_ascii_case(s.as_bytes())
                    || (*s == "ALBUMARTIST" && key.eq_ignore_ascii_case(b"ALBUM ARTIST"))
                    || (*s == "DATE" && key.eq_ignore_ascii_case(b"YEAR"))
            }) {
                push(&mut out, value);
                n += 1;
            }
        }
        if !bytes.is_empty() {
            return Err(FORMAT_COPY);
        }
    }
    for (key, _, text) in fields {
        push(&mut out, format!("{key}={text}").as_bytes());
        n += 1;
    }
    out[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
    if out.len() >= META {
        return Err(FORMAT_COPY);
    }
    Ok(out)
}

pub(super) fn flac(input: &mut impl Read, out: &mut impl Write, fields: &Fields) -> Result<()> {
    let mut head = [0u8; 4];
    input.read_exact(&mut head).map_err(|_| FORMAT_COPY)?;
    if &head != b"fLaC" {
        return Err(FORMAT_COPY);
    }
    out.write_all(&head).map_err(|_| SAVE)?;
    let mut old = None;
    let mut total = 0;
    for i in 0..1024 {
        input.read_exact(&mut head).map_err(|_| FORMAT_COPY)?;
        let last = head[0] & 128 != 0;
        head[0] &= 127;
        let size = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
        total += size;
        if total > 32 * 1024 * 1024
            || head[0] == 127
            || (i == 0 && (head[0] != 0 || size != 34))
            || (i > 0 && head[0] == 0)
        {
            return Err(FORMAT_COPY);
        }
        if head[0] == 4 {
            if old.is_some() {
                return Err(FORMAT_COPY);
            }
            let mut raw = vec![0; size];
            input.read_exact(&mut raw).map_err(|_| FORMAT_COPY)?;
            old = Some(raw);
        } else {
            out.write_all(&head).map_err(|_| SAVE)?;
            if io::copy(&mut input.take(size as u64), out).map_err(|_| SAVE)? != size as u64 {
                return Err(FORMAT_COPY);
            }
        }
        if last {
            let data = vorbis(old.as_deref(), fields)?;
            let mut header = (data.len() as u32).to_be_bytes();
            header[0] = 0x84;
            out.write_all(&header)
                .and_then(|_| out.write_all(&data))
                .map_err(|_| SAVE)?;
            if io::copy(input, out).map_err(|_| SAVE)? == 0 {
                return Err(FORMAT_COPY);
            }
            return Ok(());
        }
    }
    Err(FORMAT_COPY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;
    #[test]
    fn id3_replaces_old_header_and_keeps_mpeg_payload() {
        let data = json!({"track":{"title":"Orbit","artist":"Sample"},"tags":{"artist":"Тест","year":2025}});
        let tag = id3(&data, &fields(&data)).unwrap();
        assert!(tag.windows(4).any(|s| s == b"TPE1"));
        assert!(!tag.windows(6).any(|s| s == b"Sample"));
        let mut input = b"ID3\x04\0\0\0\0\0\x01X".to_vec();
        let frames = b"\xff\xfb\x90\0TestFrame";
        input.extend(frames);
        let mut output = Vec::new();
        mp3(&mut Cursor::new(input), &mut output, &tag).unwrap();
        assert_eq!(&output[tag.len()..], frames);
        assert!(mp3(&mut Cursor::new([0; 14]), &mut output, &tag).is_err());
    }
    #[test]
    fn flac_preserves_picture_and_comments_and_rejects_bad_metadata() {
        let mut bytes = b"fLaC\0\0\0\x22".to_vec();
        bytes.extend([0; 34]);
        bytes.extend(b"\x06\0\0\x03PNG");
        let mut old = Vec::new();
        push(&mut old, b"test");
        old.extend(2u32.to_le_bytes());
        push(&mut old, b"artist=X");
        push(&mut old, b"COMMENT=keep");
        bytes.extend([0x84, 0, 0, old.len() as u8]);
        bytes.extend(old);
        bytes.extend(b"payload");
        let mut output = Vec::new();
        flac(
            &mut &bytes[..],
            &mut output,
            &fields(&json!({"tags":{"artist":"Artist"}})),
        )
        .unwrap();
        assert!(output.windows(3).any(|s| s == b"PNG"));
        assert!(output.ends_with(b"ARTIST=Artistpayload"));
        assert!(output.windows(12).any(|s| s == b"COMMENT=keep"));
        assert!(!output.windows(8).any(|s| s == b"artist=X"));
        assert!(flac(&mut &bytes[..50], &mut Vec::new(), &Vec::new()).is_err());
    }
}
