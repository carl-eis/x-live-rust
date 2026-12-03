//! Standard per-user locations, from the `directories` crate.

use std::path::PathBuf;

/// The app's folder name inside the user's application data folders.
const APP_DIR_NAME: &str = "XLiveRust";

#[derive(Debug, thiserror::Error)]
#[error("could not determine the user's application data folder")]
pub struct NoAppDataDir;

/// The settings file: `%APPDATA%\XLiveRust\config.json`.
pub fn config_file() -> Result<PathBuf, NoAppDataDir> {
    let dirs = directories::BaseDirs::new().ok_or(NoAppDataDir)?;
    Ok(dirs.config_dir().join(APP_DIR_NAME).join("config.json"))
}

/// The app's rolling log files: `%LOCALAPPDATA%\XLiveRust\logs`.
pub fn log_dir() -> Result<PathBuf, NoAppDataDir> {
    let dirs = directories::BaseDirs::new().ok_or(NoAppDataDir)?;
    Ok(dirs.data_local_dir().join(APP_DIR_NAME).join("logs"))
}
