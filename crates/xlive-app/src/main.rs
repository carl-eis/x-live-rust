//! `xlive-rust.exe`: opens the window.

// A release build is a windowed program without a console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use std::process::ExitCode;

use anyhow::Context as _;
use xlive_core::{logging, paths};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %format!("{e:#}"), "fatal error");
            // A windowed app has no console to print to.
            ui::fatal_error(&format!("{e:#}"));
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let _log = logging::init(&paths::log_dir()?, cfg!(debug_assertions))
        .context("could not start logging")?;
    ui::run().context("could not open the window")
}
