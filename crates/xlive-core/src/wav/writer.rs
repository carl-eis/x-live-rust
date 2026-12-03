//! Writes WAV files that become RF64 if they grow past 4 GB.

use std::io::{self, Seek, SeekFrom, Write};

use super::{FORMAT_PCM, SIZE_IN_DS64, WavSpec};
use crate::sample::SampleFormat;

/// Size of a `ds64` chunk's content without a table.
const DS64_BYTES: u32 = 28;
/// `RIFF` header, the space reserved for `ds64`, `fmt `, and the `data` header.
const HEADER_BYTES: u64 = 12 + (8 + DS64_BYTES as u64) + (8 + 16) + 8;

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("writing {0:?} WAV files with {1} channels is not supported")]
    UnsupportedSpec(SampleFormat, u16),
    #[error("the audio ends in the middle of a frame")]
    PartialFrame,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Writes one integer PCM file. The file is only valid after [`finish`](Self::finish).
#[derive(Debug)]
pub struct WavWriter<W: Write + Seek> {
    inner: W,
    spec: WavSpec,
    data_bytes: u64,
    max_riff_size: u64,
}

impl<W: Write + Seek> WavWriter<W> {
    /// Writes a provisional header to `inner`, which must be empty. Wrap files in a `BufWriter`.
    pub fn new(inner: W, spec: WavSpec) -> Result<Self, WriteError> {
        // Float would need an extended `fmt ` chunk, and nothing writes it.
        if spec.format == SampleFormat::F32
            || spec.channels == 0
            || spec.frame_bytes() > usize::from(u16::MAX)
        {
            return Err(WriteError::UnsupportedSpec(spec.format, spec.channels));
        }
        let mut writer = Self {
            inner,
            spec,
            data_bytes: 0,
            // `u32::MAX` itself marks a size stored in `ds64`.
            max_riff_size: u64::from(u32::MAX) - 1,
        };
        writer.write_header(0)?;
        Ok(writer)
    }

    /// Lowers the RIFF size above which the file becomes RF64, so tests don't need 4 GB files.
    #[must_use]
    pub fn with_max_riff_size(mut self, size: u32) -> Self {
        self.max_riff_size = self.max_riff_size.min(u64::from(size));
        self
    }

    /// Appends audio that is already in the file's sample format (see [`crate::sample::encode`]).
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        self.inner.write_all(bytes)?;
        self.data_bytes += bytes.len() as u64;
        Ok(())
    }

    /// Adds cue points at the given frames, writes the final sizes, and flushes.
    pub fn finish(mut self, cues: &[u32]) -> Result<W, WriteError> {
        if !self
            .data_bytes
            .is_multiple_of(self.spec.frame_bytes() as u64)
        {
            return Err(WriteError::PartialFrame);
        }
        let mut tail = Vec::new();
        if !self.data_bytes.is_multiple_of(2) {
            tail.push(0);
        }
        if !cues.is_empty() {
            tail.extend(cue_chunk(cues));
        }
        self.inner.write_all(&tail)?;
        self.inner.seek(SeekFrom::Start(0))?;
        self.write_header(HEADER_BYTES - 8 + self.data_bytes + tail.len() as u64)?;
        self.inner.flush()?;
        Ok(self.inner)
    }

    fn write_header(&mut self, riff_size: u64) -> io::Result<()> {
        let rf64 = riff_size > self.max_riff_size;
        // Without RF64 both sizes are below 4 GB.
        let size32 = |size: u64| if rf64 { SIZE_IN_DS64 } else { size as u32 };

        let mut h = Vec::with_capacity(HEADER_BYTES as usize);
        h.extend(if rf64 { b"RF64" } else { b"RIFF" });
        h.extend(size32(riff_size).to_le_bytes());
        h.extend(b"WAVE");

        h.extend(if rf64 { b"ds64" } else { b"JUNK" });
        h.extend(DS64_BYTES.to_le_bytes());
        if rf64 {
            let frames = self.data_bytes / self.spec.frame_bytes() as u64;
            h.extend(riff_size.to_le_bytes());
            h.extend(self.data_bytes.to_le_bytes());
            h.extend(frames.to_le_bytes());
            h.extend(0u32.to_le_bytes()); // No table.
        } else {
            h.extend([0; DS64_BYTES as usize]);
        }

        h.extend(b"fmt ");
        h.extend(pcm_format(&self.spec));
        h.extend(b"data");
        h.extend(size32(self.data_bytes).to_le_bytes());
        debug_assert_eq!(h.len() as u64, HEADER_BYTES);
        self.inner.write_all(&h)
    }
}

/// The size and content of a PCM `fmt ` chunk.
pub(super) fn pcm_format(spec: &WavSpec) -> Vec<u8> {
    let frame_bytes = spec.frame_bytes() as u32;
    let mut out = Vec::with_capacity(20);
    out.extend(16u32.to_le_bytes());
    out.extend(FORMAT_PCM.to_le_bytes());
    out.extend(spec.channels.to_le_bytes());
    out.extend(spec.sample_rate.to_le_bytes());
    out.extend(spec.sample_rate.saturating_mul(frame_bytes).to_le_bytes());
    out.extend((frame_bytes as u16).to_le_bytes());
    out.extend(spec.format.bits().to_le_bytes());
    out
}

fn cue_chunk(cues: &[u32]) -> Vec<u8> {
    let count = cues.len() as u32;
    let mut out = b"cue ".to_vec();
    out.extend((4 + 24 * count).to_le_bytes());
    out.extend(count.to_le_bytes());
    for (id, frame) in (1u32..).zip(cues) {
        out.extend(id.to_le_bytes());
        out.extend(frame.to_le_bytes()); // Position in the play order.
        out.extend(b"data");
        out.extend([0; 8]); // Chunk and block start: only used with playlists and compression.
        out.extend(frame.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::super::WavInfo;
    use super::*;

    fn spec(channels: u16, format: SampleFormat) -> WavSpec {
        WavSpec {
            channels,
            sample_rate: 48000,
            format,
        }
    }

    fn write(spec: WavSpec, audio: &[u8], cues: &[u32], max_riff_size: u32) -> Vec<u8> {
        let mut writer = WavWriter::new(Cursor::new(Vec::new()), spec)
            .unwrap()
            .with_max_riff_size(max_riff_size);
        for part in audio.chunks(7) {
            writer.write(part).unwrap();
        }
        writer.finish(cues).unwrap().into_inner()
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn writes_plain_wav_with_cues() {
        let spec = spec(1, SampleFormat::I24);
        // An odd number of bytes, so the cue chunk follows a pad byte.
        let audio: Vec<u8> = (0..9).collect();
        let bytes = write(spec, &audio, &[0, 2], u32::MAX);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u32_at(&bytes, 4) as usize, bytes.len() - 8);
        assert_eq!(&bytes[12..16], b"JUNK");
        assert_eq!(bytes[HEADER_BYTES as usize..][..9], audio);

        let info = WavInfo::read(&mut Cursor::new(&bytes)).unwrap();
        assert_eq!(info.spec, spec);
        assert_eq!(info.cues, [0, 2]);
        assert_eq!((info.data_offset, info.data_bytes), (HEADER_BYTES, 9));
    }

    #[test]
    fn becomes_rf64_just_above_the_limit() {
        let spec = spec(2, SampleFormat::I16);
        let audio = [5; 400];
        let riff_size = HEADER_BYTES as u32 - 8 + 400;
        assert_eq!(&write(spec, &audio, &[], riff_size)[..4], b"RIFF");

        let bytes = write(spec, &audio, &[], riff_size - 1);
        assert_eq!(&bytes[..4], b"RF64");
        assert_eq!(u32_at(&bytes, 4), u32::MAX);
        assert_eq!(&bytes[12..16], b"ds64");
        assert_eq!(u32_at(&bytes, 16), 28);
        assert_eq!(u32_at(&bytes, 20) as usize, bytes.len() - 8);
        assert_eq!(u32_at(&bytes, 28), 400);
        assert_eq!(u32_at(&bytes, 36), 100);
        assert_eq!(u32_at(&bytes, HEADER_BYTES as usize - 4), u32::MAX);
    }

    #[test]
    fn rf64_files_read_back() {
        let spec = spec(2, SampleFormat::I16);
        let bytes = write(spec, &[5; 400], &[42], 100);
        let info = WavInfo::read(&mut Cursor::new(&bytes)).unwrap();
        assert_eq!(info.spec, spec);
        assert_eq!((info.data_bytes, info.frames()), (400, 100));
        assert_eq!(info.cues, [42]);
    }

    #[test]
    fn refuses_float_and_partial_frames() {
        let new = |spec| WavWriter::new(Cursor::new(Vec::new()), spec);
        assert!(matches!(
            new(spec(1, SampleFormat::F32)),
            Err(WriteError::UnsupportedSpec(..))
        ));
        let mut writer = new(spec(2, SampleFormat::I16)).unwrap();
        writer.write(&[0; 6]).unwrap();
        assert!(matches!(writer.finish(&[]), Err(WriteError::PartialFrame)));
    }
}
