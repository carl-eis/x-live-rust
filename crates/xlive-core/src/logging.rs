//! `tracing` setup: daily rolling log files, optional stderr output, and a panic hook that logs
//! panics before the default handler runs.

use std::backtrace::Backtrace;
use std::panic::{self, PanicHookInfo};
use std::path::{Path, PathBuf};

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{self, Rotation};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{EnvFilter, fmt as tfmt};

/// Environment variable that overrides the `info` level, using `EnvFilter` syntax (for example
/// `XLIVE_LOG=debug`).
pub const LOG_ENV_VAR: &str = "XLIVE_LOG";

/// Number of daily log files to keep.
const MAX_FILES: usize = 7;

#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    #[error("could not create the log folder {dir}: {source}")]
    CreateDir {
        dir: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not create the log file in {dir}: {source}")]
    Appender {
        dir: PathBuf,
        #[source]
        source: rolling::InitError,
    },
    #[error("a global tracing subscriber is already installed")]
    AlreadyInitialized(#[from] tracing_subscriber::util::TryInitError),
}

/// Keeps the background log writer alive. Dropping it flushes buffered lines, so keep it in
/// `main` until the process exits.
#[derive(Debug)]
pub struct LogGuard {
    _worker: WorkerGuard,
}

/// Installs the global subscriber and the panic hook. Logs go to `dir`, and also to stderr if
/// `stderr` is set.
pub fn init(dir: &Path, stderr: bool) -> Result<LogGuard, LoggingError> {
    // The appender prunes old files before it creates the folder, so create it first.
    std::fs::create_dir_all(dir).map_err(|source| LoggingError::CreateDir {
        dir: dir.to_owned(),
        source,
    })?;
    let (writer, worker) = tracing_appender::non_blocking(appender(dir)?);

    let filter = std::env::var(LOG_ENV_VAR)
        .ok()
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new("info"));
    let file_layer = tfmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_thread_names(true);
    let stderr_layer = stderr.then(|| tfmt::layer().with_writer(std::io::stderr));

    tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(stderr_layer)
        .try_init()?;
    install_panic_hook();

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        dir = %dir.display(),
        "logging started"
    );
    Ok(LogGuard { _worker: worker })
}

fn appender(dir: &Path) -> Result<rolling::RollingFileAppender, LoggingError> {
    rolling::Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("xlive-rust")
        .filename_suffix("log")
        .max_log_files(MAX_FILES)
        .build(dir)
        .map_err(|source| LoggingError::Appender {
            dir: dir.to_owned(),
            source,
        })
}

/// Logs every panic (message, location, thread and backtrace) at `error` level, then runs the
/// previously installed hook.
fn install_panic_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        log_panic(info);
        previous(info);
    }));
}

fn log_panic(info: &PanicHookInfo<'_>) {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("<non-string panic payload>");
    let location = info.location().map(ToString::to_string).unwrap_or_default();
    let thread = std::thread::current();
    let thread = thread.name().unwrap_or("<unnamed>");
    let backtrace = Backtrace::force_capture();
    tracing::error!(target: "panic", %location, thread, "panic: {message}\n{backtrace}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_creates_the_folder_and_writes_a_log_file() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("XLiveRust").join("logs");
        // Dropping the guard flushes the file.
        drop(init(&dir, false).unwrap());

        let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        let name = file.file_name().into_string().unwrap();
        assert!(name.starts_with("xlive-rust.") && name.ends_with(".log"));
        let text = std::fs::read_to_string(file.path()).unwrap();
        assert!(text.contains("logging started"));
    }
}
