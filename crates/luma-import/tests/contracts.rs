use base64::{Engine, engine::general_purpose::STANDARD};
use luma_import::{MAX_BYTES, MAX_ROWS, call};
use serde_json::{Value, json};
use std::time::Instant;

fn run(op: &str, args: Value) -> Value {
    call(op, args.as_array().unwrap()).unwrap()
}
fn read(text: &str, name: &str) -> Value {
    run("parsePlaylist", json!([text, name]))
}
fn reject(text: &str, name: &str, reason: &str) {
    assert_eq!(
        call("parsePlaylist", &[json!(text), json!(name)]).unwrap_err(),
        reason
    );
}

#[test]
fn text_encodings_delimiters_and_provider_tables() {
    let plain = "1. Эхо — Время\r\nGuest - Sun\r\nЭхо – Время\n";
    let expected = json!({"title":"Evening","rows":[{"artist":"Эхо","title":"Время"},{"artist":"Guest","title":"Sun"},{"artist":"Эхо","title":"Время"}],"skipped":0});
    assert_eq!(read(plain, "D:\\Music\\Evening.txt"), expected);
    for order in [u16::to_le_bytes, u16::to_be_bytes] {
        let bytes = format!("\u{feff}{plain}")
            .encode_utf16()
            .flat_map(order)
            .collect::<Vec<_>>();
        let source = json!({"base64":STANDARD.encode(&bytes),"name":"Evening.txt"});
        assert_eq!(
            run("parsePlaylist", json!([bytes, "Evening.txt"])),
            expected
        );
        let worker = run("transferJob", json!([{"source":source}]));
        assert_eq!(worker["title"], "Evening");
        assert_eq!(worker["rows"][0]["query"], "Эхо Время");
        assert_eq!(worker["rows"][1]["query"], "Guest Sun");
    }
    let spotify = "\u{feff}Track URI,Track Name,Album Name,Artist Name(s),Duration (ms),Added By\r\nspotify:track:abc123,\"One, \"\"Two\"\"\r\nand Three\",Disc,One;Two,123456,someone\r\n";
    assert_eq!(
        read(spotify, "Road.CSV")["rows"],
        json!([{"artist":"One, Two","title":"One, \"Two\" and Three","album":"Disc","duration":123.456,"reference":"spotify:track:abc123"}])
    );
    let russian = "sep=;\nИсполнитель;Название трека;Альбом;Длительность\nГость;\"Время; лето\";Один;1:02:03\n";
    assert_eq!(
        read(russian, "test.csv")["rows"],
        json!([{"title":"Время; лето","artist":"Гость","album":"Один","duration":3723}])
    );
    assert_eq!(
        read("Группа\tВесна\nПевец\tВчера", "paste.txt")["rows"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let summary =
        "Playlist Id,Channel Id,Title,Description\r\nPL1,CH1,\"Set, one\",\"Private\r\nnote\"\r\n";
    reject(summary, "Takeout.csv", "IMPORT_EMPTY");
    let archive =
        format!("{summary}\r\nVideo Id,Time Added\r\nAbCDe_fg-12,2021\r\nAbCDe_fg-12,2022");
    let result = read(&archive, "Takeout.csv");
    assert_eq!(result["title"], "Set, one");
    assert_eq!(
        result["rows"],
        json!(vec![
            json!({"title":"","artist":"","reference":"youtube:AbCDe_fg-12"});
            2
        ])
    );
    let grouped =
        "Playlist Name,Title,Artist\nNight,River,Sea;Rain\nDay,Sun,Sky\nNight,River,Sea;Rain";
    assert_eq!(
        run("parsePlaylist", json!([grouped, "set.csv", 1])),
        json!({
            "title":"Day","rows":[{"artist":"Sky","title":"Sun"}],"skipped":0,"playlistIndex":1,"playlists":["Night","Day"]
        })
    );
}

#[test]
fn json_shapes_flags_and_repeated_occurrences() {
    let data=json!({"playlists":[
        {"name":"Road","items":[{"track":{"trackName":"North","artistName":"Maps","trackUri":"spotify:track:abc"}},{"episode":{"episodeName":"Podcast"}},{"localTrack":{"trackName":"East","artistName":"Maps"}}]},
        {"name":"Night","tracks":{"items":[{"track":{"name":"Sky","artists":[{"name":"One"},{"name":"Two"}],"duration_ms":123000}}]}}
    ]}).to_string();
    let first = read(&data, "Set.json");
    assert_eq!(first["skipped"], 1);
    assert_eq!(first["rows"][0]["reference"], "spotify:track:abc");
    assert_eq!(
        run("parsePlaylist", json!([data, "Set.json", 1]))["rows"],
        json!([{"title":"Sky","artist":"One, Two","duration":123}])
    );
    let rows=read(&json!({"result":{"tracks":[
        {"track":{"artists":[{"name":"Группа"}],"title":"Свет","version":"Live","durationMs":120300,"albums":[{"title":"Альбом"}]}},
        {"track":{"title":"Private","version":"file:///hidden"}},
        {"track":{"title":"Свет","explicit":true,"clean":true}}
    ]}}).to_string(),"Set.json");
    assert_eq!(
        rows["rows"],
        json!([{"title":"Свет (Live)","artist":"Группа","duration":120.3,"album":"Альбом"},{"title":"Свет","artist":"","editionConflict":true}])
    );
    assert_eq!(rows["skipped"], 1);
    assert_eq!(
        read(
            "Title,Artist,Explicit,Live\nSky,Signal,TRUE,0\nSky,Signal,false,1\nSky,Signal,unknown,",
            "set.csv"
        )["rows"],
        json!([
            {"title":"Sky","artist":"Signal","explicit":true,"live":false},
            {"title":"Sky","artist":"Signal","explicit":false,"live":true},
            {"title":"Sky","artist":"Signal"},
        ])
    );
    reject(
        r#"{"user":{"name":"Private"}}"#,
        "profile.json",
        "IMPORT_UNSUPPORTED",
    );
}

#[test]
fn restricted_xml_and_local_metadata_only() {
    let library = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>Tracks</key><dict>
<key>7</key><dict><key>Name</key><string>A &amp; B</string><key>Artist</key><string>&#1051;&#x435;с</string>
<key>Total Time</key><integer>48000</integer><key>Location</key><string>file:///Users/private</string></dict>
<key>4</key><dict><key>Name</key><string><![CDATA[Sky < Rain]]></string><key>Album Artist</key><string>DJ</string></dict></dict>
<key>Playlists</key><array><dict><key>Folder</key><true/></dict>
<dict><key>Name</key><string>B</string><key>Playlist Items</key><array>
<dict><key>Track ID</key><integer>7</integer></dict><dict><key>Track ID</key><integer>4</integer></dict>
<dict><key>Track ID</key><integer>7</integer></dict><dict><key>Track ID</key><integer>99</integer></dict>
</array></dict></array></dict></plist>"#;
    let imported = read(library, "iTunes.xml");
    assert_eq!(imported["title"], "B");
    assert_eq!(imported["skipped"], 1);
    assert_eq!(
        imported["rows"][0],
        json!({"title":"A & B","artist":"Лес","duration":48})
    );
    assert_eq!(imported["rows"][0], imported["rows"][2]);
    assert_eq!(
        imported["rows"][1],
        json!({"title":"Sky < Rain","artist":"DJ"})
    );
    assert!(!imported.to_string().contains("private"));
    let wpl = r#"<?wpl version="1.0"?><smil><head><title>Studio &amp; Live</title></head><body>
<media src="D:\user\1.mp3" Title="One" Artist="A &amp; B" Album="Sky" />
<media src="https://open.spotify.com/track/ab123?si=referral" /><media src="D:\user\2.mp3" /></body></smil>"#;
    let list = read(wpl, "set.wpl");
    assert_eq!(list["title"], "Studio & Live");
    assert_eq!(
        list["rows"][1]["reference"],
        "https://open.spotify.com/track/ab123"
    );
    assert_eq!(list["skipped"], 1);
    for invalid in [
        r#"<!DOCTYPE plist SYSTEM "file:///sensitive"><plist/>"#,
        r#"<!DOCTYPE plist [<!ENTITY x "x">]><plist/>"#,
        r#"<!ENTITY foo "x"><smil/>"#,
        "<smil><title>&foo;</title></smil>",
        r#"<?xml-stylesheet href="file:///private"?><plist/>"#,
    ] {
        reject(invalid, "private.xml", "IMPORT_UNSAFE_XML");
    }
    for bad in [
        "<plist><dict></plist>",
        "<plist><dict>",
        "<smil><title>&#xD800;</title></smil>",
        "<plist/ >",
    ] {
        reject(bad, "bad.xml", "IMPORT_INVALID");
    }
    reject(
        &format!("<smil><title>{}</title></smil>", "&amp;".repeat(15000)),
        "big.xml",
        "IMPORT_INVALID",
    );
    let m3u = "#EXTM3U\n#PLAYLIST:Drive\n#EXTINF:126.5,One – First\n#EXTALB:Start\nC:\\private\\1.mp3\n\\\\nas\\lost.flac\n";
    assert_eq!(
        read(m3u, "set.m3u8"),
        json!({"title":"Drive","rows":[{"artist":"One","title":"First","album":"Start","duration":126.5}],"skipped":1})
    );
    let pls = "[playlist]\nFile2=/path/private\nTitle2=Two - Second\nLength2=-1\nTitle1=One - First\nLength1=126\nFile3=local.mp3";
    assert_eq!(
        read(pls, "Drive.pls"),
        json!({"title":"Drive","rows":[{"artist":"One","title":"First","duration":126},{"artist":"Two","title":"Second"}],"skipped":1})
    );
}

#[test]
fn worker_drops_references_and_never_uses_paths_in_queries() {
    let inputs = [
        "C:\\Users\\someone\\clip.wav",
        "/home/name",
        "file:///private",
        "https://invalid.example/x?token=example",
        "user@example.test",
        "C%3A%5CUsers",
        "a%252fb%252fc",
        "Bearer abc",
        "Authorization: Bearer abc",
        "spotify:track:abc123",
        "7u03Rcbv91xroPEdhZXvCt",
        "wNCEeXragQx",
        "secret ?api_key=xyz",
        "https：／／host",
    ];
    for text in inputs {
        for row in [json!({"title":text}), json!({"title":"Safe","artist":text})] {
            assert_eq!(run("importQuery", json!([row])), "", "{text}");
        }
    }
    let import = run(
        "transferJob",
        json!([{"source":"https://vk.com/audio-1_2?secret_token=example#stage\nspotify:track:abc123\nBand - Safe"}]),
    );
    assert_eq!(import["rows"][0]["query"], "");
    assert_eq!(import["rows"][2]["query"], "Band Safe");
    for text in ["reference", "spotify", "vk.com", "secret_token", "abc123"] {
        assert!(!import.to_string().contains(text));
    }
    let link = "https://music.yandex.ru/users/12345/playlists/300";
    assert_eq!(
        run(
            "parseYandexPlaylistLink",
            json!([format!("{link}?from=example")])
        ),
        json!({"uid":"12345","id":"300","url":link})
    );
    for bad in [
        link.replace("12345", "0"),
        link.replace("12345", "%31"),
        link.replace(".ru/", ".ru.evil.test/"),
        link.replace("/users/", "/x/../users/"),
    ] {
        assert_eq!(run("parseYandexPlaylistLink", json!([bad])), Value::Null);
    }
    assert_eq!(
        run(
            "playlistFileSource",
            json!(["https://open.spotify.com/playlist/AB123?si=private"])
        ),
        "spotify"
    );
}

#[test]
fn export_is_formula_safe_and_retains_positions_editions_and_duplicates() {
    let item = json!({"title":"Line \"Two\", 3","version":"Live","artist":"Field","album":"Collection","seconds":95,"explicit":true,"live":false,
        "file":"opaque-key","id":"recording-id","cover":"https://example.test/a","notes":"private","token":"secret"});
    let list = json!({"title":"Sample","folder":"hidden","tracks":[item,{"title":"+Formula","artist":"@artist","album":"-123"},
        {"title":"C:\\Music\\Track.mp3"},{"title":"https://example.test/music"},{"title":"opaque-key","file":"opaque-key"},item]});
    let source = run("documentSource", json!([list]));
    for format in ["playlist-json", "playlist-csv"] {
        let v = run("portableDocument", json!([source, format]));
        let text = v["text"].as_str().unwrap();
        assert_eq!(v["bytes"], text.len());
        assert_eq!(v["count"], 3);
        for private in [
            "opaque",
            "private",
            "secret",
            "example.test",
            "Music\\",
            "hidden",
        ] {
            assert!(!text.contains(private));
        }
        let parsed = read(
            text,
            if format == "playlist-json" {
                "list.json"
            } else {
                assert!(text.contains("\"'+Formula\",\"'@artist\",\"'-123\""));
                "list.csv"
            },
        );
        assert_eq!(parsed["rows"][0], parsed["rows"][2]);
        assert_eq!(parsed["rows"][0]["title"], "Line \"Two\", 3 (Live)");
        assert_eq!(parsed["rows"][0]["explicit"], true);
        assert_eq!(parsed["rows"][0]["live"], false);
    }
    let link = run(
        "transferJob",
        json!([{"linked":true,"source":{"title":"Set","count":4,"tracks":[null,{"title":"A/B","artist":"CC/DD"}]}}]),
    );
    assert_eq!(link["rows"][0]["position"], 1);
    assert_eq!(link["skipped"], 3);
    let files = json!([{"file":"a","title":"T"}]);
    let result = json!({"title":"Native","keys":["a","z","a"],"skipped":4});
    let resolved = run("resolveLocalPlaylist", json!([result, files]));
    assert_eq!(resolved["skipped"], 5);
    assert_eq!(resolved["tracks"], json!([files[0], files[0]]));
    assert_eq!(
        call("resolveLocalPlaylist", &[result, files, json!(true)]).unwrap_err(),
        "changedFiles"
    );
}

#[test]
fn ranking_manual_candidates_and_edition_collisions() {
    let wanted = json!({"title":"Ёлки, в декабре","artist":"Спектр","duration":183,"album":"Свет"});
    let a =
        json!({"id":"a","title":"елки в ДЕКАБРЕ","artist":"Спектр","seconds":184,"album":"Свет"});
    let other = json!({"id":"b","title":"ёлки в декабре","artist":"Спектр","album":"Другое"});
    let live = json!({"id":"c","title":"Елки в декабре (Live)","artist":"Спектр"});
    let pool = json!([a, other, live]);
    assert_eq!(run("matchCandidates", json!([wanted, pool]))["track"], a);
    assert_eq!(
        run("matchCandidates", json!([wanted, [other, live]]))["track"],
        Value::Null
    );
    let signal = json!({"id":"s","title":"Signal","artist":"Miró, Blue"});
    let rows = json!([{"title":"Siganl"},{"title":"Signal (feat. Blue)","artist":"Miro"}]);
    let indexed = run(
        "createPlaylistIndex",
        json!([[signal],{"rows":rows,"query":"miro sig","indices":true}]),
    );
    assert_eq!(
        indexed["matches"][0],
        json!({"track":null,"candidates":[0]})
    );
    assert_eq!(indexed["matches"][1]["track"], 0);
    assert_eq!(indexed["search"], json!([0]));
    let common = Value::Array(
        (0..300)
            .map(|i| json!({"id":i+1,"title":"Intro","artist":format!("Band {i}")}))
            .collect(),
    );
    let result = run(
        "matchPlaylist",
        json!([common,[common[299],{"title":"Intro"}],true]),
    );
    assert_eq!(result[0]["track"], 299);
    assert!(result[1]["track"].is_null());
    assert_eq!(result[1]["candidates"].as_array().unwrap().len(), 8);
}

#[test]
fn resumed_import_is_compatible_with_3x_hashes_and_rejects_stale_targets() {
    let rows = json!([{"title":"A","duration":120.3},{"title":"B","artist":"Cafe\u{301}","duration":0.000001},{"title":"C","live":true}]);
    let source = run("playlistSource", json!([rows]));
    assert_eq!(
        source,
        "1239cc45a6a7e2cd2ba78a1ab084fa8045ab1472013c7be10ed56d865811847d"
    );
    let initial = json!({"id":"a","title":"Test","tracks":[{"id":"p","file":"f1"},{"id":"r"}]});
    let target = run(
        "prepareTransfer",
        json!([initial,{"source":source,"slots":"+?+"},[]]),
    );
    assert_eq!(
        target["importProgress"]["order"],
        "6c6232f0c4459aaec0b2f94a3983e6e6319351533f760273efc3bf6e12c281fd"
    );
    assert_eq!(
        run("playlistProgress", json!([[target], source, 3]))["slots"],
        "+?+"
    );
    let full = json!({"id":"new","title":"Test","tracks":[{"id":"p","file":"f1","title":"changed"},{"id":22},{"id":"r"}]});
    let options = json!({"source":source,"slots":"+++","target":target});
    let result = run("prepareTransfer", json!([full, options, [target]]));
    assert_eq!(result["id"], "a");
    assert_eq!(result["tracks"][0], initial["tracks"][0]);
    assert_eq!(result["tracks"][1]["id"], 22);
    assert_eq!(result["importProgress"]["slots"], "+++");
    let mut renamed = target.clone();
    renamed["title"] = json!("Renamed while open");
    assert!(run("prepareTransfer", json!([full, options, [renamed]])).is_null());
    assert_eq!(
        run("playlistProgress", json!([[target, target], source, 3]))["conflict"],
        true
    );
    let old = run("legacyTransfer", json!([[initial], full, "+++"]));
    assert_eq!(old["legacy"]["slots"], "+?+");
    let ambiguous = json!({"id":"ambiguous","title":"Test","tracks":[{"id":"p","file":"f1"},{"id":"p","file":"f1"},{"id":"r"}]});
    assert_eq!(
        run("legacyTransfer", json!([[initial], ambiguous, "+++"])),
        json!({"possible":true})
    );
}

#[test]
fn batch_limits_retries_failed_searches_and_spreadsheet_output() {
    let mut entries = Value::Array(
        (0..125)
            .map(
                |i| json!({"row":{"query":format!("Artist {}",i%25)},"track":null,"candidates":[]}),
            )
            .collect(),
    );
    let first = run("planBatch", json!([entries]));
    assert_eq!(first["groups"].as_array().unwrap().len(), 20);
    assert_eq!(first["groups"][0]["indices"], json!([0, 25, 50, 75, 100]));
    for i in 0..125 {
        entries[i]["attempt"] = json!(i % 25 + 1);
    }
    entries[0]["track"] = json!({"id":"one"});
    entries[1]["excluded"] = json!(true);
    entries[2]["candidates"] = json!([{"id":"two"}]);
    assert_eq!(run("planBatch", json!([entries]))["label"], "retry");
    assert_eq!(
        run(
            "unmatchedText",
            json!([&entries.as_array().unwrap()[..4], "Missing"])
        ),
        "3. Artist 2\n4. Artist 3"
    );
    let pending = json!([{"row":{"title":"Sky","artist":"Band"},"candidates":[]}]);
    let failed = run("resolveBatch", json!([pending, [0], null, 1]));
    assert_eq!(failed[0]["failed"], true);
    let tracks = json!([{"id":"a","title":"Sky","artist":"Band"}]);
    let success = run("resolveBatch", json!([failed, [0], tracks, 2]));
    assert_eq!(success[0]["track"]["id"], "a");
    assert_eq!(success[0]["failed"], false);
}

#[test]
fn limits_and_invalid_inputs_are_rejected_before_publication() {
    reject("A\0B", "test.txt", "IMPORT_ENCODING");
    reject(&"x".repeat(MAX_BYTES + 1), "test.txt", "IMPORT_TOO_LARGE");
    reject(
        &"track\n".repeat(MAX_ROWS + 1),
        "test.txt",
        "IMPORT_TOO_MANY_ROWS",
    );
    reject(
        &format!("Artist,Title\n{}", "One,Song\n".repeat(MAX_ROWS + 1)),
        "big.csv",
        "IMPORT_TOO_MANY_ROWS",
    );
    reject(
        &format!("{}{}", "[".repeat(49), "]".repeat(49)),
        "deep.json",
        "IMPORT_INVALID",
    );
    reject("Title,Artist\nSong,\"bad", "set.csv", "IMPORT_INVALID");
    reject(
        "Cookie\tValue\nexample\tsecret",
        "set.txt",
        "IMPORT_UNSUPPORTED",
    );
    for bytes in [json!([226, 128]), json!([255, 254, 65])] {
        assert_eq!(
            call("parsePlaylist", &[bytes]).unwrap_err(),
            "IMPORT_ENCODING"
        );
    }
}

#[test]
#[ignore = "builds a 100,000-track catalog and 50,000 input rows"]
fn full_catalog_and_repeated_title() {
    let tracks=Value::Array((0..100_000).map(|i|json!({"id":format!("local-{i}"),"file":format!("key-{i}"),"title":format!("Запись {i}"),"artist":format!("Исполнитель {}",i%200),"album":format!("Диск {}",i%1500),"seconds":155+i%40})).collect());
    let mut request = json!({"query":"Запись 99999","indices":true});
    request["rows"] = Value::Array(
        (0..50_000)
            .map(|i| {
                let t = &tracks[99_999 - i * 2];
                json!({"title":t["title"],"artist":t["artist"],"duration":t["seconds"]})
            })
            .collect(),
    );
    let start = Instant::now();
    let result = call("createPlaylistIndex", &[tracks, request]).unwrap();
    eprintln!("Index 100k and match 50k: {:?}", start.elapsed());
    assert_eq!(result["count"], 100_000);
    assert_eq!(result["search"], json!([99_999]));
    for i in 0..50_000 {
        assert_eq!(result["matches"][i]["track"], 99_999 - i * 2);
    }
    let duplicates = Value::Array(
        (0..5000)
            .map(|i| json!({"id":i+1,"title":"Intro","artist":"Band"}))
            .collect(),
    );
    let rows = Value::Array(vec![json!({"title":"Intro","artist":"Band"}); 50_000]);
    let start = Instant::now();
    let result = call("matchPlaylist", &[duplicates, rows, json!(true)]).unwrap();
    eprintln!("50k repeated titles: {:?}", start.elapsed());
    for row in result.as_array().unwrap() {
        assert_eq!(row["track"], Value::Null);
        assert_eq!(row["candidates"].as_array().unwrap().len(), 8);
    }
}
