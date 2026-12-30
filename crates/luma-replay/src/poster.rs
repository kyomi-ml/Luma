//! Render at the export resolution. The background contains no user data.
//! Only calculated numbers and a calendar label ever enter this module.
use super::Card;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use image::{
    ExtendedColorType, ImageEncoder, Rgb, RgbImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};

fn number(n: u64, en: bool) -> String {
    let raw = n.to_string();
    let mut out = String::new();
    for (i, c) in raw.chars().enumerate() {
        if i != 0 && (raw.len() - i).is_multiple_of(3) {
            out.push(if en { ',' } else { '\u{a0}' });
        }
        out.push(c);
    }
    out
}
fn duration(ms: u64, en: bool) -> String {
    if ms >= 60000 {
        format!(
            "{} {}",
            number(ms / 60000, en),
            if en { "min" } else { "мин" }
        )
    } else if ms >= 1000 {
        format!("{} {}", ms / 1000, if en { "s" } else { "с" })
    } else if en {
        "< 1 s".into()
    } else {
        "< 1 с".into()
    }
}
fn face(name: &str) -> Option<FontArc> {
    let file = std::path::PathBuf::from(std::env::var_os("SystemRoot")?)
        .join("Fonts")
        .join(name);
    FontArc::try_from_vec(std::fs::read(file).ok()?).ok()
}

fn run(
    canvas: &mut RgbImage,
    font: &FontArc,
    value: &str,
    origin: (f32, f32),
    style: (f32, u8, f32, f32),
) {
    let (size, shade, width, align) = style;
    let mut scale =
        PxScale::from(size * font.height_unscaled() / font.units_per_em().unwrap_or(2048.));
    let f = font.as_scaled(scale);
    let advance: f32 = value.chars().map(|c| f.h_advance(f.glyph_id(c))).sum();
    let extent = advance.min(width);
    if advance > width {
        scale.x *= width / advance;
    }
    let f = font.as_scaled(scale);
    let mut x = origin.0 - extent * align;
    let mut previous = None;
    for c in value.chars() {
        let id = f.glyph_id(c);
        if let Some(last) = previous {
            x += f.kern(last, id);
        }
        previous = Some(id);
        let glyph = id.with_scale_and_position(scale, point(x, origin.1));
        x += f.h_advance(id);
        let Some(outline) = font.outline_glyph(glyph) else {
            continue;
        };
        let bounds = outline.px_bounds();
        outline.draw(|u, v, alpha| {
            let x = (bounds.min.x as i32 + u as i32) as u32;
            let y = (bounds.min.y as i32 + v as i32) as u32;
            if let Some(px) = canvas.get_pixel_mut_checked(x, y) {
                let a = px[0] as f32;
                *px = Rgb([(a + (shade as f32 - a) * alpha).round() as u8; 3]);
            }
        });
    }
}
fn bar(image: &mut RgbImage, hour: usize, count: usize, maximum: usize) {
    if count == 0 || maximum == 0 {
        return;
    }
    let height = (167. * count as f32 / maximum as f32).round().max(6.) as u32;
    let start = 1140 - height;
    let mid = 109. + hour as f32 * 37.5;
    let r = (height as f32 * 0.5).min(12.);
    for y in start..1140 {
        let shade = if count == maximum {
            255.
        } else {
            242. - 98. * (y - 973) as f32 / 167.
        };
        let dy = (y as f32 + 0.5 - (start + height / 2) as f32).abs() - (height as f32 * 0.5 - r);
        for x in mid as u32 - 13..mid as u32 + 14 {
            let dx = (x as f32 + 0.5 - mid).abs() - (12. - r);
            let coverage = (r + 0.5 - dx.max(0.).hypot(dy.max(0.))).clamp(0., 1.);
            let px = image.get_pixel_mut(x, y);
            let a = px[0] as f32;
            *px = Rgb([(a + (shade - a) * coverage).round() as u8; 3]);
        }
    }
}
pub fn png(card: &Card) -> Result<Vec<u8>, &'static str> {
    let tr = |ru, en| if card.en { en } else { ru };
    let mut sheet = image::load_from_memory(include_bytes!("../assets/plate.png"))
        .map_err(|_| "Недоступна обложка Replay")?
        .into_rgb8();
    let regular = face("segoeui.ttf")
        .or_else(|| face("arial.ttf"))
        .ok_or("Недоступен системный шрифт")?;
    let bold = face("segoeuib.ttf").unwrap_or_else(|| regular.clone());
    let semibold = face("seguisb.ttf").unwrap_or_else(|| bold.clone());
    let time = card.ms > 0;
    let peak = *card.hours.iter().max().unwrap_or(&0);
    let hits = card.hours.iter().filter(|n| **n == peak).count();
    let headline = if time {
        duration(card.ms, card.en)
    } else {
        number(card.starts as u64, card.en)
    };
    let caption = if time {
        tr("Время воспроизведения", "Listening time")
    } else {
        tr("Запуски треков", "Track starts")
    };
    run(
        &mut sheet,
        &semibold,
        &card.label,
        (69., 246.),
        (48., 223, 505., 0.),
    );
    run(
        &mut sheet,
        &bold,
        &headline,
        (59., 432.),
        (158., 255, 807., 0.),
    );
    run(
        &mut sheet,
        &regular,
        caption,
        (69., 511.),
        (44., 215, 720., 0.),
    );
    let metrics = [
        if time {
            (card.starts as u64, tr("Запуски треков", "Track starts"))
        } else {
            (card.days as u64, tr("Дни с музыкой", "Listening days"))
        },
        (card.distinct as u64, tr("Разные треки", "Unique tracks")),
        if card.days > 1 {
            (card.streak, tr("Дни подряд · рекорд", "Longest streak"))
        } else {
            (peak as u64, tr("Максимум за час", "Most in an hour"))
        },
    ];
    for (i, (n, name)) in metrics.iter().enumerate() {
        let cx = 218. + 322. * i as f32;
        run(
            &mut sheet,
            &bold,
            &number(*n, card.en),
            (cx, 707.),
            (76., 255, 281., 0.5),
        );
        run(
            &mut sheet,
            &semibold,
            name,
            (cx, 766.),
            (32., 225, 281., 0.5),
        );
    }
    let peak_text = if peak == 0 {
        String::new()
    } else if hits == 1 {
        format!(
            "{} {:02}:00",
            tr("Пик в", "Peak at"),
            card.hours
                .iter()
                .position(|v| *v == peak)
                .unwrap_or_default()
        )
    } else {
        format!("{} · {hits}", tr("Часов на пике", "Peak hours"))
    };
    run(
        &mut sheet,
        &semibold,
        tr("Запуски по часам", "Starts by hour"),
        (95., 925.),
        (39., 250, 435., 0.),
    );
    run(
        &mut sheet,
        &semibold,
        &peak_text,
        (984., 925.),
        (34., 221, 434., 1.),
    );
    for (i, n) in card.hours.iter().enumerate() {
        bar(&mut sheet, i, *n, peak);
    }
    let footer = if card.limited {
        tr(
            "В журнале сохранены последние 12 000 запусков",
            "Based on the last 12,000 track starts",
        )
    } else {
        tr(
            "По сохранённой статистике на устройстве",
            "Based on data saved on this device",
        )
    };
    run(
        &mut sheet,
        &regular,
        footer,
        (540., 1305.),
        (30., 198, 935., 0.5),
    );
    let mut bytes = Vec::new();
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
        .write_image(&sheet, 1080, 1350, ExtendedColorType::Rgb8)
        .map_err(|_| "Не удалось сохранить карточку")?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Карточка больше 2 МБ");
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn exact_pixel_dimensions_and_no_metadata() {
        let card = super::Card {
            label: "2026".to_owned(),
            starts: 1678,
            distinct: 24,
            days: 113,
            streak: 91,
            ms: 4578 * 60000,
            hours: std::array::from_fn(|i| if (9..21).contains(&i) { 10 + i } else { 0 }),
            limited: false,
            en: false,
        };
        let png = super::png(&card).unwrap();
        let image = image::load_from_memory(&png).unwrap();
        assert_eq!((image.width(), image.height()), (1080, 1350));
        assert!(png.len() < 2097152);
        for tag in [b"tEXt", b"iTXt", b"eXIf"] {
            assert!(!png.windows(4).any(|w| w == tag));
        }
        if let Some(dir) = std::env::var_os("LUMA_REPLAY_TEST_DIR") {
            std::fs::write(std::path::PathBuf::from(dir).join("replay-test.png"), png).unwrap();
        }
    }
}
