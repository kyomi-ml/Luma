//! Interleaved float32 to signed integer PCM. WASAPI aligns valid bits to the MSB of the container.
pub fn integer(value: f32, bits: u16) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let scale = 1_i64 << (bits - 1);
    let sample = (f64::from(value.clamp(-1.0, 1.0)) * scale as f64).round() as i64;
    (sample.clamp(-scale, scale - 1) << (32 - bits)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asymmetric_full_scale_and_silence() {
        for bits in [16, 24, 32] {
            for x in [0., f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                assert_eq!(integer(x, bits), 0);
            }
            assert_eq!(integer(-2., bits), i32::MIN);
            assert_eq!(
                integer(1., bits),
                i32::MAX & (u32::MAX << (32 - bits)) as i32
            );
            assert_eq!(integer(0.5, bits), 1 << 30);
            assert_eq!(integer(-0.5, bits), -(1 << 30));
        }
    }
    #[test]
    fn padded_24_bit_and_symmetric_rounding() {
        for i in -499..=499 {
            let value = i as f32 / 505.;
            assert_eq!(integer(value, 24).to_le_bytes()[0], 0);
            assert_eq!(integer(-value, 16), -integer(value, 16));
        }
        assert_eq!(integer(1., 24).to_le_bytes(), [0, 255, 255, 127]);
        assert_eq!(&integer(-1., 24).to_le_bytes()[1..], &[0, 0, 128]);
        assert_eq!(&integer(1., 16).to_le_bytes()[2..], &[255, 127]);
    }
}
