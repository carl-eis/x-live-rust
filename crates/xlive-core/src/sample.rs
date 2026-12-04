//! Conversion between X-Live samples and other sample formats.
//!
//! An X-Live sample is an `i32` with 24 bits of audio in its top 3 bytes and a zero low byte.

/// How a sample is stored in a WAV file. Integers are signed, except 8-bit, as WAV requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    U8,
    I16,
    I24,
    I32,
    F32,
}

impl SampleFormat {
    /// The integer format with this many bits.
    pub fn from_bits(bits: u16) -> Option<Self> {
        match bits {
            8 => Some(Self::U8),
            16 => Some(Self::I16),
            24 => Some(Self::I24),
            32 => Some(Self::I32),
            _ => None,
        }
    }

    /// Bytes per sample.
    pub fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
        }
    }

    pub fn bits(self) -> u16 {
        self.bytes() as u16 * 8
    }
}

/// Appends X-Live samples to `out` in `format`. Reducing the bit depth rounds and saturates.
pub fn encode(samples: &[i32], format: SampleFormat, out: &mut Vec<u8>) {
    encode_iter(samples.iter().copied(), samples.len(), format, out);
}

/// Like [`encode`], but adds TPDF dither when reducing to 16 or 8 bits, so that quiet passages
/// turn into a little noise instead of distortion. Formats of 24 bits or more lose nothing, so
/// they get no dither.
pub fn encode_dithered(
    samples: &[i32],
    format: SampleFormat,
    dither: &mut Dither,
    out: &mut Vec<u8>,
) {
    let bits = match format {
        SampleFormat::U8 => 8,
        SampleFormat::I16 => 16,
        _ => return encode(samples, format, out),
    };
    let step = 1i64 << (32 - bits);
    let noisy = samples.iter().map(|&sample| {
        let value = i64::from(sample) + dither.triangular(step);
        value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    });
    encode_iter(noisy, samples.len(), format, out);
}

/// The noise source for [`encode_dithered`]. Each output file has its own, so that the files don't
/// share their noise.
#[derive(Debug, Clone)]
pub struct Dither {
    state: u64,
}

impl Dither {
    /// The same seed gives the same noise.
    pub fn new(seed: u64) -> Self {
        // xorshift must not start at zero.
        Self {
            state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        }
    }

    /// xorshift64*: fast, and good enough for noise.
    fn next(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Triangular noise between `-step` and `step` (exclusive): the difference of two uniform
    /// values. `step` is a power of two of at most 2^24.
    fn triangular(&mut self, step: i64) -> i64 {
        let bits = self.next();
        let mask = step - 1;
        let a = (bits >> 40) as i64 & mask;
        let b = (bits >> 8) as i64 & mask;
        a - b
    }
}

fn encode_iter(
    samples: impl Iterator<Item = i32>,
    count: usize,
    format: SampleFormat,
    out: &mut Vec<u8>,
) {
    out.reserve(count * format.bytes());
    match format {
        SampleFormat::U8 => out.extend(samples.map(|s| (reduce(s, 8) + 128) as u8)),
        SampleFormat::I16 => {
            out.extend(samples.flat_map(|s| (reduce(s, 16) as i16).to_le_bytes()));
        }
        SampleFormat::I24 => out.extend(samples.flat_map(|s| {
            let [a, b, c, _] = reduce(s, 24).to_le_bytes();
            [a, b, c]
        })),
        SampleFormat::I32 => out.extend(samples.flat_map(i32::to_le_bytes)),
        SampleFormat::F32 => {
            out.extend(samples.flat_map(|s| (reduce(s, 24) as f32 / FLOAT_SCALE).to_le_bytes()));
        }
    }
}

/// Appends the samples in `bytes` to `out` as X-Live samples, and returns how many float values
/// were outside ±1.0 (clipped) or not a number (silenced). A partial sample at the end of `bytes`
/// is ignored.
pub fn decode(bytes: &[u8], format: SampleFormat, out: &mut Vec<i32>) -> u64 {
    out.reserve(bytes.len() / format.bytes());
    let mut clipped = 0;
    match format {
        SampleFormat::U8 => out.extend(bytes.iter().map(|&b| (i32::from(b) - 128) << 24)),
        SampleFormat::I16 => {
            let (samples, _) = bytes.as_chunks::<2>();
            out.extend(
                samples
                    .iter()
                    .map(|&b| i32::from(i16::from_le_bytes(b)) << 16),
            );
        }
        SampleFormat::I24 => {
            let (samples, _) = bytes.as_chunks::<3>();
            out.extend(
                samples
                    .iter()
                    .map(|&[a, b, c]| i32::from_le_bytes([0, a, b, c])),
            );
        }
        SampleFormat::I32 => {
            let (samples, _) = bytes.as_chunks::<4>();
            out.extend(
                samples
                    .iter()
                    .map(|&b| reduce(i32::from_le_bytes(b), 24) << 8),
            );
        }
        SampleFormat::F32 => {
            let (samples, _) = bytes.as_chunks::<4>();
            out.extend(samples.iter().map(|&b| {
                let value = f32::from_le_bytes(b);
                if !(-1.0..=1.0).contains(&value) {
                    clipped += 1;
                }
                // The cast turns NaN into 0. +1.0 is one step too high for 24 bits.
                let scaled = (value * FLOAT_SCALE).round() as i32;
                scaled.clamp(-0x80_0000, 0x7F_FFFF) << 8
            }));
        }
    }
    clipped
}

/// 2^23: full scale for 24 bits.
const FLOAT_SCALE: f32 = 8_388_608.0;

/// A peak (the highest absolute X-Live sample value) relative to full scale. Negative infinity
/// for digital silence.
pub fn peak_dbfs(peak: u32) -> f64 {
    20.0 * (f64::from(peak) / 2_147_483_648.0).log10()
}

/// The top `bits` bits of `sample` (fewer than 32), rounded and saturated.
fn reduce(sample: i32, bits: u32) -> i32 {
    let shift = 32 - bits;
    // Only rounding up can overflow.
    sample.saturating_add(1 << (shift - 1)) >> shift
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(sample: i32, format: SampleFormat) -> Vec<u8> {
        let mut out = Vec::new();
        encode(&[sample], format, &mut out);
        out
    }

    fn decoded(bytes: &[u8], format: SampleFormat) -> (i32, u64) {
        let mut out = Vec::new();
        let clipped = decode(bytes, format, &mut out);
        assert_eq!(out.len(), 1);
        (out[0], clipped)
    }

    const MAX: i32 = 0x7FFF_FF00;

    #[test]
    fn encodes_silence_and_full_scale() {
        use SampleFormat::*;
        assert_eq!(encoded(0, U8), [128]);
        assert_eq!(encoded(MAX, U8), [255]);
        assert_eq!(encoded(i32::MIN, U8), [0]);
        assert_eq!(encoded(MAX, I16), i16::MAX.to_le_bytes());
        assert_eq!(encoded(i32::MIN, I16), i16::MIN.to_le_bytes());
        assert_eq!(encoded(MAX, I24), [0xFF, 0xFF, 0x7F]);
        assert_eq!(encoded(i32::MIN, I24), [0, 0, 0x80]);
        assert_eq!(encoded(MAX, I32), MAX.to_le_bytes());
        assert_eq!(encoded(i32::MIN, F32), (-1.0f32).to_le_bytes());
    }

    #[test]
    fn reducing_rounds_to_nearest() {
        use SampleFormat::*;
        assert_eq!(encoded(0x0001_7F00, I16), [1, 0]);
        assert_eq!(encoded(0x0001_8000, I16), [2, 0]);
        assert_eq!(encoded(-0x0001_7F00, I16), (-1i16).to_le_bytes());
        assert_eq!(encoded(0x017F_0000, U8), [129]);
        assert_eq!(encoded(0x0180_0000, U8), [130]);
    }

    #[test]
    fn decodes_to_24_bits_in_the_top_bytes() {
        use SampleFormat::*;
        assert_eq!(decoded(&[0], U8), (i32::MIN, 0));
        assert_eq!(decoded(&[0x34, 0x12], I16), (0x1234_0000, 0));
        assert_eq!(decoded(&[0x56, 0x34, 0x92], I24).0 as u32, 0x9234_5600);
        assert_eq!(decoded(&0x1234_567Fi32.to_le_bytes(), I32).0, 0x1234_5600);
        assert_eq!(decoded(&0x1234_5680i32.to_le_bytes(), I32).0, 0x1234_5700);
        assert_eq!(decoded(&i32::MAX.to_le_bytes(), I32).0, MAX);
    }

    #[test]
    fn decodes_floats_and_counts_clipping() {
        let float = |v: f32| decoded(&v.to_le_bytes(), SampleFormat::F32);
        assert_eq!(float(0.5), (0x4000_0000, 0));
        assert_eq!(float(-1.0), (i32::MIN, 0));
        assert_eq!(float(1.0), (MAX, 0));
        assert_eq!(float(1.5), (MAX, 1));
        assert_eq!(float(f32::NEG_INFINITY), (i32::MIN, 1));
        assert_eq!(float(f32::NAN), (0, 1));
    }

    #[test]
    fn formats_of_24_bits_or_more_round_trip() {
        let samples = [0, 0x100, -0x100, 0x1234_5600, -0x1234_5600, MAX, i32::MIN];
        for format in [SampleFormat::I24, SampleFormat::I32, SampleFormat::F32] {
            let (mut bytes, mut back) = (Vec::new(), Vec::new());
            encode(&samples, format, &mut bytes);
            assert_eq!(decode(&bytes, format, &mut back), 0);
            assert_eq!(back, samples, "{format:?}");
        }
    }

    #[test]
    fn dither_is_small_triangular_noise() {
        let mut dither = Dither::new(7);
        // Halfway between two 16-bit steps: without dither always rounded up.
        let samples = vec![0x0001_8000; 100_000];
        let mut bytes = Vec::new();
        encode_dithered(&samples, SampleFormat::I16, &mut dither, &mut bytes);
        let values: Vec<i16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b))
            .collect();
        assert!(
            values.iter().all(|v| (0..=3).contains(v)),
            "at most 1.5 steps away"
        );
        // The average stays where the signal is: 1.5 steps.
        let mean = values.iter().map(|&v| f64::from(v)).sum::<f64>() / values.len() as f64;
        assert!((mean - 1.5).abs() < 0.02, "{mean}");
        assert!(values.contains(&1) && values.contains(&2));

        // Full scale saturates instead of wrapping.
        bytes.clear();
        encode_dithered(&[MAX; 1000], SampleFormat::U8, &mut dither, &mut bytes);
        assert!(bytes.iter().all(|&b| b >= 254));

        // 24 bits and more are lossless, so they get none.
        let (mut plain, mut dithered) = (Vec::new(), Vec::new());
        encode(&samples, SampleFormat::I24, &mut plain);
        encode_dithered(&samples, SampleFormat::I24, &mut dither, &mut dithered);
        assert_eq!(plain, dithered);
    }

    #[test]
    fn the_same_seed_gives_the_same_noise() {
        let encoded = |seed| {
            let mut bytes = Vec::new();
            encode_dithered(
                &[0; 64],
                SampleFormat::I16,
                &mut Dither::new(seed),
                &mut bytes,
            );
            bytes
        };
        assert_eq!(encoded(1), encoded(1));
        assert_ne!(encoded(1), encoded(2));
    }

    #[test]
    fn peaks_in_dbfs() {
        assert_eq!(peak_dbfs(0), f64::NEG_INFINITY);
        assert!((peak_dbfs(1 << 30) - -6.0206).abs() < 1e-3);
    }

    #[test]
    fn a_partial_sample_is_ignored() {
        let mut out = Vec::new();
        decode(&[0, 0, 1, 9, 9], SampleFormat::I24, &mut out);
        assert_eq!(out, [0x0100_0000]);
    }
}
