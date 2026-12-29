//! Offline discovery and playlist planning. No account, player or storage access.
//! Call CPU-intensive commands on the host's blocking worker pool.
mod audio;
mod discovery;
mod files;
mod library;
mod mix;
mod preview;
mod sense;
mod util;

pub use audio::*;
pub use discovery::*;
pub use files::*;
pub use library::*;
pub use mix::*;
pub use preview::*;
pub use sense::*;
pub use util::Random;

use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use util::*;

pub type Result<T> = std::result::Result<T, String>;

pub fn call(name: &str, args: &[Value]) -> Result<Value> {
    call_with_cancel(name, args, &AtomicBool::new(false))
}

pub fn call_with_cancel(name: &str, args: &[Value], stop: &AtomicBool) -> Result<Value> {
    check(stop)?;
    let arg = |i: usize| args.get(i).unwrap_or(&Value::Null);
    let list = |i: usize| rows(arg(i));
    let value = match name {
        "normalize" => json!(normalize(&string(arg(0)))),
        "fingerprint" => json!(fingerprint(arg(0))),
        "duplicates" => Value::Array(duplicates(list(0))),
        "fresh" => Value::Array(fresh(list(0), list(1), num(arg(2)), now(arg(3)))),
        "smart" => Value::Array(smart(list(0), arg(1), arg(2))),
        "describe" => json!(describe(text(arg(0)))),
        "discover" => Value::Array(discover(list(0), list(1), num(arg(2)), now(arg(3)))?),
        "summary" => summary(
            list(0),
            integer(arg(1)).unwrap_or_default(),
            integer(arg(2)).unwrap_or(i64::MAX),
        ),
        "catalogVersion" => catalog_version(arg(0)),
        "selectVersion" => select_version(arg(0), text(arg(1)), arg(2), arg(3)),
        "tagsOf" => tags_of(arg(0)),
        "tagPatch" => tag_patch(arg(0), arg(1)),
        "missingTags" => json!(missing_tags(arg(0))),
        "indexFiles" => index_files(list(0), stop)?,
        "selectFiles" => Value::Array(select_files(arg(0), arg(1))),
        "selectFileRows" => Value::Array(
            FileIndex::build(list(0), stop)?
                .select(arg(1))
                .into_iter()
                .cloned()
                .collect(),
        ),
        "matchesFilter" => json!(matches_filter(arg(0), text(arg(1)))),
        "filterTracks" => Value::Array(filter_tracks(list(0), text(arg(1)), arg(2), stop)?),
        "localRecording" => json!(local_recording(arg(0))),
        "marker" => json!(marker(arg(0))),
        "playRate" => number(play_rate(arg(0))),
        "tempo" => number(tempo(arg(0), arg(1))),
        "sameAlbum" => json!(same_album(arg(0), arg(1))),
        "albumPair" => json!(album_pair(arg(0), arg(1), arg(2))),
        "albumEdgeKey" => json!(album_edge_key(arg(0))),
        "keepsAlbumEdges" => json!(keeps_album_edges(arg(0), arg(1))),
        "mediaWindow" => media_window(arg(0), arg(1), arg(2)),
        "transitionSeconds" => number(transition_seconds(arg(0), arg(1), arg(2), arg(3))),
        "secondsLeft" => number(seconds_left(
            list(0),
            arg(1),
            arg(2),
            num(arg(3)),
            num(arg(4)),
        )),
        "deadlineAt" => json!(deadline_at(text(arg(0)), now(arg(1)))),
        "genres" => json!(genres(arg(0))),
        "filterMix" => filter_mix(list(0), arg(1), arg(2)),
        "buildMix" => build_mix(list(0), arg(1), num(arg(2)), arg(3), stop)?,
        "timedMix" => {
            let random = match args.get(2) {
                Some(Value::Null) => None,
                Some(v) if v.is_number() => Some(Random::from(&json!({"random":v}))),
                Some(o) if o.is_object() => Some(Random::from(o)),
                _ => Some(Random::from(arg(3))),
            };
            timed_mix(list(0), num(arg(1)), random, arg(3), stop)?
        }
        "replan" => replan(
            arg(0),
            list(1),
            Position {
                index: arg(2).as_u64().unwrap_or(u64::MAX) as usize,
                elapsed: num(arg(5)),
                duration: num(arg(6)),
                now: now(arg(7)),
            },
            arg(3),
            arg(4),
            stop,
        )?,
        "scenes" => scenes(),
        "initialSense" => initial_sense(),
        "rememberSense" => remember_sense(arg(0), list(1)),
        "restoreSense" => restore_sense(arg(0), arg(1), arg(2)),
        "sensePresets" => Value::Array(sense_presets(arg(0))),
        "saveScenario" => Value::Array(save_scenario(arg(0), arg(1), arg(2))?),
        "parseSense" => parse_sense(arg(0), arg(1), now(arg(2)))?,
        "planSense" => plan_sense(arg(0), stop)?,
        "discoveryKey" => json!(discovery_key(arg(0))),
        "previewStart" => number(preview_start(arg(0).as_f64().unwrap_or_default(), arg(1))),
        "discoveryOptions" => discovery_options(arg(0)),
        "excludeTrack" => exclude_track(arg(0), arg(1)),
        "historyFinds" => Value::Array(history_finds(
            list(0),
            list(1),
            list(2),
            text(arg(3)),
            truth(arg(4)),
            now(arg(5)),
        )),
        "uniqueReleases" => Value::Array(unique_releases(list(0))),
        "artistReleases" => {
            let mut seen = list(2).iter().map(string).collect();
            artist_releases(arg(0), list(1), &mut seen, now(arg(3)))
        }
        "onDevice" => json!(on_device(arg(0))),
        "seedOptions" => Value::Array(seed_options(list(0))),
        "createDiscovery" => create_discovery(arg(0)).snapshot(),
        "discoveryMore" => discovery_more(arg(0), arg(1), list(2), stop)?,
        "wheelGesture" => wheel_gesture(arg(0), num(arg(1)), num(arg(2))),
        "discoveryAudio" => discovery_audio(arg(0), arg(1))?,
        _ => return Err("Нет команды подбора".into()),
    };
    check(stop)?;
    Ok(value)
}
