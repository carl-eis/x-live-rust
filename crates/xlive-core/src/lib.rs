//! Everything in X-Live Rust that isn't the window.
//!
//! - [`session`]: session IDs, `SE_LOG.BIN`, and finding sessions in a folder.
//! - [`wav`]: WAV and RF64 reading and writing, and the X-Live take header.
//! - [`sample`]: conversion between X-Live samples and other sample formats.
//! - [`paths`]: standard per-user folders.
//! - [`logging`]: rolling-file `tracing` setup and a panic hook.
//!
//! Split and merge follow in later phases (`docs/01-plan.md`).

pub mod logging;
pub mod paths;
pub mod sample;
pub mod session;
pub mod wav;

#[cfg(test)]
mod fixtures;

/// The app's name, as shown to the user.
pub const APP_DISPLAY_NAME: &str = "X-Live Rust";
