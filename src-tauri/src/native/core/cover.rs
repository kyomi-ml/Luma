//! Decode the user-selected file once, before showing it as a preview. The
//! player gets a local content key and never the file name or EXIF metadata.
use super::{Core, Reply, json};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::fs::OpenOptions;
use std::io::{BufReader, Cursor};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
};

const INPUT_LIMIT: u64 = 16 * 1024 * 1024;
const INVALID: &str = "Выберите PNG, JPEG или WebP до 16 МиБ.";
const ERROR: &str = "Не удалось подготовить обложку.";

fn thumbnail(path: &Path) -> Option<Vec<u8>> {
    if !path.is_absolute() {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let info = file.metadata().ok()?;
    if !info.is_file()
        || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || !(1..=INPUT_LIMIT).contains(&info.len())
    {
        return None;
    }
    let mut image = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        image.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    image.limits(limits);
    let mut decoder = image.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    let side = width.min(height);
    if side == 0
        || u64::from(width) * u64::from(height) > 24 * 1024 * 1024
        || decoder.total_bytes() > 96 * 1024 * 1024
    {
        return None;
    }
    let orientation = decoder.orientation().ok();
    let mut decoded = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        decoded.apply_orientation(orientation);
    }
    let area = decoded.crop_imm(
        (decoded.width() - side) / 2,
        (decoded.height() - side) / 2,
        side,
        side,
    );
    drop(decoded);
    let square = if side > 1024 {
        area.thumbnail_exact(1024, 1024)
    } else {
        area
    };
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(square.into_rgba8())
        .write_to(&mut bytes, ImageFormat::WebP)
        .ok()?;
    Some(bytes.into_inner())
}

impl Core {
    pub(super) async fn pick_personal_cover(&self, epoch: u64, path: PathBuf) -> Reply {
        let _slot = self.decoders.acquire().await.map_err(|_| ERROR)?;
        let db = self.db.clone();
        let name = tokio::task::spawn_blocking(move || {
            let bytes = thumbnail(&path).ok_or(INVALID)?;
            db.lock()
                .map_err(|_| ERROR)?
                .stage_cover(epoch, &bytes)
                .map_err(|_| ERROR)
        })
        .await
        .map_err(|_| ERROR)??;
        Ok(json!([name]))
    }

    pub(crate) async fn personal_cover(&self, epoch: u64, path: &str) -> Option<Vec<u8>> {
        if !luma_ui::Luma::is_personal_cover(path) {
            return None;
        }
        let db = self.db.clone();
        let name = path.to_owned();
        tokio::task::spawn_blocking(move || db.lock().ok()?.cover_bytes(epoch, &name).ok())
            .await
            .ok()?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn square_preview_is_bounded_and_independent_from_the_original() {
        let file = std::env::temp_dir().join(format!("luma-cover-{}.png", uuid::Uuid::new_v4()));
        let mut picture = image::RgbaImage::new(2048, 1184);
        for col in 864..1184 {
            for y in 0..1184 {
                picture.put_pixel(col, y, image::Rgba([36, 90, 132, 255]));
            }
        }
        picture.save(&file).unwrap();
        let stored = thumbnail(&file).unwrap();
        let original = image::open(&file).unwrap();
        assert_eq!((original.width(), original.height()), (2048, 1184));
        std::fs::remove_file(file).unwrap();
        let result = image::load_from_memory_with_format(&stored, ImageFormat::WebP)
            .unwrap()
            .to_rgba8();
        assert_eq!(result.dimensions(), (1024, 1024));
        assert_eq!(result.get_pixel(512, 512).0, [36, 90, 132, 255]);
    }

    #[test]
    fn unrelated_or_oversized_input_has_no_preview() {
        let file = std::env::temp_dir().join(format!("luma-input-{}.jpg", uuid::Uuid::new_v4()));
        std::fs::write(&file, b"wrong bytes").unwrap();
        assert!(thumbnail(&file).is_none());
        let target = OpenOptions::new().write(true).open(&file).unwrap();
        target.set_len(INPUT_LIMIT + 1).unwrap();
        drop(target);
        assert!(thumbnail(&file).is_none());
        std::fs::remove_file(file).unwrap();
        assert!(thumbnail(Path::new("relative.png")).is_none());
    }
}
