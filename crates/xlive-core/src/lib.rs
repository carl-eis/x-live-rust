//! Everything in X-Live Rust that isn't the window.
//!
//! - [`session`]: session IDs, `SE_LOG.BIN`, and finding sessions in a folder.
//! - [`wav`]: WAV and RF64 reading and writing, and the X-Live take header.
//! - [`sample`]: conversion between X-Live samples and other sample formats.
//! - [`split`]: the split job.
//! - [`merge`]: the merge job.
//! - [`playback`]: a session as stereo audio, for listening.
//! - [`overview`]: the loudness of each channel over a session, for waveforms and levels.
//! - [`scene`]: channel names from X32 scene files.
//! - [`job`]: progress and cancelling.
//! - [`names`]: safe and unique file names.
//! - [`markers`]: markers as text, both ways.
//! - [`config`]: settings and presets.
//! - [`paths`]: standard per-user folders.
//! - [`logging`]: rolling-file `tracing` setup and a panic hook.

pub mod config;
pub mod job;
pub mod logging;
pub mod markers;
pub mod merge;
pub mod names;
pub mod overview;
pub mod paths;
pub mod playback;
pub mod sample;
pub mod scene;
pub mod session;
pub mod split;
pub mod wav;

#[cfg(test)]
mod fixtures;

/// The app's name, as shown to the user.
pub const APP_DISPLAY_NAME: &str = "X-Live Rust";
