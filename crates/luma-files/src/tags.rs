//! Normalize supported tag families to the 3.x JSON contract. Catalog refresh
//! reads no artwork or audio properties, and never returns raw comments.
mod webm;

use lofty::{
    aac::AacFile,
    config::ParseOptions,
    file::{AudioFile, FileType, TaggedFile, TaggedFileExt},
    id3::v2::Frame,
    mp4::{Mp4Codec, Mp4File},
    mpeg::{Layer, MpegFile, MpegVersion},
    probe::Probe,
    tag::{Accessor, ItemKey as K, ItemValue, Tag, TagItem, TagType},
};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
    sync::LazyLock,
};

pub struct Picture {
    pub ext: &'static str,
    pub data: Vec<u8>,
}

impl Picture {
    fn new(mime: &str, data: &[u8]) -> Option<Self> {
        if data.is_empty() || data.len() >= 12_000_000 {
            return None;
        }
        let ext = match mime {
            "image/jpeg" => "jpeg",
            "image/png" => "png",
            "image/webp" => "webp",
            _ => return None,
        };
        Some(Self {
            ext,
            data: data.to_vec(),
        })
    }
}

#[derive(Default)]
pub struct Metadata {
    pub fields: Map<String, Value>,
    pub picture: Option<Picture>,
    pub format: String,
    pub seconds: f64,
}

pub fn read(file: File, path: &Path, catalog: bool, job: &crate::Job) -> Option<Metadata> {
    let ext = path.extension()?;
    if ext.eq_ignore_ascii_case("webm") {
        return webm::read(file, catalog);
    }
    let options = ParseOptions::new()
        .read_properties(!catalog)
        .read_cover_art(!catalog);
    let probe = Probe::with_file_type(BufReader::new(file), FileType::from_ext(ext)?)
        .options(options)
        .guess_file_type()
        .ok()?;
    let kind = probe.file_type()?;
    let mut extra = Tag::new(TagType::VorbisComments);
    let mut seconds = None;
    let (tagged, codec, lossless): (TaggedFile, String, bool) = match kind {
        FileType::Mpeg => {
            let mp3 = MpegFile::read_from(&mut probe.into_inner(), options).ok()?;
            if let Some(id3) = mp3.id3v2() {
                for frame in id3 {
                    if let Frame::UserText(text) = frame
                        && let Some(key) = webm::key(&text.description)
                    {
                        extra.push_unchecked(TagItem::new(
                            key,
                            ItemValue::Text(text.content.to_string()),
                        ));
                    }
                }
            }
            let properties = mp3.properties();
            let version = match properties.version() {
                MpegVersion::V1 => "1",
                MpegVersion::V2 => "2",
                MpegVersion::V2_5 => "2.5",
                MpegVersion::V4 => "4",
            };
            let name = format!("MPEG {version} LAYER {}", *properties.layer() as u8);
            let samples = match properties.layer() {
                Layer::Layer1 => 384.0,
                Layer::Layer3 if version != "1" => 576.0,
                _ => 1152.0,
            };
            let rate = f64::from(properties.sample_rate());
            let duration = properties.duration().as_secs_f64();
            if rate > 0.0 {
                // Lofty rounds MPEG lengths to milliseconds. Restore complete
                // frame counts when the duration is within that rounding error.
                let exact = (duration * rate / samples).round() * samples / rate;
                if (duration - exact).abs() <= 0.001 {
                    seconds = Some(exact);
                }
            }
            (mp3.into(), name, false)
        }
        FileType::Mp4 if !catalog => {
            let mp4 = Mp4File::read_from(&mut probe.into_inner(), options).ok()?;
            let (name, lossless) = match mp4.properties().codec() {
                Some(Mp4Codec::ALAC) => ("ALAC", true),
                Some(Mp4Codec::FLAC) => ("FLAC", true),
                Some(Mp4Codec::MP3) => ("MP3", false),
                _ => ("MPEG-4/AAC", false),
            };
            (mp4.into(), name.into(), lossless)
        }
        FileType::Aac => {
            let mut reader = probe.into_inner();
            if !catalog {
                seconds = adts_duration(&mut reader, job);
                reader.rewind().ok()?;
            }
            let aac = AacFile::read_from(&mut reader, options).ok()?;
            (aac.into(), "AAC".into(), false)
        }
        FileType::Flac => (probe.read().ok()?, "FLAC".into(), true),
        FileType::Opus => (probe.read().ok()?, "OPUS".into(), false),
        FileType::Vorbis => (probe.read().ok()?, "VORBIS I".into(), false),
        FileType::Wav => (probe.read().ok()?, "WAV".into(), true),
        FileType::Aiff => (probe.read().ok()?, "AIFF".into(), true),
        FileType::Mp4 => (probe.read().ok()?, String::new(), false),
        _ => return None,
    };
    let mut tags: Vec<&Tag> = tagged.tags().iter().collect();
    tags.sort_by_key(|tag| tag.tag_type() != tagged.primary_tag_type());
    tags.push(&extra);
    let mut meta = Metadata {
        fields: fields(&tags, catalog),
        ..Default::default()
    };
    if !catalog {
        let p = tagged.properties();
        meta.seconds = seconds.unwrap_or_else(|| p.duration().as_secs_f64());
        // MP4's mp4a AudioSampleEntry uses a 16-bit sample size. Preserve
        // the container label even though AAC itself has no fixed bit depth.
        let depth = p
            .bit_depth()
            .map(u32::from)
            .or_else(|| (codec == "MPEG-4/AAC").then_some(16));
        meta.format = format_label(&codec, lossless, depth, p.sample_rate());
        meta.picture = tags
            .iter()
            .flat_map(|tag| tag.pictures())
            .next()
            .and_then(|pic| Picture::new(pic.mime_type()?.as_str(), pic.data()));
    }
    Some(meta)
}

// ADTS does not store a reliable average bitrate. Sum frame samples to avoid
// extrapolating a whole VBR file from the first packet's size.
fn adts_duration(reader: &mut BufReader<File>, job: &crate::Job) -> Option<f64> {
    const RATES: &[u32] = &[
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let end = reader.get_ref().metadata().ok()?.len();
    let mut head = [0; 10];
    reader.read_exact(&mut head).ok()?;
    let mut pos = 0;
    if &head[..3] == b"ID3" {
        if head[6..].iter().any(|b| b & 0x80 != 0) {
            return None;
        }
        let len = head[6..]
            .iter()
            .fold(0_u64, |len, &b| (len << 7) | u64::from(b));
        pos = len + if head[5] & 0x10 != 0 { 20 } else { 10 };
    }
    reader.seek(SeekFrom::Start(pos)).ok()?;
    let mut seconds = 0.0;
    while pos + 7 <= end {
        job.check().ok()?;
        let mut h = [0; 7];
        reader.read_exact(&mut h).ok()?;
        if &h[..3] == b"TAG" && end - pos == 128 {
            break;
        }
        if h[0] != 0xff || h[1] & 0xf6 != 0xf0 {
            return None;
        }
        let rate = RATES.get(usize::from((h[2] >> 2) & 15))?;
        let len = (u64::from(h[3] & 3) << 11) | (u64::from(h[4]) << 3) | u64::from(h[5] >> 5);
        if len < 7 || pos + len > end {
            return None;
        }
        seconds += f64::from((h[6] & 3) + 1) * 1024.0 / f64::from(*rate);
        pos += len;
        reader.seek_relative(len as i64 - 7).ok()?;
    }
    (seconds > 0.0).then_some(seconds)
}

fn format_label(codec: &str, lossless: bool, bits: Option<u32>, rate: Option<u32>) -> String {
    let mut parts = vec![codec.to_uppercase()];
    if lossless {
        let high = bits.is_some_and(|b| b >= 24) && rate.is_some_and(|r| r > 48_000);
        parts.push(if high { "Hi-Res" } else { "Lossless" }.into());
    }
    if let Some(bits) = bits.filter(|b| *b > 0) {
        parts.push(format!("{bits} бит"));
    }
    if let Some(rate) = rate.filter(|r| *r > 0) {
        let khz = (f64::from(rate) / 1000.0).to_string().replace('.', ",");
        parts.push(format!("{khz} кГц"));
    }
    parts.join(" · ")
}

fn fields(tags: &[&Tag], catalog: bool) -> Map<String, Value> {
    let text = |key| {
        tags.iter()
            .find_map(|tag| tag.get_string(key).filter(|s| !s.is_empty()))
    };
    let ordinal = |key| text(key)?.split('/').next()?.trim().parse::<u32>().ok();
    let mut fields = Map::new();
    for (field, key) in [
        ("albumArtist", K::AlbumArtist),
        ("mbReleaseId", K::MusicBrainzReleaseId),
    ] {
        if let Some(s) =
            text(key).filter(|s| s.encode_utf16().count() <= 512 && !s.trim().is_empty())
        {
            fields.insert(field.into(), Value::from(s.trim()));
        }
    }
    for (field, value) in [
        ("discNumber", ordinal(K::DiscNumber)),
        ("trackNumber", ordinal(K::TrackNumber)),
        (
            "year",
            tags.iter()
                .find_map(|t| t.date())
                .map(|date| u32::from(date.year)),
        ),
    ] {
        if let Some(value) = value.filter(|v| *v > 0) {
            fields.insert(field.into(), Value::from(value));
        }
    }
    if text(K::FlagCompilation).is_some_and(|s| {
        let s = s.trim();
        s == "1" || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("yes")
    }) {
        fields.insert("compilation".into(), Value::Bool(true));
    }
    let mut gain = Map::new();
    for (mode, amount, peak) in [
        ("track", K::ReplayGainTrackGain, K::ReplayGainTrackPeak),
        ("album", K::ReplayGainAlbumGain, K::ReplayGainAlbumPeak),
    ] {
        if let Some((db, _)) = text(amount)
            .and_then(ratio)
            .filter(|(db, _)| db.abs() <= 60.0)
        {
            let mut item = json!({"db": number(db)});
            if let Some((_, value)) = text(peak).and_then(ratio).filter(|(_, v)| *v > 0.0) {
                item["peak"] = number(value);
            }
            gain.insert(mode.into(), item);
        }
    }
    if !gain.is_empty() {
        fields.insert("replayGain".into(), Value::Object(gain));
    }
    let comments = tags.iter().flat_map(|t| t.get_strings(K::Comment)).take(64);
    let chapters = chapters(comments.chain(text(K::Description)));
    if !chapters.is_empty() {
        fields.insert("chapters".into(), Value::Array(chapters));
    }
    if catalog {
        return fields;
    }
    for (field, value) in [
        ("title", text(K::TrackTitle)),
        ("artist", text(K::TrackArtist)),
        ("album", text(K::AlbumTitle)),
        ("lyrics", text(K::Lyrics).or_else(|| text(K::UnsyncLyrics))),
    ] {
        if let Some(s) = value {
            fields.insert(field.into(), Value::from(s));
        }
    }
    for (field, key) in [("genre", K::Genre), ("mood", K::Mood)] {
        if let Some(values) = tags.iter().find_map(|tag| {
            let values: Vec<&str> = tag.get_strings(key).filter(|s| !s.is_empty()).collect();
            (!values.is_empty()).then_some(values)
        }) {
            fields.insert(field.into(), Value::from(values.join(", ")));
        }
    }
    if let Some(bpm) = text(K::Bpm)
        .or_else(|| text(K::IntegerBpm))
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
    {
        fields.insert("bpm".into(), number(bpm));
    }
    fields
}

fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

// As in music-metadata, a bare number is a linear power ratio. An explicit
// dB suffix denotes a logarithmic value. Invalid and unbounded values vanish.
fn ratio(text: &str) -> Option<(f64, f64)> {
    let text = text.trim();
    let unit = text
        .get(text.len().saturating_sub(2)..)
        .is_some_and(|s| s.eq_ignore_ascii_case("db"));
    let value = if unit {
        text[..text.len() - 2].trim_end()
    } else {
        text
    }
    .parse::<f64>()
    .ok()?;
    if !value.is_finite() {
        return None;
    }
    let (db, ratio) = if unit {
        (value, 10.0_f64.powf(value / 10.0))
    } else {
        (10.0 * value.log10(), value)
    };
    (ratio.is_finite() && ratio >= 0.0).then_some((db, ratio))
}

fn truncate(text: &str, units: usize) -> &str {
    let mut left = units;
    for (i, c) in text.char_indices() {
        if left < c.len_utf16() {
            return &text[..i];
        }
        left -= c.len_utf16();
    }
    text
}

fn clock_ms(time: &str) -> Option<u64> {
    let mut parts = time.rsplit(':');
    let seconds = parts.next()?.replace(',', ".").parse::<f64>().ok()?;
    let minutes = parts.next()?.parse::<u64>().ok()?;
    let hours = match parts.next() {
        None => 0,
        Some(h) if h.len() <= 3 && minutes < 60 => h.parse::<u64>().ok()?,
        _ => return None,
    };
    let ms = (hours * 3600 + minutes * 60) * 1000 + (seconds * 1000.0).round() as u64;
    (seconds < 60.0 && ms <= 604_800_000).then_some(ms)
}

fn chapters<'a>(comments: impl Iterator<Item = &'a str>) -> Vec<Value> {
    static MARKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(?:[-•*]\s*)?\[?([0-9]{1,5}:[0-9]{1,2}(?::[0-9]{2})?(?:[.,][0-9]{1,3})?)\]?(?:\s+[-–—:·]?\s*|[-–—:·]\s*)(.+)$"
    ).expect("chapter pattern")
    });
    static PRIVATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\|://|\S@\S").expect("privacy pattern"));
    let mut left = 65_536;
    let mut markers = BTreeMap::new();
    for comment in comments {
        let body = truncate(comment, left);
        left = left.saturating_sub(body.encode_utf16().count() + 1);
        for line in body.lines() {
            if let Some(pair) = MARKER.captures(line.trim())
                && let Some(ms) = clock_ms(&pair[1])
            {
                let title = truncate(pair.get(2).unwrap().as_str().trim(), 180);
                if !title.is_empty() {
                    markers.entry(ms).or_insert(title);
                }
            }
            if markers.len() >= 512 {
                break;
            }
        }
        if left == 0 || markers.len() >= 512 {
            break;
        }
    }
    markers
        .into_iter()
        .filter(|(_, title)| !PRIVATE.is_match(title))
        .map(|(ms, title)| json!({"time": number(ms as f64 / 1000.0), "title":title}))
        .collect()
}
