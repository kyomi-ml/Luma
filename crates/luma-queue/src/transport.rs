//! Only normalized categories leave the transport boundary.
use crate::{text, truth};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub const RETRY_DELAYS: [u32; 3] = [1000, 2000, 4000];

pub fn playback_failure(error: &Value, track: &Value, media: &Value) -> &'static str {
    static DEVICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)device|аудиоустройств|аудиовыход|устройство вывода|audio context").unwrap()
    });
    static LOGIN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b40[13]\b|unauthori[sz]ed|авторизац|войдите|вход в яндекс").unwrap()
    });
    static MISSING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b404\b|not found|ENOENT|нет файла|файл не найден").unwrap()
    });
    static OFFLINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:408|429|50[0-9])\b|network|fetch|offline|time.?out|timed out|ECONN|ENOTFOUND|обрыв|интернет|соединени|тайм.?аут|не ответил вовремя|сеть|сети|подключени").unwrap()
    });
    let message = error["message"].as_str().unwrap_or_else(|| text(error));
    if error["name"] == "TimeoutError" {
        return "timeout";
    }
    if DEVICE.is_match(message) {
        return "deviceError";
    }
    if LOGIN.is_match(message) {
        return "login";
    }
    if MISSING.is_match(message) {
        return if truth(&track["file"]) {
            "missing"
        } else {
            "unavailable"
        };
    }
    if truth(&track["file"]) && !text(&track["file"]).starts_with("cloud-") {
        return "missing";
    }
    if media["code"] == 2 || OFFLINE.is_match(message) {
        return "offline";
    }
    "unavailable"
}

pub fn failure_action(kind: &str, attempts: usize, failures: usize, skip: bool) -> &'static str {
    if matches!(kind, "offline" | "timeout") {
        return if attempts < RETRY_DELAYS.len() {
            "retry"
        } else {
            "stop"
        };
    }
    if !skip || !matches!(kind, "missing" | "unavailable") {
        return "stop";
    }
    if failures >= 2 { "limit" } else { "skip" }
}

fn public_field(value: &Value) -> String {
    luma_links::media::text(value).chars().take(176).collect()
}

pub fn share_moment(track: &Value, seconds: f64, fallback: &str) -> Value {
    static ID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:[0-9]{1,18}|[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12})$").unwrap()
    });
    let title = if track["titleFromFile"] == true {
        String::new()
    } else {
        public_field(&track["title"])
    };
    let artist = public_field(&track["artist"]);
    let mut name = [artist, title]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" — ");
    if name.is_empty() {
        name = public_field(&json!(fallback));
    }
    let seconds = if seconds.is_finite() {
        seconds.max(0.) as u64
    } else {
        0
    };
    let clock = format!("{}:{:02}", seconds / 60, seconds % 60);
    let id = match &track["id"] {
        Value::String(id) => id.to_owned(),
        Value::Number(id) => id.to_string(),
        _ => String::new(),
    };
    let link = if !truth(&track["file"]) && ID.is_match(&id) {
        format!("https://music.yandex.ru/track/{id}")
    } else {
        String::new()
    };
    let composed = [name.as_str(), clock.as_str(), link.as_str()]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    json!({"text":composed,"link":link})
}
