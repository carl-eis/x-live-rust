//! The system's file and folder pickers.

use std::path::{Path, PathBuf};

use slint::ComponentHandle as _;

use super::generated::MainWindow;

/// File types for a picker: a name and its extensions.
pub(crate) type Filters<'a> = [(&'a str, &'a [&'a str])];

fn dialog(ui: &MainWindow, title: &str) -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new()
        .set_title(title)
        .set_parent(&ui.window().window_handle())
}

fn with_filters(mut dialog: rfd::AsyncFileDialog, filters: &Filters<'_>) -> rfd::AsyncFileDialog {
    for (name, extensions) in filters {
        dialog = dialog.add_filter(*name, extensions);
    }
    dialog
}

/// Asks for a folder, starting at `current` if it exists.
pub(crate) async fn pick_folder(ui: &MainWindow, title: &str, current: &str) -> Option<String> {
    let mut dialog = dialog(ui, title);
    if Path::new(current).is_dir() {
        dialog = dialog.set_directory(current);
    }
    let folder = dialog.pick_folder().await?;
    Some(folder.path().display().to_string())
}

/// Asks for one file.
pub(crate) async fn pick_file(
    ui: &MainWindow,
    title: &str,
    filters: &Filters<'_>,
) -> Option<PathBuf> {
    let file = with_filters(dialog(ui, title), filters).pick_file().await?;
    Some(file.path().to_owned())
}

/// Asks for any number of files, starting in `folder` if it exists.
pub(crate) async fn pick_files(
    ui: &MainWindow,
    title: &str,
    filters: &Filters<'_>,
    folder: &Path,
) -> Vec<PathBuf> {
    let mut dialog = with_filters(dialog(ui, title), filters);
    if folder.is_dir() {
        dialog = dialog.set_directory(folder);
    }
    let files = dialog.pick_files().await.unwrap_or_default();
    files.iter().map(|file| file.path().to_owned()).collect()
}
