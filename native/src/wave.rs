//! Strict RIFF PCM reader. Never decode compressed or floating point data as integers.
use std::io::{self, Read, Seek, SeekFrom};

pub const UNITY: u32 = 1_000_000;
pub const RATES: [usize; 6] = [44100, 48000, 88200, 96000, 176400, 192000];

#[derive(Debug, Clone, Copy)]
pub struct Wave {
    pub rate: usize,
    pub bits: u16,
    pub valid: u16,
    pub start: u64,
    pub frames: u64,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "unsupported WAV")
}

fn short(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn long(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

impl Wave {
    pub fn parse(file: &mut (impl Read + Seek)) -> io::Result<Self> {
        let size = file.seek(SeekFrom::End(0))?;
        file.rewind()?;
        let mut header = [0; 12];
        file.read_exact(&mut header)?;
        let end = u64::from(long(&header[4..])) + 8;
        if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" || end > size || end < 12 {
            return Err(invalid());
        }
        let mut next = 12;
        let mut format = None;
        let mut data = None;
        // Bound chunk traversal even in malicious files containing many empty chunks.
        for _ in 0..4096 {
            if next == end {
                break;
            }
            if next + 8 > end {
                return Err(invalid());
            }
            file.seek(SeekFrom::Start(next))?;
            let mut chunk = [0; 8];
            file.read_exact(&mut chunk)?;
            let len = u64::from(long(&chunk[4..]));
            let start = next + 8;
            next = start + len + (len & 1);
            if next > end {
                return Err(invalid());
            }
            match &chunk[..4] {
                b"fmt " => {
                    if format.is_some() || !matches!(len, 16 | 18 | 40) {
                        return Err(invalid());
                    }
                    let mut b = [0; 40];
                    file.read_exact(&mut b[..len as usize])?;
                    let rate = long(&b[4..]) as usize;
                    let bits = short(&b[14..]);
                    let valid = match short(&b) {
                        1 if len == 16 || (len == 18 && short(&b[16..]) == 0) => bits,
                        0xfffe
                            if len == 40
                                && short(&b[16..]) == 22
                                && matches!(long(&b[20..]), 0 | 3)
                                && b[24..]
                                    == [
                                        1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113,
                                    ] =>
                        {
                            short(&b[18..])
                        }
                        _ => return Err(invalid()),
                    };
                    if !RATES.contains(&rate)
                        || short(&b[2..]) != 2
                        || !matches!((bits, valid), (16, 16) | (24, 24) | (32, 24) | (32, 32))
                        || short(&b[12..]) != bits / 4
                        || long(&b[8..]) != rate as u32 * u32::from(bits / 4)
                    {
                        return Err(invalid());
                    }
                    format = Some((rate, bits, valid));
                }
                b"data" if data.is_none() && len > 0 => data = Some((start, len)),
                b"data" => return Err(invalid()),
                _ => {}
            }
        }
        let (rate, bits, valid) = format.ok_or_else(invalid)?;
        let (start, len) = data.ok_or_else(invalid)?;
        let frame_bytes = u64::from(bits / 4);
        if next != end || len % frame_bytes != 0 {
            return Err(invalid());
        }
        file.seek(SeekFrom::Start(start))?;
        Ok(Self {
            rate,
            bits,
            valid,
            start,
            frames: len / frame_bytes,
        })
    }

    pub fn seek(&self, file: &mut impl Seek, frame: u64) -> io::Result<()> {
        if frame > self.frames {
            return Err(invalid());
        }
        file.seek(SeekFrom::Start(
            self.start + frame * u64::from(self.bits / 4),
        ))?;
        Ok(())
    }

    /// Interleaved stereo. Widening adds zeros to the low end, not sign bits to the high end.
    /// No gain arithmetic or floating point conversion at 100%.
    pub fn render(
        &self,
        input: &[u8],
        output: &mut [u8],
        bits: u16,
        valid: u16,
        gain: u32,
    ) -> io::Result<()> {
        let src = usize::from(self.bits / 8);
        let dst = usize::from(bits / 8);
        if gain > UNITY
            || valid < self.valid
            || !matches!((bits, valid), (16, 16) | (24, 24) | (32, 24) | (32, 32))
            || !input.len().is_multiple_of(src * 2)
            || output.len() != input.len() / src * dst
        {
            return Err(invalid());
        }
        for (pair, target) in input.chunks_exact(src).zip(output.chunks_exact_mut(dst)) {
            let mut bytes = [0u8; 4];
            bytes[4 - src..].copy_from_slice(pair);
            if self.bits > self.valid && bytes[0] != 0 {
                return Err(invalid());
            }
            if gain != UNITY {
                let shift = 32 - valid;
                let sample = i64::from(i32::from_le_bytes(bytes) >> shift);
                let scaled = sample * i64::from(gain) / i64::from(UNITY);
                bytes = ((scaled << shift) as i32).to_le_bytes();
            }
            target.copy_from_slice(&bytes[4 - dst..]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn wav(bits: u16) -> Vec<u8> {
        let width = bits / 4;
        let mut b = b"RIFF\0\0\0\0WAVEJUNK\x01\0\0\0!\0fmt \x10\0\0\0\x01\0\x02\0".to_vec();
        b.extend(48000u32.to_le_bytes());
        b.extend((48000 * u32::from(width)).to_le_bytes());
        b.extend(width.to_le_bytes());
        b.extend(bits.to_le_bytes());
        b.extend(b"data");
        b.extend(u32::from(width).to_le_bytes());
        b.extend(vec![0; width as usize]);
        let len = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&len.to_le_bytes());
        b
    }
    fn parse(b: Vec<u8>) -> io::Result<Wave> {
        Wave::parse(&mut Cursor::new(b))
    }
    #[test]
    fn padded_unknown_chunk_stereo_and_random_access() {
        for bits in [16, 24, 32] {
            let mut f = Cursor::new(wav(bits));
            let w = Wave::parse(&mut f).unwrap();
            assert_eq!((w.rate, w.bits, w.frames, w.start), (48000, bits, 1, 54));
            assert_eq!(f.position(), 54);
            w.seek(&mut f, 1).unwrap();
            assert_eq!(f.position(), f.get_ref().len() as u64);
            assert!(w.seek(&mut f, 2).is_err());
        }
    }
    #[test]
    fn rejects_float_mono_invalid_lengths_and_truncation() {
        let b = wav(16);
        for n in 0..b.len() {
            assert!(parse(b[..n].to_vec()).is_err());
        }
        for (index, value) in [
            (0, 0),
            (4, 252),
            (30, 3),
            (32, 1),
            (34, 0),
            (38, 2),
            (42, 3),
            (44, 8),
            (50, 3),
            (50, 0),
        ] {
            let mut bad = b.clone();
            bad[index] = value;
            assert!(parse(bad).is_err(), "{index}");
        }
    }
    #[test]
    fn all_i16_values_are_exact_at_unity_and_aligned_when_widened() {
        let w = parse(wav(16)).unwrap();
        let data: Vec<_> = (i16::MIN..=i16::MAX).flat_map(i16::to_le_bytes).collect();
        for (bits, valid) in [(16, 16), (24, 24), (32, 24), (32, 32)] {
            let width = (bits / 8) as usize;
            let mut out = vec![42; width * 65536];
            w.render(&data, &mut out, bits, valid, UNITY).unwrap();
            for (input, output) in data.chunks_exact(2).zip(out.chunks_exact(width)) {
                assert!(output[..width - 2].iter().all(|v| *v == 0));
                assert_eq!(input, &output[width - 2..]);
            }
        }
    }
    #[test]
    fn packed_pcm_preserves_low_bits_and_mute_and_gain_are_bounded() {
        for bits in [24, 32] {
            let w = parse(wav(bits)).unwrap();
            let input = &[1, 2, 3, 128, 254, 255, 255, 127][..usize::from(bits / 4)];
            let mut out = vec![0; input.len()];
            w.render(input, &mut out, bits, bits, UNITY).unwrap();
            assert_eq!(&out, input);
            w.render(input, &mut out, bits, bits, 0).unwrap();
            assert_eq!(out, vec![0; input.len()]);
            assert!(w.render(input, &mut out, bits, bits, UNITY + 1).is_err());
            assert!(w.render(input, &mut [0; 4], 16, 16, UNITY).is_err());
        }
        let w = parse(wav(16)).unwrap();
        let mut out = [0; 4];
        w.render(&[0, 128, 0, 64], &mut out, 16, 16, UNITY / 4)
            .unwrap();
        assert_eq!(out, [0, 224, 0, 16]);
    }
    #[test]
    fn extensible_requires_pcm_guid_and_zero_padding() {
        let mut b = wav(32);
        b[26] = 40;
        b[30..32].copy_from_slice(&0xfffeu16.to_le_bytes());
        b.splice(
            46..46,
            [
                22, 0, 24, 0, 3, 0, 0, 0, 1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113,
            ],
        );
        b[4] += 24;
        let w = parse(b.clone()).unwrap();
        assert_eq!((w.bits, w.valid), (32, 24));
        let input = [0, 255, 254, 253, 0, 252, 251, 250];
        let mut output = [0; 6];
        w.render(&input, &mut output, 24, 24, UNITY).unwrap();
        assert_eq!(output, [255, 254, 253, 252, 251, 250]);
        assert!(w.render(&[1; 8], &mut output, 24, 24, UNITY).is_err());
        b[54] = 3;
        assert!(parse(b).is_err());
    }
}
