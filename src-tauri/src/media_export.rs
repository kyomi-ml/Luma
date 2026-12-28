//! Exports only verified recordings added by the active profile. No path or
//! encoded data crosses the WebView boundary, including the save destination.
use super::{Reply, database};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Manager, WebviewWindow};

#[path = "media_tags.rs"]
mod tags;
#[allow(dead_code)]
#[path = "../../native/src/wave.rs"]
mod wave;

const BAD_RANGE: &str = "Выберите фрагмент A–B внутри записи, не более 512 МиБ.";
const BAD_SOURCE: &str = "Файл изменился или недоступен. Обновите медиатеку.";
const FORMAT: &str = "Для фрагмента нужен локальный стерео WAV PCM 16, 24 или 32 бита.";
const EXISTS: &str = "Выберите новое имя. Плеер не перезаписывает записи.";
const SAVE: &str = "Не удалось записать файл. Проверьте доступ и свободное место.";
const FORMAT_COPY: &str = "Выберите свою запись в формате MP3, FLAC или WAV PCM.";

pub async fn run(window: &WebviewWindow, req: Value, clip: bool) -> Reply {
    let source = database(window.app_handle(), "ownedRecording", req.clone()).await?;
    let ext = Path::new(source["path"].as_str().ok_or(BAD_SOURCE)?)
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let name = if clip {
        if ext != "wav" {
            return Err(FORMAT.into());
        }
        "noctlume-AB"
    } else {
        if !matches!(ext.as_str(), "wav" | "flac" | "mp3") {
            return Err(FORMAT_COPY.into());
        }
        "noctlume-copy"
    };
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .add_filter(ext.to_uppercase(), &[ext.as_str()])
        .set_file_name(format!("{name}.{ext}"))
        .save_file()
        .await
    else {
        return Ok(Value::Null);
    };
    let dest = file.path().to_path_buf();
    if !dest
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(&ext))
    {
        return Err("Расширение файла должно совпадать с выбранным форматом.".into());
    }
    // The profile, tags or library may have changed while the picker was open.
    if database(window.app_handle(), "ownedRecording", req.clone()).await? != source {
        return Err(BAD_SOURCE.into());
    }
    tauri::async_runtime::spawn_blocking(move || export(&source, &req["value"], &dest, &ext, clip))
        .await
        .map_err(|_| SAVE)?
}

fn checked_source(source: &Value) -> Result<File, &'static str> {
    let path = Path::new(source["path"].as_str().ok_or(BAD_SOURCE)?);
    let digest = source["track"]["digest"].as_str().ok_or(BAD_SOURCE)?;
    if !path.is_absolute()
        || !fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        || digest.len() != 64
    {
        return Err(BAD_SOURCE);
    }
    // FILE_SHARE_READ keeps the verified input stable until the copy completes.
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|_| BAD_SOURCE)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|_| BAD_SOURCE)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if crate::hex(&hash.finalize()) != digest {
        return Err(BAD_SOURCE);
    }
    file.rewind().map_err(|_| BAD_SOURCE)?;
    Ok(file)
}

struct Draft(PathBuf);
impl Drop for Draft {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn export(source: &Value, options: &Value, dest: &Path, ext: &str, clip: bool) -> Reply {
    if dest.try_exists().map_err(|_| SAVE)? {
        return Err(EXISTS.into());
    }
    let mut file = checked_source(source)?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = dest.with_file_name(format!(
        ".noctlume-media-{}-{nonce}.tmp",
        std::process::id()
    ));
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|_| SAVE)?;
    let draft = Draft(tmp);
    let result = if clip {
        let start = options["start"].as_f64().ok_or(BAD_RANGE)?;
        let end = options["end"].as_f64().ok_or(BAD_RANGE)?;
        json!({"duration":range(&mut file,&mut out,start,end,None)?})
    } else {
        let fields = tags::fields(source);
        match ext {
            "flac" => tags::flac(&mut file, &mut out, &fields)?,
            "mp3" => tags::mp3(&mut file, &mut out, &tags::id3(source, &fields)?)?,
            "wav" => {
                range(
                    &mut file,
                    &mut out,
                    0.,
                    0.,
                    Some(&tags::id3(source, &fields)?),
                )?;
            }
            _ => return Err(FORMAT_COPY.into()),
        }
        json!({"copied":true})
    };
    out.sync_all().map_err(|_| SAVE)?;
    drop(out);
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(&draft.0), wide(dest));
    // SAFETY: both UTF-16 paths are NUL-terminated and live for the call. MoveFileW
    // refuses a pre-existing destination, including a race after the picker.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(if dest.exists() { EXISTS } else { SAVE }.into());
    }
    Ok(result)
}

fn range(
    input: &mut (impl Read + Seek),
    out: &mut impl Write,
    start: f64,
    end: f64,
    tag: Option<&[u8]>,
) -> Result<f64, &'static str> {
    let wave = wave::Wave::parse(input).map_err(|_| FORMAT)?;
    let rate = wave.rate as f64;
    let (a, b) = if tag.is_some() {
        (0, wave.frames)
    } else {
        if !start.is_finite()
            || !end.is_finite()
            || start < 0.
            || end <= start
            || end > wave.frames as f64 / rate + 0.001
        {
            return Err(BAD_RANGE);
        }
        (
            (start * rate).round() as u64,
            ((end * rate).round() as u64).min(wave.frames),
        )
    };
    let frame = u64::from(wave.bits / 4);
    let size = b.saturating_sub(a) * frame;
    if size == 0 || (tag.is_none() && size > 512 * 1024 * 1024) {
        return Err(BAD_RANGE);
    }
    let mut fmt = Vec::new();
    let ext = wave.valid != wave.bits;
    fmt.extend(if ext { 0xfffeu16 } else { 1u16 }.to_le_bytes());
    fmt.extend(2u16.to_le_bytes());
    fmt.extend((wave.rate as u32).to_le_bytes());
    fmt.extend(((wave.rate as u64 * frame) as u32).to_le_bytes());
    fmt.extend((frame as u16).to_le_bytes());
    fmt.extend(wave.bits.to_le_bytes());
    if ext {
        fmt.extend(22u16.to_le_bytes());
        fmt.extend(wave.valid.to_le_bytes());
        fmt.extend(3u32.to_le_bytes());
        fmt.extend([1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]);
    }
    let mut header = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    header.extend((fmt.len() as u32).to_le_bytes());
    header.extend(fmt);
    if let Some(data) = tag {
        header.extend(b"id3 ");
        header.extend((data.len() as u32).to_le_bytes());
        header.extend(data);
        if data.len() % 2 == 1 {
            header.push(0)
        }
    }
    header.extend(b"data");
    header.extend((size as u32).to_le_bytes());
    let riff = u32::try_from(header.len() as u64 - 8 + size).map_err(|_| BAD_RANGE)?;
    header[4..8].copy_from_slice(&riff.to_le_bytes());
    wave.seek(input, a).map_err(|_| BAD_SOURCE)?;
    out.write_all(&header).map_err(|_| SAVE)?;
    if io::copy(&mut input.take(size), out).map_err(|_| SAVE)? != size {
        return Err(BAD_SOURCE);
    }
    Ok((b - a) as f64 / rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn synthetic() -> Vec<u8> {
        let mut data = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
        data.extend(48000u32.to_le_bytes());
        data.extend(192000u32.to_le_bytes());
        data.extend([4, 0, 16, 0]);
        data.extend(b"data");
        data.extend(19200u32.to_le_bytes());
        data.extend((0..19200).map(|i| (i % 251) as u8));
        let len = (data.len() - 8) as u32;
        data[4..8].copy_from_slice(&len.to_le_bytes());
        data
    }
    #[test]
    fn exact_ab_frames_no_extra_tags() {
        let wav = synthetic();
        let mut out = Vec::new();
        assert_eq!(
            range(&mut Cursor::new(&wav), &mut out, 0.01, 0.06, None),
            Ok(0.05)
        );
        let mut got = Cursor::new(&out);
        let info = wave::Wave::parse(&mut got).unwrap();
        assert_eq!(info.frames, 2400);
        assert_eq!(&out[info.start as usize..], &wav[44 + 1920..44 + 11520]);
        for (start, end) in [
            (-1., 0.1),
            (0., 0.),
            (0.04, 0.01),
            (0., 0.5),
            (0., f64::NAN),
            (0., 0.0000001),
        ] {
            assert!(range(&mut Cursor::new(&wav), &mut Vec::new(), start, end, None).is_err());
        }
    }
    #[test]
    fn safe_export_rechecks_source_and_preserves_input() {
        let dir = std::env::temp_dir().join(format!("noctlume-clip-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let src = dir.join("input.wav");
        let target = dir.join("copy.wav");
        let wav = synthetic();
        fs::write(&src, &wav).unwrap();
        let source = json!({"path":src,"track":{"digest":crate::hex(&Sha256::digest(&wav)), "artist":"Sample", "title":"Test"},"tags":{"artist":"Изменённый артист"}});
        assert!(export(&source, &Value::Null, &src, "wav", false).is_err());
        assert!(export(&source, &Value::Null, &target, "wav", false).is_ok());
        let copy = fs::read(&target).unwrap();
        let info = wave::Wave::parse(&mut Cursor::new(&copy)).unwrap();
        assert_eq!(&copy[info.start as usize..], &wav[44..]);
        assert_eq!(fs::read(&src).unwrap(), wav);
        assert!(export(&source, &Value::Null, &target, "wav", false).is_err());
        fs::remove_file(&target).unwrap();
        fs::write(&src, b"changed").unwrap();
        assert!(
            export(
                &source,
                &json!({"start":0,"end":0.01}),
                &target,
                "wav",
                true
            )
            .is_err()
        );
        assert!(!target.exists());
        fs::remove_file(src).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
