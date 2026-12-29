use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

#[derive(Clone, Copy)]
enum Response {
    Range,
    NoRange,
    ShortRanges,
    WrongRange,
    Login,
    Redirect,
    Retry,
    Disconnect,
    Expired,
    Slow,
    ExpireAfterDrop,
}

struct LocalMedia {
    address: std::net::SocketAddr,
    seeks: Arc<Mutex<Vec<usize>>>,
    sizes: Arc<Mutex<Vec<Option<usize>>>>,
    stalled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl LocalMedia {
    fn new(response: Response) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seeks = Arc::new(Mutex::new(Vec::new()));
        let requests = seeks.clone();
        let sizes = Arc::new(Mutex::new(Vec::new()));
        let requested_sizes = sizes.clone();
        let stalled = Arc::new(AtomicBool::new(matches!(response, Response::Slow)));
        let stall = stalled.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let shutdown = stop.clone();
        let worker = thread::spawn(move || {
            let bytes = wav(48000, 2, 48000 * 5);
            for stream in listener.incoming() {
                if shutdown.load(Ordering::Acquire) {
                    return;
                }
                let mut stream = stream.unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut req = BufReader::new(&stream);
                let mut offset = None;
                let mut upper = None;
                loop {
                    let mut line = String::new();
                    if req.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some((key, value)) = line.split_once(':')
                        && key.eq_ignore_ascii_case("range")
                    {
                        let range = value
                            .trim()
                            .strip_prefix("bytes=")
                            .and_then(|v| v.split_once('-'));
                        offset = range.and_then(|(v, _)| v.parse::<usize>().ok());
                        upper = range.and_then(|(_, v)| v.parse::<usize>().ok());
                    }
                }
                let Some(offset) = offset else {
                    continue;
                };
                requested_sizes
                    .lock()
                    .unwrap()
                    .push(upper.map(|last| last + 1 - offset));
                let first = {
                    let mut requests = requests.lock().unwrap();
                    requests.push(offset);
                    requests.len() == 1
                };
                let response = if matches!(response, Response::Retry) && !first {
                    Response::Range
                } else {
                    response
                };
                let header = match response {
                    Response::Login => Some("401 Unauthorized"),
                    Response::Redirect => Some("302 Found\r\nLocation: /must-not-be-followed"),
                    Response::Retry => Some("503 Service Unavailable"),
                    Response::Expired => Some("410 Gone"),
                    Response::ExpireAfterDrop if offset == 98_317 => Some("403 Forbidden"),
                    _ => None,
                };
                if let Some(status) = header {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                    );
                    continue;
                }
                let end = if matches!(response, Response::ShortRanges) {
                    bytes.len().min(offset + 16384)
                } else {
                    bytes.len().min(upper.map_or(bytes.len(), |last| last + 1))
                };
                if matches!(response, Response::NoRange) {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                        bytes.len()
                    );
                    let _ = stream.write_all(&bytes);
                } else {
                    let start = offset + usize::from(matches!(response, Response::WrongRange));
                    let _ = write!(
                        stream,
                        "HTTP/1.1 206 Partial Content\r\nConnection: close\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\n\r\n",
                        end - offset,
                        start,
                        end - 1,
                        bytes.len()
                    );
                    // The codec probe may inspect end tags before decoding.
                    let sent = if offset == 0
                        && matches!(response, Response::Disconnect | Response::ExpireAfterDrop)
                    {
                        98_317
                    } else {
                        end
                    };
                    if offset == 0 && !first && stall.load(Ordering::Acquire) {
                        let _ = stream.write_all(&bytes[..65_536]);
                        while stall.load(Ordering::Acquire) && !shutdown.load(Ordering::Acquire) {
                            thread::sleep(Duration::from_millis(6));
                        }
                        let _ = stream.write_all(&bytes[65_536..sent]);
                    } else {
                        let _ = stream.write_all(&bytes[offset..sent]);
                    }
                }
            }
        });
        Self {
            address,
            seeks,
            sizes,
            stalled,
            stop,
            worker: Some(worker),
        }
    }
    fn track(&self) -> Track {
        Track::new(
            42,
            Source::LocalUrl(format!(
                "http://{}/media/synthetic?id=fixture",
                self.address
            )),
        )
    }
}

#[test]
fn background_decoder_only_reads_small_ranges_until_promotion() {
    let media = LocalMedia::new(Response::Range);
    let local = File::new(wav(48_000, 2, 48_000 * 4));
    let engine = Engine::silent(48_000).unwrap();
    engine.play(local.track(1)).unwrap();
    started(&engine, 1);
    engine.prepare(media.track()).unwrap();
    until(&engine, |s| {
        s.diagnostics.prepared_count == 1 && s.diagnostics.preload_ready
    });
    {
        let sizes = media.sizes.lock().unwrap();
        assert!(sizes.len() >= 2, "{sizes:?}");
        assert!(sizes.iter().all(|&n| n == Some(96 * 1024)), "{sizes:?}");
    }
    engine.advance(1, 42).unwrap();
    started(&engine, 42);
    until(&engine, |s| {
        s.playing && s.elapsed > 1.1 && s.diagnostics.read_ahead_ms > 1000
    });
    assert!(media.sizes.lock().unwrap().contains(&None));
}

#[test]
fn slow_source_blocks_preloading_until_the_playing_stream_refills() {
    let media = LocalMedia::new(Response::Slow);
    let engine = Engine::silent(48_000).unwrap();
    engine.play(media.track()).unwrap();
    started(&engine, 42);
    let weak = until(&engine, |s| {
        s.elapsed > 0.15 && s.diagnostics.preload_pressure
    });
    assert!(!weak.diagnostics.preload_ready);
    media.stalled.store(false, Ordering::Release);
    let full = until(&engine, |s| s.playing && s.diagnostics.preload_ready);
    assert!(!full.diagnostics.preload_pressure);
    assert!(full.diagnostics.read_ahead_ms >= 1000);
}
impl Drop for LocalMedia {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
        self.worker.take().unwrap().join().unwrap();
    }
}

#[test]
fn authenticated_loopback_can_seek_with_range() {
    let media = LocalMedia::new(Response::Range);
    let engine = Engine::silent(48000).unwrap();
    engine.play(media.track()).unwrap();
    started(&engine, 42);
    engine.seek(3.2).unwrap();
    let snapshot = until(&engine, |s| s.playing && s.elapsed >= 3.24);
    assert_eq!(snapshot.duration, 5.);
    assert!(snapshot.peak[0] > 0.);
    let offsets = media.seeks.lock().unwrap();
    assert!(offsets.contains(&0));
    assert!(offsets.iter().any(|&v| v > 500_000), "{offsets:?}");
}

#[test]
fn successful_short_ranges_are_reassembled_and_stream_only_fallback_works() {
    for mode in [Response::ShortRanges, Response::NoRange] {
        let media = LocalMedia::new(mode);
        let engine = Engine::silent(48000).unwrap();
        let mut track = media.track();
        track.start = 0.9;
        engine.play(track).unwrap();
        started(&engine, 42);
        let s = until(&engine, |s| s.playing && s.elapsed > 1.02);
        assert!(s.peak[0] > 0.);
        if matches!(mode, Response::ShortRanges) {
            assert!(media.seeks.lock().unwrap().len() > 1);
        }
    }
}

#[test]
fn authorization_content_range_and_redirects_fail_closed() {
    for (mode, want) in [
        (Response::Login, AudioError::Login),
        (Response::Expired, AudioError::Expired),
        (Response::WrongRange, AudioError::Corrupt),
        (Response::Redirect, AudioError::Unavailable),
    ] {
        let media = LocalMedia::new(mode);
        let engine = Engine::silent(48000).unwrap();
        engine.play(media.track()).unwrap();
        let result = event(&engine, |e| matches!(e, Event::Failed { .. }));
        assert!(
            matches!(result,Event::Failed{serial:42,error} if error==want),
            "{result:?}"
        );
        assert_eq!(media.seeks.lock().unwrap().len(), 1);
    }
}

#[test]
fn dropped_body_resumes_at_the_next_byte_without_restarting_the_decoder() {
    let media = LocalMedia::new(Response::Disconnect);
    let engine = Engine::silent(48000).unwrap();
    engine.play(media.track()).unwrap();
    started(&engine, 42);
    let s = until(&engine, |s| {
        s.playing && s.elapsed > 0.72 && s.diagnostics.read_ahead_ms > 750
    });
    assert!(s.peak[0] > 0.);
    let seeks = media.seeks.lock().unwrap();
    assert_eq!(seeks.last(), Some(&98_317), "{seeks:?}");
    assert_eq!(seeks.iter().filter(|&&n| n == 98_317).count(), 1);
    assert!(seeks.iter().filter(|&&n| n == 0).count() <= 2);
}

#[test]
fn expired_media_url_after_a_drop_is_not_treated_as_end_of_track() {
    let media = LocalMedia::new(Response::ExpireAfterDrop);
    let engine = Engine::silent(48_000).unwrap();
    engine.play(media.track()).unwrap();
    started(&engine, 42);
    let result = event(&engine, |e| {
        matches!(
            e,
            Event::Failed { .. } | Event::Ended { .. } | Event::Retrying { .. }
        )
    });
    assert!(
        matches!(
            result,
            Event::Failed {
                serial: 42,
                error: AudioError::Login
            }
        ),
        "{result:?}"
    );
    let seeks = media.seeks.lock().unwrap();
    assert_eq!(seeks.iter().filter(|&&n| n == 98_317).count(), 1);
}

#[test]
fn retry_transient_failure_then_start_once() {
    let media = LocalMedia::new(Response::Retry);
    let engine = Engine::silent(48000).unwrap();
    engine.play(media.track()).unwrap();
    event(&engine, |e| {
        matches!(
            e,
            Event::Retrying {
                serial: 42,
                attempt: 1,
                error: AudioError::Offline
            }
        )
    });
    started(&engine, 42);
    assert!(engine.snapshot().playing);
    assert!(media.seeks.lock().unwrap().len() >= 2);
}
