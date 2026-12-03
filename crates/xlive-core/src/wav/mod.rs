//! WAV and RF64 files, and the header of X-Live take files.

mod reader;
mod take;
mod writer;

pub use reader::{ReadError, WavInfo};
pub use take::{BLOCK_BYTES, InvalidTake, MAX_TAKE_BYTES, TAKE_HEADER_BYTES, TakeHeader};
pub use writer::{WavWriter, WriteError};

use crate::sample::SampleFormat;

const FORMAT_PCM: u16 = 1;
const FORMAT_FLOAT: u16 = 3;
const FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// In RF64, a 32-bit size with this value means the real size is in the `ds64` chunk.
const SIZE_IN_DS64: u32 = u32::MAX;

/// What the samples of a WAV file look like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavSpec {
    pub channels: u16,
    pub sample_rate: u32,
    pub format: SampleFormat,
}

impl WavSpec {
    /// Bytes per frame (one sample for every channel).
    pub fn frame_bytes(&self) -> usize {
        usize::from(self.channels) * self.format.bytes()
    }
}
