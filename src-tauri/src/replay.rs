use tauri::{
    WebviewWindow,
    ipc::{InvokeBody, Request},
};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const HEADER: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const END: &[u8] = b"\0\0\0\0IEND\xaeB\x60\x82";

fn valid_card(bytes: &[u8]) -> bool {
    bytes.len() <= MAX_BYTES
        && bytes.starts_with(HEADER)
        && bytes.get(16..20) == Some(1080u32.to_be_bytes().as_slice())
        && bytes.get(20..24) == Some(1350u32.to_be_bytes().as_slice())
        && bytes.ends_with(END)
        && tauri::image::Image::from_bytes(bytes).is_ok()
}

// A top-down, 32 bpp BI_RGB DIB lets older Windows programs paste the opaque card.
// Prefer the original PNG in programs that support it.
fn card_dib(width: i32, height: i32, rgba: &[u8]) -> Vec<u8> {
    let mut dib = Vec::with_capacity(rgba.len() + 40);
    for field in [
        40,
        width,
        -height,
        (32 << 16) | 1,
        0,
        rgba.len() as i32,
        0,
        0,
        0,
        0,
    ] {
        dib.extend_from_slice(&field.to_le_bytes());
    }
    for pixel in rgba.chunks_exact(4) {
        dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
    }
    dib
}

#[tauri::command]
pub async fn copy_replay(window: WebviewWindow, request: Request<'_>) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("Недоступно".into());
    }
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("Нужна карточка PNG".into());
    };
    if bytes.len() > MAX_BYTES {
        return Err("Слишком большая карточка".into());
    }
    copy_bytes(bytes.to_vec()).await
}

pub(crate) async fn copy_bytes(bytes: Vec<u8>) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        use clipboard_win::{Clipboard, formats, raw, register_format};
        if !valid_card(&bytes) {
            return Err("Не удалось проверить карточку".to_string());
        }
        let image =
            tauri::image::Image::from_bytes(&bytes).map_err(|_| "Не удалось открыть карточку")?;
        let dib = card_dib(1080, 1350, image.rgba());
        let Some(png) = register_format("PNG") else {
            return Ok(false);
        };
        let Ok(_clipboard) = Clipboard::new_attempts(5) else {
            return Ok(false);
        };
        Ok(raw::set(png.get(), &bytes).is_ok()
            && raw::set_without_clear(formats::CF_DIB, &dib).is_ok())
    })
    .await
    .map_err(|_| "Не удалось скопировать карточку".to_string())?
}

// Only the main window supplies pixels. The OS picker owns the destination.
#[tauri::command]
pub async fn export_replay(window: WebviewWindow, request: Request<'_>) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("Недоступно".into());
    }
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("Нужна карточка PNG".into());
    };
    save_bytes(crate::Desktop::Classic(&window), bytes).await
}

pub(crate) async fn save_bytes(desktop: crate::Desktop<'_>, bytes: &[u8]) -> Result<bool, String> {
    if !valid_card(bytes) {
        return Err("Не удалось проверить карточку".into());
    }
    let Some(file) = desktop
        .dialog()
        .set_file_name("Luma-Replay.png")
        .add_filter("PNG", &["png"])
        .save_file()
        .await
    else {
        return Ok(false);
    };
    if !file
        .path()
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("png"))
    {
        return Err("Выберите файл .png".into());
    }
    file.write(bytes)
        .await
        .map_err(|_| "Не удалось записать файл. Проверьте доступ и свободное место.".to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_copy_retains_rows_and_converts_to_bgr() {
        let dib = card_dib(1, 2, &[1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(&dib[8..12], &(-2i32).to_le_bytes());
        assert_eq!(&dib[12..16], &[1, 0, 32, 0]);
        assert_eq!(&dib[40..], &[3, 2, 1, 255, 6, 5, 4, 255]);
    }

    #[test]
    fn card_checks_dimensions_and_decodes_pixels() {
        // 1-bit black PNG. IDAT is zlib.deflateSync(Buffer.alloc(136 * 1350)).
        let mut png = HEADER.to_vec();
        png.extend(1080u32.to_be_bytes());
        png.extend(1350u32.to_be_bytes());
        png.extend(b"\x01\0\0\0\0S46'\0\0\0\xc9IDAT");
        png.extend(b"\x78\x9c\xed\xc1\x31\x01\0\0\0\xc2\xa0\xf5\x4f\x6d\x0d\x0f\xa0");
        png.resize(235, 0);
        png.extend(b"\x80\x77\x03\xcd\x4e\0\x01\x98\x36\xb1\x1a");
        png.extend(END);
        assert!(valid_card(&png));
        png[19] = 0;
        assert!(!valid_card(&png));
        assert!(!valid_card(b""));
        assert!(!valid_card(&[HEADER, END].concat()));
        assert!(!valid_card(&[HEADER, &vec![0; MAX_BYTES], END].concat()));
    }
}
