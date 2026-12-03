//! Reads a merged session back and checks it against the strict rules (`docs/01-plan.md`,
//! section 2.5) before it gets its final name.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::Path;

use crate::session::{MAX_MARKERS, SE_LOG_NAME, SeLog, Session, SessionError, take_file_name};
use crate::wav::{BLOCK_BYTES, MAX_TAKE_BYTES, TAKE_HEADER_BYTES, TakeHeader};

/// What is wrong with a merged session.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("{SE_LOG_NAME} doesn't hold the values that were written")]
    Log,
    #[error("{SE_LOG_NAME} has {0} markers, more than the console's 100")]
    Markers(usize),
    #[error("the markers in {SE_LOG_NAME} are out of order or past the end")]
    MarkerOrder,
    #[error("the session ID {0:08X} is not a valid date and time")]
    Id(u32),
    #[error("{0} is not a whole number of 32 KB blocks, or too large")]
    TakeSize(String),
    #[error("the header of {0} is not exactly the X-Live take header")]
    TakeHeader(String),
    #[error("{0} has data after its audio")]
    TakeEnd(String),
    #[error("the folder holds {0}, which doesn't belong to a session")]
    ExtraFile(String),
    #[error("could not read {file}: {source}")]
    Io {
        file: String,
        #[source]
        source: io::Error,
    },
}

/// Checks the session in `folder` against `expected`, which is what was meant to be written.
pub(super) fn check(folder: &Path, expected: &SeLog) -> Result<(), CheckError> {
    // Checks SE_LOG.BIN's layout and values, and each take's format and audio size.
    let session = Session::open(folder)?;
    let log = &session.log;
    if log != expected {
        return Err(CheckError::Log);
    }
    if log.id.datetime().is_none() {
        return Err(CheckError::Id(log.id.0));
    }
    if log.markers.len() > MAX_MARKERS {
        return Err(CheckError::Markers(log.markers.len()));
    }
    let in_order = log.markers.is_sorted() && log.markers.iter().all(|&m| m < log.frames);
    if !in_order {
        return Err(CheckError::MarkerOrder);
    }

    let mut expected_files = vec![SE_LOG_NAME.to_owned()];
    for (number, take) in (1..).zip(&session.takes) {
        let name = take_file_name(number);
        let io_error = |source| CheckError::Io {
            file: name.clone(),
            source,
        };
        let data_bytes = u32::try_from(take.data_bytes)
            .ok()
            .filter(|&b| b <= MAX_TAKE_BYTES && b.is_multiple_of(BLOCK_BYTES))
            .ok_or_else(|| CheckError::TakeSize(name.clone()))?;
        let header = TakeHeader {
            channels: log.channels,
            sample_rate: log.sample_rate,
            data_bytes,
        };
        let mut file = File::open(&take.path).map_err(io_error)?;
        let mut bytes = vec![0; TAKE_HEADER_BYTES];
        file.read_exact(&mut bytes).map_err(io_error)?;
        // Our own filler, too: nothing else may be in the header.
        if header.encode().ok() != Some(bytes) {
            return Err(CheckError::TakeHeader(name));
        }
        let size = file.metadata().map_err(io_error)?.len();
        if size != TAKE_HEADER_BYTES as u64 + u64::from(data_bytes) {
            return Err(CheckError::TakeEnd(name));
        }
        expected_files.push(name);
    }

    let entries = fs::read_dir(folder).map_err(|source| CheckError::Io {
        file: folder.display().to_string(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| CheckError::Io {
            file: folder.display().to_string(),
            source,
        })?;
        // Exact names: the console writes upper case.
        let name = entry.file_name().to_string_lossy().into_owned();
        if !expected_files.contains(&name) {
            return Err(CheckError::ExtraFile(name));
        }
    }
    Ok(())
}
