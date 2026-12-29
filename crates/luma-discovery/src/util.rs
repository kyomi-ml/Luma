use crate::Result;
use chrono::Utc;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

pub const CANCELLED: &str = "Подбор отменён";
pub const DAY: i64 = 86_400_000;

pub fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}
pub fn rows(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
pub fn numeric(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite())
}
pub fn num(value: &Value) -> f64 {
    numeric(value).unwrap_or(0.0)
}
pub fn integer(value: &Value) -> Option<i64> {
    let n = value.as_f64()?;
    (n.fract() == 0. && n.abs() <= 9_007_199_254_740_991.).then_some(n as i64)
}
pub fn number(n: f64) -> Value {
    if n.fract() == 0. && n.abs() <= 9_007_199_254_740_991. {
        json!(n as i64)
    } else {
        json!(n)
    }
}
pub fn truth(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false))
        && value.as_str() != Some("")
        && value.as_f64() != Some(0.)
}
pub fn string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().map(|x| x.to_string()).unwrap_or_default(),
        Value::Bool(v) => v.to_string(),
        Value::Array(values) => values.iter().map(string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}
pub fn joined(v: &Value, keys: &[&str], sep: &str) -> String {
    keys.iter()
        .map(|k| string(&v[*k]))
        .collect::<Vec<_>>()
        .join(sep)
}
pub fn clean(value: &Value) -> String {
    text(value).split_whitespace().collect::<Vec<_>>().join(" ")
}
pub fn within(s: &str, n: usize) -> bool {
    s.encode_utf16().take(n + 1).count() <= n
}
pub fn truncate(s: &str, n: usize) -> String {
    let mut left = n;
    s.chars()
        .take_while(|c| {
            if left < c.len_utf16() {
                false
            } else {
                left -= c.len_utf16();
                true
            }
        })
        .collect()
}
pub fn now(value: &Value) -> i64 {
    integer(value).unwrap_or_else(|| Utc::now().timestamp_millis())
}

pub fn key(value: &Value) -> String {
    // Match Set/Map's distinction between the numeric 1 and the string "1".
    match value {
        Value::String(s) => format!("s{s}"),
        Value::Number(_) => format!("n{}", string(value)),
        _ => value.to_string(),
    }
}
pub fn is_local_id(id: &str) -> bool {
    id.strip_prefix("local-").is_some_and(file_key)
}
pub fn file_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
pub fn public_id(s: &str) -> bool {
    (!s.is_empty() && s.len() <= 18 && s.bytes().all(|b| b.is_ascii_digit()))
        || (s.len() == 36
            && s.bytes().enumerate().all(|(i, c)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    c == b'-'
                } else {
                    c.is_ascii_hexdigit()
                }
            }))
}

/// The same 32-bit LCG as the mix preview. Tests can pass a fixed draw in
/// place of a callback. This is only for ordering music, never security.
#[derive(Clone, Copy)]
pub enum Random {
    Fixed(f64),
    Seed(u32),
}
impl Random {
    pub fn from(opts: &Value) -> Self {
        if let Some(draw) = opts["random"].as_f64().filter(|v| (0.0..1.0).contains(v)) {
            return Self::Fixed(draw);
        }
        let seed = opts["seed"].as_f64().map(|v| {
            if (0.0..1.0).contains(&v) {
                (v * 4294967296.) as u32
            } else {
                v as u32
            }
        });
        Self::Seed(seed.unwrap_or(0x4c554d41))
    }
    pub fn draw(&mut self) -> f64 {
        match self {
            Self::Fixed(draw) => *draw,
            Self::Seed(n) => {
                *n = n.wrapping_mul(1664525).wrapping_add(1013904223);
                *n as f64 / 4294967296.
            }
        }
    }
}
