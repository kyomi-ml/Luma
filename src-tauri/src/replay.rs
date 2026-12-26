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

// Only the main window supplies pixels. The OS picker owns the destination.
#[tauri::command]
pub async fn export_replay(window: WebviewWindow, request: Request<'_>) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("Недоступно".into());
    }
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("Нужна карточка PNG".into());
    };
    if !valid_card(bytes) {
        return Err("Не удалось проверить карточку".into());
    }
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_file_name("noctlume-Replay.png")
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
