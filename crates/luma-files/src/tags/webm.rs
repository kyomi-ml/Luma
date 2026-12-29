//! WebM is outside Lofty's supported containers. Reuse the playback demuxer
//! for its track properties, comments, attachments and duration.
use super::{K, Metadata, Picture, Tag, fields, format_label};
use lofty::tag::{ItemValue, TagItem, TagType};
use std::{
    fs::File,
    io::{Read, Seek},
};
use symphonia::core::{
    codecs::audio::well_known::{CODEC_ID_OPUS, CODEC_ID_VORBIS},
    common::Limit,
    formats::{Attachment, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::{MetadataOptions, RawValue},
};

pub(super) fn key(name: &str) -> Option<K> {
    Some(match name.to_ascii_uppercase().as_str() {
        "TITLE" => K::TrackTitle,
        "ARTIST" => K::TrackArtist,
        "ALBUM" => K::AlbumTitle,
        "ALBUMARTIST" | "ALBUM_ARTIST" | "ALBUM ARTIST" => K::AlbumArtist,
        "DATE" | "DATE_RELEASED" | "DATE_RECORDED" | "YEAR" => K::RecordingDate,
        "TRACK" | "TRACKNUMBER" | "PART_NUMBER" => K::TrackNumber,
        "DISC" | "DISCNUMBER" => K::DiscNumber,
        "COMMENT" => K::Comment,
        "DESCRIPTION" => K::Description,
        "LYRICS" | "UNSYNCEDLYRICS" => K::Lyrics,
        "BPM" => K::Bpm,
        "MOOD" => K::Mood,
        "GENRE" => K::Genre,
        "COMPILATION" => K::FlagCompilation,
        "MUSICBRAINZ_ALBUMID" => K::MusicBrainzReleaseId,
        "REPLAYGAIN_ALBUM_GAIN" => K::ReplayGainAlbumGain,
        "REPLAYGAIN_TRACK_GAIN" => K::ReplayGainTrackGain,
        "REPLAYGAIN_ALBUM_PEAK" => K::ReplayGainAlbumPeak,
        "REPLAYGAIN_TRACK_PEAK" => K::ReplayGainTrackPeak,
        _ => return None,
    })
}

// Symphonia exposes Tags, but does not publish the segment's Info/Title.
// Read just that element in the bounded WebM header. Never search arbitrary
// packet or attachment bytes for apparent tag strings.
fn element(mut bytes: &[u8], wanted: u64) -> Option<&[u8]> {
    fn vint(bytes: &mut &[u8], is_id: bool) -> Option<u64> {
        let (&first, rest) = bytes.split_first()?;
        let extra = first.leading_zeros() as usize;
        if extra > if is_id { 3 } else { 7 } {
            return None;
        }
        let mut value = u64::from(if is_id {
            first
        } else {
            first & (0x7f >> extra)
        });
        let (more, rest) = rest.split_at_checked(extra)?;
        for &b in more {
            value = (value << 8) | u64::from(b);
        }
        *bytes = rest;
        Some(value)
    }
    while !bytes.is_empty() {
        let id = vint(&mut bytes, true)?;
        let length = usize::try_from(vint(&mut bytes, false)?).ok()?;
        if id == wanted {
            if wanted == 0x7ba9 && length > bytes.len() {
                return None;
            }
            return Some(&bytes[..bytes.len().min(length)]);
        }
        bytes = bytes.get(length..)?;
    }
    None
}

fn segment_title(file: &mut File) -> Option<String> {
    let mut prefix = Vec::new();
    file.take(128 * 1024).read_to_end(&mut prefix).ok()?;
    let segment = element(&prefix, 0x1853_8067)?;
    let info = element(segment, 0x1549_a966)?;
    let title = std::str::from_utf8(element(info, 0x7ba9)?)
        .ok()?
        .trim_end_matches('\0');
    (!title.is_empty()).then(|| title.to_owned())
}

pub fn read(mut file: File, catalog: bool) -> Option<Metadata> {
    let title = if !catalog {
        segment_title(&mut file)
    } else {
        None
    };
    file.rewind().ok()?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("webm");
    let options = MetadataOptions::default()
        .limit_visual_bytes(Limit::Maximum(if catalog { 0 } else { 12_000_000 }))
        .limit_tag_bytes(Limit::Maximum(16_777_216));
    let mut format = symphonia::default::get_probe()
        .probe(&hint, source, Default::default(), options)
        .ok()?;
    let track = format.default_track(TrackType::Audio)?;
    let params = track.codec_params.as_ref()?.audio()?;
    let codec = match params.codec {
        CODEC_ID_OPUS => "OPUS",
        CODEC_ID_VORBIS => "VORBIS",
        _ => "WEBM",
    };
    let info = format.media_info();
    let mut meta = Metadata {
        seconds: info
            .time_base
            .zip(info.duration)
            .and_then(|(base, duration)| base.calc_duration(duration))
            .map_or(0.0, |time| time.as_secs_f64()),
        format: format_label(codec, false, params.bits_per_sample, params.sample_rate),
        ..Default::default()
    };
    let mut tag = Tag::new(TagType::VorbisComments);
    let mut metadata = format.metadata();
    while let Some(revision) = metadata.current() {
        let containers = revision
            .per_track
            .iter()
            .map(|t| &t.metadata)
            .chain(std::iter::once(&revision.media));
        for group in containers {
            for item in &group.tags {
                let Some(key) = key(item.raw.key.rsplit('@').next()?) else {
                    continue;
                };
                if let RawValue::String(text) = &item.raw.value {
                    let text = if matches!(key, K::TrackNumber | K::DiscNumber) {
                        text.split('/').next().unwrap_or_default()
                    } else {
                        text.as_str()
                    };
                    tag.push_unchecked(TagItem::new(key, ItemValue::Text(text.into())));
                }
            }
            if !catalog && meta.picture.is_none() {
                meta.picture = group
                    .visuals
                    .iter()
                    .find_map(|v| Picture::new(v.media_type.as_deref()?, &v.data));
            }
        }
        if metadata.pop().is_none() {
            break;
        }
    }
    meta.fields = fields(&[&tag], catalog);
    if let Some(title) = title {
        meta.fields.entry("title").or_insert_with(|| title.into());
    }
    if !catalog && meta.picture.is_none() {
        meta.picture = format.attachments().iter().find_map(|a| match a {
            Attachment::File(f) => Picture::new(f.media_type.as_deref()?, &f.data),
            _ => None,
        });
    }
    Some(meta)
}
