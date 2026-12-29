use luma_queue::*;
use serde_json::{Value, json};

#[test]
fn transport_classifies_without_disclosing_raw_messages() {
    for (message, expected) in [
        ("network error", "offline"),
        ("404", "unavailable"),
        ("device missing", "deviceError"),
        ("401", "login"),
        ("нет подключения", "offline"),
        ("Сервис не ответил вовремя. Повторите попытку", "offline"),
        ("Проверьте устройство вывода звука", "deviceError"),
        ("Войдите в Яндекс", "login"),
    ] {
        assert_eq!(
            playback_failure(&json!(message), &Value::Null, &Value::Null),
            expected
        );
    }
    assert_eq!(
        playback_failure(&json!({"name":"TimeoutError"}), &Value::Null, &Value::Null),
        "timeout"
    );
    assert_eq!(
        playback_failure(&json!("404"), &json!({"file":"local"}), &Value::Null),
        "missing"
    );
    assert_eq!(
        playback_failure(&json!("other"), &Value::Null, &json!({"code":2})),
        "offline"
    );
    assert_eq!(failure_action("offline", 0, 0, true), "retry");
    assert_eq!(failure_action("timeout", 3, 0, true), "stop");
    assert_eq!(failure_action("missing", 0, 0, false), "stop");
    assert_eq!(failure_action("missing", 0, 1, true), "skip");
    assert_eq!(failure_action("unavailable", 0, 2, true), "limit");
    assert_eq!(failure_action("deviceError", 0, 0, true), "stop");
    assert_eq!(call("retryDelays", &[]).unwrap(), json!([1000, 2000, 4000]));
}

#[test]
fn moment_redacts_paths_identifiers_and_secrets() {
    let valid = share_moment(
        &json!({"id":"11","title":"Test","artist":"Example"}),
        61.2,
        "",
    );
    assert_eq!(valid["link"], "https://music.yandex.ru/track/11");
    assert_eq!(
        valid["text"],
        "Example — Test · 1:01 · https://music.yandex.ru/track/11"
    );
    for title in [
        r"C:\Music\song.mp3",
        "/home/secret/song",
        "https://invalid.local/private",
        "folder/audio",
        "token value",
        "song.flac",
    ] {
        let result = share_moment(
            &json!({"id":"12","file":"local","title":title,"artist":"Artist\nName"}),
            45.,
            "file",
        );
        assert_eq!(result["link"], "");
        assert_eq!(result["text"], "Artist Name · 0:45");
    }
    let hidden = share_moment(
        &json!({"title":"name","titleFromFile":true,"file":"mine"}),
        22.0,
        "file",
    );
    assert_eq!(hidden["text"], "file · 0:22");
    let empty = share_moment(&Value::Null, f64::NAN, "/private/path");
    assert_eq!(empty["text"], "0:00");
}

#[test]
fn manual_receipts_measure_aggregate_time_and_reject_private_or_formula_rows() {
    let at = 1900000000000_i64;
    let period = report_period(at + 1000);
    let mut journal = Vec::new();
    let mut events = Vec::new();
    for (id, ms, patch) in [
        ("good", 104000, json!({"title":"Comma, \"quotes\""})),
        ("long", 240000, json!({"seconds":900})),
        ("partial", 103999, json!({})),
        ("longPartial", 239999, json!({"seconds":901})),
        ("jump", 15000, json!({})),
        ("short", 30000, json!({"seconds":30})),
        ("legacy", 120000, json!({"seconds":null})),
        ("private", 104000, json!({"private":true})),
        ("failed", 104000, json!({"failed":true})),
        ("filename", 104000, json!({"titleFromFile":true})),
        ("path", 104000, json!({"title":r"C:\private.wav"})),
        ("formula", 104000, json!({"title":"+194"})),
        ("other", 104000, json!({"artist":"Локальный файл"})),
        ("mismatch", 104000, json!({"at":at-9999})),
    ] {
        let mut row =
            json!({"at":at,"eventId":id,"artist":"AC/DC","title":"Synthetic","seconds":208});
        row.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        journal.push(row);
        events.push(json!({"at":at,"id":id,"ms":ms}));
    }
    journal.push(journal[0].clone());
    events.extend_from_within(0..3);
    events.push(Value::Null);
    let summary = json!({"events":events});
    let last = listen_report("lastfm", &journal, &summary, &period).unwrap();
    assert_eq!(last["items"].as_array().unwrap().len(), 2);
    let csv = report_document(&last).unwrap();
    assert!(csv.contains("\"AC/DC\",\"Comma, \"\"quotes\"\"\",1900000000,208"));
    assert!(!csv.contains("good") && !csv.contains("+194"));
    receipt(&mut journal, &last);
    assert_eq!(
        listen_report("lastfm", &journal, &summary, &period).unwrap()["items"],
        json!([])
    );
    let brainz = listen_report("listenbrainz", &journal, &summary, &period).unwrap();
    assert_eq!(brainz["items"].as_array().unwrap().len(), 3);
    let document = report_document(&brainz).unwrap();
    assert!(!document.contains("good"));
    let data: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(data["listen_type"], "import");
    assert_eq!(
        data["payload"][1]["track_metadata"]["additional_info"]["duration_ms"],
        900000
    );
    assert_eq!(
        data["payload"][1]["track_metadata"]["additional_info"]["media_player"],
        "Luma"
    );
    receipt(&mut journal, &brainz);
    assert_eq!(journal[0]["exported"], 3);
    assert!(listen_report("invalid", &journal, &summary, &period).is_err());
    let mut draft = last;
    draft["items"][0]["title"] = json!("=1+2");
    assert!(report_document(&draft).is_err());
}

#[test]
fn report_bounds_and_batch_resume_over_twelve_thousand_events() {
    let now = 1900000000000_i64;
    let period = report_period(now);
    let mut journal = Vec::new();
    let mut events = Vec::new();
    for i in 1..=12000 {
        let at = now - i * 1000;
        journal.push(json!({"at":at,"eventId":i.to_string(),"artist":"🟠".repeat(180),"title":"🟢".repeat(180),"seconds":208}));
        events.push(json!({"at":at,"id":i.to_string(),"ms":200000}));
    }
    let summary = json!({"events":events});
    for kind in ["lastfm", "listenbrainz"] {
        let first = listen_report(kind, &journal, &summary, &period).unwrap();
        assert_eq!(first["more"], true);
        assert_eq!(first["items"].as_array().unwrap().len(), 1000);
        assert!(report_document(&first).unwrap().len() <= 2 * 1024 * 1024);
        receipt(&mut journal, &first);
        let second = listen_report(kind, &journal, &summary, &period).unwrap();
        assert!(
            first["items"][999]["at"].as_i64().unwrap()
                < second["items"][0]["at"].as_i64().unwrap()
        );
    }
}

#[test]
fn local_library_first_and_catalog_only_after_explicit_choice() {
    let active = json!({"id":"local-0","file":"0","artist":"One","genre":"Calm"});
    assert_eq!(continuation_source(&active, &Value::Null, false), "stop");
    assert_eq!(
        continuation_source(&active, &json!({"autoplay":true}), false),
        "library"
    );
    assert_eq!(
        continuation_source(
            &active,
            &json!({"autoplay":true,"localContinuation":"catalog"}),
            false
        ),
        "catalog"
    );
    let mut options = json!({
        "active":active,"source":"library","days":1,"now":100000000,
        "queue":[{"id":"local-old"}],"journal":[{"at":99999999,"title":"Just played","artist":"One"}],
        "files":[{"file":"a","id":"a"},{"file":"b","id":"b","genre":"Calm"},
            {"file":"c","id":"c","artist":"One"},{"file":"d","id":"d","artist":"One","title":"Just played"},
            {"file":"cloud-e","id":"e"},{"file":"f","id":"f","unavailable":true},
            {"file":"g","id":"local-old"},{"id":"not-local"}],
        "chart":[{"id":"chart"}],"recommended":[{"id":"recommendation"}]
    });
    let planned = plan_continuation(&options);
    assert_eq!(planned["reason"], "library");
    let ids = planned["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["c", "b", "a"]);
    options["source"] = json!("wave");
    assert_eq!(
        plan_continuation(&options)["rows"][0]["id"],
        "recommendation"
    );
    options["recommended"] = json!([]);
    assert_eq!(plan_continuation(&options)["reason"], "chart");
    options["source"] = json!("catalog");
    assert_eq!(plan_continuation(&options)["reason"], "catalog");
}

#[test]
fn legacy_call_names_return_explicit_source_maps() {
    let rows = json!([{"id":"a"},{"id":"b"}]);
    let inserted = call(
        "insertBatch",
        &[
            rows.clone(),
            json!(0),
            json!([{"id":"x"},{"id":"bad","unavailable":true}]),
            json!({}),
        ],
    )
    .unwrap();
    assert_eq!(inserted["start"], 1);
    assert_eq!(inserted["end"], 2);
    assert_eq!(inserted["source"], json!([0, -1, 1]));
    assert_eq!(inserted["queue"][1]["queuedByHand"], true);
    let moved = call("moveQueue", &[rows, json!(0), json!(1), json!(0)]).unwrap();
    assert_eq!(moved["source"], json!([1, 0]));
    assert_eq!(moved["index"], 1);
    assert!(call("unknown", &[]).is_err());
}
#[test]
fn inserting_prepared_tracks_preserves_ownership_occurrences_and_filters() {
    for radio in [false, true] {
        for append in [false, true] {
            let mut rows = vec![
                json!({"id":"a"}),
                json!({"id":"b","queuedByHand":true}),
                json!({"id":"c"}),
            ];
            let mut order = QueueOrder::new(&rows, 0, true, &Value::Null);
            let occurrence = order.occurrence();
            let block = vec![
                json!({"id":"x","title":"Synthetic recording","suggestion":"s"}),
                json!({"id":"y","unavailable":true}),
                Value::Null,
                json!({"id":"x"}),
            ];
            let ptr = block[0]["title"].as_str().unwrap().as_ptr();
            let mut borrowed = rows.clone();
            let borrowed_edit = insert_batch(&mut borrowed, 0, &block, radio, append).unwrap();
            let edit = insert_owned_batch(&mut rows, 0, block, radio, append).unwrap();
            edit.rebase(&mut order, &rows);
            assert_eq!(rows, borrowed);
            assert_eq!(edit.source, borrowed_edit.source);
            assert_eq!(
                edit.start,
                if append {
                    3
                } else if radio {
                    2
                } else {
                    1
                }
            );
            assert_eq!(edit.end, edit.start + 2);
            assert_eq!(rows[edit.start]["title"].as_str().unwrap().as_ptr(), ptr);
            assert_eq!(rows[edit.start]["queuedByHand"], !radio);
            assert_eq!(rows[edit.start]["suggestion"] == "wave", radio);
            assert_eq!(order.occurrence(), occurrence);
            assert_ne!(order.ids()[edit.start], order.ids()[edit.start + 1]);
            assert!(insert_owned_batch(&mut rows, 0, vec![Value::Null], radio, append).is_none());
        }
    }
}
