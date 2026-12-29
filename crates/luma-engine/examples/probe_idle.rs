//! Controlled CPU probe. The system audio driver is never opened.
#[path = "../tests/common/pcm.rs"]
mod pcm;
use luma_engine::{Engine, Snapshot, Source, Track};
use std::io::{self, Write};
use std::thread;
use std::time::{Duration, Instant};

fn measure(phase: &str) -> io::Result<()> {
    thread::sleep(Duration::from_millis(650));
    println!("begin {phase}");
    io::stdout().flush()?;
    thread::sleep(Duration::from_secs(4));
    println!("end {phase}");
    io::stdout().flush()
}

fn wait_for(engine: &Engine, ready: impl Fn(&Snapshot) -> bool) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(6);
    while !ready(&engine.snapshot()) {
        if Instant::now() >= deadline {
            return Err(io::Error::other(
                "The synthetic stream did not reach the requested state.",
            ));
        }
        thread::sleep(Duration::from_millis(15));
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = pcm::File::new(pcm::wav(48000, 2, 48000 * 15));
    let engine = Engine::silent(48000)?;
    engine.restore_device(None)?;
    measure("idle")?;
    engine.play(Track::new(1, Source::File(file.0.clone())))?;
    wait_for(&engine, |s| s.playing && s.elapsed > 0.1)?;
    measure("playing")?;
    let played = engine.snapshot().elapsed;
    if !(3.5..7.).contains(&played) {
        return Err(io::Error::other("The synthetic stream was interrupted.").into());
    }
    engine.pause()?;
    wait_for(&engine, |s| {
        !s.playing && !s.loading && s.diagnostics.buffered_ms == 0
    })?;
    let frozen = engine.snapshot().elapsed;
    measure("paused")?;
    assert_eq!(frozen, engine.snapshot().elapsed);
    // Keep counters readable while the launcher samples the final marker.
    thread::sleep(Duration::from_millis(300));
    engine.stop()?;
    Ok(())
}
