//! Credentials, file paths and arbitrary URLs do not cross the renderer boundary.
//! Limit compressed bytes, decoded pixels and parallel decoders independently.
use super::Core;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use url::Url;
mod disk;
pub(super) use disk::{Disk, Scope, forget};

const LIMIT: usize = 12 * 1024 * 1024;
const AVATARS: &str = "avatars.yandex.net";
const MUSIC_AVATARS: &str = "music-avatars.music.yandex.net";
const CONTENT: &str = "/get-music-content/";
const PLAYLIST: &str = "/get-music-user-playlist/";

pub(super) fn client() -> std::io::Result<reqwest::Client> {
    reqwest::Client::builder()
        .https_only(true)
        .pool_max_idle_per_host(3)
        .timeout(Duration::from_secs(12))
        .connect_timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| std::io::Error::other("Не удалось открыть сетевой клиент"))
}

fn remote(path: &str, pixels: u32) -> Option<Url> {
    if path.len() > 2048 {
        return None;
    }
    let mut url = Url::parse(path).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let music = url.path().starts_with(CONTENT);
    let playlist = url.path().starts_with(PLAYLIST);
    // The playlist API appends a bare Unix timestamp as a cache revision.
    // Never pass signed parameters, arbitrary query strings or URLs through.
    if let Some(q) = url.query()
        && !(playlist && matches!(q.len(), 10 | 13) && q.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let host = url.host_str()?;
    if !matches!(
        host,
        AVATARS
            | MUSIC_AVATARS
            | "avatars.yandex.ru"
            | "avatars.mds.yandex.net"
            | "avatars.mds.yandex.ru"
    ) {
        return None;
    }
    if music {
        // Both domains occur in saved tracks. Resolve legacy .ru aliases
        // here so that updating never requires a library rewrite.
        if host.ends_with(".ru") {
            url.set_host(Some(AVATARS)).ok()?;
        }
        let size = match pixels {
            ..=100 => "100x100",
            101..=200 => "200x200",
            201..=400 => "400x400",
            _ => "600x600",
        };
        url.path_segments_mut().ok()?.pop().push(size);
    } else if !playlist
        && !["/get-yapic/", "/get-music-promo/", "/get-music-misc/"]
            .iter()
            .any(|prefix| url.path().starts_with(prefix))
    {
        return None;
    }
    Some(url)
}

// On a missing thumbnail or an unreachable edge, try the other public CDN
// once at the standard size. Never follow a server-supplied redirect.
fn alternate(primary: &Url) -> Option<Url> {
    if !primary.path().starts_with(CONTENT) {
        return None;
    }
    let host = match primary.host_str()? {
        MUSIC_AVATARS | "avatars.mds.yandex.net" => AVATARS,
        AVATARS => MUSIC_AVATARS,
        _ => return None,
    };
    let mut url = primary.clone();
    url.set_host(Some(host)).ok()?;
    url.path_segments_mut().ok()?.pop().push("400x400");
    Some(url)
}

async fn request_image(http: &reqwest::Client, url: Url) -> Option<Vec<u8>> {
    let mut response = http
        .get(url)
        .header(
            reqwest::header::ACCEPT,
            "image/jpeg,image/png,image/webp,image/gif",
        )
        .send()
        .await
        .ok()?;
    if response.status() != reqwest::StatusCode::OK
        || response.content_length().is_some_and(|n| n > LIMIT as u64)
    {
        return None;
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if data.len() + chunk.len() > LIMIT {
            return None;
        }
        data.extend_from_slice(&chunk);
    }
    image::guess_format(&data).ok()?;
    Some(data)
}

fn decode(data: impl AsRef<[u8]>, size: u32) -> Option<DynamicImage> {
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
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().ok()?;
    // Preserve ImageReader::decode’s output allocation check before the
    // full buffer is created. Four 4K covers must not all expand at once.
    let bytes = decoder.total_bytes();
    limits.reserve(bytes).ok()?;
    decoder.set_limits(limits).ok()?;
    // Both disk and network decodes run in blocking workers. Small CDN
    // thumbnails stay parallel. Only the large allocation and its resize
    // are serialized, never a request, cache write or UI operation.
    static LARGE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _slot = (bytes > 4 * 1024 * 1024).then(|| LARGE.lock().unwrap_or_else(|e| e.into_inner()));
    let image = DynamicImage::from_decoder(decoder).ok()?;
    if image.width().max(image.height()) <= size {
        return Some(image);
    }
    Some(image.thumbnail(size, size))
}

impl Core {
    async fn image_data(&self, epoch: u64, path: &str, size: u32) -> Option<Vec<u8>> {
        if path.starts_with("replay:") {
            return self.statistics.poster(path);
        }
        if path.starts_with("cover:") {
            return self.personal_cover(epoch, path).await;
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
            return tokio::time::timeout(Duration::from_secs(12), async {
                if let Some(bytes) = request_image(&self.http, url.clone()).await {
                    return Some(bytes);
                }
                if self.epoch.load(Ordering::Acquire) != epoch {
                    return None;
                }
                request_image(&self.http, alternate(&url)?).await
            })
            .await
            .ok()?;
        }
        (data.len() <= LIMIT).then_some(data)
    }

    pub async fn artwork<T: Send + 'static>(
        &self,
        epoch: u64,
        path: &str,
        size: u32,
        scope: Option<Scope>,
        f: impl FnOnce(DynamicImage) -> Option<T> + Send + 'static,
    ) -> Option<T> {
        let _slot = self.decoders.acquire().await.ok()?;
        if self.epoch.load(Ordering::Acquire) != epoch {
            return None;
        }
        let size = size.clamp(48, 1024);
        let cache = scope
            .filter(|s| s.matches(&self.service.account()["uid"]))
            .and_then(|s| s.entry(path));
        let prior = if let Some(entry) = &cache {
            entry.read(size).await
        } else {
            None
        };
        if self.epoch.load(Ordering::Acquire) != epoch {
            return None;
        }
        let bytes = if prior.as_ref().is_some_and(|item| item.fresh) {
            None
        } else if prior.is_some() {
            tokio::time::timeout(Duration::from_secs(2), self.image_data(epoch, path, size))
                .await
                .ok()
                .flatten()
        } else {
            self.image_data(epoch, path, size).await
        };
        let image = tokio::task::spawn_blocking(move || {
            if let Some(bytes) = bytes
                && let Some(image) = decode(&bytes, size)
            {
                if let Some(entry) = cache {
                    let _ = entry.store(&bytes, image.width().max(image.height()));
                }
                return f(image);
            }
            f(prior?.image)
        })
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
    fn saved_music_avatars_and_playlist_timestamps() {
        let track = "https://music-avatars.music.yandex.net/get-music-content/42/ab.a.17-1/400x400";
        assert_eq!(
            remote(track, 100).as_ref().map(Url::as_str),
            Some("https://music-avatars.music.yandex.net/get-music-content/42/ab.a.17-1/100x100")
        );
        let list = "https://avatars.yandex.net/get-music-user-playlist/42/ab/400x400?1712829665068";
        assert_eq!(remote(list, 100).as_ref().map(Url::as_str), Some(list));
    }
    #[test]
    fn fallback_stays_on_public_music_cdn() {
        for (host, primary, other) in [
            (MUSIC_AVATARS, MUSIC_AVATARS, AVATARS),
            (AVATARS, AVATARS, MUSIC_AVATARS),
            ("avatars.mds.yandex.net", "avatars.mds.yandex.net", AVATARS),
            ("avatars.yandex.ru", AVATARS, MUSIC_AVATARS),
            ("avatars.mds.yandex.ru", AVATARS, MUSIC_AVATARS),
        ] {
            let path = "/get-music-content/42/ab.a.17-1/";
            for (px, suffix) in [
                (96, "100x100"),
                (200, "200x200"),
                (256, "400x400"),
                (720, "600x600"),
            ] {
                let url = remote(&format!("https://{host}{path}400x400"), px).unwrap();
                assert_eq!(url.as_str(), format!("https://{primary}{path}{suffix}"));
                assert_eq!(
                    alternate(&url).unwrap().as_str(),
                    format!("https://{other}{path}400x400")
                );
            }
        }
        let playlist =
            "https://music-avatars.music.yandex.net/get-music-user-playlist/42/abc/400x400";
        assert!(alternate(&remote(playlist, 200).unwrap()).is_none());
        for q in [
            "",
            "key=123",
            "1712829665068&key=1",
            "1712829x65068",
            "123",
            "1712829665068#frag",
        ] {
            assert!(remote(&format!("{playlist}?{q}"), 100).is_none());
        }
        for path in [
            "https://music-avatars.music.yandex.net.example.com/get-music-content/1/key/400x400",
            "https://music-avatars.music.yandex.net/token",
            "https://music-avatars.music.yandex.net/get-music-content/1/key/400x400?1712829665068",
            "https://user@music-avatars.music.yandex.net/get-music-content/1/key/400x400",
            "http://music-avatars.music.yandex.net/get-music-content/1/key/400x400",
            "https://music-avatars.music.yandex.net:8800/get-music-content/1/key/400x400",
        ] {
            assert!(remote(path, 100).is_none());
        }
    }

    #[tokio::test]
    #[ignore = "requires a public Yandex Music image on both CDNs"]
    async fn public_yandex_image() {
        let client = client().unwrap();
        for size in [100, 200, 400, 720] {
            let mut reference = None;
            for host in [MUSIC_AVATARS, AVATARS] {
                let path = format!(
                    "https://{host}/get-music-content/20622967/df81d626.a.45533401-1/400x400"
                );
                let bytes = request_image(&client, remote(&path, size).unwrap())
                    .await
                    .expect("public image response");
                let image = decode(bytes, size).expect("decoded artwork");
                let expected = size.min(600);
                assert_eq!((image.width(), image.height()), (expected, expected));
                let pixels = pixels(image).expect("uploaded artwork");
                if let Some(other) = &reference {
                    assert_eq!(&pixels.size, other);
                }
                reference = Some(pixels.size);
            }
        }
    }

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
