//! Messages shown as a sheet over the window.

use slint::ComponentHandle as _;

use super::generated::{MainWindow, MessageDialog};

/// Shows `text` with an OK button.
pub(crate) fn inform(ui: &MainWindow, title: &str, text: &str) {
    let dialog = ui.global::<MessageDialog>();
    dialog.set_title(title.into());
    dialog.set_text(text.into());
    dialog.set_open(true);
}
