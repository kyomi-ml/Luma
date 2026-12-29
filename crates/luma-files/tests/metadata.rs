use luma_files::{Files, Library};
use serde_json::{Value, json};
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn native_picker_and_folder_accept_aiff_and_aif_with_classic_text_chunks() {
    let tmp = tempdir().unwrap();
    let mut body = b"AIFFCOMM".to_vec();
    body.extend(18_u32.to_be_bytes());
    body.extend(1_u16.to_be_bytes());
    body.extend(44_100_u32.to_be_bytes());
    body.extend(16_u16.to_be_bytes());
    // Sample rate as the 80-bit extended float required by AIFF.
    body.extend([0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
    body.extend(b"NAME");
    body.extend(6_u32.to_be_bytes());
    body.extend(b"Sample");
    body.extend(b"AUTH");
    body.extend(4_u32.to_be_bytes());
    body.extend(b"Nova");
    body.extend(b"SSND");
    body.extend(88_208_u32.to_be_bytes());
    body.resize(body.len() + 88_208, 0);
    let mut data = b"FORM".to_vec();
    data.extend((body.len() as u32).to_be_bytes());
    data.extend(body);
    let lib = Library::new(tmp.path().into(), Files::default());
    for extension in ["aif", "AIFF"] {
        let path = tmp.path().join(format!("silent.{extension}"));
        fs::write(&path, &data).unwrap();
        let result = lib
            .call("pick", &[json!("files"), json!([path])], None)
            .await
            .unwrap();
        let track = &result["items"][0];
        assert_eq!(track["format"], "AIFF · Lossless · 16 бит · 44,1 кГц");
        assert_eq!(track["seconds"], 1.0);
        assert_eq!(track["title"], "Sample");
        assert_eq!(track["artist"], "Nova");
        let work = json!({"root":tmp.path(),"id":"synthetic","mode":"add","paths":[path]});
        let folder = lib
            .call("__folder", &[json!("scan"), work], None)
            .await
            .unwrap();
        assert_eq!(folder[0]["track"]["digest"], track["digest"]);
        assert_eq!(folder[0]["track"]["format"], track["format"]);
    }
}

// ID3v2.3 text, one embedded PNG and three silent MPEG frames, matching
// scripts/catalog-fixture.mjs without any external music or metadata.
fn tagged_mp3(art: &[u8]) -> Vec<u8> {
    let mut frames = Vec::new();
    let mut frame = |id: &str, data: &[u8]| {
        frames.extend(id.as_bytes());
        frames.extend((data.len() as u32).to_be_bytes());
        frames.extend([0, 0]);
        frames.extend(data);
    };
    for (id, text) in [
        ("TIT2", "Sample"),
        ("TPE1", "Guest"),
        ("TPE2", "Host"),
        ("TALB", "Test"),
        ("TRCK", "07/12"),
        ("TPOS", "2/3"),
        ("TYER", "2021"),
        ("TCMP", "1"),
        ("TXXX", "mood\0calm"),
        ("TXXX", "BPM\x00120"),
    ] {
        frame(id, format!("\0{text}").as_bytes());
    }
    let mut picture = b"\0image/png\0\x03\0".to_vec();
    picture.extend(art);
    frame("APIC", &picture);
    let mut result = b"ID3\x03\0\0".to_vec();
    for shift in [21, 14, 7, 0] {
        result.push(((frames.len() >> shift) & 127) as u8);
    }
    result.extend(frames);
    for _ in 0..3 {
        let start = result.len();
        result.resize(start + 417, 0);
        result[start..start + 4].copy_from_slice(&[255, 251, 144, 0]);
    }
    result
}

fn flac(comments: &[&str]) -> Vec<u8> {
    let mut output = vec![0_u8; 42];
    output[..4].copy_from_slice(b"fLaC");
    output[7] = 34;
    output[8..12].copy_from_slice(&[16, 0, 16, 0]);
    // 96 kHz, stereo, 24 bits, 192,000 silent samples in STREAMINFO.
    let stream = (96_000_u64 << 44) | (1 << 41) | (23 << 36) | 192_000;
    output[18..26].copy_from_slice(&stream.to_be_bytes());
    let mut block = Vec::from(4_u32.to_le_bytes());
    block.extend(b"test");
    block.extend((comments.len() as u32).to_le_bytes());
    for text in comments {
        block.extend((text.len() as u32).to_le_bytes());
        block.extend(text.as_bytes());
    }
    output.push(0x84);
    output.extend(&(block.len() as u32).to_be_bytes()[1..]);
    output.extend(block);
    output
}

#[tokio::test]
async fn id3_tags_cover_binding_and_refresh_preserve_file_identity() {
    let tmp = tempdir().unwrap();
    let data = tmp.path();
    let path = data.join("sample.mp3");
    let art = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\0\0\0";
    fs::write(&path, tagged_mp3(art)).unwrap();
    let files = Files::default();
    files.write().unwrap().insert("clip".into(), path.clone());
    let lib = Library::new(data.into(), files);
    let pick = || lib.call_owned("pick", vec![json!("files"), json!([path])], None);
    let picked = pick().await.unwrap();
    let track = &picked["items"][0];
    assert_eq!(track["file"], "clip");
    assert_eq!(track["id"], "local-clip");
    assert_eq!(track["title"], "Sample");
    assert_eq!(track["titleFromFile"], false);
    assert_eq!(track["artist"], "Guest");
    assert_eq!(track["album"], "Test");
    assert_eq!(track["mood"], "calm");
    assert_eq!(track["bpm"], 120);
    assert_eq!(track["format"], "MPEG 1 LAYER 3 · 44,1 кГц");
    assert!((track["seconds"].as_f64().unwrap() - 0.0783673469387755).abs() < 1e-8);
    let key = track["cover"]
        .as_str()
        .unwrap()
        .strip_prefix("nm://app/files/")
        .unwrap();
    assert!(key.starts_with("art-") && key.len() == 68);
    assert_eq!(
        picked["bindings"][key],
        json!(data.join(format!("{key}.png")))
    );
    assert_eq!(
        fs::read(picked["bindings"][key].as_str().unwrap()).unwrap(),
        art
    );
    assert_eq!(pick().await.unwrap(), picked);
    assert_eq!(fs::read_dir(data).unwrap().count(), 2);
    let catalog = lib
        .call("readCatalogTags", &[json!(["clip"])], None)
        .await
        .unwrap();
    assert_eq!(
        catalog,
        json!([{"albumArtist":"Host","trackNumber":7,"discNumber":2,"year":2021,"compilation":true}])
    );
    for (field, value) in catalog[0].as_object().unwrap() {
        assert_eq!(track[field], *value);
    }
    let work = json!({"root":data,"id":"x","mode":"add","paths":[path]});
    let folder = lib
        .call("__folder", &[json!("scan"), work], None)
        .await
        .unwrap();
    assert_eq!(folder[0]["art"]["key"], key);
    assert_eq!(folder[0]["art"]["path"], picked["bindings"][key]);
    assert_eq!(folder[0]["track"]["cover"], track["cover"]);
}

#[tokio::test]
async fn vorbis_comments_replaygain_lyrics_and_private_chapter_filtering() {
    let tmp = tempdir().unwrap();
    let file = tmp.path().join("album.flac");
    let files = Files::default();
    files.write().unwrap().insert("test".into(), file.clone());
    let tags = [
        "TITLE=Тест",
        "ARTIST=Исполнитель",
        "ALBUM=Альбом",
        "ALBUMARTIST= Автор ",
        "MUSICBRAINZ_ALBUMID= release-id ",
        "DISCNUMBER=2",
        "TRACKNUMBER=7",
        "DATE=2025-03-20",
        "COMPILATION=1",
        "BPM=120.5",
        "GENRE=Jazz",
        "MOOD=Спокойно",
        "LYRICS=[00:00] Test",
        "REPLAYGAIN_TRACK_GAIN=-6.00 dB",
        "REPLAYGAIN_TRACK_PEAK=0.8000",
        "REPLAYGAIN_ALBUM_GAIN=+2.00 dB",
        "REPLAYGAIN_ALBUM_PEAK=0.9000",
        "COMMENT=Private note\n00:55 Part 2\n[00:00] Part 1\n00:55 Duplicate\n01:00 https://invalid.example\n01:01 C:\\private\n01:03 a@b.test\n12:61 Invalid",
        "DESCRIPTION=1:02:03.25 · Long",
    ];
    fs::write(&file, flac(&tags)).unwrap();
    let lib = Library::new(tmp.path().into(), files);
    let read = || lib.call_owned("readCatalogTags", vec![json!(["test"])], None);
    let catalog = read().await.unwrap();
    let expected = json!({
        "albumArtist":"Автор","mbReleaseId":"release-id","year":2025,"discNumber":2,"trackNumber":7,"compilation":true,
        "replayGain":{"track":{"db":-6,"peak":0.8},"album":{"db":2,"peak":0.9}},
        "chapters":[{"time":0,"title":"Part 1"},{"time":55,"title":"Part 2"},{"time":3723.25,"title":"Long"}],
    });
    assert_eq!(catalog[0], expected);
    let pick = lib
        .call("pick", &[json!("files"), json!([file])], None)
        .await
        .unwrap();
    let track = &pick["items"][0];
    assert_eq!(track["title"], "Тест");
    assert_eq!(track["artist"], "Исполнитель");
    assert_eq!(track["album"], "Альбом");
    assert_eq!(track["lyrics"], "[00:00] Test");
    assert_eq!(track["genre"], "Jazz");
    assert_eq!(track["mood"], "Спокойно");
    assert_eq!(track["bpm"], 120.5);
    assert_eq!(track["format"], "FLAC · Hi-Res · 24 бит · 96 кГц");
    for (field, value) in expected.as_object().unwrap() {
        assert_eq!(track[field], *value);
    }
    assert!(!pick.to_string().contains("Private note"));

    let long = format!("ALBUMARTIST={}", "🙂".repeat(257));
    fs::write(
        &file,
        flac(&[
            &long,
            "REPLAYGAIN_TRACK_GAIN=61 dB",
            "REPLAYGAIN_ALBUM_GAIN=nan",
            "REPLAYGAIN_TRACK_PEAK=0.5",
            "REPLAYGAIN_ALBUM_PEAK=0.3",
            "COMMENT=no timing",
        ]),
    )
    .unwrap();
    assert_eq!(read().await.unwrap(), json!([{}]));
    fs::write(
        &file,
        flac(&[
            "REPLAYGAIN_TRACK_GAIN=1",
            "REPLAYGAIN_TRACK_PEAK=0",
            "REPLAYGAIN_ALBUM_GAIN=-60 dB",
            "REPLAYGAIN_ALBUM_PEAK=bad",
        ]),
    )
    .unwrap();
    let replay: Value = read().await.unwrap();
    assert_eq!(
        replay[0]["replayGain"],
        json!({"track":{"db":0},"album":{"db":-60}})
    );
}
