use super::*;

#[tokio::test]
async fn invalid_search_is_distinct_from_an_empty_response() {
    let f = Fixture::logged(|r| match r.path.as_str() {
        "/search" => match r.param("text")[0].as_str() {
            "null" => Reply::result(Value::Null),
            "invalid" => Reply::result(json!({"tracks":{"results":false}})),
            _ => Reply::result(json!({"tracks":{"results":[]}})),
        },
        _ => panic!("unexpected endpoint"),
    })
    .await;
    for query in ["null", "invalid"] {
        assert!(f.call("search", &[json!(query)]).await.is_err());
    }
    let empty = f.call("search", &[json!("empty")]).await.unwrap();
    assert_eq!(empty["tracks"], json!([]));
}
use crate::{
    http::yandex_url,
    model::{album, track_in, valid_track},
    playback::{best_audio, media_link},
    versions::{Versions, github},
};

const UUID: &str = "00000000-0000-4000-8000-000000000001";
const ART: &str = "music-avatars.music.yandex.net/get-music-content/42/ab.a.123-1/%%";
const COVER: &str =
    "https://music-avatars.music.yandex.net/get-music-content/42/ab.a.123-1/400x400";

#[test]
fn music_avatar_cover_works_with_and_without_a_scheme() {
    for scheme in ["", "http://", "https://", "//"] {
        let uri = format!("{scheme}{ART}");
        let parent = json!({"id":91,"coverUri":uri});
        assert_eq!(album(&parent)["cover"], COVER, "album, {scheme}");
        assert_eq!(track_in(&json!({"id":3}), &parent)["cover"], COVER);
        assert_eq!(
            track_in(&json!({"id":3,"albums":[parent]}), &Value::Null)["cover"],
            COVER
        );
        assert_eq!(
            track_in(
                &json!({"id":3,"coverUri":uri,"cover":{"uri":"ignored/%%"}}),
                &parent
            )["cover"],
            COVER
        );
    }
}

#[tokio::test]
async fn catalog_keeps_cover_priority_and_playlist_cache_version() {
    let f = Fixture::new(|r| {
        assert!(!r.authorized);
        match r.path.as_str() {
            "/landing3/chart" => Reply::result(json!({"chart":{"tracks":[
                {"track":{"id":1,"coverUri":ART,"ogImage":"other/%%"}},
                {"track":{"id":2,"coverUri":"","cover":{"uri":ART,"itemsUri":["other/%%"]}}},
                {"track":{"id":3,"cover":{"itemsUri":[ART]},"ogImage":"other/%%"}},
                {"track":{"id":4,"ogImage":ART}},
                {"track":{"id":5,"albums":[{"coverUri":ART}]}},
            ]}})),
            "/albums/1/with-tracks" => Reply::result(json!({"id":1,"title":"Collection",
                "coverUri":ART, "volumes":[[{"id":7}]]})),
            "/search" => Reply::result(json!({
                "tracks":{"results":[{"id":8,"coverUri":ART}]},
                "artists":{"results":[{"id":9,"name":"Test","cover":{"uri":ART}}]},
                "albums":{"results":[{"id":1,"coverUri":ART}]},
                "playlists":{"results":[{"kind":3,"cover":{
                    "uri":"avatars.yandex.net/get-music-user-playlist/1/2.3.4/%%?1712829665068"
                }}]}
            })),
            _ => panic!("unexpected route"),
        }
    })
    .await;
    let chart = f.call("chart", &[]).await.unwrap();
    assert_eq!(chart.as_array().unwrap().len(), 5);
    for row in chart.as_array().unwrap() {
        assert_eq!(row["cover"], COVER);
    }
    let result = f.call("album", &[json!(1)]).await.unwrap();
    assert_eq!(result["cover"], COVER);
    assert_eq!(result["tracks"][0]["cover"], COVER);
    let search = f.call("search", &[json!("demo")]).await.unwrap();
    for field in ["tracks", "artists", "albums"] {
        assert_eq!(search[field][0]["cover"], COVER);
    }
    assert_eq!(
        search["playlists"][0]["cover"],
        "https://avatars.yandex.net/get-music-user-playlist/1/2.3.4/400x400?1712829665068"
    );
}

#[test]
fn track_album_and_id_contract() {
    let a = json!({"id":8,"title":"Collection","artists":[{"name":"First","id":9},{"name":"Second"}],
        "releaseDate":"2024-01-21T00:00:00Z","genre":"pop","cover":{"itemsUri":["img.test/%%"]}});
    let mut t = json!({"id":UUID,"durationMs":243125,"version":"  Live ","contentWarning":"explicit",
        "available":false,"bpm":120,"mood":"Calm"});
    assert_eq!(
        album(&a),
        json!({"id":"8","title":"Collection","artist":"First, Second","artistId":9,
        "year":"2024","kind":"album","releaseDate":"2024-01-21","cover":"https://img.test/400x400"})
    );
    assert_eq!(
        track_in(&t, &a),
        json!({"id":UUID,"title":"Без названия","artist":"First, Second","artistId":9,
        "album":"Collection","albumId":8,"seconds":243.125,"explicit":true,"unavailable":true,
        "version":"Live","bpm":120,"genre":"pop","mood":"Calm","cover":"https://img.test/400x400"})
    );
    t["version"] = json!("   ");
    assert!(track_in(&t, &a).get("version").is_none());
    for id in ["1", "123456789012345678", UUID] {
        assert!(valid_track(id));
    }
    for id in [
        "",
        "../1",
        "١",
        "1/2",
        "1234567890123456789",
        "abc",
        "100:2",
    ] {
        assert!(!valid_track(id));
    }
}

#[tokio::test]
async fn sensitive_queries_and_invalid_ids_never_leave_the_process() {
    let called = Arc::<AtomicUsize>::default();
    let count = called.clone();
    let f = Fixture::new(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        Reply::bad(400, "invalid")
    })
    .await;
    for s in [
        "https://example.test",
        "token=bad",
        "a.example/path",
        "сайт.рф:4",
        "ＰＡＳＳＷＯＲＤ： test",
        "oauth x",
        "be\u{200b}arer hidden",
        "C:\\file",
        "/tmp/test",
        "session_id : fixture",
        "x\nx",
        "пароль=пример",
    ] {
        assert!(f.call("search", &[json!(s)]).await.is_err());
    }
    assert!(f.call("search", &[json!("x".repeat(2049))]).await.is_err());
    for method in [
        "album",
        "artist",
        "trackDetails",
        "playlist",
        "similar",
        "lyrics",
        "stream",
        "scanQuality",
    ] {
        assert!(f.call(method, &[json!("../invalid")]).await.is_err());
    }
    for method in [
        "like",
        "sharedTracks",
        "library",
        "playlists",
        "favorites",
        "upload",
        "catalogPreview",
        "__yandexFiles",
    ] {
        assert!(f.call(method, &[]).await.is_err());
    }
    assert_eq!(seen(&called), 0);
}

#[tokio::test]
async fn public_search_chart_album_artist_and_guest_radio() {
    let f=Fixture::new(|r|{
        assert!(!r.authorized);
        assert_eq!(r.host,"api.music.yandex.net");
        match r.path.as_str() {
            "/search"=>{
                assert!(!r.client);
                assert_eq!(r.param("text"),["Password & пароль"]);
                assert_eq!(r.param("page"),["2"]);
                Reply::result(json!({"tracks":{"results":[{"id":1}]},"artists":{"results":[{"id":2,"name":"Other"}]},
                    "albums":{"results":[{"id":3}]},"podcasts":{"results":[{"id":4}]},
                    "playlists":{"results":[{"uid":4,"kind":5}]},"podcast_episodes":{"results":[{"id":6}]}}))
            }
            "/landing3/chart"=>Reply::result(json!({"chart":{"tracks":[{"track":{"id":7}},{"track":null}]}})),
            "/albums/1/with-tracks"=>Reply::result(json!({"id":1,"title":"Album","year":2024,
                "volumes":[[{"id":1}],[{"id":2}]]})),
            "/artists/4/brief-info"=>Reply::result(json!({"artist":{"name":"A","id":4,"verified":true,
                "description":{"text":"Bio"}},"popularTracks":[{"id":7}],"similarArtists":[{"id":3}],"albums":[{"id":1}]})),
            "/tracks/7/similar"=>Reply::result(json!({"similarTracks":[{"id":3}]})),
            _=>panic!("unexpected route"),
        }
    }).await;
    let result = f
        .call("search", &[json!("Password & пароль"), json!(2)])
        .await
        .unwrap();
    for (field, id) in [
        ("tracks", "1"),
        ("artists", "2"),
        ("albums", "3"),
        ("playlists", "5"),
        ("episodes", "6"),
    ] {
        assert_eq!(result[field][0]["id"], id);
    }
    assert_eq!(result["albums"][1]["id"], "4");
    assert_eq!(f.call("chart", &[]).await.unwrap()[0]["id"], "7");
    let album = f.call("album", &[json!(1)]).await.unwrap();
    assert_eq!(album["tracks"][1]["year"], 2024);
    let artist = f.call("artist", &[json!(4)]).await.unwrap();
    assert_eq!(artist["bio"], "Bio");
    assert_eq!(artist["artists"][0]["id"], "3");
    assert_eq!(f.call("wave", &[json!(7)]).await.unwrap()[0]["id"], "3");
}

#[cfg(windows)]
#[tokio::test]
async fn authorized_lists_timestamps_duplicates_details_and_wave() {
    let f = Fixture::logged(|r| {
        assert!(r.authorized);
        match r.path.as_str() {
            "/users/321/likes/tracks" => Reply::result(json!({"library":{"tracks":[
                {"id":UUID,"timestamp":"2020-01-01T03:00:00.001+03:00"},{"id":42},{"id":"bad"}]}})),
            "/tracks" => {
                assert_eq!(r.method, "POST");
                assert_eq!(r.form("with-positions"), ["true"]);
                let ids = r.form("track-ids");
                assert!(ids.len() <= 100);
                Reply::result(Value::Array(
                    ids.iter()
                        .rev()
                        .map(|id| json!({"id":id,"title":"Demo"}))
                        .collect(),
                ))
            }
            "/users/321/playlists/list" => {
                Reply::result(json!([{"uid":321,"kind":4,"title":"My list"}]))
            }
            "/users/321/likes/playlists" => Reply::result(json!([
                {"playlist":{"owner":{"uid":2},"kind":4,"title":"Saved"}},
                {"playlist":{"owner":{"uid":321},"kind":4,"title":"Duplicate"}}])),
            "/users/321/playlists/4" => Reply::result(json!({"uid":321,"kind":4,"tracks":[
                {"track":{"id":1}},{"id":42},{"id":42},{"id":UUID},{"id":"bad"}]})),
            "/users/321/likes/tracks/add-multiple" | "/users/321/likes/tracks/remove" => {
                assert_eq!(r.form("track-ids"), [UUID]);
                Reply::result(json!({"revision":2}))
            }
            "/rotor/station/user%3Aonyourwave/tracks" => {
                assert!(r.param("settings2") == ["true"] || r.param("queue") == ["42"]);
                Reply::result(json!({"sequence":[{"track":{"id":9}},{}]}))
            }
            "/info" => {
                assert!(!r.client);
                Reply::json(json!({"default_avatar_id":"321/avatar_test"}))
            }
            _ => panic!("unexpected route"),
        }
    })
    .await;
    let library = f.call("library", &[]).await.unwrap();
    assert_eq!(library["tracks"][0]["id"], UUID);
    assert_eq!(library["tracks"][0]["likedAt"], 1577836800001i64);
    assert_eq!(library["tracks"][1]["id"], "42");
    assert_eq!(library["playlists"].as_array().unwrap().len(), 2);
    assert_eq!(library["playlists"][0]["title"], "My list");
    assert_eq!(library["playlists"][1]["title"], "Saved");
    let list = f.call("playlist", &[json!(4), json!(321)]).await.unwrap();
    assert_eq!(
        list["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["1", "42", "42", UUID]
    );
    let keys = vec![42; 220].into_iter().chain(0..201).collect::<Vec<_>>();
    let batch = f.call("sharedTracks", &[json!(keys)]).await.unwrap();
    assert_eq!(batch[0]["id"], "42");
    assert_eq!(batch.as_array().unwrap().len(), 201);
    assert_eq!(
        f.call("trackDetails", &[json!(UUID)]).await.unwrap()["title"],
        "Demo"
    );
    for on in [true, false] {
        f.call("like", &[json!(UUID), json!(on)]).await.unwrap();
    }
    for args in [vec![], vec![json!(42)]] {
        assert_eq!(f.call("wave", &args).await.unwrap()[0]["id"], "9");
    }
    assert_eq!(
        f.call("avatar", &[]).await.unwrap(),
        "https://avatars.yandex.net/get-yapic/321/avatar_test/islands-200"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn partial_lists_invalid_avatar_and_cancelled_favorites() {
    let counter = Arc::<AtomicUsize>::default();
    let started = counter.clone();
    let f = Fixture::logged(move |r| match r.path.as_str() {
        "/users/321/playlists/list" => Reply::result(json!([{"kind":6,"uid":321}])),
        "/users/321/likes/playlists" => Reply::bad(403, "denied"),
        "/users/321/likes/tracks" => {
            started.fetch_add(1, Ordering::SeqCst);
            Reply::slow()
        }
        "/info" => Reply::json(json!({"default_avatar_id":"../../invalid"})),
        _ => panic!("unexpected route"),
    })
    .await;
    assert_eq!(f.call("playlists", &[]).await.unwrap()["partial"], true);
    assert_eq!(f.call("avatar", &[]).await.unwrap(), "");
    let ticket = [json!("ticket")];
    let (result, ()) = tokio::join!(f.call("favorites", &ticket), async {
        until(&counter, 1).await;
        f.call("cancelFavorites", &[json!("stale")]).await.unwrap();
        f.call("cancelFavorites", &ticket).await.unwrap();
    });
    assert_eq!(result.unwrap_err(), CANCELLED);
}

#[test]
fn foreign_hosts_and_encrypted_descriptors_are_rejected() {
    for url in [
        "http://music.yandex.net",
        "https://evil.invalid",
        "https://music.yandex.net.evil.invalid",
        "https://x@music.yandex.net",
        "https://music.yandex.net:444/",
        "https://music.yandex.net\\evil",
        "https://music.yandex.net/#fragment",
    ] {
        assert!(yandex_url(url).is_err());
    }
    for host in [
        "example.invalid",
        "host.yandex.net/unsafe",
        "@music.yandex.net",
    ] {
        assert!(
            media_link(
                format!("<data><host>{host}</host><path>/a</path><ts>1</ts><s>b</s></data>")
                    .as_bytes()
            )
            .is_err()
        );
    }
    assert!(media_link(b"<bad>").is_err());
    for field in [
        json!({"transport":"encraw"}),
        json!({"isEncrypted":true}),
        json!({"key":"fixture"}),
    ] {
        let mut info =
            json!({"codec":"flac","transport":"raw","url":"https://audio.yandex.net/path"});
        info.as_object_mut()
            .unwrap()
            .extend(field.as_object().unwrap().clone());
        assert!(best_audio(&info).is_none());
    }
    assert!(github("raw.githubusercontent.com/fcensor-data/FkCensorData/../../foreign/x").is_err());
}

#[cfg(windows)]
#[tokio::test]
async fn provider_quality_fallback_only_resolves_metadata() {
    let f=Fixture::logged(|r|match r.path.as_str() {
        "/get-file-info"=>{
            assert!(r.authorized && r.client);
            assert_eq!(r.param("transports"),["raw"]);
            assert_eq!(r.param("quality"),["lossless"]);
            if r.param("trackId")==["1"] {
                Reply::result(json!({"downloadInfo":{"codec":"flac-mp4","transport":"raw",
                    "urls":["https://untrusted.invalid/example","https://audio.yandex.net/fixture"]}}))
            } else {
                Reply::result(json!({"downloadInfo":{"codec":"flac","transport":"encraw"}}))
            }
        }
        "/tracks/2/download-info"=>Reply::result(json!([
            {"codec":"mp3","bitrateInKbps":320,"preview":true,"downloadInfoUrl":"https://audio.yandex.net/preview"},
            {"codec":"aac","bitrateInKbps":256,"downloadInfoUrl":"https://audio.yandex.net/descriptor"},
            {"codec":"mp3","bitrateInKbps":128,"downloadInfoUrl":"https://audio.yandex.net/other"}
        ])),
        "/descriptor"=>{
            assert!(!r.authorized&&!r.client);
            Reply::bytes("<download><host>audio.yandex.net</host><path>/fixture</path><ts>1</ts><s>x</s></download>")
        }
        "/tracks/2/lyrics"=>{
            if r.param("format")==["LRC"] {Reply::bad(404,"absent")}else{
                Reply::result(json!({"downloadUrl":"https://lyrics.yandex.net/fixture-text"}))
            }
        }
        "/fixture-text"=>{assert!(!r.authorized&&!r.client);Reply::bytes("synthetic caption")}
        _=>panic!("unexpected route"),
    }).await;
    let preferred = f
        .call("stream", &[json!(1), json!(false), json!("best")])
        .await
        .unwrap();
    assert_eq!(preferred["tag"], "FLAC · Lossless");
    assert_eq!(preferred["preferred"], true);
    assert!(
        preferred["url"]
            .as_str()
            .unwrap()
            .starts_with("https://audio.yandex.net/")
    );
    let fallback = f
        .call("stream", &[json!(2), json!(false), json!("best")])
        .await
        .unwrap();
    assert_eq!(fallback["tag"], "AAC · 256 кбит/с");
    assert!(
        fallback["url"]
            .as_str()
            .unwrap()
            .starts_with("https://audio.yandex.net/get-mp3/")
    );
    assert_eq!(
        f.call("scanQuality", &[json!(1)]).await.unwrap(),
        "FLAC · Lossless"
    );
    assert_eq!(
        f.call("lyrics", &[json!(2), json!(false)]).await.unwrap(),
        "synthetic caption"
    );
}
fn versions() -> Value {
    json!({"sources":[{
        "tracksStorages":[{"urlTemplate":"raw.githubusercontent.com/fcensor-data/FkCensorData/main/%%.mp3",
            "trackIds":[{"id":9,"v":1,"durationMs":1000}]}],
        "tracks":{"9":{"title":"Original"}},
        "albums":{"3":{"title":"Updated","artists":[{"id":5,"name":"Demo"}],"volumes":[[{"id":9}]]}},
        "artists":{"5":{"__fckCensor":{"popular":[9]}}}
    }]})
}
#[cfg(windows)]
#[tokio::test]
async fn native_decoder_never_requests_he_aac() {
    let f=Fixture::logged(|r|{
        assert_eq!(r.path,"/get-file-info");
        assert_eq!(r.param("codecs"),["flac,flac-mp4,aac-mp4,aac,mp3"]);
        Reply::result(json!({"downloadInfo":{"transport":"raw","codec":"aac-mp4","bitrate":192,"url":"https://audio.yandex.net/fixture"}}))
    }).await;
    let quality = f
        .call("scanQuality", &[json!(1), json!("native")])
        .await
        .unwrap();
    assert_eq!(quality, "AAC · 192 кбит/с");
    let media = f
        .call(
            "stream",
            &[json!(1), json!(false), json!("best"), json!("native")],
        )
        .await
        .unwrap();
    assert_eq!(media["tag"], quality);
}
#[tokio::test]
async fn first_versions_call_loads_cached_data_even_if_auth_is_not_started() {
    let f = Fixture::new(|_| panic!("local cache must not trigger HTTP")).await;
    std::fs::write(f.dir.path().join("versions.json"), versions().to_string()).unwrap();
    assert_eq!(f.call("versions", &[]).await.unwrap()["count"], 1);
    f.catalog.restore().await;
    assert_eq!(f.call("versions", &[]).await.unwrap()["count"], 1);
}
#[tokio::test]
async fn version_matches_are_local_only_and_return_keys_without_payloads() {
    let f = Fixture::new(|_| panic!("metadata lookup must not trigger HTTP")).await;
    std::fs::write(f.dir.path().join("versions.json"), versions().to_string()).unwrap();
    assert_eq!(
        f.call("versionMatches", &[json!("DEMO")]).await.unwrap(),
        json!({"tracks":["9"],"albums":["3"]})
    );
    assert_eq!(
        f.call("versionMatches", &[json!("original")])
            .await
            .unwrap(),
        json!({"tracks":["9"],"albums":[]})
    );
    assert!(
        f.call("versionMatches", &[json!("https://example.test/")])
            .await
            .is_err()
    );
}

#[tokio::test]
async fn read_retries_once_and_discards_remote_error_details() {
    let hits = Arc::<AtomicUsize>::default();
    let called = hits.clone();
    let f = Fixture::new(move |r| {
        assert_eq!(r.path, "/landing3/chart");
        called.fetch_add(1, Ordering::SeqCst);
        Reply::bad(429, "limited")
    })
    .await;
    let message = f.call("chart", &[]).await.unwrap_err();
    assert_eq!(seen(&hits), 2);
    assert_eq!(message, "Яндекс Музыка · 429");
}
#[tokio::test]
async fn versions_persist_and_failed_refresh_keeps_last_good_snapshot() {
    let counter = Arc::<AtomicUsize>::default();
    let n = counter.clone();
    let f = Fixture::new(move |r| match r.path.as_str() {
        "/fcensor-data/FkCensorData/main/list_v2.json" => {
            assert!(!r.authorized && !r.client);
            if n.fetch_add(1, Ordering::SeqCst) == 0 {
                Reply::json(versions())
            } else {
                Reply::json(json!({"sources":[]}))
            }
        }
        "/artists/5/brief-info" => Reply::result(json!({"artist":{"id":5},"albums":[{"id":3}]})),
        _ => panic!("unexpected route"),
    })
    .await;
    f.catalog.restore().await;
    f.call("refresh", &[]).await.unwrap();
    let good = f.call("versions", &[]).await.unwrap();
    assert_eq!(good["count"], 1);
    assert_eq!(good["tracks"]["9"]["audio"], true);
    assert!(good.get("audio").is_none());
    assert!(f.call("refresh", &[]).await.is_err());
    assert_eq!(f.call("versions", &[]).await.unwrap(), good);
    assert_eq!(
        f.call("album", &[json!(3), json!(true)]).await.unwrap()["tracks"][0]["seconds"],
        1
    );
    assert_eq!(
        f.call("artist", &[json!(5), json!(true)]).await.unwrap()["tracks"][0]["title"],
        "Original"
    );
    assert_eq!(
        f.call("stream", &[json!(9), json!(true)]).await.unwrap()["tag"],
        "Оригинал"
    );
    let reboot = Fixture::catalog(&f.dir, &Events::default());
    reboot.restore().await;
    assert_eq!(reboot.call("versions", &[]).await.unwrap(), good);
    assert!(Versions::parse(br#"{"sources":[{"tracks":{},"albums":{}}]}"#).is_err());
}
