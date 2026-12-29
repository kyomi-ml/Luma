//! Translate application-owned labels only. Raw track titles, notes, profile
//! names and file paths pass through the raw text renderer unchanged.
use std::{borrow::Cow, collections::HashMap, sync::LazyLock};

const SHARED: &str = include_str!("../../../src/en.json");
const NATIVE: &str = include_str!("localization/native-en.json");
static EN: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut labels: HashMap<String, String> =
        serde_json::from_str(SHARED).expect("Shared English dictionary");
    let additions: HashMap<String, String> =
        serde_json::from_str(NATIVE).expect("Native English dictionary");
    for (key, value) in additions {
        labels.entry(key).or_insert(value);
    }
    labels
});

/// Exact lookup on a control's label. Avoid allocating while painting frames.
pub(crate) fn label(input: &str, english: bool) -> &str {
    if english {
        EN.get(input).map(String::as_str).unwrap_or(input)
    } else {
        input
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

// The raw tag participates in filtering and private cache keys. Convert only
// the app's display template and never mutate the original track or stream.
fn audio_tag(s: &str) -> Option<String> {
    if s.len() > 144
        || ![" кбит/с", " бит", " кГц"]
            .into_iter()
            .any(|end| s.ends_with(end))
    {
        return None;
    }
    let (codec, details) = s.split_once(" · ")?;
    if codec.is_empty()
        || codec.len() > 18
        || !codec
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || b"-+.".contains(&c))
    {
        return None;
    }
    let mut tag = String::with_capacity(s.len());
    tag.push_str(codec);
    for (i, piece) in details.split(" · ").enumerate() {
        tag.push_str(" · ");
        if i == 0 && matches!(piece, "Hi-Res" | "Lossless") {
            tag.push_str(piece);
            continue;
        }
        let (number, unit) = piece.split_once(' ')?;
        let decimal = unit == "кГц"
            && number
                .split_once(',')
                .is_some_and(|(a, b)| digits(a) && digits(b));
        if decimal {
            tag.push_str(&number.replace(',', "."));
        } else if digits(number) {
            tag.push_str(number);
        } else {
            return None;
        }
        tag.push_str(match unit {
            "кбит/с" => " kbps",
            "бит" => "-bit",
            "кГц" => " kHz",
            _ => return None,
        });
    }
    Some(tag)
}

/// Mirrors uiText.mjs::trStatus. Only known service message templates are
/// formatted here, so a title or a shortcut inside one stays byte-for-byte intact.
pub(crate) fn status(input: &str, english: bool) -> Cow<'_, str> {
    if !english {
        return Cow::Borrowed(input);
    }
    let key = input.trim();
    if let Some(value) = EN.get(key) {
        if key.len() == input.len() {
            return Cow::Borrowed(value);
        }
        let start = input.len() - input.trim_start().len();
        return Cow::Owned(format!(
            "{}{}{}",
            &input[..start],
            value,
            &input[start + key.len()..]
        ));
    }
    if let Some(rest) = input.strip_prefix("Загрузка · ")
        && let Some((n, total)) = rest.split_once(" из ").or_else(|| rest.split_once(" / "))
        && digits(n)
        && digits(total)
    {
        return Cow::Owned(format!("{} {n} of {total}", label("Загрузка ·", true)));
    }
    if let Some(keys) = input
        .strip_prefix("Сочетание ")
        .and_then(|v| v.strip_suffix(" занято"))
        && (1..=80).contains(&keys.encode_utf16().take(81).count())
        && !keys.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
    {
        return Cow::Owned(format!("Shortcut already in use · {keys}"));
    }
    if let Some(code) = input.strip_prefix("Яндекс Музыка · ")
        && code.len() == 3
        && digits(code)
    {
        return Cow::Owned(format!("{} · {code}", label("Яндекс Музыка", true)));
    }
    if let Some(error) = input.strip_prefix("Не удалось открыть окно текста. ")
    {
        return Cow::Owned(format!("Could not open the lyrics window. {error}"));
    }
    if let Some(text) = audio_tag(input) {
        return Cow::Owned(text);
    }
    Cow::Borrowed(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_additions_do_not_override_the_shared_dictionary() {
        let shared: HashMap<String, String> = serde_json::from_str(SHARED).unwrap();
        let native: HashMap<String, String> = serde_json::from_str(NATIVE).unwrap();
        assert_eq!(shared.len() + native.len(), EN.len());
        for (ru, en) in shared.iter().chain(&native) {
            assert_eq!(label(ru, false), ru);
            assert_eq!(label(ru, true), en);
            assert!(!en.trim().is_empty());
        }
        assert_eq!(label("Главная", true), "Home");
        assert_eq!(label("Открываем профиль…", true), "Opening your profile…");
    }
    #[test]
    fn common_status_patterns_preserve_dynamic_values() {
        for (ru, en) in [
            ("Загрузка · 3 из 10", "Uploading · 3 of 10"),
            ("Загрузка · 3 / 10", "Uploading · 3 of 10"),
            (
                "FLAC · Lossless · 16 бит · 44,1 кГц",
                "FLAC · Lossless · 16-bit · 44.1 kHz",
            ),
            (
                "WAV · Hi-Res · 24 бит · 96 кГц",
                "WAV · Hi-Res · 24-bit · 96 kHz",
            ),
            ("MP3 · 192 кбит/с", "MP3 · 192 kbps"),
            ("Яндекс Музыка · 429", "Yandex Music · 429"),
            ("Сочетание Alt+Ж занято", "Shortcut already in use · Alt+Ж"),
            (
                "Не удалось открыть окно текста. Главная",
                "Could not open the lyrics window. Главная",
            ),
            (" \u{2002}Главная \t", " \u{2002}Home \t"),
        ] {
            assert_eq!(status(ru, true), en);
            assert_eq!(status(ru, false), ru);
        }
    }
    #[test]
    fn no_partial_replacements_in_unknown_strings() {
        for s in [
            "constructor",
            "Трек · Главная 22",
            "Загрузка · 3 из 5 Главная",
            "Сочетание  занято",
            "Яндекс Музыка · 1234",
            "Настройки.flac",
            "Настройки · 44,1 кГц",
            "FLAC · 24 бит · Главная",
            "MP3 · 1,2,3 кГц",
            "Мои файлы — Главная",
        ] {
            assert_eq!(label(s, true), s);
            assert_eq!(status(s, true), s);
        }
        let long = format!("Сочетание {} занято", "Ж".repeat(81));
        assert_eq!(status(&long, true), long);
    }
}
