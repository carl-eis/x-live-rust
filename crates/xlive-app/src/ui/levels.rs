//! The level of each channel in the channel table, so the user can see which channels hold anything
//! before naming them, and which ones "skip silent" will leave out.
//!
//! The levels are of one session: the one in the player, or else the first ticked one. The waveform
//! scan (`overview.rs`) reads a part of it, and playing it raises the levels to what was heard.

use std::collections::HashMap;
use std::path::PathBuf;

use slint::{ComponentHandle as _, Model as _};
use xlive_core::playback::Levels;
use xlive_core::sample::peak_dbfs;
use xlive_core::split;

use super::app::App;
use super::generated::SplitState;
use super::{overview, player, split_tab};

/// The lowest level the meters show.
const FLOOR_DBFS: f64 = -90.0;

#[derive(Default)]
pub(crate) struct LevelsState {
    /// Every session measured so far.
    found: HashMap<PathBuf, Levels>,
    /// The session the table shows.
    shown: Option<PathBuf>,
}

/// Shows the levels and waveforms of the session in the player, or else the first ticked one, and
/// scans it if that hasn't been done. Called when either may have changed.
pub(crate) fn refresh(app: &App) {
    let target = player::loaded_folder(app).or_else(|| app.split.first_selected());
    app.split.levels.borrow_mut().shown.clone_from(&target);
    overview::ensure(app, target.as_ref());
    show(app);
    overview::draw_waves(app);
    overview::draw_seek(app);
}

/// The session the table shows.
pub(crate) fn shown(app: &App) -> Option<PathBuf> {
    app.split.levels.borrow().shown.clone()
}

/// Takes in the levels the waveform scan found in `folder` so far.
pub(crate) fn scanned(app: &App, folder: &PathBuf, levels: Levels) {
    let shown = {
        let mut state = app.split.levels.borrow_mut();
        let entry = state.found.entry(folder.clone()).or_default();
        // Playing may have found higher peaks already.
        let mut merged = levels;
        merged.raise(&entry.peaks);
        if merged.peaks.len() < entry.peaks.len() {
            merged.peaks = entry.peaks.clone();
        }
        let changed = *entry != merged;
        *entry = merged;
        changed && state.shown.as_ref() == Some(folder)
    };
    if shown {
        show(app);
    }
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
