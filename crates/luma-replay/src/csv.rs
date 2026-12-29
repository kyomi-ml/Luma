use super::{date, rows, text};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;
const LIMIT: usize = 8 * 1024 * 1024;
static REMOVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s\p{Cc}\p{Cf}]+").unwrap());

pub fn csv_name(s: &str) -> String {
    let clean = REMOVE.replace_all(s, " ");
    let label = clean.trim();
    if matches!(
        label.nfkc().find(|c| !c.is_whitespace()),
        Some('=' | '+' | '-' | '@')
    ) {
        "—".to_string()
    } else {
        label.to_owned()
    }
}
fn write(out: &mut String, fields: [&str; 14]) -> Result<(), &'static str> {
    for (i, word) in fields.iter().enumerate() {
        if word.len() > LIMIT {
            return Err("Отчёт больше 8 МБ");
        }
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(&word.replace('"', "\"\""));
        out.push('"');
    }
    out.push_str("\r\n");
    if out.len() > LIMIT {
        return Err("Отчёт больше 8 МБ");
    }
    Ok(())
}
fn number(v: &Value) -> String {
    v.as_u64().map(|n| n.to_string()).unwrap_or_default()
}
fn minutes(v: &Value) -> String {
    match v.as_u64() {
        Some(n) if n > 0 => format!("{:.4}", n as f64 / 60000.)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into(),
        _ => String::new(),
    }
}
pub fn export(data: &Value, names: bool, en: bool) -> Result<String, &'static str> {
    let mut out = String::from("\u{feff}");
    let tr = |ru, english| if en { english } else { ru };
    let fields = if en {
        [
            "Period",
            "From",
            "Through",
            "Through time",
            "Category",
            "Hour or day",
            "Artist",
            "Track",
            "Starts",
            "Minutes",
            "Artists",
            "Tracks",
            "Days",
            "Period streak",
        ]
    } else {
        [
            "Период",
            "Начало",
            "Конец",
            "До",
            "Категория",
            "Час или день",
            "Исполнитель",
            "Трек",
            "Запуски",
            "Минуты",
            "Исполнителей",
            "Треков",
            "Дней",
            "Серия за период",
        ]
    };
    write(&mut out, fields)?;
    for (key, label) in [
        ("current", tr("Выбранный", "Selected")),
        ("previous", tr("Предыдущий", "Previous")),
    ] {
        let part = &data[key];
        if part.is_null() {
            continue;
        }
        let from = part["bounds"]["from"]
            .as_i64()
            .filter(|v| *v != 0)
            .and_then(date)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let d = part["bounds"]["to"]
            .as_i64()
            .and_then(|v| v.checked_sub(1))
            .and_then(date)
            .ok_or("Недопустимая дата")?;
        let through = d.format("%Y-%m-%d").to_string();
        let time = d.format("%H:%M:%S").to_string();
        write(
            &mut out,
            [
                label,
                &from,
                &through,
                &time,
                tr("Итого", "Total"),
                "",
                "",
                "",
                &number(&part["starts"]),
                &minutes(&part["ms"]),
                &number(&part["artists"]),
                &number(&part["distinct"]),
                &number(&part["days"]),
                &number(&part["streak"]),
            ],
        )?;
        for (i, n) in rows(&part["hours"]).iter().take(24).enumerate() {
            write(
                &mut out,
                [
                    label,
                    &from,
                    &through,
                    &time,
                    tr("Час", "Hour"),
                    &format!("{i:02}:00"),
                    "",
                    "",
                    &number(n),
                    "",
                    "",
                    "",
                    "",
                    "",
                ],
            )?;
        }
        if key != "current" {
            continue;
        }
        let days = if en {
            [
                "Sunday",
                "Monday",
                "Tuesday",
                "Wednesday",
                "Thursday",
                "Friday",
                "Saturday",
            ]
        } else {
            [
                "воскресенье",
                "понедельник",
                "вторник",
                "среда",
                "четверг",
                "пятница",
                "суббота",
            ]
        };
        for (i, n) in rows(&data["weekdays"]).iter().take(7).enumerate() {
            write(
                &mut out,
                [
                    label,
                    &from,
                    &through,
                    &time,
                    tr("День недели", "Weekday"),
                    days[i],
                    "",
                    "",
                    &number(n),
                    "",
                    "",
                    "",
                    "",
                    "",
                ],
            )?;
        }
        if !names {
            continue;
        }
        for (k, caption) in [
            ("artists", tr("Исполнитель", "Artist")),
            ("tracks", tr("Трек", "Track")),
        ] {
            for row in rows(&data[k]) {
                let artist = csv_name(text(&row["artist"]));
                let title = csv_name(text(&row["title"]));
                write(
                    &mut out,
                    [
                        label,
                        &from,
                        &through,
                        &time,
                        caption,
                        "",
                        &artist,
                        &title,
                        &number(&row["starts"]),
                        &minutes(&row["ms"]),
                        "",
                        "",
                        "",
                        "",
                    ],
                )?;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn safe_cells() {
        for value in [
            "=1+2",
            "\u{feff} +123",
            "＠user",
            " －1",
            "\t-hello",
            "\u{200d}\n﹦test",
        ] {
            assert_eq!(super::csv_name(value), "—")
        }
        assert_eq!(super::csv_name("  My  \n Song "), "My Song");
    }
}
