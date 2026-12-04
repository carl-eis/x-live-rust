//! The Merge tab: the files, the session's name and markers, and running the merge.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};
use xlive_core::markers;
use xlive_core::merge::{
    self, InputFile, MergeError, MergePlan, MergeReport, MergeSettings, channel_range,
};
use xlive_core::sample::SampleFormat;
use xlive_core::session::SessionName;
use xlive_core::split::MAX_CHANNELS;
use xlive_core::wav::MAX_TAKE_BYTES;

use super::app::App;
use super::generated::{MainWindow, MergeRow, MergeState};
use super::split_tab::duration;
use super::{files, message};

/// The folder the console looks for sessions in.
const XLIVE_FOLDER: &str = "X_LIVE";
/// Padding shorter than this isn't worth mentioning in the list.
const NOTABLE_PADDING_SECONDS: f64 = 0.1;

#[derive(Default)]
pub(crate) struct MergeTab {
    rows: Rc<VecModel<MergeRow>>,
    files: RefCell<Vec<Entry>>,
}

struct Entry {
    path: PathBuf,
    /// The file, or why it can't be used.
    input: Result<InputFile, String>,
}

/// Why Merge can't start yet.
enum NotReady {
    /// Something the user still has to do, such as adding files.
    Step(String),
    /// Something wrong, such as a file that can't be used.
    Problem(String),
}

/// What the tab's fields say to do.
struct Ready {
    inputs: Vec<PathBuf>,
    name: SessionName,
    markers: Vec<f64>,
    output: PathBuf,
}

/// Fills in the saved settings and wires the callbacks. Called once.
pub(crate) fn connect(app: &Rc<App>, ui: &MainWindow) {
    let state = ui.global::<MergeState>();
    state.set_files(ModelRc::from(app.merge.rows.clone()));
    state.set_output(app.config.borrow().merge.output.as_str().into());

    /// A callback that gets the app.
    macro_rules! on {
        ($setter:ident, |$app:ident| $body:expr) => {{
            let me = Rc::downgrade(app);
            state.$setter(move || {
                if let Some($app) = me.upgrade() {
                    $body;
                }
            });
        }};
    }
    on!(on_add_files, |app| add_files(&app));
    on!(on_remove, |app| edit_list(&app, Edit::Remove));
    on!(on_move_up, |app| edit_list(&app, Edit::Up));
    on!(on_move_down, |app| edit_list(&app, Edit::Down));
    on!(on_clear, |app| edit_list(&app, Edit::Clear));
    let me = Rc::downgrade(app);
    state.on_move_file(move |from, to| {
        if let Some(app) = me.upgrade() {
            move_file(&app, from, to);
        }
    });
    on!(on_load_markers, |app| load_markers(&app));
    on!(on_browse_output, |app| browse_output(&app));
    on!(on_edited, |app| update(&app));
    on!(on_merge, |app| start(&app));
    update(app);
}

/// Copies the tab's folder into the settings, without saving them.
pub(crate) fn remember(app: &App, ui: &MainWindow) {
    let output = ui.global::<MergeState>().get_output().trim().to_owned();
    app.config.borrow_mut().merge.output = output;
}

// ----- The file list -----

fn add_files(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    let folder = PathBuf::from(&app.config.borrow().merge.input_folder);
    let me = Rc::downgrade(app);
    let result = slint::spawn_local(async move {
        let filters = [
            ("WAV audio", &["wav", "wave"][..]),
            ("All files", &["*"][..]),
        ];
        let mut paths = files::pick_files(&ui, "Add WAV files", &filters, &folder).await;
        let Some(app) = me.upgrade() else { return };
        if paths.is_empty() {
            return;
        }
        // The dialog doesn't keep the order the files were clicked in.
        paths.sort_by(|a, b| natural_cmp(&file_name(a), &file_name(b)));
        if let Some(parent) = paths[0].parent() {
            app.config.borrow_mut().merge.input_folder = parent.display().to_string();
        }
        let mut files = app.merge.files.borrow_mut();
        for path in paths {
            let input = InputFile::inspect(&path).map_err(|e| e.to_string());
            if let Err(e) = &input {
                tracing::info!(file = %path.display(), error = %e, "file can't be merged");
            }
            files.push(Entry { path, input });
        }
        drop(files);
        update(&app);
    });
    if let Err(e) = result {
        tracing::error!(error = %e, "could not open the file dialog");
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Remove,
    Up,
    Down,
    Clear,
}

fn edit_list(app: &App, edit: Edit) {
    let Some(ui) = app.ui() else { return };
    let state = ui.global::<MergeState>();
    let mut files = app.merge.files.borrow_mut();
    let current = usize::try_from(state.get_current())
        .ok()
        .filter(|&i| i < files.len());
    let selected = match (edit, current) {
        (Edit::Remove, Some(i)) => {
            files.remove(i);
            Some(i.min(files.len())).filter(|&i| i < files.len())
        }
        (Edit::Up, Some(i)) if i > 0 => {
            files.swap(i, i - 1);
            Some(i - 1)
        }
        (Edit::Down, Some(i)) if i + 1 < files.len() => {
            files.swap(i, i + 1);
            Some(i + 1)
        }
        (Edit::Clear, _) => {
            files.clear();
            None
        }
        _ => return,
    };
    drop(files);
    update(app);
    state.set_current(selected.map_or(-1, |i| i as i32));
}

/// Moves the file at `from` to `to`, for dragging.
fn move_file(app: &App, from: i32, to: i32) {
    let Some(ui) = app.ui() else { return };
    let mut files = app.merge.files.borrow_mut();
    let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
        return;
    };
    if from >= files.len() || to >= files.len() || from == to {
        return;
    }
    let entry = files.remove(from);
    files.insert(to, entry);
    drop(files);
    update(app);
    ui.global::<MergeState>().set_current(to as i32);
}

/// Shows the files, the session they make, and why Merge can't start, if it can't.
fn update(app: &App) {
    let Some(ui) = app.ui() else { return };
    let state = ui.global::<MergeState>();
    let files = app.merge.files.borrow();
    let inputs: Vec<_> = files.iter().filter_map(|e| e.input.clone().ok()).collect();
    let plan = MergePlan::new(&inputs, MAX_TAKE_BYTES).ok();

    let mut channel = 0;
    let rows: Vec<_> = files
        .iter()
        .map(|entry| {
            let name = file_name(&entry.path);
            let input = match &entry.input {
                Ok(input) => input,
                Err(reason) => {
                    return MergeRow {
                        channels: "-".into(),
                        file: name.into(),
                        format: format!("Can't be used: {reason}").into(),
                        usable: false,
                        ..MergeRow::default()
                    };
                }
            };
            let count = input.channels();
            let channels = if channel + count <= MAX_CHANNELS {
                channel_range(channel, count)
            } else {
                "-".to_owned()
            };
            channel += count;
            let rate = input.info.spec.sample_rate;
            let length = duration((input.frames() / u64::from(rate)) as u32);
            let padding = plan.as_ref().map_or(0.0, |plan| {
                (u64::from(plan.frames) - input.frames()) as f64 / f64::from(rate)
            });
            let note = if padding >= NOTABLE_PADDING_SECONDS {
                format!("padded {padding:.1} s")
            } else {
                String::new()
            };
            MergeRow {
                channels: channels.into(),
                file: name.into(),
                folder: folder_name(&entry.path).into(),
                format: describe_format(input).into(),
                length: length.into(),
                note: note.into(),
                usable: true,
            }
        })
        .collect();
    app.merge.rows.set_vec(rows);

    let (lead, channels, facts) = match &plan {
        Some(plan) if inputs.len() == files.len() => describe(plan, files.len()),
        _ => Default::default(),
    };
    state.set_summary_lead(lead.into());
    state.set_summary_channels(channels.into());
    let facts: Vec<SharedString> = facts.into_iter().map(Into::into).collect();
    state.set_summary_facts(ModelRc::new(VecModel::from(facts)));
    drop(files);
    show_problem(&state, ready(app, &state).err());
}

fn show_problem(state: &MergeState<'_>, problem: Option<NotReady>) {
    let (text, error) = match problem {
        None => (String::new(), false),
        Some(NotReady::Step(text)) => (text, false),
        Some(NotReady::Problem(text)) => (text, true),
    };
    state.set_problem(text.into());
    state.set_problem_is_error(error);
}

/// `6 files`, `→ channels 1–6`, and `Length 0:33`, `48 kHz`, then the silent channels and the
/// takes if there are any.
fn describe(plan: &MergePlan, files: usize) -> (String, String, Vec<String>) {
    let lead = match files {
        1 => "1 file".to_owned(),
        count => format!("{count} files"),
    };
    let channels = match plan.used_channels {
        1 => "→ channel 1".to_owned(),
        used => format!("→ channels {}", dash(&channel_range(0, used))),
    };
    let mut facts = vec![
        format!("Length {}", duration(plan.frames / plan.sample_rate)),
        format!("{} kHz", f64::from(plan.sample_rate) / 1000.0),
    ];
    let silent = usize::from(plan.channels) - plan.used_channels;
    if silent > 0 {
        facts.push(format!(
            "{}-channel session, {} silent",
            plan.channels,
            dash(&channel_range(plan.used_channels, silent))
        ));
    }
    if plan.takes.len() > 1 {
        facts.push(format!("{} takes", plan.takes.len()));
    }
    (lead, channels, facts)
}

/// A range such as `1-6` with an en dash.
fn dash(range: &str) -> String {
    range.replace('-', "–")
}

/// `Mono · 24-bit · 48 kHz`, and `→ 24-bit` if it is converted.
fn describe_format(input: &InputFile) -> String {
    let layout = match input.channels() {
        1 => "Mono",
        _ => "Stereo",
    };
    let format = input.info.spec.format;
    let float = if format == SampleFormat::F32 {
        " float"
    } else {
        ""
    };
    let rate = f64::from(input.info.spec.sample_rate) / 1000.0;
    let mut text = format!("{layout} · {}-bit{float} · {rate} kHz", format.bits());
    if format != SampleFormat::I24 {
        text.push_str(" → 24-bit");
    }
    text
}

/// The name of the folder a file is in.
fn folder_name(path: &Path) -> String {
    let folder = path.parent().and_then(Path::file_name);
    folder.map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// The settings from the tab, or what to do before Merge can start.
fn ready(app: &App, state: &MergeState<'_>) -> Result<Ready, NotReady> {
    use NotReady::{Problem, Step};
    let files = app.merge.files.borrow();
    if files.is_empty() {
        return Err(Step("Add the WAV files to merge.".to_owned()));
    }
    let mut inputs = Vec::with_capacity(files.len());
    for entry in files.iter() {
        match &entry.input {
            Ok(input) => inputs.push(input.clone()),
            Err(_) => {
                let name = file_name(&entry.path);
                return Err(Problem(format!(
                    "Remove {name}, which can't be used, or convert it first."
                )));
            }
        }
    }
    let plan =
        MergePlan::new(&inputs, MAX_TAKE_BYTES).map_err(|e| Problem(sentence(&e.to_string())))?;
    let name = SessionName::new(state.get_name().trim())
        .map_err(|e| Problem(format!("Session name: {e}.")))?;
    let markers =
        markers::parse(&state.get_markers()).map_err(|e| Problem(format!("Markers: {e}.")))?;
    markers::to_frames(&markers, plan.sample_rate, plan.frames)
        .map_err(|e| Problem(format!("Markers: {e}.")))?;
    let output = PathBuf::from(state.get_output().trim());
    if !output.is_absolute() {
        return Err(Step(
            "Choose the output folder: the X_LIVE folder of an SD card.".to_owned(),
        ));
    }
    Ok(Ready {
        inputs: inputs.into_iter().map(|input| input.path).collect(),
        name,
        markers,
        output,
    })
}

/// An error message as a sentence.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), chars.as_str())
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Compares names with the numbers in them in numeric order: `ch_2` before `ch_10`.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let (x, y) = match (a.peek(), b.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&x), Some(&y)) => (x, y),
        };
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let digits = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                let mut number = String::new();
                while let Some(c) = chars.next_if(char::is_ascii_digit) {
                    number.push(c);
                }
                number.trim_start_matches('0').to_owned()
            };
            let (x, y) = (digits(&mut a), digits(&mut b));
            x.len().cmp(&y.len()).then_with(|| x.cmp(&y))
        } else {
            a.next();
            b.next();
            x.to_lowercase().cmp(y.to_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

// ----- Markers and output -----

fn load_markers(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    let me = Rc::downgrade(app);
    let result = slint::spawn_local(async move {
        let filters = [("Text", &["txt", "csv"][..]), ("All files", &["*"][..])];
        let Some(path) = files::pick_file(&ui, "Load markers", &filters).await else {
            return;
        };
        let Some(app) = me.upgrade() else { return };
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                message::inform(&app, "Load markers", &format!("Could not read it: {e}"));
                return;
            }
        };
        // One line, which the field can show. Text that isn't understood stays, so the problem
        // shows.
        let line = match markers::parse(&text) {
            Ok(seconds) => seconds.iter().map(f64::to_string).collect::<Vec<_>>(),
            Err(_) => text.split_whitespace().map(str::to_owned).collect(),
        };
        ui.global::<MergeState>()
            .set_markers(line.join(", ").into());
        update(&app);
    });
    if let Err(e) = result {
        tracing::error!(error = %e, "could not open the file dialog");
    }
}

fn browse_output(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    let me = Rc::downgrade(app);
    let result = slint::spawn_local(async move {
        let state = ui.global::<MergeState>();
        let title = "Choose the X_LIVE folder of the SD card";
        let Some(folder) = files::pick_folder(&ui, title, &state.get_output()).await else {
            return;
        };
        state.set_output(folder.into());
        if let Some(app) = me.upgrade() {
            update(&app);
        }
    });
    if let Err(e) = result {
        tracing::error!(error = %e, "could not open the folder dialog");
    }
}

// ----- Merging -----

fn start(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    if app.running() {
        return;
    }
    let state = ui.global::<MergeState>();
    let ready = match ready(app, &state) {
        Ok(ready) => ready,
        Err(problem) => {
            show_problem(&state, Some(problem));
            return;
        }
    };
    remember(app, &ui);
    app.save_config();

    let named_xlive = ready
        .output
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(XLIVE_FOLDER));
    if named_xlive {
        run(app, ready);
        return;
    }
    let inside = ready.output.join(XLIVE_FOLDER);
    let text = format!(
        "The X32 plays sessions from a folder named X_LIVE at the top of the SD card, but the \
         output folder is {}.\n\nPut the session in {} instead?",
        ready.output.display(),
        inside.display()
    );
    let me = Rc::downgrade(app);
    let answers = ["Use X_LIVE inside", "Use as chosen"];
    message::choose(app, "Merge", &text, answers, move |use_inside| {
        let Some(app) = me.upgrade() else { return };
        let mut ready = ready;
        if use_inside {
            if let Some(ui) = app.ui() {
                ui.global::<MergeState>()
                    .set_output(inside.display().to_string().into());
                remember(&app, &ui);
                app.save_config();
            }
            ready.output = inside;
        }
        run(&app, ready);
    });
}

fn run(app: &Rc<App>, ready: Ready) {
    let time = chrono::Local::now().naive_local();
    let settings = MergeSettings {
        name: ready.name,
        markers: ready.markers,
        ..MergeSettings::new(ready.inputs, ready.output, time)
    };
    let output = settings.output.clone();
    let question = "A merge is still running. Stop it and quit? The unfinished session is removed.";
    app.start_job(
        question,
        move |cancel, progress| merge::merge(&settings, cancel, progress),
        move |app, result| finished(app, result, output),
    );
}

/// `result` is `None` if the job panicked.
fn finished(app: &App, result: Option<Result<MergeReport, MergeError>>, output: PathBuf) {
    match result {
        Some(Ok(report)) => app.show_summary("Merge finished", &report.to_string(), output),
        Some(Err(MergeError::Cancelled)) => {
            message::inform(app, "Merge", "Cancelled. Nothing was written.");
        }
        Some(Err(e)) => {
            tracing::warn!(error = %e, "not merged");
            message::inform(
                app,
                "Merge",
                &format!("Not merged: {e}. Nothing was written."),
            );
        }
        None => {
            let text = "The merge stopped because of an error in the app, and nothing was \
                        written. The logs folder (Help menu) has the details.";
            message::inform(app, "Merge", text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_names_sort_by_value() {
        let mut names = [
            "ch_10.wav",
            "CH_2.wav",
            "ch_1.wav",
            "Bass.wav",
            "ch_02b.wav",
            "a",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        let expected = [
            "a",
            "Bass.wav",
            "ch_1.wav",
            "CH_2.wav",
            "ch_02b.wav",
            "ch_10.wav",
        ];
        assert_eq!(names, expected);
        assert_eq!(natural_cmp("x01", "x1"), Ordering::Equal);
    }

    #[test]
    fn errors_become_sentences() {
        assert_eq!(sentence("add at least one file"), "Add at least one file.");
        assert_eq!(sentence(""), ".");
    }
}
