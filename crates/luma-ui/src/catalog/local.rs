//! Catalog identities exist only for navigation. A file's playback ID and its personal
//! tags remain untouched. Grouping and sorting yield to the render loop on big libraries.
use super::*;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use unicode_normalization::UnicodeNormalization;

#[derive(Default)]
pub(super) struct Collection {
    request: Option<Request>,
    building: Option<Builder>,
    waiting: Option<Receiver<Result<Ready, ()>>>,
    pub(super) cards: Vec<Card>,
    failed: bool,
    done: bool,
}
impl Collection {
    pub(super) fn release(&mut self) {
        if self.request.is_some() {
            *self = Self::default();
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct Request {
    page: String,
    category: String,
    order: String,
    id: String,
    revision: u64,
    provider: u64,
    query: u64,
    page_no: u64,
    count: usize,
    private: bool,
}
#[derive(Default)]
struct Builder {
    cursor: Cursor,
    terms: Vec<String>,
    cards: Vec<Card>,
    known: HashMap<String, usize>,
    detail: Option<Card>,
    tracks: Vec<Value>,
}
#[derive(Default)]
struct Cursor {
    bucket: usize,
    list: usize,
    row: usize,
}
#[derive(Default)]
struct Ready {
    cards: Vec<Card>,
    detail: Option<Value>,
}
#[derive(Default, Debug)]
pub(super) struct Card {
    kind: String,
    id: String,
    uid: String,
    title: String,
    artist: String,
    cover: String,
    year: u64,
    count: usize,
}
impl Card {
    pub(super) fn as_json(&self) -> Value {
        let mut item = json!({"id":self.id,"kind":self.kind,"title":self.title,"artist":self.artist,
            "cover":self.cover});
        if self.year > 0 {
            item["year"] = json!(self.year);
        }
        if self.count > 0 {
            item["count"] = json!(self.count);
        }
        if !self.uid.is_empty() {
            item["uid"] = json!(self.uid);
        }
        item
    }
    fn from_item(item: &Value, kind: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            id: id_of(item),
            uid: key(&item["uid"]),
            title: string(&item["title"]).to_owned(),
            artist: string(&item["artist"]).to_owned(),
            cover: string(&item["cover"]).to_owned(),
            year: number(&item["year"]),
            count: item["count"]
                .as_u64()
                .map_or_else(|| rows(&item["tracks"]).len(), |v| v as usize),
        }
    }
    fn matches(&self, terms: &[String]) -> bool {
        if terms.is_empty() {
            return true;
        }
        let mut words = format!("{} {}", self.title, self.artist);
        if self.year > 0 {
            words.push_str(&format!(" {}", self.year));
        }
        let value = searchable(&words);
        terms.iter().all(|t| value.contains(t))
    }
    fn sample(&mut self, track: &Value) {
        self.count += 1;
        if self.cover.is_empty() {
            self.cover = string(&track["cover"]).to_owned();
        }
    }
}
fn number(v: &Value) -> u64 {
    v.as_u64()
        .filter(|n| *n <= 9_007_199_254_740_991)
        .unwrap_or_default()
}
fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn norm(s: &str) -> String {
    s.nfkc().collect::<String>().to_lowercase()
}
fn searchable(s: &str) -> String {
    norm(&clean(s)).replace('ё', "е")
}
fn compilation(credit: &str) -> bool {
    matches!(
        credit.to_lowercase().as_str(),
        "various"
            | "various artists"
            | "разные артисты"
            | "разные исполнители"
            | "va"
            | "v.a"
            | "v.a."
            | "va."
    )
}
fn performer(t: &Value) -> String {
    let name = clean(string(&t["artist"]));
    if name == "Локальный файл" {
        String::new()
    } else {
        name
    }
}
fn artist_card(performer: &str) -> Option<Card> {
    if performer.is_empty() || compilation(performer) {
        return None;
    }
    Some(Card {
        kind: "localArtist".to_owned(),
        id: format!("artist:{}", norm(performer)),
        title: performer.to_owned(),
        ..Default::default()
    })
}
fn album_card(t: &Value) -> Option<Card> {
    let title = clean(string(&t["album"]));
    if title.is_empty() {
        return None;
    }
    let credit = clean(string(&t["albumArtist"]));
    let artist = if compilation(&credit) || (credit.is_empty() && t["compilation"] == true) {
        "Разные исполнители".to_owned()
    } else if credit.is_empty() {
        performer(t)
    } else {
        credit
    };
    let year = number(&t["year"]);
    let release = norm(&clean(string(&t["mbReleaseId"])));
    let identity = if release.is_empty() {
        json!([norm(&title), norm(&artist), year])
    } else {
        json!(["mb", release])
    };
    Some(Card {
        kind: "localAlbum".to_owned(),
        id: format!("album:{identity}"),
        title,
        artist,
        year,
        ..Default::default()
    })
}
fn service_card(t: &Value, artist: bool) -> Option<Card> {
    let kind = if artist { "artist" } else { "album" };
    let id = key(&t[if artist { "artistId" } else { "albumId" }]);
    if !service_id(&id) {
        return None;
    }
    Some(Card {
        kind: kind.to_owned(),
        id,
        title: string(&t[kind]).to_owned(),
        artist: if artist {
            String::new()
        } else {
            string(&t["artist"]).to_owned()
        },
        year: if artist { 0 } else { number(&t["year"]) },
        cover: string(&t["cover"]).to_owned(),
        ..Default::default()
    })
}

impl Builder {
    fn add(&mut self, card: Card, track: Option<&Value>) {
        if card.id.is_empty() || !card.matches(&self.terms) {
            return;
        }
        let key = if card.kind == "playlist" || card.kind == "list" {
            format!("{}:{}:{}", card.kind, card.uid, card.id)
        } else {
            card.id.clone()
        };
        let index = *self.known.entry(key).or_insert_with(|| {
            let i = self.cards.len();
            self.cards.push(card);
            i
        });
        if let Some(t) = track {
            self.cards[index].sample(t);
        }
    }

    fn local(&mut self, request: &Request, track: &Value) {
        let album = album_card(track);
        match request.page.as_str() {
            "localAlbum" => {
                let Some(card) = album.filter(|c| c.id == request.id) else {
                    return;
                };
                self.detail.get_or_insert(card).sample(track);
                self.tracks.push(track.clone());
                return;
            }
            "localArtist" => {}
            _ if request.category == "albums" => {
                if let Some(card) = album {
                    self.add(card, Some(track));
                }
                return;
            }
            _ if request.category != "artists" => return,
            _ => {}
        }
        let singer = artist_card(&performer(track));
        let owner = album
            .as_ref()
            .and_then(|a| artist_card(&a.artist))
            .filter(|card| singer.as_ref().is_none_or(|s| s.id != card.id));
        for card in singer.into_iter().chain(owner) {
            if request.page == "localArtist" {
                if card.id != request.id {
                    continue;
                }
                self.detail.get_or_insert(card).sample(track);
                self.tracks.push(track.clone());
                if let Some(album) = album {
                    self.add(album, Some(track));
                }
                break;
            } else {
                self.add(card, Some(track));
            }
        }
    }
    fn remote(&mut self, app: &Luma, r: &Request, track: &Value) {
        if track["file"].is_string() || app.temp["filesIndex"][id_of(track)].is_number() {
            return;
        }
        if let Some(card) = service_card(track, r.category == "artists") {
            self.add(card, None);
        }
    }

    // One row per call, including an empty playlist. A long run of empty lists
    // should remain interruptible too.
    fn step(&mut self, app: &Luma, r: &Request) -> bool {
        let files = rows(&app.data["files"]);
        let search = r.page == "search";
        if self.cursor.bucket == 0 {
            if r.category != "playlists"
                && let Some(raw) = files.get(self.cursor.row)
            {
                self.cursor.row += 1;
                if app.data["fileTags"]
                    .as_object()
                    .is_some_and(|tags| !tags.is_empty())
                    || app.data["fileMatches"]["entries"].is_object()
                {
                    let mut t = raw.clone();
                    app.file_display(&mut t);
                    self.local(r, &t);
                } else {
                    self.local(r, raw);
                }
                return true;
            }
            if !matches!(r.page.as_str(), "library" | "search") {
                return false;
            }
            self.cursor.bucket = 1;
            self.cursor.row = 0;
        }
        if search {
            if self.cursor.bucket == 1 {
                if r.category == "playlists"
                    && let Some(item) = rows(&app.data["lists"]).get(self.cursor.row)
                {
                    self.cursor.row += 1;
                    self.add(Card::from_item(item, "list"), None);
                    return true;
                }
                self.cursor.bucket = 2;
                self.cursor.row = 0;
                // The provider already ranked the remaining results, possibly after
                // spelling correction. Don't filter them a second time.
                self.terms.clear();
            }
            if r.private {
                return false;
            }
            let live = rows(&app.remote["search"][&r.category]);
            let item = if let Some(row) = live.get(self.cursor.row) {
                row
            } else if r.category == "albums"
                && let Some(id) =
                    rows(&app.temp["searchExtras"]["albums"]).get(self.cursor.row - live.len())
            {
                &app.remote["versions"]["albums"][string(id)]
            } else {
                return false;
            };
            self.cursor.row += 1;
            let kind = match r.category.as_str() {
                "artists" => "artist",
                "albums" => "album",
                _ => "playlist",
            };
            self.add(Card::from_item(item, kind), None);
            return true;
        }
        match self.cursor.bucket {
            1 | 2 => {
                let data = if self.cursor.bucket == 1 {
                    &app.remote["favorites"]
                } else {
                    &app.data["likes"]
                };
                if let Some(track) = rows(data).get(self.cursor.row) {
                    self.remote(app, r, track);
                    self.cursor.row += 1;
                } else {
                    self.cursor.bucket += 1;
                    self.cursor.row = 0;
                }
            }
            _ => {
                let Some(list) = rows(&app.data["lists"]).get(self.cursor.list) else {
                    return false;
                };
                if let Some(track) = rows(&list["tracks"]).get(self.cursor.row) {
                    self.remote(app, r, track);
                    self.cursor.row += 1;
                } else {
                    self.cursor.list += 1;
                    self.cursor.row = 0;
                }
            }
        }
        true
    }

    fn finish(mut self, r: &Request) -> Ready {
        let sorted = if r.page == "search" {
            self.cards.partition_point(|c| {
                matches!(c.kind.as_str(), "localArtist" | "localAlbum" | "list")
            })
        } else {
            self.cards.len()
        };
        sort_cards(&mut self.cards[..sorted], &r.order);
        if r.page == "search" && sorted > 0 && sorted < self.cards.len() {
            let mut provider = self.cards.split_off(sorted);
            let mut device = std::mem::take(&mut self.cards).into_iter();
            let mut online = provider.drain(..provider.len().min(r.count));
            let mut ordered = Vec::with_capacity(device.len() + online.len());
            while device.len() + online.len() > 0 {
                ordered.extend(device.next());
                ordered.extend(online.next());
            }
            drop(online);
            ordered.extend(provider);
            self.cards = ordered;
        }
        let detail = self.detail.map(|card| {
            let mut item = card.as_json();
            sort_tracks(&mut self.tracks, r.page == "localArtist");
            item["tracks"] = Value::Array(self.tracks);
            item["albums"] = Value::Array(self.cards.drain(..).map(|a| a.as_json()).collect());
            item
        });
        Ready {
            cards: self.cards,
            detail,
        }
    }
}

// Use numeric digit runs without parsing an arbitrarily large integer. Russian
// titles precede Latin titles, and case and е/ё are folded for ordering.
fn natural(a: &str, b: &str) -> Ordering {
    fn weight(c: char) -> (u8, char) {
        (
            if c.is_alphabetic() && !('а'..='я').contains(&c) {
                1
            } else {
                0
            },
            c,
        )
    }
    let (mut a, mut b) = (a, b);
    while !a.is_empty() && !b.is_empty() {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            break;
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let l = a.bytes().take_while(u8::is_ascii_digit).count();
            let m = b.bytes().take_while(u8::is_ascii_digit).count();
            let (left, right) = (
                a[..l].trim_start_matches('0'),
                b[..m].trim_start_matches('0'),
            );
            let order = left.len().cmp(&right.len()).then_with(|| left.cmp(right));
            if order != Ordering::Equal {
                return order;
            }
            a = &a[l..];
            b = &b[m..];
        } else {
            let order = weight(x).cmp(&weight(y));
            if order != Ordering::Equal {
                return order;
            }
            a = &a[x.len_utf8()..];
            b = &b[y.len_utf8()..];
        }
    }
    a.len().cmp(&b.len())
}
#[derive(PartialEq, Eq)]
struct Title(String);
impl Ord for Title {
    fn cmp(&self, other: &Self) -> Ordering {
        natural(&self.0, &other.0).then_with(|| self.0.cmp(&other.0))
    }
}
impl PartialOrd for Title {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
fn title(text: &str) -> Title {
    Title(searchable(text))
}
fn sort_cards(items: &mut [Card], order: &str) {
    items.sort_by_cached_key(|c| {
        (
            std::cmp::Reverse(if order == "year" { c.year } else { 0 }),
            if order == "artist" {
                Some(title(&c.artist))
            } else {
                None
            },
            title(&c.title),
            title(&c.artist),
            c.year,
            title(&c.id),
        )
    });
}
fn sort_tracks(items: &mut [Value], artist: bool) {
    items.sort_by_cached_key(|t| {
        let n = number(&t["trackNumber"]);
        (
            std::cmp::Reverse(if artist { number(&t["year"]) } else { 0 }),
            if artist {
                Some(title(string(&t["album"])))
            } else {
                None
            },
            number(&t["discNumber"]).max(1),
            if n == 0 { u64::MAX } else { n },
            title(string(&t["title"])),
            title(&id_of(t)),
        )
    });
}

impl Luma {
    pub(crate) fn track_route(&self, t: &Value, artist: bool) -> Option<Value> {
        if t["kind"] == "localAlbum" {
            return if artist {
                artist_card(&clean(string(&t["artist"]))).map(|card| card.as_json())
            } else {
                None
            };
        }
        let id = id_of(t);
        if !id.is_empty()
            && let Some(i) = self.temp["filesIndex"][&id].as_u64()
            && let Some(raw) = rows(&self.data["files"]).get(i as usize)
            && id_of(raw) == id
        {
            let mut file = raw.clone();
            self.file_display(&mut file);
            return if artist {
                artist_card(&performer(&file))
            } else {
                album_card(&file)
            }
            .map(|card| card.as_json());
        }
        service_card(t, artist).map(|card| card.as_json())
    }

    pub(super) fn collect_catalog(&mut self, ui: &mut Ui, category: &str, order: &str) -> bool {
        let search = self.nav.page == "search";
        let request = Request {
            page: self.nav.page.clone(),
            category: category.to_owned(),
            order: order.to_owned(),
            id: self.nav.target.clone(),
            revision: self.temp["catalogRevision"].as_u64().unwrap_or_default(),
            provider: if search {
                rows(&self.temp["searchExtras"][category]).len() as u64
            } else {
                self.catalog_state.provider.revision
            },
            query: if search {
                self.temp["queryId"].as_u64().unwrap_or_default()
            } else {
                0
            },
            page_no: if search {
                self.temp["searchPage"].as_u64().unwrap_or_default()
            } else {
                0
            },
            count: if search {
                rows(&self.remote["search"][category]).len()
            } else {
                rows(&self.data["files"]).len()
            },
            private: search
                && (self.temp["queryLocal"] == true || self.settings()["privateMode"] == true),
        };
        let mut state = std::mem::take(&mut self.catalog_state.library);
        if state.request.as_ref() != Some(&request) {
            let mut building = Builder::default();
            if search {
                let query = self.temp["queryText"].as_str().unwrap_or(&self.nav.query);
                building.terms = searchable(query)
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
            }
            state = Collection {
                request: Some(request.clone()),
                building: Some(building),
                ..Default::default()
            };
            self.temp["catalogPageSize"] = json!(100);
            if request.page.starts_with("local") {
                self.remote["collection"] = Value::Null;
            }
        }
        let mut update = None;
        if let Some(building) = state.building.as_mut() {
            let start = Instant::now();
            let mut done = false;
            for i in 0..4096 {
                if !building.step(self, &request) {
                    done = true;
                    break;
                }
                if i % 16 == 15 && start.elapsed() >= Duration::from_micros(1900) {
                    break;
                }
            }
            if done && let Some(builder) = state.building.take() {
                if builder.cards.len() + builder.tracks.len() <= 256 {
                    update = Some(builder.finish(&request));
                } else {
                    let (send, recv) = mpsc::sync_channel(1);
                    let ctx = self.context.clone();
                    let req = request.clone();
                    if std::thread::Builder::new()
                        .name("luma-catalog-order".into())
                        .spawn(move || {
                            let value = builder.finish(&req);
                            let _ = send.send(Ok(value));
                            ctx.request_repaint();
                        })
                        .is_ok()
                    {
                        state.waiting = Some(recv);
                    } else {
                        state.failed = true;
                    }
                }
            }
        }
        if let Some(recv) = &state.waiting {
            match recv.try_recv() {
                Ok(Ok(result)) => {
                    update = Some(result);
                    state.waiting = None
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => {
                    state.waiting = None;
                    state.failed = true;
                }
            }
        }
        if let Some(result) = update {
            state.cards = result.cards;
            if request.page.starts_with("local") {
                self.remote["collection"] = result.detail.unwrap_or_default();
                if self.remote["collection"].is_null() {
                    self.temp["errors"]["collection"] = json!(say(
                        "В этой подборке больше нет локальных записей.",
                        "There are no local tracks in this collection."
                    ));
                }
            }
            state.done = true;
        }
        if state.failed {
            message(
                ui,
                say(
                    "Не удалось упорядочить медиатеку.",
                    "Could not sort the library.",
                ),
            );
            if pill(ui, "RefreshCw", say("Повторить", "Retry"), false) {
                state.release();
                self.context.request_repaint();
            }
        } else if !state.done {
            ui.horizontal(|ui| {
                ui.spinner();
                message(ui, say("Собираю записи…", "Gathering your music…"));
            });
            if state.building.is_some() {
                self.context.request_repaint();
            }
        }
        let done = state.done;
        self.catalog_state.library = state;
        done
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    fn request(page: &str, category: &str, id: &str) -> Request {
        Request {
            page: page.to_owned(),
            category: category.to_owned(),
            order: "title".to_owned(),
            id: id.to_owned(),
            revision: 0,
            provider: 0,
            query: 0,
            page_no: 0,
            count: 0,
            private: false,
        }
    }
    fn build(app: &Luma, r: &Request, term: &str) -> Ready {
        let mut b = Builder {
            terms: searchable(term)
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            ..Default::default()
        };
        while b.step(app, r) {}
        b.finish(r)
    }
    // Same inputs as scripts/check-local-catalog.mjs. Navigation and playback
    // use different keys, and an album credited to a compilation has no owner.
    #[test]
    fn credits_multiple_artists_compilation_and_natural_order() {
        let mut app = fixture();
        app.data["files"] = json!([
            {"id":"local-v3","title":"Track v3","artist":"Ёлка","album":"Mix 10","albumArtist":"Lead"},
            {"id":"local-v1","title":"Track v1","artist":"Ёлка","album":"Mix 2","compilation":true},
            {"id":"local-v2","title":"Track v2","artist":"Another","album":"Mix 2","albumArtist":"Various Artists"},
            {"id":"local-v4","title":"Track v4","artist":"Lead","album":"Mix 10"},
        ]);
        app.data["lists"] = json!([]);
        let albums = build(&app, &request("library", "albums", ""), "").cards;
        assert_eq!(albums.len(), 2);
        assert_eq!(albums[0].title, "Mix 2");
        assert_eq!(albums[0].artist, "Разные исполнители");
        assert_eq!(albums[1].title, "Mix 10");
        assert_eq!(albums[1].artist, "Lead");
        assert!(app.track_route(&albums[0].as_json(), true).is_none());
        let local = |artist: bool, id: &str| {
            let req = request(
                if artist { "localArtist" } else { "localAlbum" },
                "albums",
                id,
            );
            let d = build(&app, &req, "").detail.unwrap();
            rows(&d["tracks"]).iter().map(id_of).collect::<Vec<_>>()
        };
        assert_eq!(local(false, &albums[0].id), ["local-v1", "local-v2"]);
        assert_eq!(local(true, "artist:lead"), ["local-v3", "local-v4"]);
        assert_eq!(local(true, "artist:ёлка"), ["local-v1", "local-v3"]);
        assert_eq!(
            build(&app, &request("library", "artists", ""), "")
                .cards
                .len(),
            3
        );
        assert_eq!(
            build(&app, &request("search", "albums", ""), " lead  MIX ").cards[0].title,
            "Mix 10"
        );
        assert_eq!(
            build(&app, &request("search", "artists", ""), "елка").cards[0].title,
            "Ёлка"
        );
    }
    #[test]
    fn multiple_discs_and_legacy_records_have_stable_positions() {
        let mut app = fixture();
        app.data["lists"] = json!([]);
        app.data["files"] = json!([
            {"id":"last","title":"Track b","artist":"Art","album":"Set","discNumber":2,"trackNumber":1},
            {"id":"old","title":"Track 10","artist":"Art","album":"Set"},
            {"id":"older","title":"Track 9","artist":"Art","album":"Set"},
            {"id":"second","title":"Track c","artist":"Art","album":"Set","discNumber":1,"trackNumber":2,"cover":"test"},
            {"id":"first","title":"Track z","artist":" art ","album":"SET","discNumber":1,"trackNumber":1},
            {"id":"unknown","title":"Track 0","artist":"Локальный файл","album":""},
            {"id":"other","title":"Track a","artist":"Other","album":"Set"},
            {"id":"oldMix","title":"Track q","artist":"Art","album":"Set","year":2020},
            {"id":"newMix","title":"Track w","artist":"Art","album":"Set","year":2025}
        ]);
        let req = request("localAlbum", "albums", r#"album:["set","art",0]"#);
        let item = build(&app, &req, "").detail.unwrap();
        assert_eq!(item["cover"], "test");
        assert_eq!(
            rows(&item["tracks"]).iter().map(id_of).collect::<Vec<_>>(),
            ["first", "second", "older", "old", "last"]
        );
        let mut query = request("library", "albums", "");
        query.order = "year".into();
        assert_eq!(build(&app, &query, "").cards[0].year, 2025);
        query.order = "artist".into();
        assert_eq!(
            build(&app, &query, "").cards.last().unwrap().artist,
            "Other"
        );
        app.data["files"] = json!([{"id":"a","artist":"Art","album":"Set","mbReleaseId":"Ａ"},{"id":"b","artist":"Art","album":"Set","mbReleaseId":"B"}]);
        let result = build(&app, &query, "");
        assert_eq!(result.cards.len(), 2);
        assert_eq!(result.cards[0].id, r#"album:["mb","a"]"#);
        assert!(build(&app, &req, "").detail.is_none());
    }
    #[test]
    fn replacement_keeps_service_destination_and_aggregates_deduplicate() {
        let mut app = fixture();
        let t = json!({"id":"123","albumId":7,"artistId":23,"album":"Set","artist":"Art","file":"replacement"});
        assert_eq!(app.track_route(&t, false).unwrap()["id"], "7");
        assert_eq!(app.track_route(&t, true).unwrap()["id"], "23");
        app.data["files"] = json!([]);
        app.remote["favorites"] =
            json!([{"id":"123","albumId":7,"artistId":23,"album":"Set","artist":"Art"}]);
        app.data["likes"] = app.remote["favorites"].clone();
        app.data["lists"] = json!([{"tracks":[app.remote["favorites"][0],{"id":"124","album":"Another","albumId":9,"artistId":23,"artist":"Art"}]}]);
        assert_eq!(
            build(&app, &request("library", "albums", ""), "")
                .cards
                .len(),
            2
        );
        assert_eq!(
            build(&app, &request("library", "artists", ""), "")
                .cards
                .len(),
            1
        );
    }
}
