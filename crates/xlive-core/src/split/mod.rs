//! Splits sessions into one WAV file per channel or stereo pair.
//!
//! Each session gets its own new folder. Files are written as `*.part` and renamed when the
//! session is complete. A session that fails or is cancelled leaves nothing behind.

mod plan;
mod reaper;
mod report;

use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub use plan::{ChannelSetup, MAX_CHANNELS, right_sides};
use plan::{Output, Plan};
pub use report::{SessionOutput, SessionReport, Skipped, SplitReport};

use crate::job::{CancelFlag, Progress};
use crate::markers;
use crate::names::{numbered, safe_name};
use crate::sample::{self, Dither, SampleFormat, peak_dbfs};
use crate::session::{SeLog, Session, SessionError};
use crate::wav::{WavSpec, WavWriter, WriteError};

/// How much is read at a time: a whole number of frames for 8, 16 and 32 channels. Each output gets
/// its share in one write, so large blocks keep hard disks from seeking too much.
const READ_BYTES: usize = 8 * 1024 * 1024;

/// Room for a WAV header and cue points, when estimating sizes.
const FILE_OVERHEAD: u64 = 8192;

const MARKERS_FILE: &str = "markers.txt";

/// A session to split, and which of its channels to write and how.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionJob {
    pub folder: PathBuf,
    pub channels: Vec<ChannelSetup>,
}

/// What to write, and where. The same for every session.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitSettings {
    /// Each session gets a new folder in here. Created if missing.
    pub output: PathBuf,
    /// Any integer format.
    pub format: SampleFormat,
    /// Start file names with the channel number.
    pub number_names: bool,
    /// Leave out files whose peak is below this level.
    pub silence_dbfs: Option<f64>,
    /// Write cue points and `markers.txt`.
    pub markers: bool,
    /// Add TPDF dither when writing 16 or 8 bits.
    pub dither: bool,
    /// Write a REAPER project with one track per file.
    pub reaper: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum SplitError {
    #[error("the output folder {output} is inside the session {session}")]
    OutputInSession { output: PathBuf, session: PathBuf },
    #[error("could not use the output folder {path}: {source}")]
    Output {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(
        "not enough space in {path}: this needs up to {} MB, and {} MB is free",
        needed.div_ceil(1_000_000),
        free / 1_000_000
    )]
    NoSpace {
        path: PathBuf,
        needed: u64,
        free: u64,
    },
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("none of the selected channels are in this session")]
    NoChannels,
    #[error("could not read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("could not write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: WriteError,
    },
    #[error(
        "could not write {path} past 4 GB: {source}. FAT32 drives can't hold larger files; use a \
         drive with exFAT or NTFS"
    )]
    FileTooLarge {
        path: PathBuf,
        #[source]
        source: WriteError,
    },
    #[error("cancelled")]
    Cancelled,
}

/// Splits the sessions, one after the other, each with its own channel setup.
///
/// Returns an error if the job can't start. A session that fails doesn't stop the others: the
/// report says what happened to each.
pub fn split(
    sessions: &[SessionJob],
    settings: &SplitSettings,
    cancel: &CancelFlag,
    progress: &mut dyn FnMut(Progress),
) -> Result<SplitReport, SplitError> {
    let started = Instant::now();
    let folders: Vec<PathBuf> = sessions.iter().map(|job| job.folder.clone()).collect();
    check_output_place(&settings.output, &folders)?;

    // Opened again here because the card may have changed since the sessions were listed.
    let jobs: Vec<_> = sessions
        .iter()
        .map(|job| open(&job.folder, &job.channels, settings))
        .collect();
    let ready = || jobs.iter().flatten();
    if ready().next().is_some() {
        let needed = ready()
            .map(|(session, plan)| output_bytes(&session.log, plan, settings.format))
            .sum();
        prepare_output(&settings.output, needed)?;
    }
    let mut tracker = Tracker {
        cancel,
        report: progress,
        done_bytes: 0,
        total_bytes: ready().map(|(session, _)| audio_bytes(session)).sum(),
    };

    let mut sessions = Vec::new();
    for (folder, job) in folders.iter().zip(jobs) {
        let mut title = folder.display().to_string();
        let result = job.and_then(|(session, plan)| {
            title = session_title(&session.log, ":");
            let end = tracker.done_bytes + audio_bytes(&session);
            let result = split_session(&session, &plan, settings, &mut tracker);
            // Also correct if the session failed halfway.
            tracker.done_bytes = end;
            result
        });
        let session = folder.display();
        match &result {
            Ok(output) => tracing::info!(%session, files = output.files.len(), "session split"),
            Err(e) => tracing::warn!(%session, error = %e, "session not split"),
        }
        sessions.push(SessionReport { title, result });
    }
    Ok(SplitReport {
        sessions,
        elapsed: started.elapsed(),
    })
}

/// Date, time and name. `colon` goes between the parts of the time, because folder names can't
/// have colons.
pub fn session_title(log: &SeLog, colon: &str) -> String {
    let time = match log.id.datetime() {
        Some(time) => time
            .format(&format!("%Y-%m-%d %H{colon}%M{colon}%S"))
            .to_string(),
        None => log.id.to_string(),
    };
    format!("{time} {}", log.name).trim_end().to_owned()
}

fn open(
    folder: &Path,
    setup: &[ChannelSetup],
    settings: &SplitSettings,
) -> Result<(Session, Plan), SplitError> {
    let session = Session::open(folder)?;
    let channels = session.log.channels;
    let plan = Plan::new(setup, channels, settings.number_names);
    if plan.outputs.is_empty() {
        return Err(SplitError::NoChannels);
    }
    Ok((session, plan))
}

fn audio_bytes(session: &Session) -> u64 {
    session.takes.iter().map(|take| take.data_bytes).sum()
}

/// Space for all outputs. Silent ones count too, because they are only deleted at the end.
fn output_bytes(log: &SeLog, plan: &Plan, format: SampleFormat) -> u64 {
    let outputs = plan.outputs.iter();
    outputs
        .map(|o| (o.channels.len() * format.bytes()) as u64 * u64::from(log.frames) + FILE_OVERHEAD)
        .sum()
}

/// Refuses an output folder that is, or is inside, one of the sessions.
fn check_output_place(output: &Path, sessions: &[PathBuf]) -> Result<(), SplitError> {
    let error = |source| SplitError::Output {
        path: output.to_owned(),
        source,
    };
    // The folder may not exist yet, but the existing part of its path can be resolved.
    let absolute = std::path::absolute(output).map_err(error)?;
    let existing = absolute
        .ancestors()
        .find_map(|path| path.canonicalize().ok())
        .ok_or_else(|| error(io::ErrorKind::NotFound.into()))?;
    for session in sessions {
        if let Ok(real) = session.canonicalize()
            && existing.starts_with(real)
        {
            return Err(SplitError::OutputInSession {
                output: output.to_owned(),
                session: session.clone(),
            });
        }
    }
    Ok(())
}

/// Creates the output folder and checks the free space.
fn prepare_output(output: &Path, needed: u64) -> Result<(), SplitError> {
    let error = |source| SplitError::Output {
        path: output.to_owned(),
        source,
    };
    fs::create_dir_all(output).map_err(error)?;
    let free = fs4::available_space(output).map_err(error)?;
    if free < needed {
        return Err(SplitError::NoSpace {
            path: output.to_owned(),
            needed,
            free,
        });
    }
    Ok(())
}

struct Tracker<'a> {
    cancel: &'a CancelFlag,
    report: &'a mut dyn FnMut(Progress),
    done_bytes: u64,
    total_bytes: u64,
}

impl Tracker<'_> {
    fn check_cancelled(&self) -> Result<(), SplitError> {
        if self.cancel.is_cancelled() {
            return Err(SplitError::Cancelled);
        }
        Ok(())
    }

    fn advance(&mut self, bytes: usize, current: &str) {
        self.done_bytes += bytes as u64;
        (self.report)(Progress {
            done_bytes: self.done_bytes,
            total_bytes: self.total_bytes,
            current: current.to_owned(),
        });
    }
}

/// A session's new folder and the files created in it. Dropping it deletes them, unless `kept` is
/// set.
struct Unfinished {
    folder: PathBuf,
    files: Vec<PathBuf>,
    kept: bool,
}

impl Unfinished {
    /// Creates a folder that didn't exist before.
    fn create(parent: &Path, name: &str) -> Result<Self, SplitError> {
        let mut folder = parent.join(name);
        let mut names = numbered(name).skip(1);
        loop {
            match fs::create_dir(&folder) {
                Ok(()) => {
                    return Ok(Self {
                        folder,
                        files: Vec::new(),
                        kept: false,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if let Some(next) = names.next() {
                        folder = parent.join(next);
                    }
                }
                Err(source) => {
                    let path = folder;
                    return Err(SplitError::Output { path, source });
                }
            }
        }
    }

    /// The path for a new file in the folder.
    fn add(&mut self, name: &str) -> PathBuf {
        let path = self.folder.join(name);
        self.files.push(path.clone());
        path
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        for file in &self.files {
            if let Err(e) = fs::remove_file(file)
                && e.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!(file = %file.display(), error = %e, "could not delete partial file");
            }
        }
        // Fails if someone else put a file there, which must be kept.
        if let Err(e) = fs::remove_dir(&self.folder) {
            tracing::warn!(folder = %self.folder.display(), error = %e, "could not delete folder");
        }
    }
}

/// One file being written.
struct OutputFile<'a> {
    output: &'a Output,
    part: PathBuf,
    writer: WavWriter<File>,
    written: u64,
    /// The highest absolute sample value.
    peak: u32,
    /// `None` if the settings say no dither.
    dither: Option<Dither>,
}

impl OutputFile<'_> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), SplitError> {
        self.written += bytes.len() as u64;
        self.writer
            .write(bytes)
            .map_err(|e| write_error(&self.part, self.written, e))
    }
}

fn write_error(path: &Path, size: u64, source: WriteError) -> SplitError {
    let path = path.to_owned();
    if size + FILE_OVERHEAD > u64::from(u32::MAX)
        && let WriteError::Io(e) = &source
        && matches!(
            e.kind(),
            io::ErrorKind::FileTooLarge | io::ErrorKind::StorageFull
        )
    {
        return SplitError::FileTooLarge { path, source };
    }
    SplitError::Write { path, source }
}

fn split_session(
    session: &Session,
    plan: &Plan,
    settings: &SplitSettings,
    tracker: &mut Tracker<'_>,
) -> Result<SessionOutput, SplitError> {
    tracker.check_cancelled()?;
    let log = &session.log;
    let folder_name = safe_name(&session_title(log, "-"));
    let mut unfinished = Unfinished::create(&settings.output, &folder_name)?;
    // Declared after `unfinished`, so on an error the files are closed before they are deleted.
    let mut outputs = Vec::with_capacity(plan.outputs.len());
    for (number, output) in (1..).zip(&plan.outputs) {
        let part = unfinished.add(&format!("{}.wav.part", output.name));
        let spec = WavSpec {
            channels: output.channels.len() as u16,
            sample_rate: log.sample_rate,
            format: settings.format,
        };
        // Every write is large, so there is no `BufWriter`.
        let writer = File::create_new(&part)
            .map_err(WriteError::from)
            .and_then(|file| WavWriter::new(file, spec))
            .map_err(|e| write_error(&part, 0, e))?;
        outputs.push(OutputFile {
            output,
            part,
            writer,
            written: 0,
            peak: 0,
            dither: settings.dither.then(|| Dither::new(number)),
        });
    }

    copy_audio(session, settings.format, &mut outputs, tracker)?;

    let mut result = SessionOutput {
        warnings: warnings(plan, log),
        ..SessionOutput::default()
    };
    let mut cues = Vec::new();
    if settings.markers {
        cues.extend(log.markers.iter().copied().filter(|&m| m < log.frames));
        cues.sort_unstable();
        let outside = log.markers.len() - cues.len();
        if outside > 0 {
            let warning = format!("{outside} markers past the end of the session were left out");
            result.warnings.push(warning);
        }
    }

    let mut finished = Vec::new();
    for file in outputs {
        let peak_dbfs = peak_dbfs(file.peak);
        if settings.silence_dbfs.is_some_and(|limit| peak_dbfs < limit) {
            drop(file.writer);
            fs::remove_file(&file.part).map_err(|e| write_error(&file.part, 0, e.into()))?;
            result.skipped.push(Skipped {
                name: file.output.name.clone(),
                peak_dbfs,
            });
            continue;
        }
        file.writer
            .finish(&cues)
            .map_err(|e| write_error(&file.part, file.written, e))?;
        finished.push((file.part, file.output));
    }
    tracker.check_cancelled()?;
    if finished.is_empty() {
        return Ok(result);
    }

    if !cues.is_empty() {
        let path = unfinished.add(MARKERS_FILE);
        fs::write(&path, markers::to_text(&cues, log.sample_rate))
            .map_err(|e| write_error(&path, 0, e.into()))?;
        result.markers = true;
    }
    if settings.reaper {
        let tracks: Vec<_> = finished
            .iter()
            .map(|(_, output)| reaper::Track {
                name: &output.name,
                file: format!("{}.wav", output.name),
            })
            .collect();
        // The folder may have got a number, such as `(2)`.
        let folder = unfinished.folder.file_name().unwrap_or_default();
        let name = format!("{}.{}", folder.to_string_lossy(), reaper::EXTENSION);
        let path = unfinished.add(&name);
        let text = reaper::project(&tracks, log.sample_rate, log.frames, &cues);
        fs::write(&path, text).map_err(|e| write_error(&path, 0, e.into()))?;
        result.reaper = Some(name);
    }
    for (part, output) in finished {
        let name = format!("{}.wav", output.name);
        let path = unfinished.add(&name);
        fs::rename(&part, &path).map_err(|e| write_error(&path, 0, e.into()))?;
        result.files.push(name);
    }
    unfinished.kept = true;
    result.folder = Some(unfinished.folder.clone());
    Ok(result)
}

/// Reads all takes once, in order, and gives every output its channels.
fn copy_audio(
    session: &Session,
    format: SampleFormat,
    outputs: &mut [OutputFile<'_>],
    tracker: &mut Tracker<'_>,
) -> Result<(), SplitError> {
    let channels = usize::from(session.log.channels);
    let title = session_title(&session.log, ":");
    let mut block = vec![0; READ_BYTES];
    let mut samples: Vec<i32> = Vec::new();
    let mut picked: Vec<i32> = Vec::new();
    let mut encoded = Vec::new();

    for take in &session.takes {
        let read_error = |source| SplitError::Read {
            path: take.path.clone(),
            source,
        };
        let file_name = take.path.file_name().unwrap_or_default().to_string_lossy();
        let current = format!("{title}: {file_name}");
        let mut file = File::open(&take.path).map_err(read_error)?;
        file.seek(SeekFrom::Start(take.data_offset))
            .map_err(read_error)?;
        let mut left = take.data_bytes;
        while left > 0 {
            tracker.check_cancelled()?;
            let size = left.min(READ_BYTES as u64) as usize;
            file.read_exact(&mut block[..size]).map_err(read_error)?;
            left -= size as u64;

            samples.clear();
            let (words, _) = block[..size].as_chunks::<4>();
            samples.extend(words.iter().map(|&word| i32::from_le_bytes(word)));
            for output in &mut *outputs {
                picked.clear();
                for frame in samples.chunks_exact(channels) {
                    picked.extend(output.output.channels.iter().map(|&c| frame[c]));
                }
                let peak = picked.iter().map(|s| s.unsigned_abs()).max();
                output.peak = output.peak.max(peak.unwrap_or(0));
                encoded.clear();
                match &mut output.dither {
                    Some(dither) => sample::encode_dithered(&picked, format, dither, &mut encoded),
                    None => sample::encode(&picked, format, &mut encoded),
                }
                output.write(&encoded)?;
            }
            tracker.advance(size, &current);
        }
    }
    Ok(())
}

fn warnings(plan: &Plan, log: &SeLog) -> Vec<String> {
    let mut warnings = Vec::new();
    if !plan.ignored.is_empty() {
        warnings.push(format!(
            "the session has {} channels, so these were ignored: {}",
            log.channels,
            ranges(&plan.ignored)
        ));
    }
    if let Some(channel) = plan.unpaired {
        warnings.push(format!(
            "channel {} has no next channel in this session, so its file is mono",
            channel + 1
        ));
    }
    warnings
}

/// Channel numbers in short form: `3, 17-32`.
fn ranges(channels: &[usize]) -> String {
    let mut ranges: Vec<RangeInclusive<usize>> = Vec::new();
    for number in channels.iter().map(|c| c + 1) {
        match ranges.last_mut() {
            Some(last) if *last.end() + 1 == number => *last = *last.start()..=number,
            _ => ranges.push(number..=number),
        }
    }
    let texts = ranges
        .iter()
        .map(|range| match (range.start(), range.end()) {
            (first, last) if first == last => first.to_string(),
            (first, last) => format!("{first}-{last}"),
        });
    texts.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests;
