//! The waveforms: the seek bar of the player, and one in each channel row. One scan of a session
//! feeds them and the level meters. The rows' waveforms are drawn on another thread too, so the
//! window stays responsive while a scan refines them; until a recording's are drawn, its rows show
//! that they are loading.
//!
//! The scan reads the session the levels show (the open recording) on another thread, coarse to fine, and sends what it has to the UI thread a few times a
//! second. Overviews are kept for the run of the app, so a session is only read once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use slint::{
    ComponentHandle as _, Image, Model as _, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel,
};
use xlive_core::overview::{self, Overview};
use xlive_core::session::Session;

use super::app::{App, on_ui_thread};
use super::generated::{PlayerState, SplitState};
use super::{levels, player};

/// How often a running scan shows what it has.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct OverviewState {
    /// Every session scanned so far, in part or whole.
    found: HashMap<PathBuf, Overview>,
    /// The session being scanned, and how to stop it.
    scanning: Option<(PathBuf, Arc<AtomicBool>)>,
    /// The seek bar's and a row waveform's size, in physical pixels.
    seek_size: (usize, usize),
    wave_size: (usize, usize),
    /// One image per channel, for the rows.
    waves: Rc<VecModel<Image>>,
    /// The session `waves` were drawn from, or `None` while the open one's aren't drawn yet.
    waves_of: Option<PathBuf>,
    /// The rows' waveforms are being drawn on another thread.
    drawing: bool,
    /// They must be drawn again when that is done: something changed meanwhile.
    draw_again: bool,
}

/// Wires the size callbacks. Called once.
pub(crate) fn connect(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    let split = ui.global::<SplitState>();
    split.set_waves(ModelRc::from(app.split.overview.borrow().waves.clone()));
    let me = Rc::downgrade(app);
    split.on_waves_resized(move |width, height| {
        if let Some(app) = me.upgrade() {
            let size = physical(width, height);
            let changed = {
                let mut state = app.split.overview.borrow_mut();
                std::mem::replace(&mut state.wave_size, size) != size
            };
            if changed {
                draw_waves(&app);
            }
        }
    });
    let me = Rc::downgrade(app);
    ui.global::<PlayerState>()
        .on_waveform_resized(move |width, height| {
            if let Some(app) = me.upgrade() {
                let size = physical(width, height);
                let changed = {
                    let mut state = app.split.overview.borrow_mut();
                    std::mem::replace(&mut state.seek_size, size) != size
                };
                if changed {
                    draw_seek(&app);
                }
            }
        });
}

fn physical(width: f32, height: f32) -> (usize, usize) {
    (
        width.round().max(0.0) as usize,
        height.round().max(0.0) as usize,
    )
}

/// Scans the session in `folder` unless that is done or under way, and stops scanning any other.
/// A scan that was stopped carries on from where it was.
pub(crate) fn ensure(app: &App, folder: Option<&PathBuf>) {
    let mut state = app.split.overview.borrow_mut();
    let Some(folder) = folder else { return };
    if state.scanning.as_ref().is_some_and(|(f, _)| f == folder) {
        return;
    }
    let finished = state.found.get(folder).is_some_and(Overview::is_finished);
    if finished {
        return;
    }
    if let Some((_, stop)) = state.scanning.take() {
        stop.store(true, Ordering::Relaxed);
    }
    let stop = Arc::new(AtomicBool::new(false));
    state.scanning = Some((folder.clone(), stop.clone()));
    let partial = state.found.get(folder).cloned();
    scan(folder.clone(), partial, stop);
}

/// Scans on another thread, because a card can be slow.
fn scan(folder: PathBuf, partial: Option<Overview>, stop: Arc<AtomicBool>) {
    thread::spawn(move || {
        let started = Instant::now();
        let session = match Session::open(&folder) {
            Ok(session) => session,
            Err(e) => {
                failed(folder, e.to_string());
                return;
            }
        };
        let mut overview = partial.unwrap_or_else(|| Overview::of(&session));
        let mut last: Option<Instant> = None;
        let cancelled = || stop.load(Ordering::Relaxed);
        let result = overview::scan_overview(&session, &mut overview, &cancelled, &mut |o| {
            if last.is_none_or(|t| t.elapsed() >= PROGRESS_INTERVAL) {
                last = Some(Instant::now());
                send(folder.clone(), o.clone(), false);
            }
        });
        match result {
            Ok(finished) => {
                tracing::info!(
                    folder = %folder.display(),
                    columns = overview.columns_read(),
                    finished,
                    ms = started.elapsed().as_millis() as u64,
                    "scanned a session's waveforms"
                );
                send(folder, overview, true);
            }
            Err(e) => failed(folder, e.to_string()),
        }
    });
}

fn failed(folder: PathBuf, error: String) {
    tracing::info!(folder = %folder.display(), %error, "waveforms not scanned");
    // Counted as done, so it isn't tried again and again; the levels stay unknown.
    send(folder, Overview::new(1, 0), true);
}

/// Takes in what a scan has read, on the UI thread.
fn send(folder: PathBuf, overview: Overview, last: bool) {
    on_ui_thread(move |app| {
        let levels = {
            let mut state = app.split.overview.borrow_mut();
            if last && state.scanning.as_ref().is_some_and(|(f, _)| *f == folder) {
                state.scanning = None;
            }
            let entry = state
                .found
                .entry(folder.clone())
                .or_insert_with(|| overview.clone());
            entry.merge(&overview);
            if entry.columns() == 0 && overview.columns() > 0 {
                *entry = overview;
            }
            entry.levels()
        };
        levels::scanned(app, &folder, levels);
        if levels::shown(app).as_ref() == Some(&folder) {
            draw_waves(app);
        }
        if player::loaded_folder(app).as_ref() == Some(&folder) {
            draw_seek(app);
        }
    });
}

/// An image to be coloured by the UI: white, with the mask as its alpha.
fn image(mask: &[u8], width: usize, height: usize) -> Image {
    Image::from_rgba8(pixels(mask, width, height))
}

/// The pixels of [`image`], which can be made on any thread.
fn pixels(mask: &[u8], width: usize, height: usize) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width as u32, height as u32);
    for (pixel, &alpha) in buffer.make_mut_slice().iter_mut().zip(mask) {
        *pixel = Rgba8Pixel::new(255, 255, 255, alpha);
    }
    buffer
}

fn found(app: &App, folder: &Path) -> Option<Overview> {
    app.split.overview.borrow().found.get(folder).cloned()
}

/// Draws the seek bar from the loaded session's overview: all of its channels.
pub(crate) fn draw_seek(app: &App) {
    let Some(ui) = app.ui() else { return };
    let (width, height) = app.split.overview.borrow().seek_size;
    let overview = player::loaded_folder(app).and_then(|folder| found(app, &folder));
    let picture = match overview {
        Some(overview) if width > 0 && height > 0 => {
            let all: Vec<usize> = (0..overview.channels()).collect();
            image(
                &overview::render_mask(&overview, &all, width, height),
                width,
                height,
            )
        }
        _ => Image::default(),
    };
    ui.global::<PlayerState>().set_waveform(picture);
}

/// Draws each row's waveform from the overview of the session the levels show, on another thread.
/// Until a session's are drawn, its rows show that they are loading.
pub(crate) fn draw_waves(app: &App) {
    let folder = levels::shown(app);
    let overview = folder.as_ref().and_then(|folder| found(app, folder));
    let mut state = app.split.overview.borrow_mut();
    // Another session's waveforms aren't shown on this one's rows, not even for a moment.
    let clear = (state.waves_of != folder).then(|| state.waves.clone());
    if clear.is_some() {
        state.waves_of = None;
    }
    let loading = folder.is_some() && state.waves_of.is_none();
    let (width, height) = state.wave_size;
    if state.drawing {
        state.draw_again = true;
    }
    let ready = overview.filter(|_| width > 0 && height > 0 && !state.drawing);
    if let Some(overview) = ready
        && let Some(folder) = folder
    {
        state.drawing = true;
        thread::spawn(move || {
            let masks: Vec<_> = (0..overview.channels())
                .map(|channel| {
                    let mask = overview::render_mask(&overview, &[channel], width, height);
                    pixels(&mask, width, height)
                })
                .collect();
            on_ui_thread(move |app| waves_drawn(app, folder, masks));
        });
    }
    drop(state);
    if let Some(waves) = clear
        && waves.row_count() > 0
    {
        waves.set_vec(Vec::new());
    }
    if let Some(ui) = app.ui() {
        ui.global::<SplitState>().set_waves_loading(loading);
    }
}

/// Shows the rows' waveforms drawn from the session in `folder`, if it is still the one shown, and
/// draws them again if something changed meanwhile.
fn waves_drawn(app: &App, folder: PathBuf, masks: Vec<SharedPixelBuffer<Rgba8Pixel>>) {
    let current = levels::shown(app).as_ref() == Some(&folder);
    let (waves, again) = {
        let mut state = app.split.overview.borrow_mut();
        state.drawing = false;
        if current {
            state.waves_of = Some(folder);
        }
        (state.waves.clone(), std::mem::take(&mut state.draw_again))
    };
    if current {
        if waves.row_count() == masks.len() {
            for (index, mask) in masks.into_iter().enumerate() {
                waves.set_row_data(index, Image::from_rgba8(mask));
            }
        } else {
            waves.set_vec(masks.into_iter().map(Image::from_rgba8).collect::<Vec<_>>());
        }
    }
    if again {
        draw_waves(app);
    } else if let Some(ui) = app.ui() {
        let loading =
            levels::shown(app).is_some() && app.split.overview.borrow().waves_of.is_none();
        ui.global::<SplitState>().set_waves_loading(loading);
    }
}
