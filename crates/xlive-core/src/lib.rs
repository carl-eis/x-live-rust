//! Everything in X-Live Rust that isn't the window.
//!
//! - [`paths`]: standard per-user folders.
//! - [`logging`]: rolling-file `tracing` setup and a panic hook.
//!
//! The session format, split and merge follow in later phases (`docs/01-plan.md`).

pub mod logging;
pub mod paths;

/// The app's name, as shown to the user.
pub const APP_DISPLAY_NAME: &str = "X-Live Rust";
