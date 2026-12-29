//! Synthetic timing labels only; no provider credentials, HTTP or playback.
use super::*;
use crate::{Event as HostEvent, scene::Graphics};
use editing::{Cursor, History, stamp, target};
use timing::{chapters, parse_time, timestamp, track_chapters};

const SAMPLE: &str = "[ti:Fixture]\r\n[length:01:02.500]\r\n[offset:+250]\r\n[Part A]\r\n[00:01.250][00:11.250]<00:01.250>Item <00:02.000>one<00:03.250>\r\n[00:04.25]Item two\r\n[00:20][Chorus]\r\n[00:21]Item three";
fn parse(text: &str) -> Document {
    Document::parse(text, 0., 0, 1.)
}

#[test]
fn import_normalizes_text_and_converts_srt_vtt_without_styles() {
    let srt = "1\r\n00:00:01,040 --> 00:00:02,510\r\n<i>Test</i> A\r\n\r\n2\r\n00:00:03,012 --> 00:00:04,000\r\nTest B";
    let raw = "WEBVTT\n\nNOTE synthetic\n\n00:01.040 --> 00:02.510 align:start\n<c.sample>Test</c> A\n\nB\n00:03.012 --> 00:04.000\nTest B\n";
    for data in [srt, raw] {
        let out = timing::import_text(data).unwrap();
        assert_eq!(
            out,
            "[00:01.040]Test A\n[00:02.510]\n[00:03.012]Test B\n[00:04.000]"
        );
        assert_eq!(times(&parse(&out)), [1.04, 2.51, 3.012, 4.0]);
    }
    assert_eq!(
        timing::import_text("\u{feff}тест\r\nвторая\r").unwrap(),
        "тест\nвторая\n"
    );
    assert_eq!(timing::import_text("plain\0text"), Err(Problem::Invalid));
    assert_eq!(
        timing::import_text("WEBVTT\n\nbad\n\n"),
        Err(Problem::Invalid)
    );
}
fn times(doc: &Document) -> Vec<f64> {
    doc.timed
        .iter()
        .map(|&i| doc.rows[i].time.unwrap())
        .collect()
}
fn plays(track: Value) -> Luma {
    let mut app = Luma::with_context(Context::default(), Graphics::default());
    app.player.active = track;
    app.player.serial = 7;
    app.player.elapsed = 1.8;
    app.player.duration = 125.;
    app.player.playing = true;
    app.player.started = true;
    app.nav.drawer = "lyrics".into();
    app
}
fn embedded() -> Value {
    json!({"id":"local-hello","file":"hello","lyrics":SAMPLE,"title":"Fixture","artist":"Examples"})
}

#[test]
fn old_recording_keys_do_not_leak_a_title_or_source() {
    assert_eq!(
        recording_key(&embedded()),
        "file:wqdj9h-1hvxthj:m3bicr-2y0dev"
    );
    assert_eq!(
        recording_key(&json!({"id":"234"})),
        "catalog:cqmr4i-374dm8:ztntfp-45h"
    );
    assert_eq!(
        recording_key(&json!({"id":234,"audio":"fake?parameter=x"})),
        "original:cqmr4i-374dm8:9929g4-yiw9yk"
    );
    assert_eq!(revision("Тест"), "1ta0e0j-xwcokx");
}
#[test]
fn repeated_timestamp_sections_and_countdowns() {
    let doc = parse(SAMPLE);
    assert!(doc.issues.is_empty());
    assert_eq!(doc.length, 62.5);
    assert_eq!(doc.offset, 250);
    assert_eq!(times(&doc), vec![1., 4., 11., 20.75]);
    assert_eq!(
        doc.timed
            .iter()
            .map(|&i| doc.rows[i].text.as_str())
            .collect::<Vec<_>>(),
        ["Item one", "Item two", "Item one", "Item three"]
    );
    assert_eq!(
        doc.sections
            .iter()
            .map(|&i| doc.rows[i].jump)
            .collect::<Vec<_>>(),
        [Some(1.), Some(19.75)]
    );
    assert_eq!(doc.moment(0.).row, None);
    assert_eq!(doc.moment(1.).word, Some(0));
    assert_eq!(doc.moment(1.76).word, Some(1));
    assert_eq!(doc.moment(11.751).word, Some(1));
    assert_eq!(doc.moment(11.751).update, 13.);
    assert_eq!(doc.moment(18.).count, 3);
    assert_eq!(doc.moment(21.).count, 0);
}
#[test]
fn section_shift_rescale_and_export_roundtrip() {
    assert_eq!(times(&Document::parse(SAMPLE, 0., 250, 1.))[0], 1.25);
    let stretched = Document::parse(SAMPLE, 0., 0, 2.);
    assert_eq!(stretched.rows[stretched.timed[2]].words[1].time, 23.5);
    assert_eq!(times(&stretched).last(), Some(&41.5));
    let again = parse(&stretched.serialize(true));
    assert_eq!(again.rows[again.timed[2]].words[1].time, 23.5);
    let plain = stretched.serialize(false);
    assert!(!plain.contains('<'));
    assert_eq!(parse(&plain).rows[again.timed[2]].text, "Item one");
}
#[test]
fn invalid_overlap_time_limits_and_cyrillic_labels() {
    let doc = Document::parse("[00:..]X\n[00:20]A\n[00:01]<00:03>C <00:02>D", 15., 0, 1.);
    assert_eq!(
        doc.issues.iter().map(|(_, i)| *i).collect::<Vec<_>>(),
        [
            Problem::Invalid,
            Problem::Late,
            Problem::Order,
            Problem::WordOrder
        ]
    );
    assert_eq!(doc.rows[0].time, None);
    assert_eq!(doc.rows[0].text, "[00:..]X");
    assert_eq!(times(&doc), vec![1., 20.]);
    assert_eq!(
        parse("[offset:1000]\n[00:00]Item").issues[0].1,
        Problem::Early
    );
    assert_eq!(
        parse("[00:01]Item <00:05>one\n[00:03]Two").issues[0].1,
        Problem::Overlap
    );
    assert!(parse(&("[00:00]".repeat(65) + "X")).limited());
    assert!(parse(&"x\n".repeat(8200)).limited());
    assert!(parse(&"А".repeat(MAX_BYTES / 2 + 1)).limited());
    assert!(parse(&("[00:01]".repeat(64) + &"<00:01>x".repeat(513))).limited());
    let russian = parse("\u{feff}[припев 1]\r[00:01,25]А\r[00:03]Б");
    assert_eq!(russian.sections, [0]);
    assert_eq!(times(&russian), [1.25, 3.]);
    for s in [
        "00:..",
        "00:1.2.3",
        "00:60",
        "12:62:12",
        "-1:00",
        "1:01!",
        "169:00:00",
    ] {
        assert_eq!(parse_time(s), None, "{s}");
    }
    assert_eq!(parse_time("1:02:03.45"), Some(3723.45));
    assert_eq!(timestamp(59.9998), "01:00.000");
}
#[test]
fn word_tapping_preserves_sections_and_undo() {
    let mut h = History::from("[offset:+250]\n[Verse 1]\nFirst second\n\nOther".into());
    let tap = |h: &mut History, by_word, at| {
        let t = target(&h.current.text, h.current.cursor, by_word).unwrap();
        h.change(stamp(&h.current.text, &t, by_word, at, 250).unwrap())
            .unwrap();
    };
    tap(&mut h, true, 2.);
    tap(&mut h, true, 3.);
    tap(&mut h, false, 7.);
    assert!(target(&h.current.text, h.current.cursor, false).is_none());
    let doc = parse(&h.current.text);
    assert_eq!(times(&doc), [2., 7.]);
    assert_eq!(doc.rows[doc.timed[0]].words[1].time, 3.);
    let old = h.current.text.clone();
    assert!(h.move_history(true));
    assert_eq!(parse(&h.current.text).timed.len(), 1);
    assert!(h.move_history(false));
    assert_eq!(h.current.text, old);
    h.current.cursor = Cursor { line: 2, word: 0 };
    tap(&mut h, false, 4.);
    let moved = parse(&h.current.text);
    assert_eq!(moved.rows[moved.timed[0]].words[1].time, 5.);
}
#[test]
fn chapter_override_and_dedupe() {
    let data =
        "00:01 First\n[01:02] Second\n1:02:03.25 · Long\n00:01 Duplicate\n12:61 Invalid\nPlain";
    assert_eq!(
        chapters(data, 0.)
            .iter()
            .map(|t| t.time)
            .collect::<Vec<_>>(),
        [1., 62., 3723.25]
    );
    assert_eq!(chapters(data, 60.).len(), 1);
    let result = track_chapters(&json!({"description":data}), &json!("00:02 Override"), 0.);
    assert_eq!((result[0].time, result[0].title.as_str()), (2., "Override"));
}
#[test]
fn imports_never_leak_to_media_links_even_when_overlay_opted_in() {
    let mut app = plays(embedded());
    app.load_lyrics(true);
    assert_eq!(app.current_line(), "Item one");
    assert!(app.requests().is_empty());
    app.lyric_edit(
        json!({"source":"imported","imported":{"text":"[00:01]local"},"showCaption":"imported"}),
    );
    app.load_lyrics(true);
    assert_eq!(app.library_lyrics.current.source, Source::Imported);
    app.set_overlay_visible(true);
    assert!(app.current_line().is_empty());
    assert!(app.requests().is_empty());
    assert_eq!(app.library_lyrics.current.display.doc.rows[0].text, "local");
    app.lyric_edit(json!({"source":"personal","personal":{"text":"[00:01]test"}}));
    app.load_lyrics(true);
    assert!(app.current_line().is_empty());
    app.lyric_edit(json!({"source":"embedded","offsets":{"embedded":1000}}));
    app.load_lyrics(true);
    assert!(app.current_line().is_empty());
    app.player.elapsed = 2.;
    assert_eq!(app.current_line(), "Item one");
    app.player.private = true;
    app.lyrics_tick();
    assert!(app.current_line().is_empty());
    app.lyric_patch("trackNotes", json!({"notes":[{"text":"marker","time":2.}]}));
    app.lyric_patch("trackNotes", json!({"notes":null}));
    assert!(app.data["trackNotes"].as_object().unwrap().is_empty());
}
#[test]
fn local_track_cannot_inject_a_catalog_id() {
    let mut app = plays(
        json!({"id":"local-untrusted","file":"untrusted","lyricCatalogId":"123","lyrics":"https://invalid.example/file"}),
    );
    app.data["settings"]["autoFileMetadata"] = json!(true);
    app.load_lyrics(true);
    assert!(app.requests().is_empty());
    assert_eq!(app.library_lyrics.current.source, Source::Embedded);
    assert!(app.library_lyrics.current.text.is_empty());
}
#[test]
fn catalog_requests_single_flight_stale_replies_and_cache_clear() {
    let mut app = plays(json!({"id":"22"}));
    app.load_lyrics(true);
    app.load_lyrics(true);
    let one = app.requests();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].name, "lyrics");
    assert_eq!(one[0].args, json!(["22", false]));
    app.player.active = json!({"id":"23","audio":"fake?ignored"});
    app.player.serial += 1;
    app.load_lyrics(true);
    let two = app.requests();
    assert_eq!(two[0].args, json!(["23", true]));
    app.receive(HostEvent::Result(one[0].id, Ok(json!("[00:00]stale"))));
    assert!(app.current_line().is_empty());
    app.receive(HostEvent::Result(two[0].id, Ok(json!(SAMPLE))));
    assert_eq!(app.current_line(), "Item one");
    app.player.elapsed = 18.;
    assert!(app.current_line().is_empty());
    assert_eq!(app.library_lyrics.cache.len(), 1);
    app.lyric_refresh(true);
    assert_eq!(app.library_lyrics.cache.len(), 1);
    assert!(app.library_lyrics.cache.front().unwrap().1.is_none());
    assert!(app.requests().is_empty());
    app.lyric_refresh(false);
    let retry = app.requests();
    assert_eq!(retry.len(), 1);
    app.data["settings"]["privateMode"] = json!(true);
    app.lyrics_tick();
    app.receive(HostEvent::Result(retry[0].id, Ok(json!(SAMPLE))));
    assert!(app.current_line().is_empty());
    assert!(app.library_lyrics.cache.is_empty());
    assert!(app.requests().is_empty());
}
#[test]
fn provider_cache_is_bounded_by_bytes_and_length() {
    let mut library = Library::default();
    let text: Arc<str> = "x".repeat(MAX_BYTES).into();
    for i in 0..8 {
        library.remember(&i.to_string(), Some(text.clone()));
    }
    assert_eq!(library.cache.len(), 4);
    for i in 0..100 {
        library.remember(&i.to_string(), None);
    }
    assert_eq!(library.cache.len(), 32);
}
#[test]
fn parser_worker_delivery_respects_last_selection() {
    let ctx = Context::default();
    let mut parsed = Parsed::default();
    for (n, text) in [
        "[00:01]A\n".repeat(3000),
        "[00:01]B\n".repeat(2100),
        "[00:01]last".to_owned(),
    ]
    .into_iter()
    .enumerate()
    {
        parsed.request(
            &ctx,
            Parse {
                text: text.into(),
                duration: 0.,
                shift: 0,
                scale: 1.,
            },
        );
        if n == 0 {
            assert!(parsed.busy());
        }
    }
    let limit = std::time::Instant::now() + Duration::from_secs(8);
    while parsed.busy() && std::time::Instant::now() < limit {
        parsed.poll(&ctx);
        std::thread::yield_now();
    }
    assert!(!parsed.busy());
    assert_eq!(parsed.doc.rows.len(), 1);
    assert_eq!(parsed.doc.rows[0].text, "last");
}
#[test]
fn lyrics_workspace_stage_and_overlay_render_without_a_window() {
    for en in [false, true] {
        let mut app = plays(embedded());
        crate::kit::appearance(en, true, false);
        app.load_lyrics(true);
        let ctx = app.context.clone();
        let mut note = json!({});
        note["chapters"] = json!("00:00 First\n00:07 Second");
        note["notes"] = json!([{"id":"a","text":"Note","time":2.}]);
        app.lyric_patch("trackNotes", note);
        for tab in ["text", "editor", "markers", "stage", "overlay"] {
            app.temp["lyrics"]["tab"] = json!(tab);
            app.set_overlay_visible(tab == "overlay");
            let (w, h) = match tab {
                "overlay" => (530., 92.),
                "stage" => (620., 410.),
                _ => (282., 950.),
            };
            let mut used = 0.;
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., w + 16., h + 16.)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.set_width(w);
                        let r = ui.available_rect_before_wrap();
                        match tab {
                            "overlay" => app.lyrics_overlay(ui, r),
                            "stage" => app.lyrics_stage(ui, r),
                            _ => app.lyrics_view(ui),
                        }
                        used = ui.min_rect().width();
                    });
                },
            );
            assert!(out.shapes.len() > 3, "tab={tab}");
            assert!(used <= w + 3., "tab={tab} size={used} expected {w}");
        }
        assert!(app.requests().is_empty());
    }
}
