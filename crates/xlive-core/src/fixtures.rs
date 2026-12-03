//! Generates small X-Live sessions for tests.

use std::fs;
use std::path::{Path, PathBuf};

use crate::session::{SE_LOG_NAME, SeLog, SessionId, SessionName, take_file_name};
use crate::wav::{BLOCK_BYTES, TakeHeader};

/// A session to generate. The default is 8 channels and one 32 KB take, without markers or name.
#[derive(Debug, Clone)]
pub(crate) struct SessionFixture {
    pub(crate) id: SessionId,
    pub(crate) channels: u16,
    pub(crate) sample_rate: u32,
    /// Size of each take, in blocks of 32 KB.
    pub(crate) take_blocks: Vec<u32>,
    /// Frame positions.
    pub(crate) markers: Vec<u32>,
    pub(crate) name: &'static str,
}

impl Default for SessionFixture {
    fn default() -> Self {
        Self {
            id: SessionId(0x5D09_4B71),
            channels: 8,
            sample_rate: 48000,
            take_blocks: vec![1],
            markers: Vec::new(),
            name: "",
        }
    }
}

impl SessionFixture {
    /// The sample at `frame` (counted across takes) of `channel` (from 0). Different for every
    /// channel and frame of a session up to 131072 frames long, and never silent.
    pub(crate) fn sample(channel: u16, frame: u32) -> i32 {
        let value = ((u32::from(channel) + 1) << 17) | (frame & 0x1_FFFF);
        let value = (value << 8) as i32;
        if frame.is_multiple_of(2) {
            value
        } else {
            -value
        }
    }

    pub(crate) fn log(&self) -> SeLog {
        let takes: Vec<u32> = self
            .take_blocks
            .iter()
            .map(|blocks| blocks * BLOCK_BYTES / 4)
            .collect();
        SeLog {
            id: self.id,
            channels: self.channels,
            sample_rate: self.sample_rate,
            frames: takes.iter().sum::<u32>() / u32::from(self.channels),
            takes,
            markers: self.markers.clone(),
            name: SessionName::new(self.name).unwrap(),
        }
    }

    /// Writes the session into a new folder in `parent` and returns that folder.
    pub(crate) fn write(&self, parent: &Path) -> PathBuf {
        let folder = parent.join(self.id.to_string());
        fs::create_dir(&folder).unwrap();
        let log = self.log();
        fs::write(folder.join(SE_LOG_NAME), log.encode().unwrap()).unwrap();

        let mut frame = 0;
        for (number, samples) in (1..).zip(&log.takes) {
            let header = TakeHeader {
                channels: self.channels,
                sample_rate: self.sample_rate,
                data_bytes: samples * 4,
            };
            let mut bytes = header.encode().unwrap();
            for _ in 0..samples / u32::from(self.channels) {
                for channel in 0..self.channels {
                    bytes.extend(Self::sample(channel, frame).to_le_bytes());
                }
                frame += 1;
            }
            fs::write(folder.join(take_file_name(number)), bytes).unwrap();
        }
        folder
    }
}
