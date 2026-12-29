mod common;

use common::{File, event, started, until, wav};
use luma_engine::{AudioError, Config, Engine, Event, Sleep, Source, Track};
use serde_json::json;
use std::time::Duration;

#[test]
fn reading_changed_meter_values_never_consumes_the_events_or_prior_snapshot() {
    let e = Engine::silent(48000).unwrap();
    e.restore_device(None).unwrap();
    let observed = until(&e, |s| s.diagnostics.device.is_some());
    let first = e.poll_snapshot().expect("first device publication");
    assert_eq!(first.diagnostics.device, observed.diagnostics.device);
    assert!(e.poll_snapshot().is_none());
    assert_eq!(e.snapshot().diagnostics.device, first.diagnostics.device);
    event(&e, |x| matches!(x, Event::DevicesUpdated));
    e.volume(0.13).unwrap();
    e.volume(0.38).unwrap();
    until(&e, |s| s.diagnostics.volume == 0.38);
    assert_eq!(e.poll_snapshot().unwrap().diagnostics.volume, 0.38);
    assert!(e.poll_snapshot().is_none());
}

#[test]
fn rejects_bad_inputs_without_starting_output() {
    assert!(matches!(Engine::silent(0), Err(AudioError::InvalidValue)));
    let e = Engine::silent(48000).unwrap();
    for level in [f32::NAN, -1., 1.01, f32::INFINITY] {
        assert_eq!(e.volume(level), Err(AudioError::InvalidValue));
    }
    assert_eq!(e.seek(f64::NAN), Err(AudioError::InvalidValue));
    assert_eq!(
        e.play(Track::new(
            1,
            Source::LocalUrl("https://outside.invalid/signed".into())
        )),
        Err(AudioError::InvalidSource)
    );
    assert_eq!(e.play_cue("random/path"), Err(AudioError::InvalidValue));
    e.play_cue("app_open").unwrap();
    e.refresh_devices().unwrap();
    event(&e, |x| matches!(x, Event::DevicesUpdated));
    let devices = e.devices();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].id, "luma.silent");
    assert!(devices[0].is_default);
    assert_eq!(e.snapshot().diagnostics.rate, 0);
    e.set_device(Some(devices[0].id.clone())).unwrap();
    event(&e, |x| {
        matches!(
            x,
            Event::DeviceChanged {
                device: Some(_),
                ..
            }
        )
    });
    e.set_device(Some("missing".into())).unwrap();
    event(&e, |x| {
        matches!(
            x,
            Event::OutputFailed {
                error: AudioError::Device,
            }
        )
    });
    assert_eq!(e.snapshot().diagnostics.device, Some(devices[0].clone()));
}

#[test]
fn rejected_output_switch_keeps_the_current_recording_and_position() {
    let f = File::new(wav(48_000, 2, 48_000 * 3));
    let e = Engine::silent(48_000).unwrap();
    e.play(f.track(1000)).unwrap();
    started(&e, 1000);
    let before = until(&e, |s| s.elapsed > 0.08 && s.playing);
    e.set_device(Some("missing".into())).unwrap();
    event(&e, |x| {
        matches!(
            x,
            Event::OutputFailed {
                error: AudioError::Device
            }
        )
    });
    let after = until(&e, |s| s.elapsed > before.elapsed + 0.08);
    assert_eq!(after.serial, before.serial);
    assert!(after.playing);
    assert_eq!(after.diagnostics.device, before.diagnostics.device);
}

#[test]
fn mono_resampling_tag_normalization_pause_seek_and_resume() {
    let f = File::new(wav(44100, 1, 44100 * 4));
    let e = Engine::silent(48000).unwrap();
    let mut track = f.track(8);
    track.meta = json!({"replayGain":{"track":{"db":-6}}});
    e.configure(Config::from_json(
        &json!({"normalize":true,"replayGain":"album"}),
        &json!({"peq":[{"hz":1333,"db":3,"q":1}]}),
    ))
    .unwrap();
    e.volume(0.55).unwrap();
    e.play(track).unwrap();
    started(&e, 8);
    let s = until(&e, |s| s.playing && s.elapsed > 0.08 && s.peak[0] > 0.);
    assert_eq!(s.serial, 8);
    assert_eq!(s.duration, 4.);
    assert_eq!(s.diagnostics.source_rate, 44100);
    assert_eq!(s.diagnostics.source_channels, 1);
    assert_eq!(s.diagnostics.rate, 48000);
    assert_eq!(s.diagnostics.bits, 16);
    assert_eq!(s.diagnostics.level, "track");
    assert!((s.diagnostics.gain - 0.501187).abs() < 0.0001);
    assert_eq!(s.diagnostics.filters, 1);
    assert_eq!(s.diagnostics.preamp, -3.);
    assert_eq!(s.diagnostics.volume, 0.55);
    assert!(s.spectrum.iter().any(|&v| v > 0.4));
    assert_eq!(s.peak[0], s.peak[1]);
    e.pause().unwrap();
    let paused = until(&e, |s| {
        !s.playing && !s.loading && s.diagnostics.buffered_ms == 0
    });
    std::thread::sleep(Duration::from_millis(95));
    assert!((e.snapshot().elapsed - paused.elapsed).abs() < 0.005);
    e.seek(3.55).unwrap();
    let sought = until(&e, |s| (s.elapsed - 3.55).abs() < 0.001);
    assert!(!sought.playing);
    e.resume().unwrap();
    until(&e, |s| s.playing && s.elapsed > 3.55);
    event(&e, |evt| matches!(evt, Event::Ended { serial: 8 }));
    assert!(!e.snapshot().playing);
    e.stop().unwrap();
    until(&e, |s| s.serial == 0 && s.duration == 0.);
}

#[test]
fn handover_uses_the_prepared_entry_once_and_sleep_suppresses_it() {
    let f = File::new(wav(48000, 2, 24000));
    let e = Engine::silent(48000).unwrap();
    e.play(f.track(31)).unwrap();
    e.prepare(f.track(32)).unwrap();
    started(&e, 31);
    event(&e, |evt| {
        matches!(evt, Event::Transition { from: 31, to: 32 })
    });
    started(&e, 32);
    e.prepare(f.track(33)).unwrap();
    e.sleep(Sleep::EndOfTrack).unwrap();
    until(&e, |s| s.serial == 32 && s.diagnostics.sleep < 0.92);
    event(&e, |evt| matches!(evt, Event::SleepElapsed { serial: 32 }));
    let s = e.snapshot();
    assert_eq!(s.serial, 32);
    assert!(!s.playing && !s.loading);
    assert!(e.poll().is_none());
    e.resume().unwrap();
    until(&e, |s| s.serial == 32 && s.playing && s.elapsed < 0.4);
    e.stop().unwrap();
    until(&e, |s| s.serial == 0);
}

#[test]
fn cues_keep_the_media_clock_and_stop_when_disabled_or_muted() {
    let f = File::new(wav(48000, 2, 96000));
    let e = Engine::silent(48000).unwrap();
    let cues = Config::from_json(&json!({"sounds":true,"soundVolume":0.2}), &json!({}));
    e.configure(cues).unwrap();
    e.volume(0.).unwrap();
    e.play_cue("glass_soft").unwrap();
    e.refresh_devices().unwrap();
    event(&e, |evt| matches!(evt, Event::DevicesUpdated));
    assert_eq!(e.snapshot().diagnostics.rate, 0);
    e.volume(0.3).unwrap();
    e.play_cue("glass_soft").unwrap();
    event(&e, |evt| {
        matches!(
            evt,
            Event::DeviceChanged {
                device: Some(_),
                ..
            }
        )
    });
    assert_eq!(e.snapshot().serial, 0);
    e.play(f.track(4)).unwrap();
    started(&e, 4);
    e.play_cue("app_open").unwrap();
    e.play_cue("toggle_off").unwrap();
    let s = until(&e, |s| s.playing && s.elapsed > 0.12);
    assert_eq!(s.serial, 4);
    e.configure(Config::default()).unwrap();
    e.sleep(Sleep::After(Duration::from_millis(420))).unwrap();
    let fading = until(&e, |s| s.playing && s.diagnostics.sleep < 0.8);
    assert_eq!(fading.diagnostics.volume, 0.3);
    event(&e, |evt| matches!(evt, Event::SleepElapsed { serial: 4 }));
    assert!(!e.snapshot().playing);
}

#[test]
fn cancelled_workers_never_replace_a_new_request() {
    let f = File::new(wav(48000, 2, 48000 * 2));
    let e = Engine::silent(48000).unwrap();
    for serial in 1..=16 {
        e.play(f.track(serial)).unwrap();
        e.prepare(f.track(100 + serial)).unwrap();
        e.clear_next().unwrap();
        e.seek(serial as f64 / 100.).unwrap();
    }
    e.play(f.track(200)).unwrap();
    started(&e, 200);
    let s = until(&e, |s| s.playing && s.elapsed > 0.1);
    assert_eq!(s.serial, 200);
    e.stop().unwrap();
    until(&e, |s| s.serial == 0);
    assert!(e.poll().is_none());
}

#[test]
fn failed_source_does_not_expose_paths_or_poison_the_next_entry() {
    let e = Engine::silent(48000).unwrap();
    let broken = File::new(b"not audio".to_vec());
    e.play(broken.track(1)).unwrap();
    event(&e, |evt| matches!(evt, Event::Failed { serial: 1, .. }));
    let missing = Track::new(
        2,
        Source::File(std::env::temp_dir().join("luma-invalid-private-path-test.wav")),
    );
    e.play(missing).unwrap();
    let error = event(&e, |evt| {
        matches!(
            evt,
            Event::Failed {
                serial: 2,
                error: AudioError::Missing
            }
        )
    });
    assert!(!format!("{error:?}").contains("private-path"));
    let ok = File::new(wav(48000, 1, 12800));
    e.play(ok.track(3)).unwrap();
    started(&e, 3);
}

#[test]
fn analyser_updates_live_gain_and_reuses_supplied_measurements() {
    let f = File::new(wav(16000, 1, 16000 * 4));
    let e = Engine::silent(16000).unwrap();
    e.configure(Config::from_json(
        &json!({"normalize":true,"replayGain":"lufs","lufsTarget":-16}),
        &json!({}),
    ))
    .unwrap();
    e.play(f.track(71)).unwrap();
    started(&e, 71);
    let measured = event(&e, |evt| matches!(evt, Event::Analysed { serial: 71, .. }));
    let Event::Analysed { measurement, .. } = measured else {
        unreachable!()
    };
    assert_eq!(measurement["rate"], 16000);
    assert_eq!(measurement["duration"], 4.);
    assert!(measurement["lufs"].is_number());
    until(&e, |s| s.diagnostics.level == "lufs");
    let mut next = f.track(72);
    next.meta = json!({"analysis":measurement});
    e.play(next).unwrap();
    started(&e, 72);
    assert_eq!(e.snapshot().diagnostics.level, "lufs");
    std::thread::sleep(Duration::from_millis(80));
    assert!(e.poll().is_none());
}
#[test]
fn preview_freezes_main_deck_resumes_once_and_obeys_pause() {
    let source = File::new(wav(48000, 2, 144000));
    let engine = Engine::silent(48000).unwrap();
    engine.play(source.track(1)).unwrap();
    started(&engine, 1);
    let at = until(&engine, |s| s.elapsed > 0.08).elapsed;
    let mut preview = source.track(2);
    preview.start = 0.5;
    engine.preview(preview, 0.42).unwrap();
    event(&engine, |evt| {
        matches!(evt, Event::PreviewStarted { serial: 2 })
    });
    let preview = until(&engine, |s| {
        s.preview
            .as_ref()
            .is_some_and(|p| p.serial == 2 && p.playing && p.elapsed > 0.1)
    });
    assert_eq!(preview.serial, 1);
    assert!(!preview.playing && !preview.loading);
    assert!((preview.elapsed - at).abs() < 0.12);
    event(&engine, |evt| {
        matches!(evt, Event::PreviewEnded { serial: 2 })
    });
    until(&engine, |s| {
        s.serial == 1 && s.playing && s.elapsed > preview.elapsed + 0.07
    });
    engine.pause().unwrap();
    let paused = until(&engine, |s| !s.playing && s.diagnostics.buffered_ms == 0);
    engine.preview(source.track(3), 1.).unwrap();
    event(&engine, |evt| {
        matches!(evt, Event::PreviewStarted { serial: 3 })
    });
    engine.stop_preview().unwrap();
    event(&engine, |evt| {
        matches!(evt, Event::PreviewEnded { serial: 3 })
    });
    let s = until(&engine, |s| {
        s.preview.is_none() && !s.playing && s.diagnostics.buffered_ms == 0
    });
    assert_eq!(s.serial, 1);
    assert_eq!(s.elapsed, paused.elapsed);
}
#[test]
fn preview_failure_and_new_play_cannot_reactivate_an_old_entry() {
    let source = File::new(wav(48000, 1, 96000));
    let broken = File::new(b"invalid".to_vec());
    let engine = Engine::silent(48000).unwrap();
    engine.play(source.track(1)).unwrap();
    started(&engine, 1);
    engine.preview(broken.track(2), 0.2).unwrap();
    event(&engine, |evt| {
        matches!(evt, Event::PreviewFailed { serial: 2, .. })
    });
    until(&engine, |s| {
        s.serial == 1 && s.playing && s.preview.is_none()
    });
    engine.preview(source.track(3), 1.2).unwrap();
    event(&engine, |evt| {
        matches!(evt, Event::PreviewStarted { serial: 3 })
    });
    engine.play(source.track(4)).unwrap();
    started(&engine, 4);
    engine.stop_preview().unwrap();
    until(&engine, |s| {
        s.serial == 4 && s.preview.is_none() && s.playing && s.elapsed > 0.1
    });
    assert_eq!(
        engine.preview(source.track(5), -1.),
        Err(AudioError::InvalidValue)
    );
}
#[test]
fn calibration_uses_a_bounded_reference_with_no_media_session() {
    let e = Engine::silent(48000).unwrap();
    assert!(matches!(
        e.calibration(Some(99)),
        Err(AudioError::InvalidValue)
    ));
    e.volume(0.).unwrap();
    e.calibration(Some(500)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(e.snapshot().diagnostics.rate, 0);
    e.volume(0.5).unwrap();
    e.calibration(Some(2000)).unwrap();
    let s = until(&e, |s| s.diagnostics.rate == 48000);
    assert!(!s.playing && !s.loading && s.serial == 0 && s.preview.is_none());
    e.calibration(None).unwrap();
    while let Some(event) = e.poll() {
        assert!(matches!(
            event,
            Event::DeviceChanged { .. } | Event::DevicesUpdated
        ));
    }
}

#[test]
fn exposed_filter_curve_is_the_same_as_the_dsp() {
    let config = Config::from_json(
        &json!({}),
        &json!({"peq":[
            {"hz":500,"db":3,"q":1},{"hz":500,"db":5,"q":2},{"hz":22000,"db":-7,"q":1}
        ]}),
    );
    assert!((config.peq_response(48000, 500., None) - 8.).abs() < 1e-5);
    assert!((config.peq_response(48000, 500., Some(0)) - 5.).abs() < 1e-5);
    for size in [6, 10, 12, 15, 31] {
        let grid = luma_engine::frequencies(size);
        assert_eq!(grid.len(), size);
        assert!(grid.windows(2).all(|p| p[0] < p[1]));
    }
    assert!(luma_engine::headphone_profiles().next().is_some());
}
#[test]
fn unavailable_profile_route_does_not_activate_the_system_default() {
    let source = File::new(wav(44100, 1, 88200));
    let engine = Engine::silent(48000).unwrap();
    engine.restore_device(Some("disconnected".into())).unwrap();
    event(&engine, |e| {
        matches!(
            e,
            Event::DeviceChanged {
                device: None,
                paused: true
            }
        )
    });
    event(&engine, |e| matches!(e, Event::DevicesUpdated));
    assert_eq!(engine.devices().len(), 1);
    assert_eq!(engine.snapshot().diagnostics.rate, 0);
    engine.play(source.track(9)).unwrap();
    event(&engine, |e| {
        matches!(
            e,
            Event::Failed {
                serial: 9,
                error: AudioError::Device
            }
        )
    });
    let failed = engine.snapshot();
    assert!(!failed.playing && !failed.loading && failed.diagnostics.device.is_none());
    engine.set_device(None).unwrap();
    event(&engine, |e| matches!(e, Event::OutputSelected { id: None }));
    assert_eq!(engine.snapshot().diagnostics.rate, 0);
    engine.play(source.track(10)).unwrap();
    started(&engine, 10);
    until(&engine, |s| s.playing && s.elapsed > 0.04);
    engine.set_device(Some("luma.silent".into())).unwrap();
    event(
        &engine,
        |e| matches!(e,Event::OutputSelected{id:Some(id)} if id=="luma.silent"),
    );
    until(&engine, |s| s.serial == 10 && s.playing);
}
