//! Windows CurrentUser DPAPI, byte-for-byte compatible with session.bin from 3.x.
use crate::{
    Result,
    model::{digits, id_text, text},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

pub const RESTORE: &str = "Не удалось восстановить вход в Яндекс";
pub const SAVE: &str =
    "Не удалось сохранить вход на компьютере. Проверьте доступ к папке профиля и свободное место.";
pub const INVALID_TOKEN: &str = "Яндекс не подтвердил вход. Запросите новый код.";

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    #[serde(alias = "access_token")]
    pub access_token: String,
    #[serde(
        default,
        alias = "refresh_token",
        skip_serializing_if = "Option::is_none"
    )]
    pub refresh_token: Option<String>,
    #[serde(default, alias = "token_type", skip_serializing_if = "Option::is_none")]
    token_type: Option<String>,
    #[serde(default, alias = "expires_in", skip_serializing_if = "Option::is_none")]
    expires_in: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub identity: Value,
}
impl Drop for Credentials {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

impl Credentials {
    fn check(&self) -> Result<()> {
        let valid =
            |s: &str| !s.is_empty() && s.len() <= 16384 && s.bytes().all(|b| b.is_ascii_graphic());
        if !valid(&self.access_token)
            || self
                .refresh_token
                .as_deref()
                .is_some_and(|s| !s.is_empty() && !valid(s))
        {
            return Err(INVALID_TOKEN.into());
        }
        Ok(())
    }
    pub fn from_payload(payload: Value, previous: Option<&Self>) -> Result<Self> {
        let mut token: Self = serde_json::from_value(payload).map_err(|_| INVALID_TOKEN)?;
        token.check()?;
        token.expires_at = token
            .expires_in
            .map(|seconds| now_ms().saturating_add(seconds.saturating_mul(1000)));
        if token.refresh_token.as_deref().is_none_or(str::is_empty) {
            token.refresh_token = previous.and_then(|t| t.refresh_token.clone());
        }
        token.identity = previous.map(|t| t.identity.clone()).unwrap_or_default();
        Ok(token)
    }
    pub fn offline_identity(&self) -> Value {
        let uid = &self.identity["uid"];
        if !digits(&id_text(uid), 32) {
            return Value::Null;
        }
        let name = text(&self.identity["name"]);
        json!({"uid":uid,"name":if name.is_empty(){"Яндекс"}else{name},"offline":true})
    }
    pub fn load(data: &Path) -> Result<Option<Self>> {
        let bytes = match read_bounded(&data.join("session.bin"), 1024 * 1024) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            data => data.map_err(|_| RESTORE)?,
        };
        let plain = dpapi(&bytes, false).map_err(|_| RESTORE)?;
        let token: Self = serde_json::from_slice(&plain).map_err(|_| RESTORE)?;
        token.check().map_err(|_| RESTORE)?;
        Ok(Some(token))
    }
    pub fn stage(&self, data: &Path) -> Result<Staged> {
        let clear = Zeroizing::new(serde_json::to_vec(self).map_err(|_| SAVE)?);
        let protected = dpapi(&clear, true).map_err(|_| SAVE)?;
        Staged::new(&data.join("session.bin"), &protected).map_err(|_| SAVE.into())
    }
}

#[cfg(windows)]
fn dpapi(input: &[u8], protect: bool) -> io::Result<Zeroizing<Vec<u8>>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    if input.is_empty() || input.len() > 1024 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let blob = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: blob borrows a bounded, initialized slice for this synchronous
    // API. DPAPI treats it as input only. No UI, machine scope or entropy.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &blob,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &blob,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful DPAPI calls give the caller a LocalAlloc allocation
    // of cbData bytes. Copy once, wipe that allocation and release it once.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}
#[cfg(not(windows))]
fn dpapi(_: &[u8], _: bool) -> io::Result<Zeroizing<Vec<u8>>> {
    // Never fall back to writing plaintext on hosts without DPAPI.
    Err(io::ErrorKind::Unsupported.into())
}

pub fn read_bounded(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

/// Staging may block and runs outside the identity lock. The guarded commit
/// is a single same-directory replacement, never a delete followed by a write.
pub struct Staged {
    path: PathBuf,
    target: PathBuf,
    pending: bool,
}
impl Staged {
    pub fn new(target: &Path, bytes: &[u8]) -> io::Result<Self> {
        let path = target.with_extension(format!("{}.tmp", Uuid::new_v4()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let staged = Self {
            path,
            target: target.to_owned(),
            pending: true,
        };
        let result = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        result?;
        Ok(staged)
    }
    pub fn commit(mut self) -> io::Result<()> {
        fs::rename(&self.path, &self.target)?;
        self.pending = false;
        Ok(())
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        if self.pending {
            let _ = fs::remove_file(&self.path);
        }
    }
}
