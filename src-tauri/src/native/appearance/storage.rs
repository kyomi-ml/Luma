//! Profile-bound files. An uncommitted material is owned by a pending
//! selection object. The selector never sends a path or a filename to the UI.
use super::{ColorImage, video};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufReader, Cursor, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub(crate) mod migration;

const MIB: u64 = 1024 * 1024;
const MAX_IMAGE: u64 = 16 * MIB;
const MAX_VIDEO: u64 = 64 * MIB;
const FORMATS: [&str; 3] = ["webp", "webm", "mp4"];
const UNSUPPORTED: &str =
    "Не удалось открыть фон. Выберите PNG, JPEG, WebP до 16 МиБ или MP4, WebM до 64 МиБ.";
const UNAVAILABLE: &str = "Фон недоступен. Повторите выбор файла.";
const SAVE_ERROR: &str =
    "Не удалось сохранить фон. Проверьте место на диске и права на папку профиля.";
pub const MAX_PIXELS: u64 = 33_554_432;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Photo,
    WebM,
    Mp4,
}
impl Kind {
    fn suffix(self) -> &'static str {
        match self {
            Self::Photo => "webp",
            Self::WebM => "webm",
            Self::Mp4 => "mp4",
        }
    }
    fn video(self) -> bool {
        self != Self::Photo
    }
    fn sniff(extension: &str, head: &[u8], size: u64) -> Result<Self, String> {
        let kind = match extension {
            "png" if head.starts_with(b"\x89PNG\r\n\x1a\n") => Self::Photo,
            "jpg" | "jpeg" if head.starts_with(&[255, 216, 255]) => Self::Photo,
            "webp" if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") => Self::Photo,
            "mp4" if head.get(4..8) == Some(b"ftyp") => Self::Mp4,
            "webm" if head.starts_with(&[26, 69, 223, 163]) => Self::WebM,
            _ => return Err(UNSUPPORTED.into()),
        };
        let maximum = if kind.video() { MAX_VIDEO } else { MAX_IMAGE };
        if size == 0 || size > maximum {
            return Err(UNSUPPORTED.into());
        }
        Ok(kind)
    }
}

pub struct Asset {
    pub id: String,
    pub path: PathBuf,
    pub video: bool,
    staged: AtomicBool,
}
impl Asset {
    pub fn commit(&self) {
        self.staged.store(false, Ordering::Release);
    }
    pub fn discard(&self) {
        self.staged.store(true, Ordering::Release);
    }
}
impl Drop for Asset {
    fn drop(&mut self) {
        if *self.staged.get_mut()
            && valid_id(&self.id)
            && self.path.file_stem().and_then(|v| v.to_str()) == Some(&self.id)
            && self
                .path
                .extension()
                .and_then(|v| v.to_str())
                .is_some_and(|s| FORMATS.contains(&s))
        {
            // The file was created with create_new in this managed directory.
            // A running reader owns an Arc too, so no codec can still hold it.
            let _ = fs::remove_file(&self.path);
        }
    }
}
pub struct Loaded {
    pub asset: Arc<Asset>,
    pub frame: ColorImage,
}
fn valid_id(id: &str) -> bool {
    id.len() == 36
        && Uuid::parse_str(id).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == id)
}
fn local_entry(path: &Path, folder: bool) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| {
        m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && if folder { m.is_dir() } else { m.is_file() }
    })
}
fn directory(root: &Path, owner: i64, create: bool) -> Result<PathBuf, String> {
    if owner <= 0 || !local_entry(root, true) {
        return Err(UNAVAILABLE.into());
    }
    let mut existing = root.to_path_buf();
    for component in ["appearance".to_string(), owner.to_string()] {
        existing.push(component);
        if create
            && let Err(e) = fs::create_dir(&existing)
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(SAVE_ERROR.into());
        }
        if !local_entry(&existing, true) {
            return Err(UNAVAILABLE.into());
        }
    }
    Ok(existing)
}
fn check(path: &Path) -> Result<(File, Kind, u64), String> {
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .ok_or(UNSUPPORTED)?
        .to_ascii_lowercase();
    let mut file = File::open(path).map_err(|_| UNAVAILABLE)?;
    let info = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !info.is_file() {
        return Err(UNSUPPORTED.into());
    }
    let mut head = [0u8; 16];
    file.read_exact(&mut head).map_err(|_| UNSUPPORTED)?;
    let kind = Kind::sniff(&ext, &head, info.len())?;
    std::io::Seek::rewind(&mut file).map_err(|_| UNAVAILABLE)?;
    Ok((file, kind, info.len()))
}
fn decode(file: File) -> Result<DynamicImage, String> {
    let mut decoder = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(|_| UNSUPPORTED)?;
    if !matches!(
        decoder.format(),
        Some(ImageFormat::Png | ImageFormat::WebP | ImageFormat::Jpeg)
    ) {
        return Err(UNSUPPORTED.into());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(32_768);
    limits.max_image_height = Some(32_768);
    limits.max_alloc = Some(192 * MIB);
    decoder.limits(limits);
    let mut decoder = decoder.into_decoder().map_err(|_| UNSUPPORTED)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(UNSUPPORTED.into());
    }
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| UNSUPPORTED)?;
    if let Some(value) = orientation {
        image.apply_orientation(value);
    }
    Ok(image)
}
fn smaller(image: DynamicImage, edge: u32) -> DynamicImage {
    if image.width().max(image.height()) <= edge {
        image
    } else {
        image.thumbnail(edge, edge)
    }
}
fn texture(image: DynamicImage) -> ColorImage {
    let image = smaller(image, 1920).into_rgba8();
    ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}
fn encode(image: DynamicImage, mut out: File) -> Result<ColorImage, String> {
    // Flatten animation and EXIF tags. Lossless WebP can be larger than the
    // selected original. Reduce dimensions before accepting an oversized copy.
    let mut image = smaller(image, 3840);
    for edge in [3840, 3000, 2304, 1920, 1536] {
        image = smaller(image, edge);
        let mut bytes = Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, ImageFormat::WebP)
            .map_err(|_| UNSUPPORTED)?;
        if bytes.position() > MAX_IMAGE {
            continue;
        }
        out.write_all(bytes.get_ref())
            .and_then(|_| out.sync_all())
            .map_err(|_| SAVE_ERROR)?;
        return Ok(texture(image));
    }
    Err(UNSUPPORTED.into())
}
pub fn prepare(root: &Path, owner: i64, input: &Path) -> Result<Loaded, String> {
    let (source, kind, length) = check(input)?;
    prepare_file(root, owner, source, kind, length)
}

fn prepare_file(
    root: &Path,
    owner: i64,
    source: File,
    kind: Kind,
    length: u64,
) -> Result<Loaded, String> {
    let id = Uuid::new_v4().to_string();
    let path = directory(root, owner, true)?.join(format!("{id}.{}", kind.suffix()));
    let mut dest = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| SAVE_ERROR)?;
    let asset = Arc::new(Asset {
        id,
        path,
        video: kind.video(),
        staged: AtomicBool::new(true),
    });
    let frame = if kind.video() {
        let copied =
            std::io::copy(&mut source.take(MAX_VIDEO + 1), &mut dest).map_err(|_| SAVE_ERROR)?;
        if copied != length {
            return Err(UNSUPPORTED.into());
        }
        dest.sync_all().map_err(|_| SAVE_ERROR)?;
        drop(dest);
        video::first_frame(&asset.path)?
    } else {
        encode(decode(source)?, dest)?
    };
    Ok(Loaded { asset, frame })
}
fn find(root: &Path, owner: i64, id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err(UNAVAILABLE.into());
    }
    let folder = directory(root, owner, false)?;
    FORMATS
        .iter()
        .map(|suffix| folder.join(format!("{id}.{suffix}")))
        .find(|path| local_entry(path, false))
        .ok_or_else(|| UNAVAILABLE.into())
}
pub(super) fn needs_upgrade(root: &Path, owner: i64, id: &str) -> bool {
    valid_id(id) && find(root, owner, id).is_err()
}
pub fn load(root: &Path, owner: i64, id: &str) -> Result<Loaded, String> {
    let path = find(root, owner, id)?;
    let (file, kind, _) = check(&path)?;
    let frame = if kind.video() {
        video::first_frame(&path)?
    } else {
        texture(decode(file)?)
    };
    Ok(Loaded {
        asset: Arc::new(Asset {
            id: id.into(),
            path,
            video: kind.video(),
            staged: AtomicBool::new(false),
        }),
        frame,
    })
}
pub fn forget(root: &Path, owner: i64, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err(UNAVAILABLE.into());
    }
    // An old settings marker can refer to an unavailable WebView material.
    // It may be cleared locally without touching browser storage.
    if let Ok(path) = find(root, owner, id) {
        fs::remove_file(path).map_err(|_| "Не удалось удалить копию фона.")?;
    }
    Ok(())
}
