//! The main window, its menu, and starting and stopping the app.

use std::cell::{Cell, RefCell};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use slint::{CloseRequestResponse, ComponentHandle as _};
use xlive_core::config::{Config, ConfigStore};
use xlive_core::job::{CancelFlag, Progress};
use xlive_core::{APP_DISPLAY_NAME, paths};

use super::generated::{JobState, MainWindow, SummaryDialog};
use super::merge_tab::{self, MergeTab};
use super::message::{self, Dialogs};
use super::overview;
use super::player::{self, Player};
use super::split_tab::{self, SplitTab};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Everything the window's callbacks need. Lives on the UI thread.
pub(crate) struct App {
    ui: slint::Weak<MainWindow>,
    store: ConfigStore,
    pub(crate) config: RefCell<Config>,
    pub(crate) dialogs: Dialogs,
    pub(crate) split: SplitTab,
    pub(crate) merge: MergeTab,
    pub(crate) player: Player,
    /// The one job that may run, split or merge.
    job: RefCell<Option<Job>>,
    /// The folder "Open output folder" in the summary opens.
    pub(crate) last_output: RefCell<PathBuf>,
    /// The user wants to quit as soon as the cancelled job has cleaned up.
    quitting: Cell<bool>,
}

struct Job {
    cancel: Arc<CancelFlag>,
    thread: JoinHandle<()>,
    /// Asks whether to stop the job and quit.
    quit_question: &'static str,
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

/// The window, from code that has no app at hand. Only on the UI thread.
pub(crate) fn current_ui() -> Option<MainWindow> {
    CURRENT.with(|current| current.borrow().upgrade())?.ui()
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
        merge: MergeTab::default(),
        player: Player::default(),
        job: RefCell::new(None),
        last_output: RefCell::default(),
        quitting: Cell::new(false),
    });
    CURRENT.with(|current| *current.borrow_mut() = Rc::downgrade(&app));

    connect_menu(&app, &ui);
    message::connect(&app);
    player::connect(&app, &ui);
    split_tab::connect(&app, &ui);
    overview::connect(&app);
    merge_tab::connect(&app, &ui);
    connect_summary(&app, &ui);
    if let Some(e) = config_error {
        tracing::warn!(error = %e, "using default settings");
        let text = format!(
            "{e}\n\nThe app starts with default settings. The old file is kept as config.json.bad."
        );
        message::inform(&app, "Settings", &text);
    }

    ui.run()?;
    player::close(&app);
    // Only still running if the event loop ended in an unusual way, such as Windows shutting down.
    app.stop_and_wait();
    split_tab::remember(&app, &ui);
    merge_tab::remember(&app, &ui);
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
        let Some(question) = self.job.borrow().as_ref().map(|job| job.quit_question) else {
            return true;
        };
        let me = Rc::downgrade(self);
        message::ask(self, "Quit", question, move || {
            let Some(app) = me.upgrade() else { return };
            if app.running() {
                app.quitting.set(true);
                app.cancel_job();
            } else {
                quit();
            }
        });
        false
    }

    pub(crate) fn running(&self) -> bool {
        self.job.borrow().is_some()
    }

    fn cancel_job(&self) {
        if let Some(job) = &*self.job.borrow() {
            job.cancel.cancel();
        }
        if let Some(ui) = self.ui() {
            ui.global::<JobState>().set_cancelling(true);
        }
    }

    /// Cancels a running job and waits until it has cleaned up.
    fn stop_and_wait(&self) {
        if let Some(job) = self.job.borrow_mut().take() {
            job.cancel.cancel();
            // The thread catches panics itself.
            let _ = job.thread.join();
        }
    }

    /// Runs `work` on its own thread, with progress shown at the bottom of the window. Then `done`
    /// gets its result on the UI thread, or `None` if it panicked. `done` isn't called if the app
    /// is quitting.
    pub(crate) fn start_job<R: Send + 'static>(
        &self,
        quit_question: &'static str,
        work: impl FnOnce(&CancelFlag, &mut dyn FnMut(Progress)) -> R + Send + 'static,
        done: impl FnOnce(&Rc<App>, Option<R>) + Send + 'static,
    ) {
        let Some(ui) = self.ui() else { return };
        if self.running() {
            return;
        }
        let job_state = ui.global::<JobState>();
        job_state.set_fraction(0.0);
        job_state.set_text("Starting...".into());
        job_state.set_cancelling(false);
        job_state.set_running(true);

        let cancel = Arc::new(CancelFlag::default());
        let flag = cancel.clone();
        let thread = thread::spawn(move || {
            let mut last = None;
            let mut progress = |progress: Progress| {
                if last.is_none_or(|last: Instant| last.elapsed() >= PROGRESS_INTERVAL) {
                    last = Some(Instant::now());
                    on_ui_thread(move |app| app.show_progress(&progress));
                }
            };
            let result = panic::catch_unwind(AssertUnwindSafe(|| work(&flag, &mut progress)));
            on_ui_thread(move |app| {
                app.stop_and_wait();
                if !app.job_ended() {
                    done(app, result.ok());
                }
            });
        });
        *self.job.borrow_mut() = Some(Job {
            cancel,
            thread,
            quit_question,
        });
    }

    fn show_progress(&self, progress: &Progress) {
        if let Some(ui) = self.ui() {
            let state = ui.global::<JobState>();
            state.set_fraction(progress.fraction());
            state.set_text(progress.current.as_str().into());
        }
    }

    /// Called when a job has ended. Returns whether the app is quitting, so nothing needs to be
    /// shown.
    fn job_ended(&self) -> bool {
        if let Some(ui) = self.ui() {
            ui.global::<JobState>().set_running(false);
        }
        if self.quitting.get() {
            quit();
        }
        self.quitting.get()
    }

    /// Shows what a job did, with a button that opens `output`.
    pub(crate) fn show_summary(&self, title: &str, text: &str, output: PathBuf) {
        let Some(ui) = self.ui() else { return };
        *self.last_output.borrow_mut() = output;
        let dialog = ui.global::<SummaryDialog>();
        dialog.set_title(title.into());
        dialog.set_text(text.into());
        dialog.set_open(true);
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
    ui.on_shortcuts(move || {
        if let Some(app) = me.upgrade() {
            message::inform(&app, "Keyboard shortcuts", SHORTCUTS);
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

fn connect_summary(app: &Rc<App>, ui: &MainWindow) {
    let me = Rc::downgrade(app);
    ui.global::<SummaryDialog>().on_open_output(move || {
        let Some(app) = me.upgrade() else { return };
        let result = open_folder(&app.last_output.borrow());
        if let Err(e) = result {
            message::inform(&app, "Open output folder", &format!("{e:#}"));
        }
    });
}

/// Shows a folder in Explorer.
pub(crate) fn open_folder(folder: &Path) -> anyhow::Result<()> {
    Command::new("explorer.exe").arg(folder).spawn()?;
    Ok(())
}

/// The keys, for the Keyboard shortcuts button.
const SHORTCUTS: &str = "Space: play or pause\n\
     Up and Down: solo the channel above or below\n\
     Left and Right: move 5 s, when the seek bar has the focus\n\
     Home and End: go to the start or the end, when the seek bar has the focus\n\
     Ctrl+O: choose the recordings folder (Split) or add files (Merge)\n\
     F5: read the recordings folder again\n\
     Ctrl+Enter: split or merge\n\
     Esc: close a dialog\n\n\
     Keys go to a text field first while you type in it, so Space, Up and Down only work \
     outside text fields.";

fn about(app: &App) {
    message::inform(
        app,
        &format!("About {APP_DISPLAY_NAME}"),
        &format!(
            "{APP_DISPLAY_NAME} {}\n\n\
             Splits and merges X-Live multitrack recordings.\n\n\
             Based on X32Xlive_Wav and X32Wav_Xlive by Patrick-Gilles Maillot.\n\
             Interface made with Slint (https://slint.dev).\n\n\
             Free software under the GNU GPL, version 3 or later, with no warranty.",
            env!("CARGO_PKG_VERSION")
        ),
    );
}
