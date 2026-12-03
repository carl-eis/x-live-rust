//! What a WAV file given to merge holds, and whether it can be used.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::sample::SampleFormat;
use crate::wav::{ReadError, WavInfo};

/// Why a file can't be merged.
#[derive(Debug, thiserror::Error)]
pub enum InputError {
    #[error("could not open it: {0}")]
    Open(#[source] io::Error),
    #[error("not a usable WAV file: {0}")]
    Read(#[source] ReadError),
    #[error("8-bit audio can't be used; use 16, 24 or 32 bits")]
    EightBit,
    #[error("it has {0} channels; only mono and stereo files can be used")]
    Channels(u16),
    #[error("its sample rate is {0} Hz; the X32 only plays 44100 and 48000 Hz")]
    SampleRate(u32),
    #[error("it has no audio")]
    Empty,
}

/// A WAV file that can be merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputFile {
    pub path: PathBuf,
    pub info: WavInfo,
}

impl InputFile {
    /// Reads the file's headers. The audio isn't read.
    pub fn inspect(path: &Path) -> Result<Self, InputError> {
        let mut file = File::open(path).map_err(InputError::Open)?;
        let info = WavInfo::read(&mut file).map_err(|e| match e {
            ReadError::Io(e) => InputError::Open(e),
            e => InputError::Read(e),
        })?;
        let spec = info.spec;
        if spec.format == SampleFormat::U8 {
            return Err(InputError::EightBit);
        }
        if !matches!(spec.channels, 1 | 2) {
            return Err(InputError::Channels(spec.channels));
        }
        if !matches!(spec.sample_rate, 44100 | 48000) {
            return Err(InputError::SampleRate(spec.sample_rate));
        }
        if info.data_bytes == 0 {
            return Err(InputError::Empty);
        }
        Ok(Self {
            path: path.to_owned(),
            info,
        })
    }

    /// The file name, for the user.
    pub fn name(&self) -> String {
        file_name(&self.path)
    }

    /// 1 or 2.
    pub fn channels(&self) -> usize {
        usize::from(self.info.spec.channels)
    }

    pub fn frames(&self) -> u64 {
        self.info.frames()
    }

    /// The format, and what merge does to it: `24-bit mono`, `16-bit stereo -> 24-bit`.
    pub fn describe_format(&self) -> String {
        let layout = match self.channels() {
            1 => "mono",
            _ => "stereo",
        };
        let format = self.info.spec.format;
        let float = if format == SampleFormat::F32 {
            " float"
        } else {
            ""
        };
        let change = if format == SampleFormat::I24 {
            ""
        } else {
            " -> 24-bit"
        };
        format!("{}-bit{float} {layout}{change}", format.bits())
    }
}

/// The last part of a path, for the user.
pub(super) fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}
