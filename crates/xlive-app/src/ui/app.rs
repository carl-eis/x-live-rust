//! The main window and its menu.

use std::process::Command;

use slint::ComponentHandle as _;
use xlive_core::{APP_DISPLAY_NAME, paths};

use super::generated::MainWindow;
use super::message;

/// Runs the window until the user closes it.
pub(crate) fn run() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;

    ui.on_quit(|| {
        if let Err(e) = slint::quit_event_loop() {
            tracing::error!(error = %e, "could not quit");
        }
    });
    let weak = ui.as_weak();
    ui.on_open_logs(move || {
        if let (Some(ui), Err(e)) = (weak.upgrade(), open_logs()) {
            message::inform(&ui, "Open logs folder", &format!("{e:#}"));
        }
    });
    let weak = ui.as_weak();
    ui.on_about(move || {
        if let Some(ui) = weak.upgrade() {
            about(&ui);
        }
    });

    ui.run()
}

fn open_logs() -> anyhow::Result<()> {
    Command::new("explorer.exe")
        .arg(paths::log_dir()?)
        .spawn()?;
    Ok(())
}

fn about(ui: &MainWindow) {
    message::inform(
        ui,
        &format!("About {APP_DISPLAY_NAME}"),
        &format!(
            "{APP_DISPLAY_NAME} {}\n\n\
             Splits and merges X-Live multitrack sessions.\n\n\
             Based on X32Xlive_Wav and X32Wav_Xlive by Patrick-Gilles Maillot.\n\
             Interface made with Slint (https://slint.dev).\n\n\
             Free software under the GNU GPL, version 3 or later, with no warranty.",
            env!("CARGO_PKG_VERSION")
        ),
    );
}
