use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub fn wav(rate: u32, channels: u16, frames: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    let size = (frames * channels as usize * 2) as u32;
    bytes.extend(b"RIFF");
    bytes.extend((size + 36).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(channels.to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend((rate * channels as u32 * 2).to_le_bytes());
    bytes.extend((channels * 2).to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(size.to_le_bytes());
    for i in 0..frames {
        let signal = (std::f64::consts::TAU * 440. * i as f64 / rate as f64).sin();
        for ch in 0..channels {
            let amplitude = if ch % 2 == 0 { 10240. } else { -7168. };
            bytes.extend(((signal * amplitude) as i16).to_le_bytes());
        }
    }
    bytes
}

pub struct File(pub PathBuf);
impl File {
    pub fn new(data: Vec<u8>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("luma-движок-{}-{id}.wav", std::process::id()));
        let mut file = std::fs::File::create_new(&path).unwrap();
        file.write_all(&data).unwrap();
        Self(path)
    }
}
impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
