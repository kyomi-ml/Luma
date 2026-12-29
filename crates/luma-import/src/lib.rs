//! Offline playlist transfer and matching. All input is caller-supplied data.
//! No filesystem, network, profile globals, or persistent caches are used.
use serde_json::Value;

pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_ROWS: usize = 50_000;
const INVALID: &str = "IMPORT_INVALID";
const TOO_LARGE: &str = "IMPORT_TOO_LARGE";
const TOO_MANY: &str = "IMPORT_TOO_MANY_ROWS";
const UNSUPPORTED: &str = "IMPORT_UNSUPPORTED";
const EMPTY: &str = "IMPORT_EMPTY";
const INDEX: &str = "IMPORT_INDEX";
type Result<T> = std::result::Result<T, &'static str>;

macro_rules! re {
    ($pattern:literal) => {{
        static RE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).expect("constant pattern"));
        &*RE
    }};
}

mod batch;
mod documents;
mod labels;
mod matcher;
mod native;
mod parse;
mod progress;
mod xml;

pub use documents::{document_header, document_row};

/// Run on a blocking worker. Large catalog inputs are borrowed while building
/// a temporary index, which expires with this call and cannot cross profiles.
pub fn call(name: &str, args: &[Value]) -> std::result::Result<Value, String> {
    dispatch(name, args, None).map_err(str::to_owned)
}

/// Native workers can borrow the profile's immutable playlist column. Only
/// review and commit validation consume it, in place of the null third slot.
pub fn call_with_lists(
    name: &str,
    args: &[Value],
    lists: &Value,
) -> std::result::Result<Value, String> {
    if !matches!(name, "reviewPlaylist" | "checkImport") || !args.get(2).is_some_and(Value::is_null)
    {
        return Err(INVALID.into());
    }
    dispatch(name, args, Some(lists)).map_err(str::to_owned)
}

fn dispatch(name: &str, args: &[Value], lists: Option<&Value>) -> Result<Value> {
    let get = |i| args.get(i).unwrap_or(&Value::Null);
    let a = get(0);
    let b = get(1);
    let c = lists.unwrap_or_else(|| get(2));
    match name {
        "cleanPlaylistLabel" => Ok(Value::from(labels::label(string(a)))),
        "parseYandexPlaylistLink" => Ok(labels::yandex_link(string(a)).unwrap_or_default()),
        "playlistFileSource" => Ok(labels::file_source(string(a))
            .map(Value::from)
            .unwrap_or_default()),
        "parsePlaylist" => {
            let filename = match args.get(1) {
                Some(v) => v.as_str().ok_or(INVALID)?,
                None => "playlist.txt",
            };
            parse::parse(a, filename, index(args.get(2))?)
        }
        "xmlPlaylists" => xml::lists(
            string(a),
            args.get(1)
                .map_or(Ok(MAX_ROWS), |v| index(Some(v)))?
                .min(MAX_ROWS),
            None,
        ),
        "documentSource" => documents::source(a),
        "portableDocument" => documents::portable_document(a, string(b)),
        "publicPlaylist" => documents::public(a),
        "transferJob" => documents::transfer(a),
        "reviewPlaylist" => native::review(a, array(b)?, array(c)?, get(3)),
        "checkImport" => native::check(a, b, array(c)?, get(3) == true, lists.is_some()),
        "resolveLocalPlaylist" => documents::resolve_local(a, array(b)?, c == true),
        "importQuery" => Ok(Value::from(matcher::query(a))),
        "matchCandidates" => Ok(matcher::candidates(a, array(b)?, compact(c))),
        "createPlaylistIndex" => matcher::create(array(a)?, b),
        "matchPlaylist" => matcher::match_rows(array(a)?, array(b)?, compact(c)),
        "searchPlaylist" => Ok(matcher::search(array(a)?, string(b), compact(c))),
        "playlistSource" => progress::source(array(a)?, index(args.get(1))?).map(Value::String),
        "sameRecording" => Ok(Value::Bool(progress::same_recording(a, b))),
        "sameTitle" => Ok(Value::Bool(progress::same_title(a, b))),
        "legacyTransfer" => progress::legacy(array(a)?, b, string(c)),
        "playlistProgress" => progress::progress(array(a)?, string(b), index(Some(c))?),
        "prepareTransfer" => progress::prepare(a, b, array(c)?),
        "group" => Ok(Value::from(batch::group(a))),
        "planBatch" => batch::plan(array(a)?),
        "unmatchedText" => batch::unmatched(array(a)?, string(b)),
        "resolveBatch" => batch::resolve(array(a)?, array(b)?, c, get(3)),
        "searchCatalog" => Ok(batch::catalog(a)),
        _ => Err(UNSUPPORTED),
    }
}

fn compact(options: &Value) -> bool {
    options == true || options["indices"] == true
}

fn index(value: Option<&Value>) -> Result<usize> {
    match value {
        None => Ok(0),
        Some(v) => v
            .as_f64()
            .filter(|x| *x >= 0.0 && *x <= 9_007_199_254_740_991.0 && x.fract() == 0.0)
            .map(|x| x as usize)
            .ok_or(INDEX),
    }
}

fn array(v: &Value) -> Result<&[Value]> {
    v.as_array().map(Vec::as_slice).ok_or(INVALID)
}

fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn limited<T>(rows: &[T]) -> Result<&[T]> {
    if rows.len() > MAX_ROWS {
        Err(TOO_MANY)
    } else {
        Ok(rows)
    }
}

fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(v) => v.as_f64() != Some(0.0),
        Value::String(v) => !v.is_empty(),
        _ => true,
    }
}
