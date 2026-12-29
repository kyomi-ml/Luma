//! Credentials, file paths and arbitrary URLs do not cross the renderer boundary.
//! Limit compressed bytes, decoded pixels and parallel decoders independently.
use super::Core;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use std::sync::atomic::Ordering;
use tokio::io::AsyncReadExt;
use url::Url;

const LIMIT: usize = 12 * 1024 * 1024;

fn remote(path: &str, pixels: u32) -> Option<Url> {
    if path.len() > 2048 {
        return None;
    }
    let mut url = Url::parse(path).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    match url.host_str()? {
        "avatars.yandex.net"
        | "avatars.yandex.ru"
        | "avatars.mds.yandex.net"
        | "avatars.mds.yandex.ru" => {
            if ![
                "/get-music-content/",
                "/get-yapic/",
                "/get-music-user-playlist/",
                "/get-music-promo/",
                "/get-music-misc/",
            ]
            .iter()
            .any(|prefix| url.path().starts_with(prefix))
            {
                return None;
            }
            if url.path().starts_with("/get-music-content/") {
                let size = match pixels {
                    ..=100 => "100x100",
                    101..=200 => "200x200",
                    201..=400 => "400x400",
                    _ => "600x600",
                };
                url.path_segments_mut().ok()?.pop().push(size);
            }
        }
        _ => return None,
    }
    Some(url)
}

fn decode(data: Vec<u8>, size: u32) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::WebP | ImageFormat::Jpeg | ImageFormat::Gif)
    ) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(80 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    if image.width().max(image.height()) <= size {
        return Some(image);
    }
    Some(image.thumbnail(size, size))
}

impl Core {
    async fn image_data(&self, path: &str, size: u32) -> Option<Vec<u8>> {
        if path.starts_with("replay:") {
            return self.statistics.poster(path);
        }
        let mut data = Vec::new();
        if let Some(key) = path.strip_prefix("nm://app/files/") {
            let local = self.service.file(key).await?;
            let file = tokio::fs::File::open(local).await.ok()?;
            let metadata = file.metadata().await.ok()?;
            if !metadata.is_file() || metadata.len() > LIMIT as u64 {
                return None;
            }
            file.take(LIMIT as u64 + 1)
                .read_to_end(&mut data)
                .await
                .ok()?;
        } else {
            let url = remote(path, size)?;
            let mut response = self
                .http
                .get(url)
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?;
            if response.content_length().is_some_and(|n| n > LIMIT as u64) {
                return None;
            }
            while let Some(chunk) = response.chunk().await.ok()? {
                if data.len() + chunk.len() > LIMIT {
                    return None;
                }
                data.extend_from_slice(&chunk);
            }
        }
        (data.len() <= LIMIT).then_some(data)
    }

    pub async fn artwork<T: Send + 'static>(
        &self,
        epoch: u64,
        path: &str,
        size: u32,
        f: impl FnOnce(DynamicImage) -> Option<T> + Send + 'static,
    ) -> Option<T> {
        let _slot = self.decoders.acquire().await.ok()?;
        if self.epoch.load(Ordering::Acquire) != epoch {
            return None;
        }
        let size = size.clamp(48, 1024);
        let bytes = self.image_data(path, size).await?;
        let image = tokio::task::spawn_blocking(move || f(decode(bytes, size)?))
            .await
            .ok()??;
        (self.epoch.load(Ordering::Acquire) == epoch).then_some(image)
    }
}
pub fn pixels(image: DynamicImage) -> Option<luma_ui::eframe::egui::ColorImage> {
    let img = image.into_rgba8();
    Some(luma_ui::eframe::egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}
pub fn png(image: DynamicImage) -> Option<Vec<u8>> {
    let mut stream = Cursor::new(Vec::new());
    image.write_to(&mut stream, ImageFormat::Png).ok()?;
    Some(stream.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn allowlist_and_size() {
        let src = "https://avatars.yandex.net/get-music-content/123/ab/400x400";
        assert!(remote(src, 100).unwrap().as_str().ends_with("/100x100"));
        for invalid in [
            "http://localhost:9000",
            "file:///c:/test",
            "https://avatars.yandex.net.example.org/get-music-content/a/b/400x400",
            "https://avatars.yandex.net/",
            "https://example.com@avatars.yandex.net/get-yapic/123/400x400",
        ] {
            assert!(remote(invalid, 100).is_none());
        }
        let raw = include_bytes!("../../../public/icon.png").to_vec();
        let image = decode(raw, 96).unwrap();
        assert_eq!((image.width(), image.height()), (96, 96));
        assert!(decode(vec![0; 64], 96).is_none());
    }
}
