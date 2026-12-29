//! Optional developer check. Supply a local FFmpeg binary as the only argument.
//! No network, hardware output, music collection or account is used.
use luma_engine::{Engine, Event, Source, Track};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

fn verify(path: &Path, wanted_rate: u32) -> Result<(), String> {
    let engine = Engine::silent(48000).map_err(|e| e.to_string())?;
    engine
        .play(Track::new(1, Source::File(path.into())))
        .map_err(|e| e.to_string())?;
    let began = Instant::now();
    let mut sought = false;
    while began.elapsed() < Duration::from_secs(8) {
        if let Some(Event::Failed { error, .. }) = engine.poll() {
            return Err(format!("{error:?}"));
        }
        let s = engine.snapshot();
        if s.playing && s.peak[0] > 0.01 {
            if s.diagnostics.source_rate != wanted_rate {
                return Err(format!("wrong source rate {}", s.diagnostics.source_rate));
            }
            if !(1.95..=2.1).contains(&s.duration) {
                return Err(format!("wrong duration {}", s.duration));
            }
            if !sought {
                engine.seek(1.2).map_err(|e| e.to_string())?;
                sought = true;
            } else if s.elapsed > 1.23 {
                println!(
                    "OK  {} Hz, {}, {:.3} s",
                    s.diagnostics.source_rate, s.diagnostics.codec, s.duration
                );
                return Ok(());
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(format!("timeout after seek = {sought}"))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ffmpeg = std::env::args_os()
        .nth(1)
        .ok_or("Pass a path to a local FFmpeg executable")?;
    let mut failed = Vec::new();
    let standard = [
        ("pcm_s16le", "wav", 44100),
        ("pcm_s24le", "wav", 96000),
        ("pcm_s32le", "wav", 192000),
        ("pcm_f32le", "wav", 48000),
        ("flac", "flac", 44100),
        ("flac", "mp4", 48000),
        ("libmp3lame", "mp3", 44100),
        ("aac", "aac", 44100),
        ("aac", "m4a", 48000),
        ("alac", "m4a", 44100),
        ("libvorbis", "ogg", 48000),
        ("libvorbis", "webm", 44100),
        ("libopus", "ogg", 48000),
        ("libopus", "opus", 48000),
        ("libopus", "webm", 48000),
        ("pcm_s16le", "aiff", 44100),
        ("pcm_s24be", "aiff", 96000),
    ];
    let with_cover = [
        ("libmp3lame", "mp3", 44100),
        ("flac", "flac", 44100),
        ("aac", "m4a", 48000),
        ("alac", "m4a", 44100),
    ];
    for ((codec, extension, rate), cover) in standard
        .into_iter()
        .map(|fmt| (fmt, false))
        .chain(with_cover.into_iter().map(|fmt| (fmt, true)))
    {
        let suffix = if cover { "+cover" } else { "" };
        let file = std::env::temp_dir().join(format!(
            "luma-{}-{codec}{suffix}.{extension}",
            std::process::id()
        ));
        print!("{codec}/{extension}{suffix} ");
        let mut cmd = Command::new(&ffmpeg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        cmd.args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=437:duration=2:sample_rate={rate}"),
        ]);
        if cover {
            // A large generated image precedes or follows the audio packets.
            // The decoder may skip art but must keep seeking on the audio track.
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=768x768:d=1:r=1",
                "-map",
                "0:a:0",
                "-map",
                "1:v:0",
                "-c:v",
                "png",
                "-threads:v",
                "1",
                "-compression_level",
                "0",
                "-disposition:v",
                "attached_pic",
                "-metadata:s:v",
                "comment=Cover (front)",
                "-metadata",
                "title=Тестовая запись",
                "-metadata",
                "artist=Fixture",
            ]);
        }
        let status = cmd
            .args(["-ac", "2", "-c:a", codec, "-strict", "-2", "-n"])
            .arg(&file)
            .status()?;
        if !status.success() {
            return Err(format!("Failed to create {codec}/{extension}{suffix} fixture").into());
        }
        let result = if cover && std::fs::metadata(&file)?.len() < 1_000_000 {
            Err("Missing attached PNG fixture".to_owned())
        } else {
            verify(&file, rate)
        };
        std::fs::remove_file(file)?;
        if let Err(message) = result {
            println!("FAILED {message}");
            failed.push(format!("{codec}/{extension}{suffix}"));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("Failed conversions {failed:?}").into())
    }
}
