//! The 32 KB header of an X-Live take file (`docs/01-plan.md`, section 2.2).

use super::WavSpec;
use super::writer::pcm_format;
use crate::sample::SampleFormat;

/// Size of everything before the audio.
pub const TAKE_HEADER_BYTES: usize = 32 * 1024;
/// The audio in a take is a multiple of this.
pub const BLOCK_BYTES: u32 = 32 * 1024;
/// The most audio a take may hold.
pub const MAX_TAKE_BYTES: u32 = 0xFFFF_0000;

/// Where the JUNK area's content starts and ends.
const JUNK_START: usize = 44;
const JUNK_END: usize = TAKE_HEADER_BYTES - 8;
/// The extra `data` header inside the JUNK area.
const INNER_DATA: usize = 504;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} does not fit the X-Live take format")]
pub struct InvalidTake(TakeHeader);

/// The values that differ between take headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TakeHeader {
    /// 8, 16 or 32.
    pub channels: u16,
    /// 44100 or 48000.
    pub sample_rate: u32,
    /// Size of the audio: a multiple of [`BLOCK_BYTES`], at most [`MAX_TAKE_BYTES`].
    pub data_bytes: u32,
}

impl TakeHeader {
    /// The header's [`TAKE_HEADER_BYTES`] bytes, with the JUNK area filled with spaces like the C
    /// tool does.
    pub fn encode(&self) -> Result<Vec<u8>, InvalidTake> {
        if !matches!(self.channels, 8 | 16 | 32)
            || !matches!(self.sample_rate, 44100 | 48000)
            || self.data_bytes == 0
            || self.data_bytes > MAX_TAKE_BYTES
            || !self.data_bytes.is_multiple_of(BLOCK_BYTES)
        {
            return Err(InvalidTake(*self));
        }
        let mut data_header = *b"data\0\0\0\0";
        data_header[4..].copy_from_slice(&self.data_bytes.to_le_bytes());

        let mut h = Vec::with_capacity(TAKE_HEADER_BYTES);
        h.extend(b"RIFF");
        h.extend((self.data_bytes + TAKE_HEADER_BYTES as u32 - 8).to_le_bytes());
        h.extend(b"WAVEfmt ");
        h.extend(pcm_format(&WavSpec {
            channels: self.channels,
            sample_rate: self.sample_rate,
            format: SampleFormat::I32,
        }));
        h.extend(b"JUNK");
        h.extend(((JUNK_END - JUNK_START) as u32).to_le_bytes());
        h.resize(JUNK_END, b' ');
        h[INNER_DATA..INNER_DATA + 8].copy_from_slice(&data_header);
        h.extend(data_header);
        Ok(h)
    }

    /// Whether `bytes`, the start of a take file, is this header. The filler in the JUNK area may
    /// differ.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        let Ok(expected) = self.encode() else {
            return false;
        };
        bytes.len() >= TAKE_HEADER_BYTES
            && [
                0..JUNK_START,
                INNER_DATA..INNER_DATA + 8,
                JUNK_END..TAKE_HEADER_BYTES,
            ]
            .into_iter()
            .all(|range| bytes[range.clone()] == expected[range])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: TakeHeader = TakeHeader {
        channels: 16,
        sample_rate: 48000,
        data_bytes: 0x081B_8000,
    };

    #[test]
    fn encodes_the_documented_layout() {
        let h = HEADER.encode().unwrap();
        assert_eq!(h.len(), TAKE_HEADER_BYTES);
        // The first 44 bytes of the console recording 5D094B71.
        let start = b"RIFF\xF8\xFF\x1B\x08WAVEfmt \x10\0\0\0\x01\0\x10\0\x80\xBB\0\0\
            \0\xE0\x2E\0\x40\0\x20\0JUNK\xCC\x7F\0\0";
        assert_eq!(&h[..44], start);
        let data = b"data\0\x80\x1B\x08";
        assert_eq!(&h[504..512], data);
        assert_eq!(&h[32760..], data);
        assert!(h[44..504].iter().chain(&h[512..32760]).all(|&b| b == b' '));
    }

    #[test]
    fn matches_ignores_only_the_filler() {
        let mut h = HEADER.encode().unwrap();
        h[600] = 0;
        assert!(HEADER.matches(&h));
        for at in [5, 43, 504, 511, 32760, 32767] {
            let mut damaged = h.clone();
            damaged[at] ^= 1;
            assert!(!HEADER.matches(&damaged), "byte {at}");
        }
        assert!(!HEADER.matches(&h[..100]));
    }

    #[test]
    fn refuses_values_outside_the_format() {
        let encode = |channels, sample_rate, data_bytes| {
            TakeHeader {
                channels,
                sample_rate,
                data_bytes,
            }
            .encode()
        };
        assert!(encode(32, 44100, MAX_TAKE_BYTES).is_ok());
        assert!(encode(2, 48000, BLOCK_BYTES).is_err());
        assert!(encode(8, 96000, BLOCK_BYTES).is_err());
        assert!(encode(8, 48000, 0).is_err());
        assert!(encode(8, 48000, 1000).is_err());
        assert!(encode(8, 48000, MAX_TAKE_BYTES + BLOCK_BYTES).is_err());
    }
}
