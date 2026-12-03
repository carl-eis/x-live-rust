//! Merges WAV files into a session the X-Live card can play.
//!
//! The session is built in a folder named `<ID>.part`, checked, and only then renamed to its ID.
//! A merge that fails or is cancelled leaves nothing behind. Merge writes only the strict format
//! of `docs/01-plan.md`, section 2.5.

mod check;
mod input;
mod plan;

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{NaiveDateTime, TimeDelta};

pub use check::CheckError;
pub use input::{InputError, InputFile};
pub use plan::{MergePlan, PlanError};

use crate::job::{CancelFlag, Progress};
use crate::markers::{self, MarkerError};
use crate::sample;
use crate::session::{SE_LOG_NAME, SeLog, SessionId, SessionName, take_file_name};
use crate::split::session_title;
use crate::wav::{MAX_TAKE_BYTES, TAKE_HEADER_BYTES, TakeHeader};

/// Frames converted at a time: up to 4 MB of output with 32 channels.
const BLOCK_FRAMES: usize = 32 * 1024;

/// Suffix of the folder a session is built in.
const PART_SUFFIX: &str = ".part";

/// What to merge, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeSettings {
    /// WAV files, in channel order.
    pub inputs: Vec<PathBuf>,
    /// The `X_LIVE` folder the session goes into. Created if missing.
    pub output: PathBuf,
    pub name: SessionName,
    /// Marker times in seconds, in any order.
    pub markers: Vec<f64>,
    /// The session's start time, which becomes its ID. Usually the local time now.
    pub time: NaiveDateTime,
    /// [`MAX_TAKE_BYTES`], except in tests.
    pub max_take_bytes: u32,
}

impl MergeSettings {
    pub fn new(inputs: Vec<PathBuf>, output: PathBuf, time: NaiveDateTime) -> Self {
        Self {
            inputs,
            output,
            name: SessionName::default(),
            markers: Vec::new(),
            time,
            max_take_bytes: MAX_TAKE_BYTES,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    #[error("{file} can't be used: {source}")]
    Input {
        file: String,
        #[source]
        source: InputError,
    },
    #[error(transparent)]
    Plan(#[from] PlanError),
    #[error(transparent)]
    Markers(#[from] MarkerError),
    #[error("the computer's clock gives a date the X32 can't store")]
    Clock,
    #[error("could not use the output folder {path}: {source}")]
    Output {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(
        "not enough space in {path}: this needs {} MB, and {} MB is free",
        needed.div_ceil(1_000_000),
        free / 1_000_000
    )]
    NoSpace {
        path: PathBuf,
        needed: u64,
        free: u64,
    },
    #[error("could not read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path} changed while it was being merged")]
    Changed { path: PathBuf },
    #[error("could not write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the new session failed its final check, so it was removed: {0}")]
    Check(#[from] CheckError),
    #[error("cancelled")]
    Cancelled,
}

/// What a merge did.
#[derive(Debug)]
pub struct MergeReport {
    pub folder: PathBuf,
    pub log: SeLog,
    pub used_channels: usize,
    pub inputs: Vec<InputReport>,
    pub elapsed: Duration,
}

/// What happened to one file.
#[derive(Debug, Clone, PartialEq)]
pub struct InputReport {
    pub name: String,
    /// From 0.
    pub first_channel: usize,
    pub channels: usize,
    /// Silence added at the end, in frames.
    pub padded_frames: u64,
    /// Float samples outside ±1.0 that were clipped.
    pub clipped: u64,
}

/// Merges the files into a new session in `settings.output`.
pub fn merge(
    settings: &MergeSettings,
    cancel: &CancelFlag,
    progress: &mut dyn FnMut(Progress),
) -> Result<MergeReport, MergeError> {
    let started = Instant::now();
    // Inspected again here because the files may have changed since they were listed.
    let inputs = settings
        .inputs
        .iter()
        .map(|path| {
            InputFile::inspect(path).map_err(|source| MergeError::Input {
                file: input::file_name(path),
                source,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let plan = MergePlan::new(&inputs, settings.max_take_bytes)?;
    let marker_frames = markers::to_frames(&settings.markers, plan.sample_rate, plan.frames)?;

    let output = &settings.output;
    let output_error = |source| MergeError::Output {
        path: output.clone(),
        source,
    };
    fs::create_dir_all(output).map_err(output_error)?;
    let needed = plan.audio_bytes()
        + (plan.takes.len() * TAKE_HEADER_BYTES) as u64
        + crate::session::SE_LOG_BYTES as u64;
    let free = fs4::available_space(output).map_err(output_error)?;
    if free < needed {
        return Err(MergeError::NoSpace {
            path: output.clone(),
            needed,
            free,
        });
    }

    let (mut unfinished, id) = Unfinished::create(output, settings.time)?;
    let log = SeLog {
        id,
        channels: plan.channels,
        sample_rate: plan.sample_rate,
        frames: plan.frames,
        takes: plan.takes.iter().map(|&bytes| bytes / 4).collect(),
        markers: marker_frames,
        name: settings.name,
    };
    let mut writer = Writer {
        plan: &plan,
        cancel,
        progress,
        done_bytes: 0,
        current: session_title(&log, ":"),
    };
    let clipped = writer.write_takes(&unfinished.folder, &inputs)?;

    let log_path = unfinished.folder.join(SE_LOG_NAME);
    // `encode` checks the values once more.
    let bytes = log.encode().map_err(|e| MergeError::Write {
        path: log_path.clone(),
        source: io::Error::other(e),
    })?;
    write_synced(&log_path, &bytes).map_err(|source| MergeError::Write {
        path: log_path,
        source,
    })?;
    writer.check_cancelled()?;

    check::check(&unfinished.folder, &log)?;
    let folder = output.join(id.to_string());
    fs::rename(&unfinished.folder, &folder).map_err(|source| MergeError::Write {
        path: folder.clone(),
        source,
    })?;
    unfinished.kept = true;
    tracing::info!(folder = %folder.display(), takes = log.takes.len(), "session merged");

    let inputs = inputs
        .iter()
        .zip(&plan.first_channels)
        .zip(clipped)
        .map(|((input, &first_channel), clipped)| InputReport {
            name: input.name(),
            first_channel,
            channels: input.channels(),
            padded_frames: u64::from(plan.frames) - input.frames(),
            clipped,
        })
        .collect();
    Ok(MergeReport {
        folder,
        log,
        used_channels: plan.used_channels,
        inputs,
        elapsed: started.elapsed(),
    })
}

/// The folder a session is built in. Dropping it deletes the folder, unless `kept` is set.
struct Unfinished {
    folder: PathBuf,
    kept: bool,
}

impl Unfinished {
    /// Creates `<ID>.part` for the first ID from `time` that is free, with or without `.part`.
    /// Each try adds 2 seconds, the step of a session ID.
    fn create(output: &Path, mut time: NaiveDateTime) -> Result<(Self, SessionId), MergeError> {
        loop {
            let id = SessionId::from_datetime(time).ok_or(MergeError::Clock)?;
            let name = id.to_string();
            let folder = output.join(format!("{name}{PART_SUFFIX}"));
            if !output.join(&name).exists() {
                match fs::create_dir(&folder) {
                    Ok(()) => {
                        let unfinished = Self {
                            folder,
                            kept: false,
                        };
                        return Ok((unfinished, id));
                    }
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(source) => {
                        return Err(MergeError::Output {
                            path: folder,
                            source,
                        });
                    }
                }
            }
            time = time
                .checked_add_signed(TimeDelta::seconds(2))
                .ok_or(MergeError::Clock)?;
        }
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        // Only holds files this job created.
        if let Err(e) = fs::remove_dir_all(&self.folder) {
            let folder = self.folder.display();
            tracing::warn!(%folder, error = %e, "could not delete the unfinished session");
        }
    }
}

/// An input being read.
struct Source<'a> {
    input: &'a InputFile,
    file: File,
    /// Audio bytes not read yet.
    left: u64,
    first_channel: usize,
    clipped: u64,
}

struct Writer<'a> {
    plan: &'a MergePlan,
    cancel: &'a CancelFlag,
    progress: &'a mut dyn FnMut(Progress),
    done_bytes: u64,
    current: String,
}

impl Writer<'_> {
    fn check_cancelled(&self) -> Result<(), MergeError> {
        if self.cancel.is_cancelled() {
            return Err(MergeError::Cancelled);
        }
        Ok(())
    }

    /// Writes every take, and returns the number of clipped samples of each input.
    fn write_takes(&mut self, folder: &Path, inputs: &[InputFile]) -> Result<Vec<u64>, MergeError> {
        let mut sources = Vec::with_capacity(inputs.len());
        for (input, &first_channel) in inputs.iter().zip(&self.plan.first_channels) {
            let read_error = |source| MergeError::Read {
                path: input.path.clone(),
                source,
            };
            let mut file = File::open(&input.path).map_err(read_error)?;
            file.seek(SeekFrom::Start(input.info.data_offset))
                .map_err(read_error)?;
            sources.push(Source {
                input,
                file,
                left: input.info.data_bytes,
                first_channel,
                clipped: 0,
            });
        }

        let frame_bytes = self.plan.frame_bytes();
        let mut block = vec![0u8; BLOCK_FRAMES * frame_bytes];
        let mut raw = Vec::new();
        let mut samples = Vec::new();
        for (number, &take_bytes) in (1..).zip(&self.plan.takes) {
            let name = take_file_name(number);
            let path = folder.join(&name);
            let write_error = |source| MergeError::Write {
                path: path.clone(),
                source,
            };
            let header = TakeHeader {
                channels: self.plan.channels,
                sample_rate: self.plan.sample_rate,
                data_bytes: take_bytes,
            };
            let header = header
                .encode()
                .map_err(|e| write_error(io::Error::other(e)))?;
            let mut file = File::create_new(&path).map_err(write_error)?;
            file.write_all(&header).map_err(write_error)?;

            let current = format!("{}: {name}", self.current);
            let mut frames_left = take_bytes as usize / frame_bytes;
            while frames_left > 0 {
                self.check_cancelled()?;
                let frames = frames_left.min(BLOCK_FRAMES);
                let out = &mut block[..frames * frame_bytes];
                out.fill(0);
                for source in &mut sources {
                    fill(source, frames, frame_bytes, out, &mut raw, &mut samples)?;
                }
                file.write_all(out).map_err(write_error)?;
                frames_left -= frames;
                self.done_bytes += out.len() as u64;
                (self.progress)(Progress {
                    done_bytes: self.done_bytes,
                    total_bytes: self.plan.audio_bytes(),
                    current: current.clone(),
                });
            }
            file.sync_all().map_err(write_error)?;
        }
        Ok(sources.iter().map(|s| s.clipped).collect())
    }
}

/// Reads up to `frames` frames of `source` and puts them in its channels of `out`. Nothing is
/// put there once the source has ended, so the rest stays silent.
fn fill(
    source: &mut Source<'_>,
    frames: usize,
    frame_bytes: usize,
    out: &mut [u8],
    raw: &mut Vec<u8>,
    samples: &mut Vec<i32>,
) -> Result<(), MergeError> {
    let input_frame_bytes = source.input.info.spec.frame_bytes();
    let size = (frames * input_frame_bytes).min(source.left as usize);
    if size == 0 {
        return Ok(());
    }
    raw.resize(size, 0);
    source.file.read_exact(raw).map_err(|e| match e.kind() {
        io::ErrorKind::UnexpectedEof => MergeError::Changed {
            path: source.input.path.clone(),
        },
        _ => MergeError::Read {
            path: source.input.path.clone(),
            source: e,
        },
    })?;
    source.left -= size as u64;

    samples.clear();
    source.clipped += sample::decode(raw, source.input.info.spec.format, samples);
    let channels = source.input.channels();
    let at = source.first_channel * 4;
    for (frame, input) in out
        .chunks_exact_mut(frame_bytes)
        .zip(samples.chunks_exact(channels))
    {
        for (channel, sample) in input.iter().enumerate() {
            frame[at + channel * 4..][..4].copy_from_slice(&sample.to_le_bytes());
        }
    }
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Channel numbers from 0, for the user: `3`, or `5-6`.
pub fn channel_range(first: usize, count: usize) -> String {
    match count {
        0 | 1 => (first + 1).to_string(),
        count => format!("{}-{}", first + 1, first + count),
    }
}

/// Seconds with one decimal, for padding.
fn seconds(frames: u64, sample_rate: u32) -> String {
    format!("{:.1} s", frames as f64 / f64::from(sample_rate))
}

/// The summary for the user.
impl fmt::Display for MergeReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let log = &self.log;
        let elapsed = self.elapsed.as_secs();
        writeln!(
            f,
            "Merged {} files into a new session in {:02}:{:02}.\n",
            self.inputs.len(),
            elapsed / 60,
            elapsed % 60
        )?;
        writeln!(f, "Folder: {}", self.folder.display())?;
        writeln!(f, "Session: {}", session_title(log, ":"))?;
        let length = log.frames / log.sample_rate;
        let plural = |count: usize, word: &str| match count {
            1 => format!("1 {word}"),
            count => format!("{count} {word}s"),
        };
        writeln!(
            f,
            "{} channels, {} kHz, {:02}:{:02}, {}, {}",
            log.channels,
            f64::from(log.sample_rate) / 1000.0,
            length / 60,
            length % 60,
            plural(log.takes.len(), "take"),
            plural(log.markers.len(), "marker")
        )?;
        writeln!(f, "\nChannels:")?;
        for input in &self.inputs {
            write!(
                f,
                "  {:<6} {}",
                channel_range(input.first_channel, input.channels),
                input.name
            )?;
            if input.padded_frames >= u64::from(log.sample_rate) / 100 {
                write!(
                    f,
                    "  (padded {})",
                    seconds(input.padded_frames, log.sample_rate)
                )?;
            }
            if input.clipped > 0 {
                write!(f, "  ({} float samples clipped)", input.clipped)?;
            }
            writeln!(f)?;
        }
        let silent = usize::from(log.channels) - self.used_channels;
        if silent > 0 {
            let range = channel_range(self.used_channels, silent);
            writeln!(
                f,
                "  {range:<6} silent, to fill the session to {} channels",
                log.channels
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
