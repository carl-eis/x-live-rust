//! The level of each channel in the channel table, so the user can see which channels hold anything
//! before naming them, and which ones "skip silent" will leave out.
//!
//! The levels are of one session: the one in the player, or else the first ticked one. A quick scan
//! on another thread reads a part of it, and playing it raises the levels to what was heard.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use slint::{ComponentHandle as _, Model as _};
use xlive_core::playback::{self, Levels};
use xlive_core::sample::peak_dbfs;
use xlive_core::session::Session;
use xlive_core::split;

use super::app::{App, on_ui_thread};
use super::generated::SplitState;
use super::{player, split_tab};

/// Pieces of 4096 frames read by the quick scan: all of a session up to about 22 s at 48 kHz, and at
/// most 64 MB of a 16-channel one, which a slow card reads in a few seconds.
const SCAN_READS: usize = 256;
/// The lowest level the meters show.
const FLOOR_DBFS: f64 = -90.0;

#[derive(Default)]
pub(crate) struct LevelsState {
    /// Every session measured so far.
    found: HashMap<PathBuf, Levels>,
    /// The session the table shows.
    shown: Option<PathBuf>,
    /// The session being scanned, and how to stop it.
    scanning: Option<(PathBuf, Arc<AtomicBool>)>,
}

/// Shows the levels of the session in the player, or else the first ticked one, and scans it if
/// that hasn't been done. Called when either may have changed.
pub(crate) fn refresh(app: &App) {
    let target = player::loaded_folder(app).or_else(|| app.split.first_selected());
    let start = {
        let mut state = app.split.levels.borrow_mut();
        state.shown.clone_from(&target);
        let scanning = state.scanning.as_ref().map(|(folder, _)| folder);
        match &target {
            Some(folder) if !state.found.contains_key(folder) && scanning != Some(folder) => {
                if let Some((_, stop)) = state.scanning.take() {
                    stop.store(true, Ordering::Relaxed);
                }
                let stop = Arc::new(AtomicBool::new(false));
                state.scanning = Some((folder.clone(), stop.clone()));
                Some((folder.clone(), stop))
            }
            _ => None,
        }
    };
    if let Some((folder, stop)) = start {
        scan(folder, stop);
    }
    show(app);
}

/// Scans on another thread, because a card can be slow.
fn scan(folder: PathBuf, stop: Arc<AtomicBool>) {
    thread::spawn(move || {
        let cancelled = || stop.load(Ordering::Relaxed);
        let result = Session::open(&folder)
            .map_err(|e| e.to_string())
            .and_then(|session| {
                playback::scan_levels(&session, SCAN_READS, &cancelled).map_err(|e| e.to_string())
            });
        on_ui_thread(move |app| {
            let mut state = app.split.levels.borrow_mut();
            if state.scanning.as_ref().is_some_and(|(f, _)| *f == folder) {
                state.scanning = None;
            }
            match result {
                Ok(Some(levels)) => {
                    // Playing may have found higher peaks already.
                    let entry = state.found.entry(folder).or_default();
                    let mut merged = levels;
                    merged.raise(&entry.peaks);
                    *entry = merged;
                }
                Ok(None) => return,
                Err(e) => {
                    tracing::info!(folder = %folder.display(), error = %e, "levels not scanned");
                    state.found.insert(folder, Levels::default());
                }
            }
            drop(state);
            show(app);
        });
    });
}

/// Raises the levels of the session in `folder` to what the player has read.
pub(crate) fn raise(app: &App, folder: &PathBuf, peaks: &[u32]) {
    let mut state = app.split.levels.borrow_mut();
    let shown = state.shown.as_ref() == Some(folder);
    let levels = state.found.entry(folder.clone()).or_default();
    if levels.peaks.len() < peaks.len() {
        levels.peaks.resize(peaks.len(), 0);
    }
    let changed = levels.raise(peaks);
    drop(state);
    if changed && shown {
        show(app);
    }
}

/// Fills in each channel row's level, whether it is silent, and whether a ticked session has it.
pub(crate) fn show(app: &App) {
    let Some(ui) = app.ui() else { return };
    let split_state = ui.global::<SplitState>();
    let state = app.split.levels.borrow();
    let levels = state
        .shown
        .as_ref()
        .and_then(|folder| state.found.get(folder));
    let peaks = levels.map_or(&[][..], |levels| &levels.peaks[..]);
    let threshold = split_state
        .get_skip_silent()
        .then(|| split_tab::parse_dbfs(&split_state.get_silence()))
        .flatten();
    let recorded = app.split.max_selected_channels();

    let setup = app.split.channel_setup();
    let right_sides = split::right_sides(&setup);
    for (index, row) in app.split.channels.iter().enumerate() {
        let new = {
            let mut row = row.clone();
            row.recorded = recorded == 0 || index < recorded;
            match peaks.get(index) {
                Some(&peak) => {
                    let dbfs = peak_dbfs(peak);
                    row.level = ((dbfs - FLOOR_DBFS) / -FLOOR_DBFS).clamp(0.0, 1.0) as f32;
                    row.level_text = if dbfs.is_finite() {
                        format!("{dbfs:.0} dB").into()
                    } else {
                        "no signal".into()
                    };
                    // A pair is kept if either side has signal.
                    let pair = if right_sides[index] {
                        Some(index - 1)
                    } else if setup[index].extract && setup[index].stereo {
                        Some(index + 1)
                    } else {
                        None
                    };
                    let other = pair.and_then(|i| peaks.get(i)).copied().unwrap_or(0);
                    let loudest = peak_dbfs(peak.max(other));
                    row.silent = threshold.is_some_and(|limit| loudest < limit);
                }
                None => {
                    row.level = -1.0;
                    row.level_text = "".into();
                    row.silent = false;
                }
            }
            row
        };
        if new != row {
            app.split.channels.set_row_data(index, new);
        }
    }

    let text = match (&state.shown, levels) {
        (None, _) => String::new(),
        (Some(folder), None) => format!("Reading the levels of {}...", app.split.title_of(folder)),
        (Some(_), Some(levels)) if levels.peaks.is_empty() => String::new(),
        (Some(folder), Some(levels)) if levels.complete => {
            format!("Levels of {}.", app.split.title_of(folder))
        }
        (Some(folder), Some(_)) => format!(
            "Levels of {}, from a quick scan (and what was played): the real peaks may be higher.",
            app.split.title_of(folder)
        ),
    };
    split_state.set_levels_text(text.into());
}
