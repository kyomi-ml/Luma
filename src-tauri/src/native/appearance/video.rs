//! Windows Media Foundation, synchronous source reader on a worker thread.
//! Only the first video stream is selected. There is no audio client, output
//! window, media session, URL fetched from a document, or external process.
use super::{ColorImage, storage::MAX_PIXELS};
use luma_ui::eframe::egui::Color32;
use std::{
    os::windows::ffi::OsStrExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
    },
    core::PCWSTR,
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const UNSUPPORTED: &str = "Windows не смогла прочитать видео. Попробуйте MP4 с видеодорожкой H.264 или выберите изображение.";
const MAX_EDGE: usize = 1280;
const FRAME: Duration = Duration::from_micros(33_333);

struct Apartment;
impl Apartment {
    fn start() -> Result<Self, String> {
        // SAFETY: this worker owns an MTA initialization on the current thread.
        // On startup failure there is no MF instance and we unwind COM here.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|_| UNSUPPORTED)?;
            if MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_err() {
                CoUninitialize();
                return Err(UNSUPPORTED.into());
            }
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: scoped in first_frame/run. All readers and samples are
        // destroyed before this guard. Initialization occurred on this thread.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    width: usize,
    height: usize,
    stride: i32,
}
impl Layout {
    fn read(ty: &IMFMediaType) -> Result<Self, String> {
        // SAFETY: IMFMediaType is owned by a live reader on this worker.
        let packed = unsafe { ty.GetUINT64(&MF_MT_FRAME_SIZE) }.map_err(|_| UNSUPPORTED)?;
        let w = packed >> 32;
        let h = packed & 0xffff_ffff;
        if w == 0 || h == 0 || w > 32_768 || h > 32_768 || w * h > MAX_PIXELS {
            return Err(UNSUPPORTED.into());
        }
        // SAFETY: both APIs only read the type and the validated width. An
        // RGB32 DIB can use a negative default stride (bottom-up rows).
        let stride = unsafe {
            ty.GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|v| v as i32)
                .or_else(|_| MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.data1, w as u32))
        }
        .unwrap_or(-((w as i32) * 4));
        Ok(Self {
            width: w as usize,
            height: h as usize,
            stride,
        })
    }

    fn image(self, data: &[u8]) -> Result<ColorImage, String> {
        let pitch = self.stride.unsigned_abs() as usize;
        let (w, h) = (self.width, self.height);
        if w == 0 || h == 0 || pitch < w * 4 || pitch.checked_mul(h).is_none_or(|n| n > data.len())
        {
            return Err(UNSUPPORTED.into());
        }
        let scale = w.max(h).max(MAX_EDGE);
        let width = (w * MAX_EDGE / scale).max(1);
        let height = (h * MAX_EDGE / scale).max(1);
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            let sy = (2 * y + 1) * h / (2 * height);
            let start = if self.stride < 0 { h - sy - 1 } else { sy } * pitch;
            let row = &data[start..start + w * 4];
            if width == w {
                pixels.extend(
                    row.chunks_exact(4)
                        .map(|c| Color32::from_rgb(c[2], c[1], c[0])),
                );
            } else {
                for x in 0..width {
                    let at = ((2 * x + 1) * w / (2 * width)) * 4;
                    pixels.push(Color32::from_rgb(row[at + 2], row[at + 1], row[at]));
                }
            }
        }
        Ok(ColorImage::new([width, height], pixels))
    }
}
struct Locked<'a>(&'a IMFMediaBuffer);
impl Drop for Locked<'_> {
    fn drop(&mut self) {
        // SAFETY: constructed only after successful Lock. This guard owns
        // exactly one Unlock and cannot outlive the borrowed sample buffer.
        unsafe {
            let _ = self.0.Unlock();
        }
    }
}
struct Frame {
    sample: IMFSample,
    layout: Layout,
    ticks: i64,
}
impl Frame {
    fn pixels(self) -> Result<ColorImage, String> {
        // SAFETY: own sample, valid receiver, no competing reads or writes.
        let buffer = unsafe { self.sample.ConvertToContiguousBuffer() }.map_err(|_| UNSUPPORTED)?;
        let mut data = std::ptr::null_mut();
        let (mut capacity, mut used) = (0, 0);
        // SAFETY: all three out-pointers are valid for this synchronous call.
        unsafe { buffer.Lock(&mut data, Some(&mut capacity), Some(&mut used)) }
            .map_err(|_| UNSUPPORTED)?;
        let _lock = Locked(&buffer);
        if data.is_null() || used == 0 || used > capacity || u64::from(used) > MAX_PIXELS * 5 {
            return Err(UNSUPPORTED.into());
        }
        // SAFETY: IMFMediaBuffer guarantees used initialized bytes until the
        // matching Unlock. No view or borrowed data is returned by image().
        let bytes = unsafe { std::slice::from_raw_parts(data, used as usize) };
        self.layout.image(bytes)
    }
}
struct Reader {
    reader: IMFSourceReader,
    layout: Layout,
}
impl Reader {
    fn open(path: &Path) -> Result<Self, String> {
        let wide = path
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        let mut attributes = None;
        // SAFETY: this is a generated, validated local file path; wide is
        // NUL-terminated and lives through CreateSourceReader. The caller
        // holds the apartment on this thread. All interface pointers are
        // local RAII values and each output is checked before use.
        unsafe {
            MFCreateAttributes(&mut attributes, 1).map_err(|_| UNSUPPORTED)?;
            let attributes = attributes.ok_or(UNSUPPORTED)?;
            attributes
                .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
                .map_err(|_| UNSUPPORTED)?;
            let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attributes)
                .map_err(|_| UNSUPPORTED)?;
            reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
                .map_err(|_| UNSUPPORTED)?;
            reader
                .SetStreamSelection(VIDEO, true)
                .map_err(|_| UNSUPPORTED)?;
            let native = reader
                .GetNativeMediaType(VIDEO, 0)
                .map_err(|_| UNSUPPORTED)?;
            Layout::read(&native)?;
            let rgb = MFCreateMediaType().map_err(|_| UNSUPPORTED)?;
            rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|_| UNSUPPORTED)?;
            rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(|_| UNSUPPORTED)?;
            reader
                .SetCurrentMediaType(VIDEO, None, &rgb)
                .map_err(|_| UNSUPPORTED)?;
            let layout =
                Layout::read(&reader.GetCurrentMediaType(VIDEO).map_err(|_| UNSUPPORTED)?)?;
            Ok(Self { reader, layout })
        }
    }
    fn next(&mut self) -> Result<Option<Frame>, String> {
        for _ in 0..128 {
            let (mut flags, mut ticks, mut sample) = (0, 0, None);
            // SAFETY: the source reader is synchronous and all output pointers
            // refer to valid stack values. A successful read may lack a sample.
            unsafe {
                self.reader.ReadSample(
                    VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ticks),
                    Some(&mut sample),
                )
            }
            .map_err(|_| UNSUPPORTED)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(UNSUPPORTED.into());
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                // SAFETY: reader remains alive on this thread. Verify RGB32
                // again so a stream change cannot silently alter pixel format.
                let ty =
                    unsafe { self.reader.GetCurrentMediaType(VIDEO) }.map_err(|_| UNSUPPORTED)?;
                // SAFETY: valid type and constant key on the same thread.
                if unsafe { ty.GetGUID(&MF_MT_SUBTYPE) }.ok() != Some(MFVideoFormat_RGB32) {
                    return Err(UNSUPPORTED.into());
                }
                self.layout = Layout::read(&ty)?;
            }
            if let Some(sample) = sample {
                return Ok(Some(Frame {
                    sample,
                    layout: self.layout,
                    ticks,
                }));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
        }
        Err(UNSUPPORTED.into())
    }
}
pub fn first_frame(path: &Path) -> Result<ColorImage, String> {
    let _apartment = Apartment::start()?;
    let mut reader = Reader::open(path)?;
    reader.next()?.ok_or(UNSUPPORTED)?.pixels()
}
fn wait(deadline: Instant, cancel: &AtomicBool) -> bool {
    loop {
        if cancel.load(Ordering::Acquire) {
            return false;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        thread::park_timeout(left.min(Duration::from_millis(32)));
    }
}
pub fn play(
    path: &Path,
    cancel: &AtomicBool,
    mut emit: impl FnMut(ColorImage) -> bool,
) -> Result<(), String> {
    let _apartment = Apartment::start()?;
    while !cancel.load(Ordering::Acquire) {
        let mut reader = Reader::open(path)?;
        let start = Instant::now();
        let mut first = None;
        let mut last = None;
        while !cancel.load(Ordering::Acquire) {
            let Some(frame) = reader.next()? else { break };
            let delta = frame
                .ticks
                .saturating_sub(*first.get_or_insert(frame.ticks));
            let offset = Duration::from_nanos((delta.max(0) as u64).saturating_mul(100));
            if offset > Duration::from_secs(86_400) {
                return Err(UNSUPPORTED.into());
            }
            if last.is_some_and(|prev| offset.saturating_sub(prev) < FRAME) {
                continue;
            }
            let deadline = start + offset;
            if !wait(deadline, cancel) {
                return Ok(());
            }
            if last.is_some() && start.elapsed() > offset + Duration::from_millis(125) {
                continue;
            }
            if !emit(frame.pixels()?) {
                return Ok(());
            }
            last = Some(offset);
        }
        if first.is_none() && !cancel.load(Ordering::Acquire) {
            return Err(UNSUPPORTED.into());
        }
        // Reopening a local managed stream is a bounded EOF fallback and also
        // handles WebM files without a usable seek index. Limit tiny loops.
        let next = start + (last.unwrap_or_default() + FRAME).max(Duration::from_millis(250));
        if !wait(next, cancel) {
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bottom_up_rgb32_with_padding_and_short_buffer() {
        let bytes = [
            255, 0, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let layout = Layout {
            width: 2,
            height: 2,
            stride: -12,
        };
        assert_eq!(
            layout.image(&bytes).unwrap().pixels,
            vec![Color32::RED, Color32::BLACK, Color32::BLUE, Color32::GREEN]
        );
        assert!(layout.image(&bytes[..22]).is_err());
        assert_eq!(
            Layout {
                stride: 12,
                ..layout
            }
            .image(&bytes)
            .unwrap()
            .pixels[0],
            Color32::BLUE
        );
        assert!(
            Layout {
                stride: i32::MIN,
                ..layout
            }
            .image(&bytes)
            .is_err()
        );
    }
}
