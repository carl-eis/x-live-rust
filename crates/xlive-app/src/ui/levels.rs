//! The level of each channel in the channel table, so the user can see which channels hold anything
//! before naming them, and which ones "skip silent" will leave out.
//!
//! The levels are of one session: the one in the player, or else the first ticked one. The waveform
//! scan (`overview.rs`) reads a part of it, and playing it raises the levels to what was heard.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};
use xlive_core::playback::Levels;
use xlive_core::sample::peak_dbfs;
use xlive_core::split;

use super::app::App;
use super::generated::{ChannelRow, SplitState};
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

    let complete = levels.is_some_and(|levels| levels.complete);
    let known = !peaks.is_empty();
    let shown = state.shown.clone();
    drop(state);
    describe(
        app,
        &split_state,
        shown.as_deref(),
        known,
        complete,
        recorded,
    );
    split_tab::check_name_target(app);
}

/// The texts around the channel table: where the levels come from, which channels are silent or
/// hidden, and what the split makes.
fn describe(
    app: &App,
    state: &SplitState<'_>,
    shown: Option<&Path>,
    known: bool,
    complete: bool,
    recorded: usize,
) {
    let rows: Vec<ChannelRow> = app.split.channels.iter().collect();
    let in_table: Vec<&ChannelRow> = rows.iter().filter(|row| row.recorded).collect();
    let silent: Vec<SharedString> = in_table
        .iter()
        .filter(|row| row.silent)
        .map(|row| format!("{:02}", row.number).into())
        .collect();
    let heading = if silent.is_empty() && !known {
        plural(in_table.len(), "channel")
    } else {
        format!(
            "{} with sound",
            plural(in_table.len() - silent.len(), "channel")
        )
    };
    state.set_channels_heading(heading.into());
    state.set_silent_numbers(ModelRc::new(VecModel::from(silent)));

    let (name, reason) = match shown {
        Some(folder) => {
            let reason = if player::loaded_folder(app).as_deref() == Some(folder) {
                "the recording that's playing"
            } else {
                "the first ticked recording"
            };
            (app.split.title_of(folder), reason)
        }
        None => (String::new(), ""),
    };
    state.set_levels_name(name.into());
    state.set_levels_reason(reason.into());

    let selected = split_tab::selected_count(app);
    let mut note = Vec::new();
    if recorded > 0 && recorded < rows.len() {
        let these = if selected == 1 {
            "This recording has"
        } else {
            "These recordings have"
        };
        note.push(format!(
            "{these} {recorded} channels, so {}–{} are hidden.",
            recorded + 1,
            rows.len()
        ));
    }
    if shown.is_some() && !known {
        note.push("Reading the levels...".to_owned());
    } else if shown.is_some() && !complete {
        note.push(
            "Levels come from a quick scan, so real peaks can be a little higher.".to_owned(),
        );
    }
    state.set_channels_note(note.join(" ").into());

    let title = match selected {
        0 => String::new(),
        1 => "1 folder, for the recording".to_owned(),
        count => format!("{count} folders, one per recording"),
    };
    state.set_outcome_title(title.into());
    let text = match shown {
        Some(folder) if selected > 0 => outcome(app, folder, &rows),
        _ => String::new(),
    };
    state.set_outcome_text(text.into());
}

/// `King of Kings: 5 files (1+2 as one stereo file), 10 silent channels left out`.
fn outcome(app: &App, folder: &Path, rows: &[ChannelRow]) -> String {
    let count = app.split.channels_of(folder).unwrap_or(0).min(rows.len());
    let rows = &rows[..count];
    let mut files = 0;
    let mut pairs = Vec::new();
    let mut silent = 0;
    for (index, row) in rows.iter().enumerate() {
        if !row.extract || row.right_side {
            continue;
        }
        let pair = row.stereo && index + 1 < count;
        if row.silent {
            silent += if pair { 2 } else { 1 };
            continue;
        }
        files += 1;
        if pair {
            pairs.push(format!("{}+{}", row.number, row.number + 1));
        }
    }
    let mut text = format!("{}: {}", app.split.title_of(folder), plural(files, "file"));
    match pairs.len() {
        0 => {}
        1 => text.push_str(&format!(" ({} as one stereo file)", pairs[0])),
        _ => text.push_str(&format!(" ({} as stereo files)", pairs.join(", "))),
    }
    if silent > 0 {
        text.push_str(&format!(", {} left out", plural(silent, "silent channel")));
    }
    text
}

/// `1 file`, `5 files`.
fn plural(count: usize, what: &str) -> String {
    if count == 1 {
        format!("1 {what}")
    } else {
        format!("{count} {what}s")
    }
}
