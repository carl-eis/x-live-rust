//! What a split did, and the summary shown to the user.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use super::SplitError;

/// The result of a split job.
#[derive(Debug)]
pub struct SplitReport {
    pub sessions: Vec<SessionReport>,
    pub elapsed: Duration,
}

#[derive(Debug)]
pub struct SessionReport {
    /// The session's date, time and name, or its folder if it couldn't be opened.
    pub title: String,
    pub result: Result<SessionOutput, SplitError>,
}

/// The output of one session that was split.
#[derive(Debug, Default)]
pub struct SessionOutput {
    /// `None` if every channel was silent, so nothing was written.
    pub folder: Option<PathBuf>,
    /// Names of the audio files.
    pub files: Vec<String>,
    /// Whether `markers.txt` was written.
    pub markers: bool,
    /// The REAPER project's file name, if one was written.
    pub reaper: Option<String>,
    pub skipped: Vec<Skipped>,
    pub warnings: Vec<String>,
}

/// A file that was left out because it is silent.
#[derive(Debug, Clone, PartialEq)]
pub struct Skipped {
    pub name: String,
    /// Negative infinity for digital silence.
    pub peak_dbfs: f64,
}

impl fmt::Display for Skipped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.peak_dbfs.is_finite() {
            write!(f, "{} (peak {:.1} dBFS)", self.name, self.peak_dbfs)
        } else {
            write!(f, "{} (no signal)", self.name)
        }
    }
}

/// The summary for the user.
impl fmt::Display for SplitReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = self.elapsed.as_secs();
        writeln!(
            f,
            "Finished {} of {} sessions in {:02}:{:02}.",
            self.sessions.iter().filter(|s| s.result.is_ok()).count(),
            self.sessions.len(),
            seconds / 60,
            seconds % 60
        )?;
        for session in &self.sessions {
            writeln!(f, "\n{}", session.title)?;
            match &session.result {
                Ok(output) => write!(f, "{output}")?,
                Err(SplitError::Cancelled) => writeln!(f, "  Cancelled, nothing written")?,
                Err(e) => writeln!(f, "  FAILED: {e}")?,
            }
        }
        Ok(())
    }
}

impl fmt::Display for SessionOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.folder {
            Some(folder) => writeln!(f, "  Folder: {}", folder.display())?,
            None => writeln!(
                f,
                "  NOTHING WRITTEN: every selected channel is below the silence threshold"
            )?,
        }
        if !self.files.is_empty() {
            writeln!(
                f,
                "  Files ({}): {}",
                self.files.len(),
                self.files.join(", ")
            )?;
        }
        if self.markers {
            writeln!(f, "  Markers: cue points in each file, and markers.txt")?;
        }
        if let Some(reaper) = &self.reaper {
            writeln!(f, "  REAPER project: {reaper}")?;
        }
        if !self.skipped.is_empty() {
            let skipped: Vec<_> = self.skipped.iter().map(ToString::to_string).collect();
            writeln!(f, "  Skipped as silent: {}", skipped.join(", "))?;
        }
        for warning in &self.warnings {
            writeln!(f, "  Note: {warning}")?;
        }
        Ok(())
    }
}
