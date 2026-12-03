//! The main window, its menu, and starting and stopping the app.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::process::Command;
use std::rc::{Rc, Weak};

use slint::{CloseRequestResponse, ComponentHandle as _};
use xlive_core::config::{Config, ConfigStore};
use xlive_core::{APP_DISPLAY_NAME, paths};

use super::generated::{JobState, MainWindow};
use super::message::{self, Dialogs};
use super::split_tab::{self, SplitTab};

/// Everything the window's callbacks need. Lives on the UI thread.
pub(crate) struct App {
    ui: slint::Weak<MainWindow>,
    store: ConfigStore,
    pub(crate) config: RefCell<Config>,
    pub(crate) dialogs: Dialogs,
    pub(crate) split: SplitTab,
    /// The user wants to quit as soon as the cancelled job has cleaned up.
    quitting: Cell<bool>,
}

thread_local! {
    /// The running app, for results that arrive from other threads through the event loop.
    static CURRENT: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
}

/// Runs `f` on the UI thread with the app, if it is still running. Can be called from any thread.
pub(crate) fn on_ui_thread(f: impl FnOnce(&Rc<App>) + Send + 'static) {
    let result = slint::invoke_from_event_loop(move || {
        let app = CURRENT.with(|current| current.borrow().upgrade());
        if let Some(app) = app {
            f(&app);
        }
    });
    if let Err(e) = result {
        tracing::debug!(error = %e, "the window is already closed");
    }
}

/// Runs the window until the user closes it.
pub(crate) fn run() -> anyhow::Result<()> {
    let ui = MainWindow::new()?;
    let store = ConfigStore::new(paths::config_file()?);
    let (config, config_error) = store.load_or_default();
    let app = Rc::new(App {
        ui: ui.as_weak(),
        store,
        config: RefCell::new(config),
        dialogs: Dialogs::default(),
        split: SplitTab::default(),
        quitting: Cell::new(false),
    });
    CURRENT.with(|current| *current.borrow_mut() = Rc::downgrade(&app));

    connect_menu(&app, &ui);
    message::connect(&app);
    split_tab::connect(&app, &ui);
    if let Some(e) = config_error {
        tracing::warn!(error = %e, "using default settings");
        let text = format!(
            "{e}\n\nThe app starts with default settings. The old file is kept as config.json.bad."
        );
        message::inform(&app, "Settings", &text);
    }

    ui.run()?;
    // Only still running if the event loop ended in an unusual way, such as Windows shutting down.
    app.split.stop_and_wait();
    split_tab::remember(&app, &ui);
    if let Err(e) = app.store.save(&app.config.borrow()) {
        tracing::error!(error = %e, "could not save the settings");
    }
    Ok(())
}

impl App {
    /// The window, unless it is being destroyed.
    pub(crate) fn ui(&self) -> Option<MainWindow> {
        self.ui.upgrade()
    }

    /// Saves the settings and tells the user if that fails.
    pub(crate) fn save_config(&self) {
        let result = self.store.save(&self.config.borrow());
        if let Err(e) = result {
            tracing::error!(error = %e, "could not save the settings");
            message::inform(self, "Settings", &format!("Settings not saved: {e}"));
        }
    }

    /// Quits, after asking if a job is running. Returns whether the window may close now.
    fn request_quit(self: &Rc<Self>) -> bool {
        if !self.split.running() {
            return true;
        }
        let me = Rc::downgrade(self);
        let text = "A split is still running. Stop it and quit? The session being split is \
                    removed from the output folder; finished sessions are kept.";
        message::ask(self, "Quit", text, move || {
            let Some(app) = me.upgrade() else { return };
            if app.split.running() {
                app.quitting.set(true);
                app.cancel_job();
            } else {
                quit();
            }
        });
        false
    }

    fn cancel_job(&self) {
        self.split.cancel();
        if let Some(ui) = self.ui() {
            ui.global::<JobState>().set_cancelling(true);
        }
    }

    /// Called when a job has ended. Returns whether the app is quitting, so nothing needs to be
    /// shown.
    pub(crate) fn job_ended(&self) -> bool {
        if let Some(ui) = self.ui() {
            ui.global::<JobState>().set_running(false);
        }
        if self.quitting.get() {
            quit();
        }
        self.quitting.get()
    }
}

fn quit() {
    if let Err(e) = slint::quit_event_loop() {
        tracing::error!(error = %e, "could not quit");
    }
}

fn connect_menu(app: &Rc<App>, ui: &MainWindow) {
    let me = Rc::downgrade(app);
    ui.window().on_close_requested(move || {
        if me.upgrade().is_none_or(|app| app.request_quit()) {
            CloseRequestResponse::HideWindow
        } else {
            CloseRequestResponse::KeepWindowShown
        }
    });
    let me = Rc::downgrade(app);
    ui.on_quit(move || {
        if me.upgrade().is_none_or(|app| app.request_quit()) {
            quit();
        }
    });
    let me = Rc::downgrade(app);
    ui.on_open_logs(move || {
        let Some(app) = me.upgrade() else { return };
        let result = paths::log_dir()
            .map_err(anyhow::Error::from)
            .and_then(|dir| open_folder(&dir));
        if let Err(e) = result {
            message::inform(&app, "Open logs folder", &format!("{e:#}"));
        }
    });
    let me = Rc::downgrade(app);
    ui.on_about(move || {
        if let Some(app) = me.upgrade() {
            about(&app);
        }
    });
    let me = Rc::downgrade(app);
    ui.global::<JobState>().on_cancel(move || {
        if let Some(app) = me.upgrade() {
            app.cancel_job();
        }
    });
}

/// Shows a folder in Explorer.
pub(crate) fn open_folder(folder: &Path) -> anyhow::Result<()> {
    Command::new("explorer.exe").arg(folder).spawn()?;
    Ok(())
}

fn about(app: &App) {
    message::inform(
        app,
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
