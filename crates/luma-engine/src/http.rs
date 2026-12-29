//! Only the app's local transport handles the upstream account and network.
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use symphonia::core::io::MediaSource;
use ureq::{Agent, BodyReader, http::Uri};

use super::{AudioError, Result};

// Keep speculative reads small even when a server or socket buffers ahead.
const FUTURE_RANGE: u64 = 96 * 1024;

pub(crate) fn validate_url(url: &str) -> Result<()> {
    if url.len() > 16 * 1024 || !url.starts_with("http://127.0.0.1:") || url.contains(['#', '\\']) {
        return Err(AudioError::InvalidSource);
    }
    let parsed = url.parse::<Uri>().map_err(|_| AudioError::InvalidSource)?;
    let port = parsed
        .port_u16()
        .filter(|n| *n > 0)
        .ok_or(AudioError::InvalidSource)?;
    // Reject userinfo, aliases and URI parser ambiguities before any socket opens.
    if parsed.scheme_str() != Some("http")
        || parsed
            .authority()
            .is_none_or(|a| a.as_str() != format!("127.0.0.1:{port}"))
    {
        return Err(AudioError::InvalidSource);
    }
    Ok(())
}

pub(crate) struct RangeSource {
    agent: Agent,
    url: String,
    body: Option<BodyReader<'static>>,
    position: u64,
    length: Option<u64>,
    response_end: Option<u64>,
    last_reconnect: Option<u64>,
    speculative: Option<Arc<AtomicBool>>,
    seekable: bool,
    cancel: Arc<AtomicBool>,
}

fn status(code: u16) -> AudioError {
    match code {
        401 | 403 => AudioError::Login,
        404 | 410 => AudioError::Expired,
        408 | 504 => AudioError::Timeout,
        429 | 500..=599 => AudioError::Offline,
        _ => AudioError::Unavailable,
    }
}

fn bytes_range(header: &str) -> Option<(u64, u64, u64)> {
    let (slice, total) = header.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = slice.split_once('-')?;
    let first = first.parse().ok()?;
    let end = last.parse::<u64>().ok()?.checked_add(1)?;
    let total = total.parse().ok()?;
    (first < end && end <= total).then_some((first, end, total))
}

impl RangeSource {
    pub fn open(
        url: &str,
        cancel: Arc<AtomicBool>,
        speculative: Option<Arc<AtomicBool>>,
    ) -> Result<Self> {
        validate_url(url)?;
        let config = Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(2)))
            .timeout_recv_response(Some(Duration::from_secs(12)))
            .timeout_per_read(Some(Duration::from_secs(6)))
            .timeout_per_write(Some(Duration::from_secs(2)))
            .max_response_header_size(32 * 1024)
            .build();
        let mut source = Self {
            agent: config.into(),
            url: url.into(),
            body: None,
            position: 0,
            length: None,
            response_end: None,
            last_reconnect: None,
            speculative,
            seekable: false,
            cancel,
        };
        source.request()?;
        Ok(source)
    }

    fn request(&mut self) -> Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(AudioError::Closed);
        }
        let speculative = self
            .speculative
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Acquire));
        let range = if speculative {
            format!(
                "bytes={}-{}",
                self.position,
                self.position.saturating_add(FUTURE_RANGE - 1)
            )
        } else {
            format!("bytes={}-", self.position)
        };
        let response = self
            .agent
            .get(self.url.as_str())
            .header("Accept-Encoding", "identity")
            .header("Range", range)
            .call()
            .map_err(|e| match e {
                ureq::Error::Timeout(_) => AudioError::Timeout,
                ureq::Error::StatusCode(code) => status(code),
                _ => AudioError::Offline,
            })?;
        let header = |key: &str| response.headers().get(key).and_then(|v| v.to_str().ok());
        let size = header("content-length")
            .map(|s| s.parse::<u64>())
            .transpose()
            .map_err(|_| AudioError::Corrupt)?;
        if header("content-encoding").is_some_and(|s| !s.eq_ignore_ascii_case("identity")) {
            return Err(AudioError::Corrupt);
        }
        let length = match response.status().as_u16() {
            206 => {
                let (offset, end, total) = header("content-range")
                    .and_then(bytes_range)
                    .ok_or(AudioError::Corrupt)?;
                if offset != self.position || size.is_some_and(|n| n != end - offset) {
                    return Err(AudioError::Corrupt);
                }
                if speculative && end - offset > FUTURE_RANGE {
                    return Err(AudioError::Unavailable);
                }
                self.seekable = true;
                self.response_end = Some(end);
                Some(total)
            }
            200 if self.position == 0 => {
                if speculative && size.is_none_or(|n| n > FUTURE_RANGE) {
                    return Err(AudioError::Unavailable);
                }
                self.seekable =
                    header("accept-ranges").is_some_and(|s| s.eq_ignore_ascii_case("bytes"));
                self.response_end = size;
                size
            }
            code => return Err(status(code)),
        };
        if self.length.is_some() && self.length != length {
            return Err(AudioError::Corrupt);
        }
        self.length = length;
        self.body = Some(response.into_body().into_reader());
        Ok(())
    }

    fn read_chunk(&mut self, dst: &mut [u8]) -> Result<usize> {
        let limit = self.response_end.map_or(dst.len(), |end| {
            (end.saturating_sub(self.position)).min(dst.len() as u64) as usize
        });
        let body = self.body.as_mut().ok_or(AudioError::Offline)?;
        let n = body.read(&mut dst[..limit]).map_err(|e| {
            let timeout = e.kind() == io::ErrorKind::TimedOut
                || matches!(
                    e.get_ref()
                        .and_then(|err| err.downcast_ref::<ureq::Error>()),
                    Some(ureq::Error::Timeout(_))
                );
            if timeout {
                AudioError::Timeout
            } else {
                AudioError::Offline
            }
        })?;
        if n == 0 && self.response_end.is_some_and(|end| self.position < end) {
            return Err(AudioError::Offline);
        }
        self.position += n as u64;
        Ok(n)
    }
}

impl Read for RangeSource {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::other(AudioError::Closed));
        }
        if dst.is_empty() || self.length == Some(self.position) {
            return Ok(0);
        }
        if self.body.is_none() || self.response_end == Some(self.position) {
            self.request().map_err(io::Error::other)?;
        }
        match self.read_chunk(dst) {
            // Recover a dropped socket without discarding the demuxer or skipping
            // buffered samples. Repeated short failures go to the deck backoff.
            Err(AudioError::Offline | AudioError::Timeout)
                if self.seekable
                    && self.position > 0
                    && self.length.is_some_and(|n| self.position < n)
                    && self
                        .last_reconnect
                        .is_none_or(|p| self.position.saturating_sub(p) >= 256 * 1024) =>
            {
                self.body = None;
                self.last_reconnect = Some(self.position);
                self.request().map_err(io::Error::other)?;
                self.read_chunk(dst)
            }
            other => other,
        }
        .map_err(io::Error::other)
    }
}

impl Seek for RangeSource {
    fn seek(&mut self, how: SeekFrom) -> io::Result<u64> {
        let target = match how {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.length.and_then(|len| len.checked_add_signed(n)),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
        }
        .filter(|&n| self.length.is_none_or(|len| n <= len))
        .ok_or(io::ErrorKind::InvalidInput)?;
        if target != self.position {
            if !self.seekable {
                return Err(io::ErrorKind::Unsupported.into());
            }
            self.position = target;
            self.body = None;
            self.response_end = None;
        }
        Ok(target)
    }
}
impl MediaSource for RangeSource {
    fn is_seekable(&self) -> bool {
        self.seekable
    }
    fn byte_len(&self) -> Option<u64> {
        self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_local_endpoints() {
        for url in [
            "https://127.0.0.1:65535/x",
            "http://127.0.0.1/x",
            "http://127.0.0.1:0/x",
            "http://127.0.0.1:1234@outside.invalid/",
            "http://localhost:1234/x",
            "http://127.0.0.1:1234\\@outside.invalid",
            "http://127.0.0.1:1234/x#fragment",
            "http://127.0.0.1:1234/x\r\ninvalid",
            "http://127.0.0.1:65536/x",
        ] {
            assert_eq!(validate_url(url), Err(AudioError::InvalidSource));
        }
        assert!(validate_url("http://127.0.0.1:1234/media/7?q=1").is_ok());
    }
    #[test]
    fn range_checks_offsets_and_bounds() {
        assert_eq!(bytes_range("bytes 2-9/10"), Some((2, 10, 10)));
        for s in [
            "bytes 1-0/10",
            "bytes 0-5/5",
            "bytes */7",
            "bytes 0-18446744073709551615/7",
            "other 0-1/2",
        ] {
            assert_eq!(bytes_range(s), None);
        }
    }
}
