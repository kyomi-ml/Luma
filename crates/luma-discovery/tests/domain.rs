use chrono::{Local, TimeZone};
use luma_discovery::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

fn row(i: usize) -> Value {
    json!({"id":i.to_string(),"title":format!("Row {i}"),"artist":"Example","seconds":180})
}
fn local(i: usize) -> Value {
    let mut t = row(i);
    t["id"] = json!(format!("local-{i}"));
    t["file"] = json!(i.to_string());
    t
}
fn scenario(query: &str) -> Value {
    let mut input = initial_sense();
    input["query"] = json!(query);
    input
}

#[test]
fn sense_scan_matches_full_worker_across_irregular_slices() {
    let stop = AtomicBool::new(false);
    let mut tracks = (0..7631).map(local).collect::<Vec<_>>();
    for (i, t) in tracks.iter_mut().enumerate() {
        t["bpm"] = json!(65 + i % 90);
        t["artist"] = json!(format!("Artist {}", i % 37));
        t["genre"] = json!(if i % 3 == 0 { "rock" } else { "jazz" });
        t["seconds"] = json!(95 + i % 123);
    }
    let mut input = json!({"input":scenario("focus jazz 120 minutes"),"seed":59,"now":1700000000000i64,"settings":{"fade":3,"rate":1.25},
        "likedIds":["local-25","local-88"],"journal":[{"id":"local-77","title":"Row 77","artist":"Artist 3","at":1600000000000i64}]});
    input["files"] = Value::Array(tracks);
    let expected = plan_sense(&input, &stop).unwrap();
    assert!(expected["matches"].as_u64().unwrap() > 3000);
    let files = input["files"].as_array().unwrap();
    let log = input["journal"].as_array().unwrap();
    for budget in [1, 37, 256, 5003] {
        let mut job = SenseScan::begin(&input, log, &stop).unwrap();
        let mut steps = 0;
        loop {
            let advance = job.advance(files, &Value::Null, budget, 2, &stop).unwrap();
            assert!(job.retained() < 1536);
            assert!(job.scanned() <= files.len());
            if let Some(result) = advance {
                assert_eq!(result, expected);
                break;
            }
            steps += 1;
            assert!(steps < 9000);
        }
    }
}

#[test]
fn sliced_discovery_preserves_skipped_positions_and_artist_matches() {
    let mut tracks = (0..240).map(local).collect::<Vec<_>>();
    for (i, t) in tracks.iter_mut().enumerate() {
        t["artist"] = json!(if i % 17 == 0 { "Desired" } else { "Skipped" });
    }
    let input = json!({"options":{"source":"files"},"seeds":[{"id":"local-seed","file":"seed","artist":"Desired","title":"Seed"}],"now":1,"seed":5});
    let stop = AtomicBool::new(false);
    let run = |budget| {
        let make = || create_discovery_from(&input, &tracks, &[], &[]);
        let mut state = make().snapshot();
        for _ in 0..300 {
            state = discovery_page(make(), &state, &[], &stop, budget).unwrap();
            if state["complete"] == true {
                return state;
            }
        }
        panic!("no completion");
    };
    let clipped = run(4);
    assert_eq!(clipped["items"], run(usize::MAX)["items"]);
    assert_eq!(clipped["items"].as_array().unwrap().len(), 15);
}
#[test]
fn combined_mix_keeps_reserve_only_for_deadlines_and_local_wall_time_matches() {
    let mut tracks = (0..8).map(local).collect::<Vec<_>>();
    for (i, t) in tracks.iter_mut().enumerate() {
        t["genre"] = json!(if i % 2 == 0 { "Jazz" } else { "Chill" });
    }
    for deadline in [false, true] {
        let mix = call(
            "buildMix",
            &[
                json!(tracks),
                json!({"genre":"Jazz"}),
                json!(6),
                json!({"nearest":deadline,"seed":5}),
            ],
        )
        .unwrap();
        assert_eq!(mix["rows"].as_array().unwrap().len(), 2);
        assert_eq!(mix["genres"], json!(["Chill", "Jazz"]));
        assert_eq!(mix["pool"].as_array().map(Vec::len), deadline.then_some(4));
        assert_eq!(mix["seconds"], 360);
    }
    let now = Local
        .with_ymd_and_hms(2027, 12, 31, 23, 56, 0)
        .earliest()
        .unwrap()
        .timestamp_millis();
    assert_eq!(local_time(now, true), "23:56:00");
    let finish = deadline_at("00:05", now).unwrap();
    assert!(different_day(now, finish));
    assert_eq!(local_time(finish, false), "00:05");
}
#[test]
fn bilingual_queries_and_midnight_are_deterministic() {
    let now = Local
        .with_ymd_and_hms(2027, 12, 31, 23, 45, 0)
        .earliest()
        .unwrap()
        .timestamp_millis();
    let parse = |q| parse_sense(&scenario(q), &Value::Null, now);
    assert_eq!(
        parse("Road trip for 27 minutes, no repeats from the last week").unwrap(),
        parse("В дорогу на 27 минут, без повторов за неделю").unwrap()
    );
    assert_eq!(
        parse("No hip-hop or pop").unwrap()["exclude"],
        json!(["рэп", "поп"])
    );
    assert_eq!(
        parse("One and a half hours for focused work").unwrap()["minutes"],
        90
    );
    assert_eq!(parse("Until 12:15 AM").unwrap()["minutes"], 30);
    assert_eq!(
        parse("До 00:15").unwrap()["end"],
        Local
            .with_ymd_and_hms(2028, 1, 1, 0, 15, 0)
            .earliest()
            .unwrap()
            .timestamp_millis()
    );
    for bad in [
        "До 25:00",
        "На 22 минуты до 00:15",
        "No repeats for 400 days",
        "From 300 to 120 BPM",
        "Jazz without jazz",
        "Workout for -1 hour",
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
    assert!(parse(&"😀".repeat(91)).is_err());
}
#[test]
fn remembered_mix_never_serializes_titles_or_queries() {
    let rows = vec![local(1), local(2)];
    let ids = remember_sense(&json!({}), &rows);
    assert_eq!(ids, json!(["local-1", "local-2"]));
    let settings = json!({"senseLast":ids});
    let replay = restore_sense(&settings, &json!({"local-1":rows[0]}), &Value::Null);
    assert_eq!(replay["missing"], 1);
    assert_eq!(replay["seconds"], 180);
    let private = json!({"privateMode":true,"senseLast":ids});
    assert!(remember_sense(&private, &rows).is_null());
    assert!(restore_sense(&private, &json!({}), &Value::Null).is_null());
    assert!(remember_sense(&Value::Null, &[row(1)]).is_null());
    assert!(remember_sense(&Value::Null, &vec![local(2); 301]).is_null());
    let saved =
        save_scenario(&Value::Null, &json!("  К  работе "), &scenario("Calm jazz")).unwrap();
    let state = json!({"sensePresets":saved});
    assert_eq!(sense_presets(&state)[0]["name"], "К работе");
    assert!(save_scenario(&state, &json!("к РАБОТЕ"), &scenario("Другой запрос")).is_err());
    assert!(save_scenario(&private, &json!("private"), &scenario("Jazz")).is_err());
}

#[test]
fn planning_preserves_private_history_and_timing() {
    let a = local(1);
    let b = local(2);
    let mut req = json!({"files":[a,b,a,row(4)],"input":scenario("Из любимых без повторов"),"now":10000,
        "likedIds":["local-1","local-2"],"journal":[{"title":"Row 1","artist":"Example","at":9999}],
        "settings":{"rate":1.5,"fade":3},"random":0.1});
    let plan = |v: &Value| plan_sense(v, &AtomicBool::new(false)).unwrap();
    assert_eq!(plan(&req)["rows"], json!([b]));
    req["settings"]["privateMode"] = json!(true);
    let value = plan(&req);
    assert_eq!(value["rows"], json!([a, b]));
    assert_eq!(value["points"][1]["at"], 117);
    assert_eq!(value["seconds"], 237);
    assert_eq!(value["spec"]["days"], 0);
    assert!(!value.to_string().contains("журнале"));
}
#[test]
fn hundred_thousand_tracks_bounded_ranking_and_cancellation() {
    let mut input = json!({"input":scenario("Тренировка на 30 минут"),"seed":42,"now":1000000});
    input["files"] = Value::Array(
        (0..100_000)
            .map(|id| {
                let mut item = local(id);
                item["bpm"] = json!(70 + id % 90);
                item
            })
            .collect(),
    );
    let stop = AtomicBool::new(true);
    assert!(call_with_cancel("planSense", std::slice::from_ref(&input), &stop).is_err());
    stop.store(false, Ordering::Relaxed);
    let started = std::time::Instant::now();
    let plan = plan_sense(&input, &stop).unwrap();
    println!("100k Sense {:?}", started.elapsed());
    assert_eq!(plan["matches"], 100000);
    assert_eq!(plan["rows"].as_array().unwrap().len(), 10);
    assert_eq!(plan["seconds"], 1800);
    let points = plan["points"].as_array().unwrap();
    assert!(points[5]["bpm"].as_u64().unwrap() > points[0]["bpm"].as_u64().unwrap());
    assert!(points[5]["bpm"].as_u64().unwrap() > points[9]["bpm"].as_u64().unwrap());
    input["options"] = json!({"source":"files","minutes":3});
    for track in input["files"].as_array_mut().unwrap() {
        track["seconds"] = json!(300);
    }
    let mut deck = create_discovery(&input);
    assert!(deck.requests().is_empty());
    let started = std::time::Instant::now();
    deck.more(&[], &stop).unwrap();
    println!("100k file discovery {:?}", started.elapsed());
    assert_eq!(deck.snapshot()["complete"], true);
    assert_eq!(deck.snapshot()["items"], json!([]));
}
#[test]
fn current_track_and_manual_prefix_survive_replanning() {
    let queue = vec![row(1), row(1), row(2), row(3)];
    let goal = json!({"end":300000,"pool":[row(5),row(6)]});
    let result = replan(
        &goal,
        &queue,
        Position {
            index: 1,
            elapsed: 100.,
            duration: 0.,
            now: 0,
        },
        &json!({}),
        &Value::Null,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(&result.as_array().unwrap()[..2], &queue[..2]);
    assert_eq!(result[2], queue[2]);
    assert_eq!(result.as_array().unwrap().len(), 3);
    let order = timed_mix(
        &[row(1), row(1), row(2)],
        6.,
        None,
        &Value::Null,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(order["rows"], json!([row(1), row(2)]));
}
#[test]
fn history_and_releases_keep_latest_metadata() {
    let now = 1_000_000_000_000i64;
    let mut old = row(1);
    old["at"] = json!(now - 40 * 86400000i64);
    let mut current = row(1);
    current["at"] = json!(now);
    let picks = history_finds(&[current, old], &[], &[], "forgotten", false, now);
    assert!(picks.is_empty());
    let known = json!({"title":"Artist","known":[2]});
    let mut seen = std::collections::HashSet::from(["1".to_owned()]);
    let news = artist_releases(&known, &[row(1), row(2), row(3), row(3)], &mut seen, now);
    assert_eq!(news["fresh"].as_array().unwrap().len(), 1);
    assert_eq!(news["fresh"][0]["id"], "3");
    assert!(
        artist_releases(&known, &[row(3)], &mut seen, now)["fresh"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        unique_releases(&[row(1), row(2), json!({"id":1,"title":"Old"})]),
        vec![row(1), row(2)]
    );
}

#[test]
fn discovery_deck_never_sends_local_metadata_and_rejects_late_pages() {
    let mixed = json!({"seeds":[local(10),row(11),row(12)],"files":[local(8)],"random":0.0});
    let mut deck = create_discovery(&mixed);
    let (ticket, requests) = deck.begin().unwrap();
    assert_eq!(
        requests,
        json!([{"name":"similar","args":["11"]},{"name":"similar","args":["12"]}])
            .as_array()
            .unwrap()
            .clone()
    );
    assert!(deck.begin().is_none());
    deck.cancel(ticket);
    let stop = AtomicBool::new(false);
    assert!(deck.submit(ticket, &[json!([row(3)])], &stop).is_err());
    let (new, _) = deck.begin().unwrap();
    assert!(deck.submit(new, &[], &stop).is_err());
    assert_eq!(deck.snapshot()["items"], json!([]));
    let (new, _) = deck.begin().unwrap();
    deck.submit(
        new,
        &[json!([row(21), row(22)]), json!([row(31), row(32)])],
        &stop,
    )
    .unwrap();
    let state = deck.snapshot();
    let order = state["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["track"]["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(order, ["21", "31", "22", "32", "local-8"]);
    let local_only = json!({"files":[local(1)],"seeds":[local(2)],"account":true});
    assert!(create_discovery(&local_only).requests().is_empty());
    let mut invalid = state;
    invalid["cursor"]["last"] = json!("local-2");
    assert!(discovery_more(&mixed, &invalid, &[json!([])], &stop).is_err());
}
#[test]
fn wheel_momentum_and_reversal() {
    let mut wheel = WheelGesture::default();
    let values = [4, 10, 15, 70, 18, 8, 2]
        .into_iter()
        .enumerate()
        .map(|(i, d)| wheel.step(d as f64, (i * 36) as f64))
        .collect::<Vec<_>>();
    assert_eq!(values, [0, 0, 1, 0, 0, 0, 0]);
    assert_eq!(wheel.step(-76., 222.), -1);
    assert_eq!(wheel.step(-72., 254.), 0);
    assert_eq!(wheel.step(-44., 500.), -1);
}
#[test]
fn preview_transport_supersession_end_and_timeout() {
    let mut p = Preview::default();
    p.apply(&json!({"op":"adjust","volume":3,"rate":0.2}))
        .unwrap();
    let first = p
        .apply(&json!({"op":"play","track":local(3),"now":0}))
        .unwrap();
    assert_eq!(first["commands"][0]["name"], "fileUrl");
    let ticket = p.generation();
    p.apply(&json!({"op":"play","track":row(4),"now":10}))
        .unwrap();
    let next = p.generation();
    let stale = p.apply(&json!({"op":"ready","generation":ticket})).unwrap();
    assert_eq!(stale["stale"], true);
    let start = p
        .apply(&json!({"op":"ready","generation":next,"now":11}))
        .unwrap();
    assert_eq!(start["commands"][0]["start"], 57);
    assert_eq!(start["commands"][0]["end"], 87);
    assert_eq!(start["commands"][0]["volume"], 1);
    assert_eq!(start["commands"][0]["rate"], 0.5);
    p.apply(&json!({"op":"playing","generation":next})).unwrap();
    let end = p
        .apply(&json!({"op":"time","generation":next,"currentTime":87}))
        .unwrap();
    assert_eq!(end["state"]["phase"], "finished");
    p.apply(&json!({"op":"play","track":row(5),"now":100}))
        .unwrap();
    let timeout = p.apply(&json!({"op":"tick","now":15100})).unwrap();
    assert_eq!(timeout["state"]["phase"], "offline");
    assert!(
        p.apply(&json!({"op":"play","track":{"id":"local-unsafe"}}))
            .is_err()
    );
}
#[test]
fn manual_tags_and_source_selection() {
    let a = json!({"id":"local-a","file":"a","artist":"Локальный файл","title":"Name","seconds":120,"titleFromFile":true});
    let mut b = a.clone();
    b["id"] = json!("local-b");
    b["file"] = json!("b");
    let tracks = [a.clone(), b];
    let index = FileIndex::build(&tracks, &AtomicBool::new(false)).unwrap();
    assert_eq!(index.select(&json!({"category":"duplicates"})).len(), 2);
    assert_eq!(missing_tags(&a), ["title", "artist", "album"]);
    assert_eq!(
        tag_patch(&a, &json!({"title":"Edited"})),
        json!({"title":"Edited","titleFromFile":false})
    );
    let edited = select_version(
        &a,
        "",
        &json!({"audio":true,"artist":"Remote"}),
        &json!({"title":"Manual"}),
    );
    assert_eq!(edited["artist"], a["artist"]);
    assert_eq!(edited["title"], "Manual");
    assert!(edited.get("audio").is_none());
}
