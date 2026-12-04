//! The Split tab: the session list, channel setup, presets, renaming, and running the split.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;

use chrono::{Datelike as _, Local, NaiveDate, NaiveDateTime};
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};
use xlive_core::config::SplitConfig;
use xlive_core::sample::SampleFormat;
use xlive_core::scene::Scene;
use xlive_core::session::{self, FoundSession, Session, SessionName};
use xlive_core::split::{
    self, ChannelSetup, MAX_CHANNELS, SessionJob, SplitError, SplitReport, SplitSettings,
};

use super::app::{App, on_ui_thread};
use super::generated::{ChannelRow, MainWindow, PlayerState, SessionRow, SplitState};
use super::levels::{self, LevelsState};
use super::overview::OverviewState;
use super::{files, message, player};

const BIT_DEPTHS: [u16; 4] = [8, 16, 24, 32];
/// The entry above the presets, for when none is chosen.
const NO_PRESET: &str = "No preset";
/// Names one click puts in a channel's name field.
const QUICK_NAMES: [&str; 10] = [
    "Vocal",
    "Backing vocal",
    "Keys",
    "Acoustic",
    "Electric",
    "Bass",
    "Kick",
    "Snare",
    "Overheads",
    "Talkback",
];
/// What a session without a name is called.
pub(super) const UNTITLED: &str = "Untitled recording";

#[derive(Default)]
pub(crate) struct SplitTab {
    sessions: Rc<VecModel<SessionRow>>,
    /// The folder of each row in `sessions`.
    folders: RefCell<Vec<PathBuf>>,
    /// The channel count of each row in `sessions`, or 0 if it is damaged.
    channel_counts: RefCell<Vec<u16>>,
    /// The date and time of each row in `sessions`, if it is known.
    times: RefCell<Vec<Option<NaiveDateTime>>>,
    /// The channel setup of the open recording.
    pub(super) channels: Rc<VecModel<ChannelRow>>,
    /// The recording whose channels the table shows.
    open: RefCell<Option<PathBuf>>,
    /// The folder name of the recording to open when it is listed: the one opened last, also
    /// while the list is read again.
    wanted: RefCell<String>,
    /// The channel setup of each recording, by [`recording_key`]. The open recording's is in the
    /// table instead.
    setups: RefCell<BTreeMap<String, Vec<ChannelSetup>>>,
    /// Counts scans, so that the result of an outdated one is ignored.
    scan: Cell<u64>,
    /// The user chose the channel quick names go to, by clicking its name field or a quick name.
    /// Otherwise they go to the first channel without a name.
    name_target_chosen: Cell<bool>,
    pub(super) levels: RefCell<LevelsState>,
    pub(super) overview: RefCell<OverviewState>,
}

impl SplitTab {
    pub(super) fn channel_setup(&self) -> Vec<ChannelSetup> {
        let rows = self.channels.iter();
        rows.map(|row| ChannelSetup {
            extract: row.extract,
            name: row.name.trim().to_owned(),
            stereo: row.stereo,
        })
        .collect()
    }

    fn show_channels(&self, channels: &[ChannelSetup]) {
        let right_sides = split::right_sides(channels);
        let rows = (1..).zip(channels.iter().zip(right_sides));
        self.channels.set_vec(
            rows.map(|(number, (channel, right_side))| ChannelRow {
                number,
                extract: channel.extract,
                name: channel.name.as_str().into(),
                stereo: channel.stereo,
                right_side,
                // Filled in by `levels::show`.
                recorded: true,
                level: -1.0,
                level_text: SharedString::new(),
                silent: false,
            })
            .collect::<Vec<_>>(),
        );
    }

    fn update_right_sides(&self) {
        let right_sides = split::right_sides(&self.channel_setup());
        for (index, right_side) in right_sides.into_iter().enumerate() {
            if let Some(mut row) = self.channels.row_data(index)
                && row.right_side != right_side
            {
                row.right_side = right_side;
                self.channels.set_row_data(index, row);
            }
        }
    }

    /// The row of the session in `folder`, if it is listed.
    pub(super) fn row_of(&self, folder: &Path) -> Option<usize> {
        self.folders.borrow().iter().position(|f| f == folder)
    }

    /// The recording whose channels the table shows.
    pub(super) fn open_recording(&self) -> Option<PathBuf> {
        self.open.borrow().clone()
    }

    /// Whether the session in `folder` is ticked.
    pub(super) fn is_selected(&self, folder: &Path) -> bool {
        let row = self.row_of(folder).and_then(|i| self.sessions.row_data(i));
        row.is_some_and(|row| row.selected && row.usable)
    }

    /// The channel setup of the recording in `folder`: the table if it is open.
    pub(super) fn setup_of(&self, folder: &Path) -> Vec<ChannelSetup> {
        if self.open.borrow().as_deref() == Some(folder) {
            return self.channel_setup();
        }
        let setups = self.setups.borrow();
        setups
            .get(&recording_key(folder))
            .cloned()
            .unwrap_or_else(blank_setup)
    }

    /// Every recording's channel setup that differs from a blank one, the open one's included.
    fn all_setups(&self) -> BTreeMap<String, Vec<ChannelSetup>> {
        let mut setups = self.setups.borrow().clone();
        if let Some(open) = &*self.open.borrow() {
            setups.insert(recording_key(open), self.channel_setup());
        }
        let blank = blank_setup();
        setups.retain(|_, setup| *setup != blank);
        setups
    }

    /// The session's name, or for one without a name, its date and time.
    pub(super) fn title_of(&self, folder: &Path) -> String {
        let index = self.row_of(folder);
        let row = index.and_then(|i| self.sessions.row_data(i));
        let time = index.and_then(|i| self.times.borrow().get(i).copied().flatten());
        match (row, time) {
            (Some(row), _) if !row.name.is_empty() => row.name.into(),
            (Some(_), Some(time)) => format!("{UNTITLED} of {}", short_date(time)),
            (Some(row), None) => row.title.into(),
            (None, _) => folder.display().to_string(),
        }
    }

    /// The channel count of the session in `folder`, if it is listed and not damaged.
    pub(super) fn channels_of(&self, folder: &Path) -> Option<usize> {
        let index = self.row_of(folder)?;
        let count = self.channel_counts.borrow().get(index).copied()?;
        (count > 0).then_some(usize::from(count))
    }

    fn selected_folders(&self) -> Vec<PathBuf> {
        let folders = self.folders.borrow();
        let rows = self.sessions.iter().zip(&*folders);
        rows.filter(|(row, _)| row.selected && row.usable)
            .map(|(_, folder)| folder.clone())
            .collect()
    }
}

/// What a recording is known by in the settings: its folder's name, which the card makes from the
/// time it was recorded. It stays the same when the card is read from another drive or copied.
fn recording_key(folder: &Path) -> String {
    match folder.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => folder.display().to_string(),
    }
}

/// Every channel ticked, without a name or stereo pairs.
fn blank_setup() -> Vec<ChannelSetup> {
    vec![ChannelSetup::default(); MAX_CHANNELS]
}

/// Fills in the saved settings and wires the callbacks. Called once.
pub(crate) fn connect(app: &Rc<App>, ui: &MainWindow) {
    let state = ui.global::<SplitState>();
    state.set_sessions(ModelRc::from(app.split.sessions.clone()));
    state.set_channels(ModelRc::from(app.split.channels.clone()));
    let depths: Vec<SharedString> = BIT_DEPTHS.iter().map(|b| b.to_string().into()).collect();
    state.set_bit_depths(ModelRc::new(VecModel::from(depths)));
    let quick: Vec<SharedString> = QUICK_NAMES.iter().map(|&name| name.into()).collect();
    state.set_quick_names(ModelRc::new(VecModel::from(quick)));
    restore(app, &state);

    /// A callback that gets the app, and the window's arguments if there are any.
    macro_rules! on {
        ($setter:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {{
            let me = Rc::downgrade(app);
            state.$setter(move |$($arg),*| {
                if let Some($app) = me.upgrade() {
                    $body;
                }
            });
        }};
    }
    on!(on_browse_source, |app| browse(&app, Folder::Source));
    on!(on_browse_output, |app| browse(&app, Folder::Output));
    on!(on_scan, |app| scan(&app));
    on!(on_sessions_changed, |app| {
        count_selected(&app);
        levels::refresh(&app);
    });
    on!(on_select_sessions, |app, selected| {
        for (index, mut row) in app.split.sessions.iter().enumerate() {
            row.selected = selected && row.usable;
            app.split.sessions.set_row_data(index, row);
        }
        count_selected(&app);
        levels::refresh(&app);
    });
    on!(on_rename, |app, index| ask_new_name(&app, index));
    on!(on_open_session, |app, index| {
        let folder = app.split.folders.borrow().get(index as usize).cloned();
        if folder.is_some() {
            open_recording(&app, folder);
        }
    });
    on!(on_play_from, |app, fraction| {
        let index = app
            .split
            .open_recording()
            .and_then(|f| app.split.row_of(&f));
        if let Some(index) = index {
            play(&app, index, fraction);
        }
    });
    on!(on_channels_changed, |app| {
        app.split.update_right_sides();
        channels_changed(&app);
    });
    on!(on_set_stereo, |app, number, stereo| {
        set_stereo(&app, number, stereo)
    });
    on!(on_quick_name, |app, name| quick_name(&app, &name));
    on!(on_name_focused, |app, number| {
        if let Some(ui) = app.ui() {
            ui.global::<SplitState>().set_name_target(number);
            app.split.name_target_chosen.set(true);
        }
    });
    on!(on_select_channels, |app, extract| {
        let mut channels = app.split.channel_setup();
        for channel in &mut channels {
            channel.extract = extract;
        }
        app.split.show_channels(&channels);
        channels_changed(&app);
    });
    on!(on_silence_changed, |app| levels::show(&app));
    on!(on_preset_chosen, |app| apply_preset(&app));
    on!(on_save_preset, |app| ask_preset_name(&app));
    on!(on_delete_preset, |app| delete_preset(&app));
    on!(on_names_from_scene, |app| names_from_scene(&app));
    on!(on_split, |app| start(&app));

    let me = Rc::downgrade(app);
    ui.global::<PlayerState>().on_play_session(move |index| {
        if let Some(app) = me.upgrade() {
            play(&app, index as usize, 0.0);
        }
    });

    scan(app);
}

/// Opens the session in row `index` and plays it from `fraction` (0 to 1) of its length.
fn play(app: &Rc<App>, index: usize, fraction: f32) {
    let folder = app.split.folders.borrow().get(index).cloned();
    let (Some(folder), Some(row)) = (folder, app.split.sessions.row_data(index)) else {
        return;
    };
    open_recording(app, Some(folder.clone()));
    let title = match row.name.as_str() {
        "" => UNTITLED.into(),
        _ => row.name,
    };
    let time = app.split.times.borrow().get(index).copied().flatten();
    let subtitle = time.map(short_date).unwrap_or_default();
    player::load(app, folder, title, subtitle.into(), fraction);
}

/// Shows the channel setup of the recording in `folder` in the table, and keeps the one it showed.
fn open_recording(app: &App, folder: Option<PathBuf>) {
    if *app.split.open.borrow() == folder {
        return;
    }
    let table = app.split.channel_setup();
    let previous = app.split.open.replace(folder.clone());
    if let Some(previous) = previous {
        let key = recording_key(&previous);
        app.split.setups.borrow_mut().insert(key, table);
    }
    // From the stored ones: the table is the previous recording's.
    let setup = match &folder {
        Some(folder) => {
            let key = recording_key(folder);
            let stored = app.split.setups.borrow().get(&key).cloned();
            *app.split.wanted.borrow_mut() = key;
            stored.unwrap_or_else(blank_setup)
        }
        None => blank_setup(),
    };
    app.split.show_channels(&setup);
    let preset = {
        let config = app.config.borrow();
        let same = config.presets.iter().find(|p| p.channels == setup);
        same.map(|p| p.name.clone()).unwrap_or_default()
    };
    show_presets(app, &preset);
    app.split.name_target_chosen.set(false);
    show_open_index(app);
    player::channels_changed(app);
    levels::refresh(app);
}

/// Marks the open recording's row in the session list. Called again when the list changes.
fn show_open_index(app: &App) {
    let Some(ui) = app.ui() else { return };
    let open = app.split.open_recording();
    let index = open.and_then(|folder| app.split.row_of(&folder));
    ui.global::<SplitState>()
        .set_open_index(index.map_or(-1, |i| i as i32));
}

/// The channel table changed: the player and the levels follow it.
fn channels_changed(app: &App) {
    player::channels_changed(app);
    levels::show(app);
}

/// Pairs the channel `number` (from 1) with the next one as one stereo file, or splits the pair.
fn set_stereo(app: &App, number: i32, stereo: bool) {
    let Some(index) = usize::try_from(number - 1).ok() else {
        return;
    };
    let Some(mut row) = app.split.channels.row_data(index) else {
        return;
    };
    row.stereo = stereo;
    app.split.channels.set_row_data(index, row);
    app.split.update_right_sides();
    channels_changed(app);
}

/// Whether the row of a channel is in the table and has a name field that counts.
fn nameable(row: &ChannelRow, show_silent: bool) -> bool {
    row.extract && !row.right_side && row.recorded && (show_silent || !row.silent)
}

/// Puts `name` in the name field of the channel quick names go to, then moves on to the next
/// channel.
fn quick_name(app: &App, name: &str) {
    let Some(ui) = app.ui() else { return };
    let state = ui.global::<SplitState>();
    let show_silent = state.get_show_silent();
    let rows: Vec<ChannelRow> = app.split.channels.iter().collect();
    let target = usize::try_from(state.get_name_target() - 1)
        .ok()
        .filter(|&i| rows.get(i).is_some_and(|row| nameable(row, show_silent)))
        .or_else(|| rows.iter().position(|row| nameable(row, show_silent)));
    let Some(target) = target else { return };
    let mut row = rows[target].clone();
    row.name = name.into();
    app.split.channels.set_row_data(target, row);
    let next = rows
        .iter()
        .enumerate()
        .skip(target + 1)
        .find(|(_, row)| nameable(row, show_silent))
        .map_or(target, |(index, _)| index);
    state.set_name_target(next as i32 + 1);
    app.split.name_target_chosen.set(true);
    channels_changed(app);
}

/// Makes quick names go to a channel in the table: the one the user chose if it is still there, or
/// else the first one without a name.
pub(super) fn check_name_target(app: &App) {
    let Some(ui) = app.ui() else { return };
    let state = ui.global::<SplitState>();
    let show_silent = state.get_show_silent();
    let current = usize::try_from(state.get_name_target() - 1).ok();
    let valid = current
        .and_then(|i| app.split.channels.row_data(i))
        .is_some_and(|row| nameable(&row, show_silent));
    if valid && app.split.name_target_chosen.get() {
        return;
    }
    app.split.name_target_chosen.set(false);
    let rows: Vec<ChannelRow> = app.split.channels.iter().collect();
    let target = rows
        .iter()
        .position(|row| nameable(row, show_silent) && row.name.trim().is_empty())
        .or_else(|| rows.iter().position(|row| nameable(row, show_silent)));
    state.set_name_target(target.map_or(0, |i| i as i32 + 1));
}

// ----- Settings and presets -----

fn restore(app: &App, state: &SplitState<'_>) {
    let config = app.config.borrow();
    let split = &config.split;
    state.set_source(split.source.as_str().into());
    state.set_output(split.output.as_str().into());
    let depth = BIT_DEPTHS.iter().position(|&bits| bits == split.bits);
    state.set_bit_depth(depth.map_or(0, |index| index as i32));
    state.set_number_names(split.number_names);
    state.set_skip_silent(split.skip_silent);
    state.set_silence(split.silence_dbfs.to_string().into());
    state.set_markers(split.markers);
    state.set_dither(split.dither);
    state.set_reaper(split.reaper);
    app.split.setups.replace(split.recordings.clone());
    app.split.wanted.replace(split.open_recording.clone());
    // A recording is opened when the list has been read.
    app.split.show_channels(&blank_setup());
    drop(config);
    show_presets(app, "");
}

/// Copies the tab's fields into the settings, without saving them.
pub(crate) fn remember(app: &App, ui: &MainWindow) {
    let state = ui.global::<SplitState>();
    let mut config = app.config.borrow_mut();
    config.split = SplitConfig {
        source: state.get_source().trim().to_owned(),
        output: state.get_output().trim().to_owned(),
        bits: BIT_DEPTHS
            .get(state.get_bit_depth() as usize)
            .copied()
            .unwrap_or(config.split.bits),
        number_names: state.get_number_names(),
        skip_silent: state.get_skip_silent(),
        // An invalid entry is not worth keeping.
        silence_dbfs: parse_dbfs(&state.get_silence()).unwrap_or(config.split.silence_dbfs),
        markers: state.get_markers(),
        dither: state.get_dither(),
        reaper: state.get_reaper(),
        recordings: app.split.all_setups(),
        open_recording: app.split.wanted.borrow().clone(),
    };
}

/// A level at or below full scale. A decimal comma is fine too.
pub(super) fn parse_dbfs(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (value.is_finite() && value <= 0.0).then_some(value)
}

fn chosen_preset(state: &SplitState<'_>) -> Option<String> {
    let index = usize::try_from(state.get_preset())
        .ok()
        .filter(|&i| i > 0)?;
    state.get_presets().row_data(index).map(Into::into)
}

/// Lists the presets and chooses the one named `chosen`, if it exists.
fn show_presets(app: &App, chosen: &str) {
    let Some(ui) = app.ui() else { return };
    let state = ui.global::<SplitState>();
    let config = app.config.borrow();
    let names = config.presets.iter().map(|p| p.name.as_str());
    let index = names.clone().position(|name| name == chosen);
    let model: Vec<SharedString> = [NO_PRESET]
        .into_iter()
        .chain(names)
        .map(Into::into)
        .collect();
    state.set_presets(ModelRc::new(VecModel::from(model)));
    state.set_preset(index.map_or(0, |index| index as i32 + 1));
}

fn apply_preset(app: &App) {
    let Some(ui) = app.ui() else { return };
    let Some(name) = chosen_preset(&ui.global::<SplitState>()) else {
        return;
    };
    let channels = app
        .config
        .borrow()
        .preset(&name)
        .map(|p| p.channels.clone());
    if let Some(channels) = channels {
        app.split.show_channels(&channels);
        channels_changed(app);
    }
}

fn ask_preset_name(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    let current = chosen_preset(&ui.global::<SplitState>()).unwrap_or_default();
    let check = |name: &str| match name {
        "" => Err("Enter a name.".to_owned()),
        name => Ok(name.to_owned()),
    };
    let me = Rc::downgrade(app);
    let done = move |name: String| {
        let Some(app) = me.upgrade() else { return };
        if app.config.borrow().preset(&name).is_none() {
            save_preset(&app, &name);
            return;
        }
        let me = me.clone();
        let question = format!("Replace the preset \"{name}\"?");
        message::ask(&app, "Save preset", &question, move || {
            if let Some(app) = me.upgrade() {
                save_preset(&app, &name);
            }
        });
    };
    let text = "Saves which channels to extract, their names and the stereo pairs.";
    message::ask_name(app, "Save preset", text, &current, check, done);
}

fn save_preset(app: &App, name: &str) {
    let channels = app.split.channel_setup();
    app.config.borrow_mut().set_preset(name, channels);
    show_presets(app, name);
    app.save_config();
}

fn delete_preset(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    let Some(name) = chosen_preset(&ui.global::<SplitState>()) else {
        return;
    };
    let me = Rc::downgrade(app);
    let question = format!("Delete the preset \"{name}\"? The channel table stays as it is.");
    message::ask(app, "Delete preset", &question, move || {
        let Some(app) = me.upgrade() else { return };
        app.config.borrow_mut().remove_preset(&name);
        show_presets(&app, "");
        app.save_config();
    });
}

// ----- Sessions -----

#[derive(Clone, Copy)]
enum Folder {
    Source,
    Output,
}

fn browse(app: &Rc<App>, which: Folder) {
    let Some(ui) = app.ui() else { return };
    let me = Rc::downgrade(app);
    let result = slint::spawn_local(async move {
        let state = ui.global::<SplitState>();
        let (title, current) = match which {
            Folder::Source => ("Choose an X_LIVE folder or a session", state.get_source()),
            Folder::Output => ("Choose the output folder", state.get_output()),
        };
        let Some(folder) = files::pick_folder(&ui, title, &current).await else {
            return;
        };
        let Some(app) = me.upgrade() else { return };
        match which {
            Folder::Source => {
                state.set_source(folder.into());
                scan(&app);
            }
            Folder::Output => state.set_output(folder.into()),
        }
    });
    if let Err(e) = result {
        tracing::error!(error = %e, "could not open the folder dialog");
    }
}

/// Lists the sessions in the source folder. Reads on another thread, because a card or sleeping disk
/// can be slow.
fn scan(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    let generation = app.split.scan.get() + 1;
    app.split.scan.set(generation);
    let source = ui.global::<SplitState>().get_source().trim().to_owned();
    if source.is_empty() {
        show_sessions(
            app,
            &[],
            "Choose the X_LIVE folder of the SD card, or a copy of it.",
        );
        return;
    }
    show_sessions(app, &[], "Looking for recordings...");
    thread::spawn(move || {
        let result = session::scan(Path::new(&source));
        on_ui_thread(move |app| {
            if app.split.scan.get() != generation {
                return;
            }
            match result {
                Ok(found) => show_sessions(app, &found, "There are no X-Live recordings here."),
                Err(e) => show_sessions(app, &[], &format!("Could not read this folder: {e}")),
            }
        });
    });
}

fn show_sessions(app: &App, found: &[FoundSession], empty_text: &str) {
    let times: Vec<_> = found
        .iter()
        .map(|f| f.session.as_ref().ok().and_then(|s| s.log.id.datetime()))
        .collect();
    let mut rows: Vec<_> = found.iter().map(session_row).collect();
    // The day above the first session of each day.
    let mut day = None;
    for (row, time) in rows.iter_mut().zip(&times) {
        let this = time.map(|t| t.date());
        if this.is_some() && this != day {
            row.heading = day_heading(this.unwrap_or_default()).into();
        }
        day = this.or(day);
    }
    let usable = rows.iter().filter(|row| row.usable).count();
    app.split.sessions.set_vec(rows);
    *app.split.times.borrow_mut() = times;
    *app.split.folders.borrow_mut() = found.iter().map(|f| f.folder.clone()).collect();
    *app.split.channel_counts.borrow_mut() = found
        .iter()
        .map(|f| f.session.as_ref().map_or(0, |s| s.log.channels))
        .collect();
    if let Some(ui) = app.ui() {
        let state = ui.global::<SplitState>();
        state.set_sessions_text(empty_text.into());
        state.set_usable_count(usable as i32);
        let found_text = match found.len() {
            0 => String::new(),
            1 => "1 recording found".to_owned(),
            count => format!("{count} recordings found"),
        };
        state.set_found_text(found_text.into());
    }
    count_selected(app);
    player::show_session_index(app);
    // The recording opened last, or else the one playing, or else the first.
    let open = {
        let folders = app.split.folders.borrow();
        let usable = |i: &usize| {
            app.split
                .sessions
                .row_data(*i)
                .is_some_and(|row| row.usable)
        };
        let wanted = app.split.wanted.borrow();
        let by_key = (0..folders.len()).find(|i| recording_key(&folders[*i]) == *wanted);
        let playing = player::loaded_folder(app).and_then(|f| app.split.row_of(&f));
        let first = (0..folders.len()).find(usable);
        let index = by_key.filter(usable).or(playing).or(first);
        index.map(|i| folders[i].clone())
    };
    open_recording(app, open);
    show_open_index(app);
    levels::refresh(app);
}

fn session_row(found: &FoundSession) -> SessionRow {
    match &found.session {
        Ok(session) => SessionRow {
            selected: true,
            usable: true,
            title: split::session_title(&session.log, ":").into(),
            name: session.log.name.to_string().into(),
            details: session_details(session).into(),
            heading: SharedString::new(),
        },
        Err(e) => {
            let name = found.folder.file_name().unwrap_or_default();
            SessionRow {
                selected: false,
                usable: false,
                title: name.to_string_lossy().as_ref().into(),
                name: SharedString::new(),
                details: format!("Damaged: {e}").into(),
                heading: SharedString::new(),
            }
        }
    }
}

/// `09:27 · 0:44 · 16 channels`, then the markers and takes if there are any.
fn session_details(session: &Session) -> String {
    let log = &session.log;
    let mut parts = Vec::with_capacity(5);
    if let Some(time) = log.id.datetime() {
        parts.push(time.format("%H:%M").to_string());
    }
    parts.push(duration(log.frames / log.sample_rate));
    parts.push(format!("{} channels", log.channels));
    match log.markers.len() {
        0 => {}
        1 => parts.push("1 marker".to_owned()),
        count => parts.push(format!("{count} markers")),
    }
    if session.takes.len() > 1 {
        parts.push(format!("{} takes", session.takes.len()));
    }
    parts.join(" · ")
}

/// `SUNDAY 9 AUGUST`, with the year if it isn't this year.
fn day_heading(date: NaiveDate) -> String {
    let format = if date.year() == Local::now().year() {
        "%A %-d %B"
    } else {
        "%A %-d %B %Y"
    };
    date.format(format).to_string().to_uppercase()
}

/// `Sun 9 Aug · 09:27`.
pub(super) fn short_date(time: NaiveDateTime) -> String {
    time.format("%a %-d %b · %H:%M").to_string()
}

/// `m:ss`, or `h:mm:ss` from an hour.
pub(super) fn duration(seconds: u32) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours == 0 {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}

fn count_selected(app: &App) {
    if let Some(ui) = app.ui() {
        let count = app.split.sessions.iter().filter(|row| row.selected).count();
        ui.global::<SplitState>().set_selected_count(count as i32);
    }
}

/// The number of ticked sessions.
pub(super) fn selected_count(app: &App) -> usize {
    let rows = app.split.sessions.iter();
    rows.filter(|row| row.selected && row.usable).count()
}

fn ask_new_name(app: &Rc<App>, index: i32) {
    let index = index as usize;
    let folder = app.split.folders.borrow().get(index).cloned();
    let (Some(folder), Some(row)) = (folder, app.split.sessions.row_data(index)) else {
        return;
    };
    let text = format!(
        "New name for the recording of {}: at most 16 characters, or empty for no name.",
        row.title
    );
    let me = Rc::downgrade(app);
    let check = |name: &str| SessionName::new(name).map_err(|e| format!("Not possible: {e}."));
    let done = move |name: SessionName| {
        let Some(app) = me.upgrade() else { return };
        let file = folder.join(session::SE_LOG_NAME);
        let question = format!(
            "Write the name \"{name}\" to {}?\n\nThis changes the recording's own folder, but only \
             the 16 bytes of the name. The audio is not touched.",
            file.display()
        );
        let (me, folder) = (me.clone(), folder.clone());
        message::ask(&app, "Rename recording", &question, move || {
            if let Some(app) = me.upgrade() {
                rename(&app, &folder, name);
            }
        });
    };
    message::ask_name(app, "Rename recording", &text, &row.name, check, done);
}

fn rename(app: &App, folder: &Path, name: SessionName) {
    if let Err(e) = session::rename(folder, name) {
        tracing::warn!(folder = %folder.display(), error = %e, "session not renamed");
        message::inform(app, "Rename recording", &format!("Not renamed: {e}"));
        return;
    }
    tracing::info!(folder = %folder.display(), %name, "session renamed");
    // The list may have changed while the question was open.
    let index = app.split.row_of(folder);
    if let Some(index) = index
        && let Some(mut row) = app.split.sessions.row_data(index)
    {
        row.name = name.to_string().into();
        let time = app.split.times.borrow().get(index).copied().flatten();
        if let Some(time) = time {
            let title = format!("{} {name}", time.format("%Y-%m-%d %H:%M:%S"));
            row.title = title.trim_end().into();
        }
        app.split.sessions.set_row_data(index, row);
        levels::show(app);
    }
}

// ----- Splitting -----

fn start(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    if app.running() {
        return;
    }
    let state = ui.global::<SplitState>();
    let settings = match settings(&state) {
        Ok(settings) => settings,
        Err(reason) => {
            state.set_error(reason.into());
            return;
        }
    };
    let jobs = match jobs(app) {
        Ok(jobs) => jobs,
        Err(reason) => {
            state.set_error(reason.into());
            return;
        }
    };
    state.set_error("".into());
    remember(app, &ui);
    app.save_config();

    let output = settings.output.clone();
    let question = "A split is still running. Stop it and quit? The session being split is \
                    removed from the output folder; finished sessions are kept.";
    app.start_job(
        question,
        move |cancel, progress| split::split(&jobs, &settings, cancel, progress),
        move |app, result| finished(app, result, output),
    );
}

/// The settings from the tab's fields, or what is wrong with them.
fn settings(state: &SplitState<'_>) -> Result<SplitSettings, String> {
    let output = PathBuf::from(state.get_output().trim());
    if !output.is_absolute() {
        return Err("Choose an output folder.".to_owned());
    }
    let silence_dbfs = if state.get_skip_silent() {
        let level = parse_dbfs(&state.get_silence());
        Some(level.ok_or("The silence threshold must be a number of 0 or less, such as -70.")?)
    } else {
        None
    };
    let bits = BIT_DEPTHS.get(state.get_bit_depth() as usize);
    Ok(SplitSettings {
        output,
        format: bits
            .and_then(|&bits| SampleFormat::from_bits(bits))
            .ok_or("Choose the number of bits.")?,
        number_names: state.get_number_names(),
        silence_dbfs,
        markers: state.get_markers(),
        dither: state.get_dither(),
        reaper: state.get_reaper(),
    })
}

/// Each ticked session with its own channel setup, or which one has no channels to write.
fn jobs(app: &App) -> Result<Vec<SessionJob>, String> {
    let folders = app.split.selected_folders();
    let job = |folder: PathBuf| {
        let channels = app.split.setup_of(&folder);
        let count = app.split.channels_of(&folder).unwrap_or(MAX_CHANNELS);
        if !channels.iter().take(count).any(|channel| channel.extract) {
            let title = app.split.title_of(&folder);
            return Err(format!("Tick at least one channel of {title}."));
        }
        Ok(SessionJob { folder, channels })
    };
    folders.into_iter().map(job).collect()
}

/// `result` is `None` if the job panicked.
fn finished(app: &App, result: Option<Result<SplitReport, SplitError>>, output: PathBuf) {
    match result {
        Some(Ok(report)) => {
            let all_ok = report.sessions.iter().all(|s| s.result.is_ok());
            let title = if all_ok {
                "Split finished"
            } else {
                "Split not completed"
            };
            app.show_summary(title, &report.to_string(), output);
        }
        Some(Err(e)) => message::inform(app, "Split", &format!("Nothing was split: {e}.")),
        None => {
            let text = "The split stopped because of an error in the app. The logs folder (Help \
                        menu) has the details.";
            message::inform(app, "Split", text);
        }
    }
}

// ----- Names from a scene file -----

fn names_from_scene(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    let me = Rc::downgrade(app);
    let result = slint::spawn_local(async move {
        let filters = [("X32 scene", &["scn"][..]), ("All files", &["*"][..])];
        let Some(path) = files::pick_file(&ui, "Choose an X32 scene file", &filters).await else {
            return;
        };
        let Some(app) = me.upgrade() else { return };
        let text = match fs::read(&path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                message::inform(&app, "Names from scene", &format!("Could not read it: {e}"));
                return;
            }
        };
        match Scene::parse(&text) {
            Ok(scene) => apply_scene(&app, &scene, &path),
            Err(e) => message::inform(&app, "Names from scene", &format!("{e}.")),
        }
    });
    if let Err(e) = result {
        tracing::error!(error = %e, "could not open the file dialog");
    }
}

/// Puts the scene's names in the channel table, which stays editable, and says how they were
/// matched.
fn apply_scene(app: &App, scene: &Scene, path: &Path) {
    let names = scene.recorded_names(MAX_CHANNELS);
    let mut channels = app.split.channel_setup();
    let mut moved = String::new();
    let mut count = 0;
    for (recorded, (channel, name)) in (1..).zip(channels.iter_mut().zip(&names)) {
        let Some(name) = name else { continue };
        channel.name = name.name.clone();
        count += 1;
        if name.console_channel != recorded {
            let _ = writeln!(
                moved,
                "  Recorded channel {recorded}: console channel {} (\"{}\"), which takes input \
                 {recorded}",
                name.console_channel, name.name
            );
        }
    }
    app.split.show_channels(&channels);
    channels_changed(app);
    tracing::info!(file = %path.display(), count, "names taken from a scene");

    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let mut text = format!(
        "Names for {count} channels were taken from {file}. Each recorded channel gets the name \
         of the console channel whose source is the input with its number, or else of the \
         console channel with its number.\n\nThis is only right if the card records local inputs 1 to 32 \
         in order, as it does by default. Check the names, and correct them in the table if your \
         card routing differs."
    );
    if !moved.is_empty() {
        let _ = write!(text, "\n\nMatched by source:\n{moved}");
    }
    message::inform(app, "Names from scene", text.trim_end());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_thresholds() {
        assert_eq!(parse_dbfs(" -70 "), Some(-70.0));
        assert_eq!(parse_dbfs("-62,5"), Some(-62.5));
        for text in ["", "quiet", "3", "-inf", "NaN"] {
            assert_eq!(parse_dbfs(text), None, "{text}");
        }
    }

    #[test]
    fn durations() {
        assert_eq!(duration(44), "0:44");
        assert_eq!(duration(605), "10:05");
        assert_eq!(duration(3599), "59:59");
        assert_eq!(duration(3 * 3600 + 65), "3:01:05");
    }

    #[test]
    fn dates() {
        let time = NaiveDate::from_ymd_opt(2020, 8, 9)
            .and_then(|date| date.and_hms_opt(9, 27, 12))
            .expect("a valid date");
        assert_eq!(short_date(time), "Sun 9 Aug · 09:27");
        // Not this year, so with the year.
        assert_eq!(day_heading(time.date()), "SUNDAY 9 AUGUST 2020");
        let today = Local::now().date_naive();
        assert!(!day_heading(today).contains(&today.year().to_string()));
    }
}
