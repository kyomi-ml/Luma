use super::*;

fn state() -> Snapshot {
    Snapshot::parse(json!({
        "epoch": 3, "serial": 2, "revision": 4,
        "status": "playing", "title": "Signal", "artist": "Studio", "album": "Glass",
        "duration": 120.5, "position": 16.4, "rate": 1.25, "canSeek": true,
        "canPrevious": true, "canNext": false, "canPause": true
    }))
    .unwrap()
}

#[test]
fn current_line_is_a_display_override_only_while_playing() {
    let data = json!({
        "epoch": 3, "serial": 2, "revision": 4, "status": "playing",
        "title":"Signal","artist":"Studio","line":"Caption 1?"
    });
    let active = Snapshot::parse(data.clone()).unwrap();
    assert_eq!(active.display_artist(), "Caption 1?");
    assert_eq!(active.artist, "Studio");
    for (field, value, expected) in [
        ("status", json!("paused"), "Studio"),
        ("status", json!("loading"), "Studio"),
        ("status", json!("stopped"), ""),
        ("private", json!(true), ""),
        ("line", json!("https://example.test/"), "Studio"),
        ("line", json!(""), "Studio"),
    ] {
        let mut next = data.clone();
        next[field] = value;
        let next = Snapshot::parse(next).unwrap();
        assert!(next.line.is_empty());
        assert_eq!(next.display_artist(), expected);
    }
}

#[test]
fn old_profile_timeline_and_art_are_rejected() {
    let current = state();
    let mut next = current.clone();
    assert!(!current.accepts(&current));
    next.revision += 1;
    assert!(current.accepts(&next));
    next.serial -= 1;
    assert!(!current.accepts(&next));
    next.epoch += 1;
    assert!(!current.accepts(&next));
    assert!(current.accepts_art(3, 2));
    assert!(!current.accepts_art(1, 2));
    assert!(!current.accepts_art(3, 1));
    assert!(!Snapshot::default().accepts_art(0, 0));
}

#[test]
fn profile_unmount_clears_all_controls_before_reopen() {
    let active = state();
    let disposed = Snapshot::parse(json!({
        "epoch": 3, "serial": 3, "revision": 5, "private": true, "status": "stopped"
    }))
    .unwrap();
    assert!(active.accepts(&disposed));
    assert_eq!(disposed.title, "Luma");
    assert!(!disposed.accepts(&active));
    assert!(!disposed.accepts_art(3, 2));
    assert!(!disposed.accepts_art(3, 3));
    assert!(thumbbar::buttons(&disposed).iter().all(|key| !key.enabled));
}

#[test]
fn privacy_is_enforced_after_ipc() {
    let hidden = Snapshot::parse(json!({
        "epoch": 3, "serial": 3, "revision": 5, "private": true, "status": "playing",
        "title": "Old title", "artist": "Name", "album": "Album"
    }))
    .unwrap();
    assert_eq!(hidden.title, "Luma");
    assert!(hidden.artist.is_empty() && hidden.album.is_empty());
    assert!(!hidden.accepts_art(3, 3));
    let no_title = Snapshot::parse(json!({
        "epoch": 3, "serial": 4, "revision": 6, "status": "paused",
        "title": "C:\\Private\\demo.wav", "artist": "artist", "album": "album"
    }))
    .unwrap();
    assert_eq!(no_title.title, "Luma");
    assert!(no_title.artist.is_empty());
    assert!(
        Snapshot::parse(json!({"epoch":1, "serial":1, "revision":1, "status":"invalid"})).is_none()
    );
    assert!(
        Snapshot::parse(json!({"epoch":1, "serial":1, "revision":1, "status":"playing", "rate":0}))
            .is_none()
    );
}

#[test]
fn capability_and_position_bounds() {
    let view = state();
    assert_eq!(view.action(Command::Next), None);
    assert_eq!(view.action(Command::Play), None);
    assert_eq!(view.action(Command::Pause), Some(("pause", None)));
    assert_eq!(view.action(Command::Toggle), Some(("toggle", None)));
    assert_eq!(
        view.action(Command::Seek(999.0)),
        Some(("seek", Some(120.5)))
    );
    assert_eq!(view.action(Command::Seek(f64::NAN)), None);
    assert_eq!(smtc::time(4.567).Duration, 45_670_000);
    let stopped = Snapshot::default();
    assert_eq!(stopped.action(Command::Seek(12.0)), None);
    assert_eq!(stopped.action(Command::Toggle), None);
}

#[test]
fn rejects_unbounded_or_forged_cover_images() {
    assert!(smtc::png("AAAA").is_none());
    assert!(smtc::png(&"A".repeat(450000)).is_none());
}

#[test]
fn toolbar_owns_only_its_command_ids() {
    use windows::Win32::UI::Shell::THBN_CLICKED;
    let clicked = (THBN_CLICKED as usize) << 16;
    assert_eq!(thumbbar::command(clicked | 0x3f31), Some(Command::Previous));
    assert_eq!(thumbbar::command(clicked | 0x3f32), Some(Command::Toggle));
    assert_eq!(thumbbar::command(clicked | 0x3f33), Some(Command::Next));
    assert_eq!(thumbbar::command(0x3f32), None);
    assert_eq!(thumbbar::command(clicked | 1), None);
    let keys = thumbbar::buttons(&state());
    assert_eq!(keys[1].tip, "Пауза");
    assert!(keys[1].enabled);
    assert!(!keys[2].enabled);
    let paused = Snapshot {
        can_play: true,
        can_pause: false,
        en: true,
        ..state()
    };
    assert_eq!(thumbbar::buttons(&paused)[1].tip, "Play");
    for key in keys {
        let pixels = thumbbar::pixels(key.icon);
        let count = pixels.chunks_exact(4).filter(|px| px[3] > 170).count();
        assert!((100..700).contains(&count));
        assert!(
            pixels
                .chunks_exact(4)
                .all(|px| px[0] == px[1] && px[1] == px[2] && px[2] <= px[3])
        );
    }
}
