//! The shape of a merged session: its channels, length and takes (`docs/01-plan.md`, section 2.5).

use super::input::InputFile;
use crate::session::MAX_TAKES;
use crate::split::MAX_CHANNELS;
use crate::wav::{BLOCK_BYTES, MAX_TAKE_BYTES};

/// Why a set of files can't become a session.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("add at least one file")]
    NoInputs,
    #[error("the files have {0} channels together, but a session can have at most 32")]
    TooManyChannels(usize),
    #[error(
        "{file} is at {rate} Hz, but the first file is at {first} Hz. All files must have the \
         same sample rate; this app doesn't resample"
    )]
    MixedRates { file: String, rate: u32, first: u32 },
    #[error("the files are longer than an X-Live session can be")]
    TooLong,
}

/// How the files fill a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePlan {
    pub sample_rate: u32,
    /// 8, 16 or 32.
    pub channels: u16,
    /// Channels the files fill. The rest are silent.
    pub used_channels: usize,
    /// The first channel (from 0) of each file.
    pub first_channels: Vec<usize>,
    /// The longest file, in frames.
    pub input_frames: u64,
    /// The session's length: the longest file, padded to a whole number of 32 KB blocks.
    pub frames: u32,
    /// Audio bytes in each take.
    pub takes: Vec<u32>,
}

impl MergePlan {
    /// Channels follow the order of `inputs`; a stereo file fills two. `max_take_bytes` is
    /// [`MAX_TAKE_BYTES`] except in tests, and is rounded down to whole blocks.
    pub fn new(inputs: &[InputFile], max_take_bytes: u32) -> Result<Self, PlanError> {
        let first = inputs.first().ok_or(PlanError::NoInputs)?;
        let sample_rate = first.info.spec.sample_rate;
        if let Some(other) = inputs
            .iter()
            .find(|i| i.info.spec.sample_rate != sample_rate)
        {
            return Err(PlanError::MixedRates {
                file: other.name(),
                rate: other.info.spec.sample_rate,
                first: sample_rate,
            });
        }

        let mut first_channels = Vec::with_capacity(inputs.len());
        let mut used_channels = 0;
        for input in inputs {
            first_channels.push(used_channels);
            used_channels += input.channels();
        }
        let channels: u16 = match used_channels {
            0..=8 => 8,
            9..=16 => 16,
            17..=MAX_CHANNELS => 32,
            _ => return Err(PlanError::TooManyChannels(used_channels)),
        };

        // A block holds a whole number of frames for 8, 16 and 32 channels.
        let frame_bytes = u64::from(channels) * 4;
        let block_frames = u64::from(BLOCK_BYTES) / frame_bytes;
        let input_frames = inputs.iter().map(InputFile::frames).max().unwrap_or(0);
        let frames = input_frames.next_multiple_of(block_frames);
        let frames = u32::try_from(frames).map_err(|_| PlanError::TooLong)?;

        let max_take_bytes =
            (max_take_bytes.min(MAX_TAKE_BYTES) / BLOCK_BYTES).max(1) * BLOCK_BYTES;
        let mut left = u64::from(frames) * frame_bytes;
        let mut takes = Vec::new();
        while left > 0 {
            let take = left.min(u64::from(max_take_bytes));
            takes.push(take as u32);
            left -= take;
            if takes.len() > MAX_TAKES {
                return Err(PlanError::TooLong);
            }
        }
        Ok(Self {
            sample_rate,
            channels,
            used_channels,
            first_channels,
            input_frames,
            frames,
            takes,
        })
    }

    /// Bytes per frame in the takes.
    pub fn frame_bytes(&self) -> usize {
        usize::from(self.channels) * 4
    }

    /// All audio bytes, in all takes.
    pub fn audio_bytes(&self) -> u64 {
        self.takes.iter().map(|&t| u64::from(t)).sum()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::sample::SampleFormat;
    use crate::wav::{WavInfo, WavSpec};

    fn input(channels: u16, sample_rate: u32, frames: u64) -> InputFile {
        let spec = WavSpec {
            channels,
            sample_rate,
            format: SampleFormat::I24,
        };
        InputFile {
            path: PathBuf::from(format!("{channels}ch-{frames}.wav")),
            info: WavInfo {
                spec,
                data_offset: 44,
                data_bytes: frames * spec.frame_bytes() as u64,
                cues: Vec::new(),
            },
        }
    }

    fn plan(inputs: &[InputFile]) -> Result<MergePlan, PlanError> {
        MergePlan::new(inputs, MAX_TAKE_BYTES)
    }

    #[test]
    fn channels_fill_up_to_the_next_session_size() {
        let mono = input(1, 48000, 1000);
        let stereo = input(2, 48000, 1000);
        let p = plan(&[mono.clone(), stereo.clone(), mono.clone()]).unwrap();
        assert_eq!((p.channels, p.used_channels), (8, 4));
        assert_eq!(p.first_channels, [0, 1, 3]);

        let sizes = [(8, 8), (9, 16), (16, 16), (17, 32), (32, 32)];
        for (used, channels) in sizes {
            let p = plan(&vec![mono.clone(); used]).unwrap();
            assert_eq!((p.channels, p.used_channels), (channels, used));
        }
        // 16 stereo files fill 32 channels; one more mono file is too many.
        let mut full = vec![stereo; 16];
        assert_eq!(plan(&full).unwrap().channels, 32);
        full.push(mono);
        assert_eq!(plan(&full), Err(PlanError::TooManyChannels(33)));
        assert_eq!(plan(&[]), Err(PlanError::NoInputs));
    }

    #[test]
    fn mixed_sample_rates_are_refused() {
        let error = plan(&[input(1, 48000, 10), input(1, 44100, 10)]).unwrap_err();
        assert!(matches!(
            error,
            PlanError::MixedRates {
                rate: 44100,
                first: 48000,
                ..
            }
        ));
        assert_eq!(plan(&[input(1, 44100, 10)]).unwrap().sample_rate, 44100);
    }

    #[test]
    fn the_length_is_padded_to_whole_blocks() {
        // 1024 frames of 8 channels make one 32 KB block.
        let p = plan(&[input(1, 48000, 1000), input(1, 48000, 1025)]).unwrap();
        assert_eq!((p.input_frames, p.frames), (1025, 2048));
        assert_eq!(p.takes, [65536]);
        // 512 frames of 16 channels make a block.
        let p = plan(&vec![input(1, 48000, 512); 9]).unwrap();
        assert_eq!((p.frames, p.takes.as_slice()), (512, [32768].as_slice()));
    }

    #[test]
    fn long_sessions_are_divided_into_takes() {
        let one = input(2, 48000, 1024 * 10 + 1);
        let p = MergePlan::new(slice(&one), 4 * BLOCK_BYTES).unwrap();
        assert_eq!(p.frames, 1024 * 11);
        let block = BLOCK_BYTES;
        assert_eq!(p.takes, [4 * block, 4 * block, 3 * block]);
        assert_eq!(p.audio_bytes(), u64::from(p.frames) * 32);
        // Odd limits are rounded down to whole blocks.
        let p = MergePlan::new(slice(&one), 4 * BLOCK_BYTES + 100).unwrap();
        assert_eq!(p.takes.len(), 3);

        // The real limit: 0xFFFF0000 bytes are 134215680 frames of 8 channels.
        let p = plan(&[input(1, 48000, 134_215_681)]).unwrap();
        assert_eq!(p.takes, [MAX_TAKE_BYTES, BLOCK_BYTES]);

        let too_many_takes = input(1, 48000, 1024 * 257);
        assert_eq!(
            MergePlan::new(slice(&too_many_takes), BLOCK_BYTES),
            Err(PlanError::TooLong)
        );
        let exactly_256 = input(1, 48000, 1024 * 256);
        assert_eq!(
            MergePlan::new(slice(&exactly_256), BLOCK_BYTES)
                .unwrap()
                .takes
                .len(),
            256
        );
        // More frames than SE_LOG.BIN can count.
        assert_eq!(plan(&[input(1, 48000, 1 << 32)]), Err(PlanError::TooLong));
    }

    fn slice(input: &InputFile) -> &[InputFile] {
        std::slice::from_ref(input)
    }
}
