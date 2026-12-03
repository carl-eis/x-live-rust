//! The system's folder picker.

use std::path::Path;

use slint::ComponentHandle as _;

use super::generated::MainWindow;

/// Asks for a folder, starting at `current` if it exists.
pub(crate) async fn pick_folder(ui: &MainWindow, title: &str, current: &str) -> Option<String> {
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title(title)
        .set_parent(&ui.window().window_handle());
    if Path::new(current).is_dir() {
        dialog = dialog.set_directory(current);
    }
    let folder = dialog.pick_folder().await?;
    Some(folder.path().display().to_string())
}
