//! Synthetic assets only. No output device or user folder is opened.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{Rgb, RgbImage};
use std::fs;
use uuid::Uuid;

struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("luma-background-test-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        if self.0.parent() == Some(std::env::temp_dir().as_path())
            && self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("luma-background-test-")
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn photo_selection_is_local_reversible_and_scoped() {
    let tmp = Folder::new();
    let input = tmp.0.join("fixture.png");
    let source = RgbImage::from_pixel(19, 17, Rgb([202, 174, 55]));
    source.save(&input).unwrap();
    let data = fs::read(&input).unwrap();
    let pending = storage::prepare(&tmp.0, 12, &input).unwrap();
    let temp = pending.asset.path.clone();
    assert!(temp.is_file());
    assert_eq!(pending.frame.size, [19, 17]);
    drop(pending);
    assert!(!temp.exists());
    let saved = storage::prepare(&tmp.0, 12, &input).unwrap();
    let id = saved.asset.id.clone();
    saved.asset.commit();
    drop(saved);
    assert!(storage::load(&tmp.0, 13, &id).is_err());
    assert!(storage::load(&tmp.0, 12, "../fixture").is_err());
    assert!(storage::load(&tmp.0, 12, "").is_err());
    let active = storage::load(&tmp.0, 12, &id).unwrap();
    assert_eq!(active.frame.size, [19, 17]);
    assert_eq!(active.frame.pixels[0].to_array(), [202, 174, 55, 255]);
    drop(active);
    storage::forget(&tmp.0, 12, &id).unwrap();
    assert!(storage::load(&tmp.0, 12, &id).is_err());
    assert_eq!(fs::read(input).unwrap(), data);
}
#[test]
fn rejects_fake_payloads_before_decode_and_detects_stale_session() {
    let tmp = Folder::new();
    let fake = tmp.0.join("fake.mp4");
    fs::write(&fake, b"not a real media file").unwrap();
    assert!(storage::prepare(&tmp.0, 1, &fake).is_err());
    let file = fs::File::create(&fake).unwrap();
    file.set_len(65 * 1024 * 1024).unwrap();
    drop(file);
    assert!(storage::prepare(&tmp.0, 1, &fake).is_err());
    let state = State::default();
    assert!(state.current(1, 0).is_ok());
    assert!(state.current(2, 0).is_err());
    state.reset();
    assert!(state.current(1, 0).is_err());
    assert!(state.current(2, 1).is_ok());
}
#[test]
fn graphics_guard_ignores_a_clean_shutdown_and_recovers_after_two_failures() {
    let tmp = Folder::new();
    let mut guard = probe::Probe::default();
    assert!(!guard.run(&tmp.0, "begin"));
    drop(guard);
    let mut guard = probe::Probe::default();
    assert!(!guard.run(&tmp.0, "begin"));
    assert!(!guard.run(&tmp.0, "failed"));
    assert!(!guard.run(&tmp.0, "begin"));
    assert!(guard.run(&tmp.0, "failed"));
    assert!(guard.run(&tmp.0, "begin"));
    assert!(!guard.run(&tmp.0, "clear"));
    assert!(!guard.run(&tmp.0, "begin"));
}

// Synthetic 0.4-second H.264 baseline clip with no audio stream. 64 × 48,
// ten frames per second, red top half and blue bottom half. Encoding the
// 921 bytes inline lets CI test the actual decoder without invoking FFmpeg.
const FIXTURE: &str = concat!(
    "AAAAIGZ0eXBpc29tAAACAGlzb21pc28yYXZjMW1wNDEAAAAIZnJlZQAAAGVtZGF0AAAAO2WIhA//",
    "//wRRQABDF8cAARUY4AAoUScnJ//H+CQFQoABHxAABAhAAEARCAACAwAAVNbW1mgrjmpaWlwAAAA",
    "BkGaID/GwAAAAAZBmkA7xsAAAAAGQZpgN8bAAAADDG1vb3YAAABsbXZoZAAAAAAAAAAAAAAAAAAA",
    "A+gAAAGQAAEAAAEAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAAAAAQAAAAAAAAAAAAAAAAAAQAAA",
    "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAIAAAJbdHJhawAAAFx0a2hkAAAAAwAAAAAAAAAA",
    "AAAAAQAAAAAAAAGQAAAAAAAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAAAAAQAAAAAAAAAAAAAA",
    "AAAAQAAAAABAAAAAMAAAAAAAJGVkdHMAAAAcZWxzdAAAAAAAAAABAAABkAAAAAAAAQAAAAAB021k",
    "aWEAAAAgbWRoZAAAAAAAAAAAAAAAAAAAKAAAABAAVcQAAAAAAC1oZGxyAAAAAAAAAAB2aWRlAAAA",
    "AAAAAAAAAAAAVmlkZW9IYW5kbGVyAAAAAX5taW5mAAAAFHZtaGQAAAABAAAAAAAAAAAAAAAkZGlu",
    "ZgAAABxkcmVmAAAAAAAAAAEAAAAMdXJsIAAAAAEAAAE+c3RibAAAALZzdHNkAAAAAAAAAAEAAACm",
    "YXZjMQAAAAAAAAABAAAAAAAAAAAAAAAAAAAAAABAADAASAAAAEgAAAAAAAAAAQxMYXZjIGxpYngy",
    "NjQAAAAAAAAAAAAAAAAAAAAAAAAAABj//wAAACxhdmNDAULACv/hABVnQsAK2hHsBEAAAAMAQAAA",
    "BQPEiagBAARozg/IAAAAEHBhc3AAAAABAAAAAQAAABRidHJ0AAAAAAAAB0QAAAAAAAAAGHN0dHMA",
    "AAAAAAAAAQAAAAQAAAQAAAAAFHN0c3MAAAAAAAAAAQAAAAEAAAAcc3RzYwAAAAAAAAABAAAAAQAA",
    "AAQAAAABAAAAJHN0c3oAAAAAAAAAAAAAAAQAAAA/AAAACgAAAAoAAAAKAAAAFHN0Y28AAAAAAAAA",
    "AQAAADAAAAA9dWR0YQAAADVtZXRhAAAAAAAAACFoZGxyAAAAAAAAAABtZGlyYXBwbAAAAAAAAAAA",
    "AAAAAAhpbHN0",
);
#[test]
fn actual_media_foundation_rgb_orientation_timing_and_cancel() {
    let tmp = Folder::new();
    let input = tmp.0.join("video.mp4");
    fs::write(&input, STANDARD.decode(FIXTURE).unwrap()).unwrap();
    let pending = storage::prepare(&tmp.0, 1, &input).unwrap();
    assert_eq!(pending.frame.size, [64, 48]);
    let top = pending.frame.pixels[32 + 64 * 8];
    let bottom = pending.frame.pixels[32 + 64 * 36];
    assert!(
        top.r() > 200 && top.b() < 45 && bottom.b() > 200 && bottom.r() < 45,
        "{top:?} {bottom:?}"
    );
    let stop = AtomicBool::new(false);
    let mut count = 0;
    let first = std::time::Instant::now();
    video::play(&pending.asset.path, &stop, |frame| {
        assert_eq!(frame.size, [64, 48]);
        count += 1;
        if count == 5 {
            stop.store(true, Ordering::Release);
        }
        true
    })
    .unwrap();
    assert_eq!(count, 5);
    assert!(first.elapsed() >= Duration::from_millis(330));
    let state = State::default();
    let id = pending.asset.id.clone();
    state.current(4, 0).unwrap().preview = Some(pending.into());
    assert!(state.take_frame().unwrap().preview);
    assert!(state.take_frame().is_none());
    let (a, cancel) = state.current(4, 0).unwrap().motion(&id, 1).unwrap();
    assert!(state.current(4, 0).unwrap().motion("", 0).is_none());
    assert!(!cancel.load(Ordering::Acquire));
    state.current(4, 0).unwrap().apply(&id).unwrap();
    state.current(4, 0).unwrap().motion("", 2);
    assert!(cancel.load(Ordering::Acquire));
    assert!(a.path.is_file());
    drop(a);
}
fn stored_marker(tmp: &Folder, marker: &str) -> (crate::Database, PathBuf, i64, u64) {
    let v5 = tmp.0.join("v5");
    fs::create_dir(&v5).unwrap();
    let mut hub = crate::store::profiles::Hub::default();
    let info = hub.run(&v5, "profileOpen", json!({"snapshot":{}})).unwrap();
    let owner = info["owner"].as_i64().unwrap();
    let epoch = info["epoch"].as_u64().unwrap();
    hub.run(
        &v5,
        "storageWrite",
        json!({"epoch":epoch,"value":{"settings":{"materialId":marker}}}),
    )
    .unwrap();
    (Arc::new(Mutex::new(hub)), v5, owner, epoch)
}

#[test]
fn material_permission_is_bound_to_the_selected_sqlite_profile_and_marker() {
    let tmp = Folder::new();
    let id = Uuid::new_v4().to_string();
    let (db, v5, owner, epoch) = stored_marker(&tmp, &id);
    let mut hub = db.lock().unwrap();
    assert!(hub.matches_material(epoch, owner, &id));
    assert!(!hub.matches_material(epoch, owner + 1, &id));
    assert!(!hub.matches_material(epoch + 1, owner, &id));
    assert!(!hub.matches_material(epoch, owner, "unrelated"));
    hub.run(
        &v5,
        "storageWrite",
        json!({"epoch":epoch,"value":{"settings":{"materialId":null}}}),
    )
    .unwrap();
    assert!(!hub.matches_material(epoch, owner, &id));
    hub.run(
        &v5,
        "storageWrite",
        json!({"epoch":epoch,"value":{"settings":{"materialId":id}}}),
    )
    .unwrap();
    let other = hub
        .run(&v5, "profileOpen", json!({"account":{"uid":872}}))
        .unwrap();
    assert!(!hub.matches_material(epoch, owner, &id));
    assert!(!hub.matches_material(
        other["epoch"].as_u64().unwrap(),
        other["owner"].as_i64().unwrap(),
        &id
    ));
}

#[tokio::test]
async fn classic_background_upload_is_atomic_bounded_and_reversible() {
    let tmp = Folder::new();
    let marker = Uuid::new_v4().to_string();
    let (db, v5, owner, epoch) = stored_marker(&tmp, &marker);
    let root = v5.with_file_name("v6");
    let send = |data| migrate_background(db.clone(), root.clone(), data);
    let mut random = 17u32;
    let photo = RgbImage::from_fn(384, 288, |_, _| {
        let pixel = std::array::from_fn(|_| {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            random as u8
        });
        Rgb(pixel)
    });
    let mut webp = std::io::Cursor::new(Vec::new());
    photo.write_to(&mut webp, image::ImageFormat::WebP).unwrap();
    let bytes = webp.into_inner();
    const PACKET: usize = 192 * 1024;
    assert!(bytes.len() > PACKET);
    let photo_begin = json!({"op":"begin","owner":owner,"epoch":epoch,"marker":marker,"mime":"image/webp","size":bytes.len()});
    for (field, invalid) in [
        ("mime", json!("text/html")),
        ("size", json!(16 * 1024 * 1024 + 1)),
        ("size", json!(0)),
        ("marker", json!("../private")),
        ("owner", json!(owner + 1)),
        ("epoch", json!(epoch + 1)),
        ("path", json!("arbitrary")),
    ] {
        let mut bad = photo_begin.clone();
        bad[field] = invalid;
        assert!(send(bad).await.is_err());
    }
    assert!(!root.join("appearance").exists());
    let folder = root.join("appearance").join(owner.to_string());
    let empty = || fs::read_dir(&folder).unwrap().next().is_none();
    for op in ["cancel", "bad_offset", "truncated", "bad_payload", "finish"] {
        let ticket = send(photo_begin.clone()).await.unwrap();
        assert!(ticket.is_string());
        assert!(
            send(json!({"op":"cancel","ticket":"not-current"}))
                .await
                .is_err()
        );
        let next = match op {
            "bad_offset" => {
                json!({"op":"chunk","ticket":ticket,"offset":1,"data":STANDARD.encode(&bytes[..PACKET])})
            }
            "truncated" => json!({"op":"chunk","ticket":ticket,"offset":0,"data":"AA=="}),
            "bad_payload" => {
                json!({"op":"chunk","ticket":ticket,"offset":0,"data":STANDARD.encode(vec![0;PACKET])})
            }
            _ => json!({"op":op,"ticket":ticket}),
        };
        assert_eq!(send(next).await.is_ok(), op == "cancel");
        assert!(empty());
    }
    let ticket = send(photo_begin.clone()).await.unwrap();
    for (index, data) in bytes.chunks(PACKET).enumerate() {
        let offset = index * PACKET;
        let reply = send(
            json!({"op":"chunk","ticket":ticket,"offset":offset,"data":STANDARD.encode(data)}),
        )
        .await
        .unwrap();
        assert_eq!(reply, offset + data.len());
        assert!(storage::load(&root, owner, &marker).is_err());
    }
    assert_eq!(
        send(json!({"op":"finish","ticket":ticket})).await.unwrap(),
        true
    );
    let saved = storage::load(&root, owner, &marker).unwrap();
    assert_eq!(saved.frame.size, [384, 288]);
    assert_eq!(
        saved.frame.pixels[0].to_array()[..3],
        photo.get_pixel(0, 0).0
    );
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    let original = fs::read(&saved.asset.path).unwrap();
    assert_eq!(send(photo_begin.clone()).await.unwrap(), Value::Null);
    assert_eq!(fs::read(&saved.asset.path).unwrap(), original);
    assert!(storage::load(&root, owner + 1, &marker).is_err());
    drop(saved);
    let second = Uuid::new_v4().to_string();
    let save = |id: &str| {
        db.lock()
            .unwrap()
            .run(
                &v5,
                "storageWrite",
                json!({"epoch":epoch,"value":{"settings":{"materialId":id}}}),
            )
            .unwrap()
    };
    save(&second);
    let video = STANDARD.decode(FIXTURE).unwrap();
    let movie_begin = json!({"op":"begin","owner":owner,"epoch":epoch,"marker":second,"mime":"video/mp4","size":video.len()});
    for change in [true, false] {
        let ticket = send(movie_begin.clone()).await.unwrap();
        send(json!({"op":"chunk","ticket":ticket,"offset":0,"data":STANDARD.encode(&video)}))
            .await
            .unwrap();
        if change {
            save(&marker);
        }
        let result = send(json!({"op":"finish","ticket":ticket})).await;
        assert_eq!(result.is_err(), change);
        if change {
            assert!(storage::load(&root, owner, &second).is_err());
            save(&second);
        }
    }
    let movie = storage::load(&root, owner, &second).unwrap();
    assert_eq!(movie.frame.size, [64, 48]);
    assert_eq!(fs::read(&movie.asset.path).unwrap(), video);
    assert_eq!(fs::read_dir(folder).unwrap().count(), 2);
}
