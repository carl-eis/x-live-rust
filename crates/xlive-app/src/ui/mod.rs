//! The interface, built with Slint. Layout is in `ui/*.slint`; this module fills in the
//! properties and handles the callbacks. Everything here runs on the UI thread.

mod app;
mod files;
mod levels;
mod merge_tab;
mod message;
mod overview;
mod player;
mod split_tab;

/// The Rust API generated from `ui/app.slint`.
#[allow(
    unreachable_pub,
    missing_debug_implementations,
    clippy::all,
    clippy::todo,
    clippy::dbg_macro,
    clippy::print_stdout,
    clippy::undocumented_unsafe_blocks
)]
mod generated {
    slint::include_modules!();
}

pub(crate) use app::run;

/// Tells the user why the app can't start, in a message box (the release build has no
/// console). Used when there is no window.
pub(crate) fn fatal_error(message: &str) {
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(xlive_core::APP_DISPLAY_NAME)
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}
