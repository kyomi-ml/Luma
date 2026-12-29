//! Resolve provider-supplied metadata only. Audio bytes belong to the local
//! media transport. This module has no encrypted playback path.
use crate::{
    Api, Result,
    credentials::now_ms,
    http::{Music, SOURCE, yandex_url},
    model::{digits, present, rows, text, track_id},
    sdk,
    versions::github,
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use hmac::{Hmac, KeyInit, Mac};
use md5::{Digest, Md5};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use url::Url;

const UNAVAILABLE: &str = "Запись недоступна для этого аккаунта";
const NO_TEXT: &str = "Текст недоступен для этой записи";
const CODECS: &str = "flac,flac-mp4,aac-mp4,he-aac-mp4,aac,he-aac,mp3";
const NATIVE_CODECS: &str = "flac,flac-mp4,aac-mp4,aac,mp3";

fn signature(input: &str, key: &str, padded: bool) -> Result<String> {
    let mut hmac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).map_err(|_| SOURCE)?;
    hmac.update(input.as_bytes());
    let base64 = if padded { STANDARD } else { STANDARD_NO_PAD };
    Ok(base64.encode(hmac.finalize().into_bytes()))
}

pub(super) fn best_audio(info: &Value) -> Option<Value> {
    if info["transport"] != "raw" || present(&info["isEncrypted"]) || present(&info["key"]) {
        return None;
    }
    let url = rows(&info["urls"])
        .iter()
        .chain(std::iter::once(&info["url"]))
        .find_map(|s| yandex_url(text(s)).ok())?;
    let tag = match text(&info["codec"]) {
        "flac" | "flac-mp4" => "FLAC · Lossless".to_owned(),
        codec @ ("aac-mp4" | "aac" | "mp3" | "he-aac-mp4" | "he-aac") => {
            let rate = info["bitrate"].as_u64().filter(|n| *n > 0)?;
            format!(
                "{} · {rate} кбит/с",
                codec.trim_end_matches("-mp4").to_ascii_uppercase()
            )
        }
        _ => return None,
    };
    Some(json!({"url":url.as_str(),"tag":tag,"preferred":true}))
}

#[derive(Deserialize)]
struct Descriptor {
    host: String,
    path: String,
    ts: String,
    s: String,
}

pub(super) fn media_link(xml: &[u8]) -> Result<Url> {
    let d: Descriptor = quick_xml::de::from_reader(xml).map_err(|_| SOURCE)?;
    if d.host.is_empty()
        || !d
            .host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        || !d.path.starts_with('/')
        || d.path.contains(['\\', '#'])
        || d.s.is_empty()
        || !digits(&d.ts, 32)
        || d.path.split('/').any(|p| matches!(p, "." | ".."))
    {
        return Err(SOURCE.into());
    }
    // This is the legacy raw-link descriptor format of the pinned SDK.
    // The host, path, expiry and descriptor value all come from the provider.
    let mut checksum = Md5::new();
    checksum.update(sdk::SIGN_SALT);
    checksum.update(&d.path[1..]);
    checksum.update(&d.s);
    let digest = crate::hex(&checksum.finalize());
    yandex_url(&format!(
        "https://{}/get-mp3/{digest}/{}{}",
        d.host, d.ts, d.path
    ))
}

impl Api<'_> {
    async fn preferred(&self, id: &str, native: bool) -> Result<Value> {
        let codecs = if native { NATIVE_CODECS } else { CODECS };
        let ts = (now_ms() / 1000).to_string();
        let data = format!("{ts}{id}lossless{}raw", codecs.replace(',', ""));
        let sign = signature(&data, sdk::DESKTOP_SIGN_KEY, false)?;
        let result = self
            .music(Music::get("/get-file-info").desktop().query(&[
                ("ts", &ts),
                ("trackId", id),
                ("quality", "lossless"),
                ("codecs", codecs),
                ("transports", "raw"),
                ("sign", &sign),
            ]))
            .await?;
        let info = &result["downloadInfo"];
        if !codecs.split(',').any(|allowed| info["codec"] == allowed) {
            return Err(UNAVAILABLE.into());
        }
        best_audio(info).ok_or_else(|| UNAVAILABLE.into())
    }

    pub async fn stream(
        &self,
        key: &Value,
        original: bool,
        quality: &Value,
        native: bool,
    ) -> Result<Value> {
        let id = track_id(key)?;
        if original && let Some(entry) = self.core.db().audio.get(&id) {
            return Ok(json!({"url":entry["url"],"tag":"Оригинал"}));
        }
        if quality == "best"
            && self.session.uid().is_ok()
            && let Ok(best) = self.preferred(&id, native).await
        {
            return Ok(best);
        }
        let rate = quality
            .as_u64()
            .or_else(|| text(quality).parse().ok())
            .unwrap_or(320);
        let options = self
            .music(Music::get(&format!("/tracks/{id}/download-info")))
            .await?;
        let option = rows(&options)
            .iter()
            .filter(|info| {
                matches!(text(&info["codec"]), "mp3" | "flac" | "aac" | "ogg")
                    && !present(&info["isEncrypted"])
                    && !present(&info["key"])
                    && matches!(text(&info["transport"]), "" | "raw")
                    && yandex_url(text(&info["downloadInfoUrl"])).is_ok()
            })
            .min_by_key(|info| {
                (
                    present(&info["preview"]),
                    info["bitrateInKbps"]
                        .as_u64()
                        .unwrap_or_default()
                        .abs_diff(rate),
                )
            })
            .ok_or(UNAVAILABLE)?;
        let descriptor = yandex_url(text(&option["downloadInfoUrl"]))?;
        let xml = self.core.http.download(descriptor, 64 * 1024, 14).await?;
        let url = media_link(&xml)?;
        let tag = if present(&option["preview"]) {
            "Фрагмент".to_owned()
        } else if option["codec"] == "flac" {
            "FLAC · Lossless".to_owned()
        } else {
            format!(
                "{} · {} кбит/с",
                text(&option["codec"]).to_ascii_uppercase(),
                option["bitrateInKbps"].as_u64().ok_or(UNAVAILABLE)?
            )
        };
        Ok(json!({"url":url.as_str(),"tag":tag}))
    }

    async fn fetch_text(&self, url: Url) -> Result<Value> {
        let bytes = self.core.http.download(url, 2 * 1024 * 1024, 8).await?;
        let value = String::from_utf8(bytes).map_err(|_| NO_TEXT)?;
        if value.is_empty() {
            return Err(NO_TEXT.into());
        }
        Ok(Value::String(value))
    }
    async fn lyrics_for(&self, id: &str, format: &str) -> Result<Value> {
        if !digits(id, 18) {
            return Err(NO_TEXT.into());
        }
        let ts = now_ms() / 1000;
        let numeric = id.parse::<u64>().map_err(|_| NO_TEXT)?;
        let sign = signature(&format!("{numeric}{ts}"), sdk::DEFAULT_SIGN_KEY, true)?;
        let meta = self
            .music(Music::get(&format!("/tracks/{id}/lyrics")).query(&[
                ("format", format),
                ("timeStamp", &ts.to_string()),
                ("sign", &sign),
            ]))
            .await?;
        self.fetch_text(yandex_url(text(&meta["downloadUrl"]))?)
            .await
    }
    pub async fn lyrics(&self, key: &Value, original: bool) -> Result<Value> {
        let id = track_id(key)?;
        if original {
            let path = self
                .core
                .db()
                .tracks
                .get(&id)
                .and_then(|row| github(text(&row["lyrics"])).ok());
            if let Some(url) = path
                && let Ok(lyrics) = self.fetch_text(url).await
            {
                return Ok(lyrics);
            }
        }
        for format in ["LRC", "TEXT"] {
            if let Ok(value) = self.lyrics_for(&id, format).await {
                return Ok(value);
            }
        }
        Err(NO_TEXT.into())
    }
}
