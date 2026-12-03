//! Finds the format, audio and cue points in a WAV or RF64 file.

use std::io::{self, Read, Seek, SeekFrom};

use super::{FORMAT_EXTENSIBLE, FORMAT_FLOAT, FORMAT_PCM, SIZE_IN_DS64, WavSpec};
use crate::sample::SampleFormat;

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("not a WAV file")]
    NotWav,
    #[error("the file has no {0:?} chunk")]
    MissingChunk(&'static str),
    #[error("the {0:?} chunk is damaged")]
    BadChunk(&'static str),
    #[error("the {chunk:?} chunk needs {needed} bytes but the file has only {available} left")]
    Truncated {
        chunk: String,
        needed: u64,
        available: u64,
    },
    #[error("unsupported sample format (type {tag}, {bits} bits)")]
    UnsupportedFormat { tag: u16, bits: u16 },
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The layout of a WAV file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavInfo {
    pub spec: WavSpec,
    /// Where the audio starts in the file.
    pub data_offset: u64,
    /// Size of the audio: always a whole number of frames.
    pub data_bytes: u64,
    /// Cue points, as frame positions in file order.
    pub cues: Vec<u32>,
}

impl WavInfo {
    /// Reads the chunk headers, skipping unknown chunks by their size.
    ///
    /// The RIFF size is not checked, because many programs get it wrong. Chunk sizes are checked
    /// against the file. A truncated chunk after the audio is ignored.
    pub fn read<R: Read + Seek>(reader: &mut R) -> Result<Self, ReadError> {
        let file_len = reader.seek(SeekFrom::End(0))?;
        reader.seek(SeekFrom::Start(0))?;
        if file_len < 12 {
            return Err(ReadError::NotWav);
        }
        let riff: [u8; 12] = read_array(reader)?;
        let rf64 = match &riff[..4] {
            b"RIFF" => false,
            b"RF64" => true,
            _ => return Err(ReadError::NotWav),
        };
        if &riff[8..] != b"WAVE" {
            return Err(ReadError::NotWav);
        }

        let mut ds64_data_bytes = None;
        let mut spec = None;
        let mut data = None;
        let mut cues = Vec::new();
        let mut pos = 12;
        while file_len.saturating_sub(pos) >= 8 {
            reader.seek(SeekFrom::Start(pos))?;
            let header: [u8; 8] = read_array(reader)?;
            let (id, size32) = (&header[..4], u32_at(&header, 4));
            let start = pos + 8;
            let available = file_len - start;
            let size = match ds64_data_bytes {
                Some(size) if id == b"data" && size32 == SIZE_IN_DS64 => size,
                _ => u64::from(size32),
            };
            if size > available {
                if data.is_some() {
                    break;
                }
                return Err(ReadError::Truncated {
                    chunk: String::from_utf8_lossy(id).into_owned(),
                    needed: size,
                    available,
                });
            }
            match id {
                b"ds64" if rf64 => {
                    if size < 28 {
                        return Err(ReadError::BadChunk("ds64"));
                    }
                    let body: [u8; 16] = read_array(reader)?;
                    let (low, high) = (u32_at(&body, 8), u32_at(&body, 12));
                    ds64_data_bytes = Some(u64::from(low) | u64::from(high) << 32);
                }
                b"fmt " if spec.is_none() => spec = Some(read_format(reader, size)?),
                b"data" if data.is_none() => data = Some((start, size)),
                b"cue " if cues.is_empty() => cues = read_cues(reader, size)?,
                _ => {}
            }
            // `size` fits in the file, so this can't overflow.
            pos = start + size + size % 2;
        }

        let spec = spec.ok_or(ReadError::MissingChunk("fmt "))?;
        let (data_offset, data_bytes) = data.ok_or(ReadError::MissingChunk("data"))?;
        if !data_bytes.is_multiple_of(spec.frame_bytes() as u64) {
            return Err(ReadError::BadChunk("data"));
        }
        Ok(Self {
            spec,
            data_offset,
            data_bytes,
            cues,
        })
    }

    pub fn frames(&self) -> u64 {
        self.data_bytes / self.spec.frame_bytes() as u64
    }
}

fn read_format(reader: &mut impl Read, size: u64) -> Result<WavSpec, ReadError> {
    if size < 16 {
        return Err(ReadError::BadChunk("fmt "));
    }
    let body: [u8; 16] = read_array(reader)?;
    let mut tag = u16_at(&body, 0);
    let channels = u16_at(&body, 2);
    let sample_rate = u32_at(&body, 4);
    let block_align = u16_at(&body, 12);
    let bits = u16_at(&body, 14);
    if tag == FORMAT_EXTENSIBLE {
        if size < 40 {
            return Err(ReadError::BadChunk("fmt "));
        }
        // The real format is the start of a GUID, after 8 bytes about size, bits and speakers.
        let extension: [u8; 24] = read_array(reader)?;
        tag = u16_at(&extension, 8);
    }
    let format = match (tag, bits) {
        (FORMAT_PCM, 8) => SampleFormat::U8,
        (FORMAT_PCM, 16) => SampleFormat::I16,
        (FORMAT_PCM, 24) => SampleFormat::I24,
        (FORMAT_PCM, 32) => SampleFormat::I32,
        (FORMAT_FLOAT, 32) => SampleFormat::F32,
        _ => return Err(ReadError::UnsupportedFormat { tag, bits }),
    };
    let spec = WavSpec {
        channels,
        sample_rate,
        format,
    };
    if channels == 0 || sample_rate == 0 || usize::from(block_align) != spec.frame_bytes() {
        return Err(ReadError::BadChunk("fmt "));
    }
    Ok(spec)
}

fn read_cues(reader: &mut impl Read, size: u64) -> io::Result<Vec<u32>> {
    if size < 4 {
        return Ok(Vec::new());
    }
    let count: [u8; 4] = read_array(reader)?;
    let count = u64::from(u32_at(&count, 0)).min((size - 4) / 24);
    (0..count)
        .map(|_| read_array::<24>(reader).map(|cue| u32_at(&cue, 20)))
        .collect()
}

fn read_array<const N: usize>(reader: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from(u16_at(bytes, at)) | u32::from(u16_at(bytes, at + 2)) << 16
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::slice;

    use super::*;

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    fn fmt(tag: u16, channels: u16, bits: u16) -> Vec<u8> {
        let align = channels * bits / 8;
        let mut body = Vec::new();
        body.extend(tag.to_le_bytes());
        body.extend(channels.to_le_bytes());
        body.extend(48000u32.to_le_bytes());
        body.extend((48000 * u32::from(align)).to_le_bytes());
        body.extend(align.to_le_bytes());
        body.extend(bits.to_le_bytes());
        body
    }

    fn wav(id: &[u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend([0; 4]);
        out.extend(b"WAVE");
        out.extend(chunks.concat());
        out
    }

    fn read(bytes: Vec<u8>) -> Result<WavInfo, ReadError> {
        WavInfo::read(&mut Cursor::new(bytes))
    }

    #[test]
    fn skips_unknown_and_odd_sized_chunks() {
        // The unknown chunk contains a decoy, as X-Live takes do.
        let info = read(wav(
            b"RIFF",
            &[
                chunk(b"fmt ", &fmt(1, 2, 24)),
                chunk(b"JUNK", b"xxdata\x04\0\0\0abc"),
                chunk(b"data", &[7; 12]),
            ],
        ))
        .unwrap();
        assert_eq!(info.spec.channels, 2);
        assert_eq!(info.spec.format, SampleFormat::I24);
        // 12 + (8 + 16) + (8 + 13 + 1 pad) + 8
        assert_eq!((info.data_offset, info.data_bytes), (66, 12));
        assert_eq!(info.frames(), 2);
    }

    #[test]
    fn reads_extensible_and_float_formats() {
        let mut extensible = fmt(FORMAT_EXTENSIBLE, 1, 32);
        extensible.extend([22, 0, 32, 0, 4, 0, 0, 0, 3, 0]);
        extensible.extend([0; 14]);
        for body in [extensible, fmt(FORMAT_FLOAT, 1, 32)] {
            let chunks = [chunk(b"fmt ", &body), chunk(b"data", &[0; 8])];
            let info = read(wav(b"RIFF", &chunks)).unwrap();
            assert_eq!(info.spec.format, SampleFormat::F32);
        }
    }

    #[test]
    fn refuses_files_that_are_not_usable_wavs() {
        let format = chunk(b"fmt ", &fmt(1, 1, 16));
        let data = chunk(b"data", &[0; 4]);
        assert!(matches!(read(vec![]), Err(ReadError::NotWav)));
        assert!(matches!(read(vec![b'x'; 100]), Err(ReadError::NotWav)));
        assert!(matches!(
            read(wav(b"RIFF", slice::from_ref(&format))),
            Err(ReadError::MissingChunk("data"))
        ));
        assert!(matches!(
            read(wav(b"RIFF", slice::from_ref(&data))),
            Err(ReadError::MissingChunk("fmt "))
        ));
        assert!(matches!(
            read(wav(b"RIFF", &[chunk(b"fmt ", &fmt(85, 1, 16)), data])),
            Err(ReadError::UnsupportedFormat { tag: 85, bits: 16 })
        ));
        // Half a frame.
        assert!(matches!(
            read(wav(b"RIFF", &[format, chunk(b"data", &[0; 3])])),
            Err(ReadError::BadChunk("data"))
        ));
        // No channels.
        assert!(matches!(
            read(wav(b"RIFF", &[chunk(b"fmt ", &fmt(1, 0, 16))])),
            Err(ReadError::BadChunk("fmt "))
        ));
    }

    #[test]
    fn refuses_audio_that_runs_past_the_end() {
        let chunks = [chunk(b"fmt ", &fmt(1, 1, 16)), chunk(b"data", &[0; 100])];
        let mut bytes = wav(b"RIFF", &chunks);
        bytes.truncate(bytes.len() - 10);
        assert!(matches!(
            read(bytes),
            Err(ReadError::Truncated {
                needed: 100,
                available: 90,
                ..
            })
        ));
    }

    #[test]
    fn a_truncated_chunk_after_the_audio_is_ignored() {
        let mut bytes = wav(
            b"RIFF",
            &[
                chunk(b"fmt ", &fmt(1, 1, 16)),
                chunk(b"data", &[0; 4]),
                chunk(b"LIST", &[0; 20]),
            ],
        );
        bytes.truncate(bytes.len() - 5);
        assert_eq!(read(bytes).unwrap().data_bytes, 4);
    }

    #[test]
    fn refuses_an_absurd_ds64_size() {
        let mut data = b"data".to_vec();
        data.extend([0xFF; 4]);
        data.extend([0; 4]);
        let chunks = [
            chunk(b"ds64", &[0xFF; 28]),
            chunk(b"fmt ", &fmt(1, 1, 16)),
            data,
        ];
        assert!(matches!(
            read(wav(b"RF64", &chunks)),
            Err(ReadError::Truncated {
                needed: u64::MAX,
                ..
            })
        ));
    }
}
