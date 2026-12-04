//! Listening to a session from the Split tab: the player bar under the lists.
//!
//! Three parts work together:
//! - the UI thread, which owns the sound card stream and handles the buttons;
//! - a reader thread, which reads and mixes the session a little ahead into a queue;
//! - the sound card's callback, which plays from the queue and never touches a file.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use cpal::{FromSample, SizedSample};
use slint::{
    ComponentHandle as _, Image, Model as _, ModelRc, SharedString, Timer, TimerMode, VecModel,
};
use xlive_core::playback::{self, Mix, Renderer, Source};
use xlive_core::session::Session;

use super::app::{App, on_ui_thread};
use super::generated::{MainWindow, PlayerState};
use super::{levels, message};

/// How far the reader keeps ahead of the sound card: enough for a slow card, short enough that a
/// change of channels is heard soon.
const AHEAD: Duration = Duration::from_millis(400);
/// Output frames mixed at a time.
const CHUNK_FRAMES: usize = 2048;
/// How often the position on screen is updated.
const REFRESH: Duration = Duration::from_millis(50);
/// The first entry of the "Listen" list.
const ALL_TICKED: &str = "Ticked channels";

#[derive(Default)]
pub(crate) struct Player {
    playing: RefCell<Option<Playing>>,
    timer: Timer,
    /// What "Listen" offers for the loaded session, after "Ticked channels".
    sources: RefCell<Vec<Source>>,
    /// Counts loads, so that a session that opens after another was chosen is ignored.
    load: Cell<u64>,
}

/// A loaded session.
struct Playing {
    folder: PathBuf,
    channels: u16,
    sample_rate: u32,
    /// The session's length.
    frames: u64,
    shared: Arc<Shared>,
    commands: Sender<Command>,
    reader: Option<JoinHandle<()>>,
    stream: cpal::Stream,
    /// Whether `stream` was last started rather than paused.
    stream_running: Cell<bool>,
    mix: Mix,
}

/// What the three parts share.
struct Shared {
    queue: Mutex<Queue>,
    /// Wakes the reader when there is room in the queue or a command.
    wake: Condvar,
    playing: AtomicBool,
    /// The session frame being heard.
    position: AtomicU64,
    /// Volume from 0 to 1, as `f32` bits.
    volume: AtomicU32,
    /// Set when the reader or the sound card failed.
    error: Mutex<Option<String>>,
    /// The peak of each channel in what the reader has read.
    peaks: Mutex<Vec<u32>>,
}

#[derive(Default)]
struct Queue {
    /// Counts seeks. Audio read for an earlier one is dropped.
    generation: u64,
    chunks: VecDeque<Chunk>,
    /// Frames of the first chunk already played.
    played: usize,
    /// Frames in the queue, not yet played.
    frames: usize,
    /// The reader has reached the end of the session.
    end: bool,
}

struct Chunk {
    /// The session frame of the first output frame.
    start: f64,
    /// Session frames per output frame.
    ratio: f64,
    /// Left, right, left, ...
    samples: Vec<f32>,
}

enum Command {
    Seek { frame: u64, generation: u64 },
    Mix(Mix),
    Quit,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        // The queue stays usable if a thread panicked while holding it.
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn fail(&self, error: String) {
        self.playing.store(false, Ordering::Relaxed);
        let mut slot = self.error.lock().unwrap_or_else(|e| e.into_inner());
        slot.get_or_insert(error);
    }
}

impl Playing {
    fn position(&self) -> u64 {
        self.shared.position.load(Ordering::Relaxed)
    }

    fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    /// Continues from `frame`, dropping what was read ahead.
    fn seek(&self, frame: u64) {
        let frame = frame.min(self.frames);
        let generation = {
            let mut queue = self.shared.queue();
            queue.generation += 1;
            queue.chunks.clear();
            queue.played = 0;
            queue.frames = 0;
            queue.end = false;
            queue.generation
        };
        self.shared.position.store(frame, Ordering::Relaxed);
        self.send(Command::Seek { frame, generation });
    }

    fn send(&self, command: Command) {
        // Only fails if the reader has stopped, which shows as an error.
        let _ = self.commands.send(command);
        self.shared.wake.notify_one();
    }

    fn set_playing(&self, playing: bool) {
        self.shared.playing.store(playing, Ordering::Relaxed);
        self.run_stream(playing);
    }

    /// A paused stream doesn't keep the sound card, or Windows, awake.
    fn run_stream(&self, playing: bool) {
        if self.stream_running.replace(playing) == playing {
            return;
        }
        let result = if playing {
            self.stream.play()
        } else {
            self.stream.pause()
        };
        if let Err(e) = result {
            tracing::warn!(error = %e, "could not start or pause the sound card");
            if playing {
                self.shared
                    .fail(format!("The sound card could not start: {e}"));
            }
        }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.send(Command::Quit);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Fills in the bar and wires its callbacks. Called once.
pub(crate) fn connect(app: &Rc<App>, ui: &MainWindow) {
    let state = ui.global::<PlayerState>();
    state.set_volume(80.0);
    show_closed(&state);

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
    on!(on_play_pause, |app| play_pause(&app));
    on!(on_stop, |app| {
        if let Some(playing) = &*app.player.playing.borrow() {
            playing.set_playing(false);
            playing.seek(0);
        }
        refresh(&app);
    });
    on!(on_skip, |app, seconds| skip(&app, seconds));
    on!(on_seek, |app, seconds| {
        if let Some(playing) = &*app.player.playing.borrow() {
            playing.seek(to_frame(seconds, playing.sample_rate));
        }
        refresh(&app);
    });
    on!(on_volume_changed, |app| set_volume(&app));
    on!(on_listen_changed, |app| update_mix(&app));
    on!(on_solo_channel, |app, number| solo(&app, number));
    on!(on_move_solo, |app, step| move_solo(&app, step));
    on!(on_close, |app| close(&app));
    state.on_snap(snap);
    set_volume(app);
}

/// A position picked on the seek bar, moved onto a marker if one is within `tolerance` seconds.
fn snap(seconds: f32, tolerance: f32) -> f32 {
    let Some(ui) = super::app::current_ui() else {
        return seconds;
    };
    let markers = ui.global::<PlayerState>().get_markers();
    markers
        .iter()
        .map(|marker| (marker, (marker - seconds).abs()))
        .filter(|&(_, distance)| distance <= tolerance)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(seconds, |(marker, _)| marker)
}

fn to_frame(seconds: f32, sample_rate: u32) -> u64 {
    (f64::from(seconds.max(0.0)) * f64::from(sample_rate)).round() as u64
}

fn set_volume(app: &App) {
    let Some(ui) = app.ui() else { return };
    let volume = (ui.global::<PlayerState>().get_volume() / 100.0).clamp(0.0, 1.0);
    // Squared, so the slider feels even to the ear.
    let gain = volume * volume;
    if let Some(playing) = &*app.player.playing.borrow() {
        playing
            .shared
            .volume
            .store(gain.to_bits(), Ordering::Relaxed);
    }
}

fn play_pause(app: &Rc<App>) {
    if let Some(playing) = &*app.player.playing.borrow() {
        let play = !playing.is_playing();
        let at_end = {
            let queue = playing.shared.queue();
            queue.end && queue.frames == 0
        };
        if play && at_end {
            // At the end: start again.
            playing.seek(0);
        }
        playing.set_playing(play);
    }
    refresh(app);
}

fn skip(app: &App, seconds: f32) {
    if let Some(playing) = &*app.player.playing.borrow() {
        let position = playing.position() as f64 / f64::from(playing.sample_rate);
        let target = (position + f64::from(seconds)).max(0.0) as f32;
        playing.seek(to_frame(target, playing.sample_rate));
    }
    refresh(app);
}

/// Stops playing and unloads the session.
pub(crate) fn close(app: &App) {
    // Dropped outside the borrow: dropping waits for the reader.
    let playing = app.player.playing.borrow_mut().take();
    let closed = playing.is_some();
    drop(playing);
    // A session still opening isn't wanted any more.
    app.player.load.set(app.player.load.get() + 1);
    app.player.timer.stop();
    app.player.sources.borrow_mut().clear();
    if let Some(ui) = app.ui() {
        show_closed(&ui.global::<PlayerState>());
    }
    if closed {
        levels::refresh(app);
    }
}

fn show_closed(state: &PlayerState<'_>) {
    state.set_loaded(false);
    state.set_playing(false);
    state.set_title("".into());
    state.set_subtitle("".into());
    state.set_position(0.0);
    state.set_length(0.0);
    state.set_session_index(-1);
    state.set_channels(0);
    state.set_solo(0);
    state.set_listen(ModelRc::new(VecModel::from(vec![SharedString::from(
        ALL_TICKED,
    )])));
    state.set_listen_index(0);
    state.set_waveform(Image::default());
    state.set_markers(ModelRc::default());
}

/// Loads the session in `folder` and starts playing it from `fraction` (0 to 1) of its length.
/// `title` is its name and `subtitle` its date and time.
pub(crate) fn load(
    app: &Rc<App>,
    folder: PathBuf,
    title: SharedString,
    subtitle: SharedString,
    fraction: f32,
) {
    close(app);
    let generation = app.player.load.get() + 1;
    app.player.load.set(generation);
    if let Some(ui) = app.ui() {
        ui.global::<PlayerState>()
            .set_title(format!("Opening {title}...").into());
    }
    // A card or sleeping disk can be slow.
    thread::spawn(move || {
        let session = Session::open(&folder);
        on_ui_thread(move |app| match session {
            _ if app.player.load.get() != generation => {}
            Ok(session) => {
                if let Err(e) = start(app, &session, &title, &subtitle, fraction) {
                    tracing::warn!(folder = %folder.display(), error = %e, "could not play");
                    close(app);
                    message::inform(app, "Play", &e);
                }
            }
            Err(e) => {
                close(app);
                message::inform(app, "Play", &format!("Could not open the session: {e}."));
            }
        });
    });
}

fn start(
    app: &Rc<App>,
    session: &Session,
    title: &str,
    subtitle: &str,
    fraction: f32,
) -> Result<(), String> {
    let Some(ui) = app.ui() else { return Ok(()) };
    let log = &session.log;
    let setup = app.split.setup_of(&session.folder);
    let sources = playback::sources(&setup, log.channels);
    *app.player.sources.borrow_mut() = sources;
    show_sources(app, &ui, 0);
    let mix = chosen_mix(app, log.channels);

    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("There is no sound output. Check the sound settings of Windows.")?;
    let config = device
        .default_output_config()
        .map_err(|e| format!("The sound output can't be used: {e}"))?;
    let format = config.sample_format();
    let config: cpal::StreamConfig = config.into();
    let shared = Arc::new(Shared {
        queue: Mutex::default(),
        wake: Condvar::new(),
        playing: AtomicBool::new(false),
        position: AtomicU64::new(0),
        volume: AtomicU32::new(0),
        error: Mutex::default(),
        peaks: Mutex::default(),
    });
    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(&device, &config, &shared),
        cpal::SampleFormat::I16 => build::<i16>(&device, &config, &shared),
        cpal::SampleFormat::I32 => build::<i32>(&device, &config, &shared),
        cpal::SampleFormat::U16 => build::<u16>(&device, &config, &shared),
        cpal::SampleFormat::F64 => build::<f64>(&device, &config, &shared),
        other => {
            return Err(format!(
                "The sound output uses {other} samples, which isn't supported."
            ));
        }
    }
    .map_err(|e| format!("The sound output can't be used: {e}"))?;

    let renderer = Renderer::new(session, config.sample_rate, mix.clone());
    let (commands, receiver) = mpsc::channel();
    let reader = {
        let shared = shared.clone();
        let rate = config.sample_rate;
        thread::Builder::new()
            .name("playback".to_owned())
            .spawn(move || read_ahead(renderer, rate, &shared, &receiver))
            .map_err(|e| format!("Could not start playing: {e}"))?
    };
    tracing::info!(
        folder = %session.folder.display(),
        output_rate = config.sample_rate,
        output_channels = config.channels,
        "playing a session"
    );
    let playing = Playing {
        folder: session.folder.clone(),
        channels: log.channels,
        sample_rate: log.sample_rate,
        frames: u64::from(log.frames),
        shared,
        commands,
        reader: Some(reader),
        stream,
        // Started below; a new stream may or may not be running already.
        stream_running: Cell::new(false),
        mix,
    };
    *app.player.playing.borrow_mut() = Some(playing);
    set_volume(app);

    let state = ui.global::<PlayerState>();
    state.set_loaded(true);
    state.set_title(title.into());
    state.set_subtitle(subtitle.into());
    state.set_length(log.frames as f32 / log.sample_rate as f32);
    state.set_position(0.0);
    state.set_channels(i32::from(log.channels));
    let rate = log.sample_rate.max(1) as f32;
    let markers: Vec<f32> = log.markers.iter().map(|&m| m as f32 / rate).collect();
    state.set_markers(ModelRc::new(VecModel::from(markers)));
    show_session_index(app);
    show_solo(app);
    levels::refresh(app);

    let me = Rc::downgrade(app);
    app.player
        .timer
        .start(TimerMode::Repeated, REFRESH, move || {
            if let Some(app) = me.upgrade() {
                refresh(&app);
            }
        });
    if let Some(playing) = &*app.player.playing.borrow() {
        let start = (f64::from(fraction.clamp(0.0, 1.0)) * playing.frames as f64) as u64;
        if start > 0 {
            playing.seek(start);
        }
        playing.set_playing(true);
    }
    refresh(app);
    Ok(())
}

/// Shows the position and state, and any error.
fn refresh(app: &App) {
    let Some(ui) = app.ui() else { return };
    let state = ui.global::<PlayerState>();
    let heard;
    let error = {
        let playing = app.player.playing.borrow();
        let Some(playing) = &*playing else { return };
        let peaks = playing
            .shared
            .peaks
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        heard = (playing.folder.clone(), peaks.clone());
        drop(peaks);
        let error = playing
            .shared
            .error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if error.is_none() {
            if !playing.is_playing() {
                // Played to the end: let the sound card rest.
                playing.run_stream(false);
            }
            state.set_playing(playing.is_playing());
            if !state.get_dragging() {
                let seconds = playing.position() as f64 / f64::from(playing.sample_rate);
                state.set_position(seconds as f32);
            }
        }
        error
    };
    levels::raise(app, &heard.0, &heard.1);
    if let Some(error) = error {
        tracing::warn!(%error, "playback stopped");
        close(app);
        message::inform(app, "Play", &error);
    }
}

/// The folder of the loaded session.
pub(crate) fn loaded_folder(app: &App) -> Option<PathBuf> {
    let playing = app.player.playing.borrow();
    playing.as_ref().map(|playing| playing.folder.clone())
}

/// Marks the loaded session's row in the session list. Called again when the list changes.
pub(crate) fn show_session_index(app: &App) {
    let Some(ui) = app.ui() else { return };
    let playing = app.player.playing.borrow();
    let index = playing
        .as_ref()
        .and_then(|playing| app.split.row_of(&playing.folder));
    let index = index.map_or(-1, |index| index as i32);
    ui.global::<PlayerState>().set_session_index(index);
}

/// The channel table, or the recording it shows, changed: offers the pairs and names of the loaded
/// session, and plays its ticked channels if they are chosen.
pub(crate) fn channels_changed(app: &App) {
    let loaded = app
        .player
        .playing
        .borrow()
        .as_ref()
        .map(|p| (p.folder.clone(), p.channels));
    let Some((folder, channels)) = loaded else {
        return;
    };
    let Some(ui) = app.ui() else { return };
    let chosen = chosen_source(app).map(|source| source.channels[0]);
    let sources = playback::sources(&app.split.setup_of(&folder), channels);
    let index = chosen
        .and_then(|first| sources.iter().position(|s| s.channels[0] == first))
        .map_or(0, |index| index + 1);
    *app.player.sources.borrow_mut() = sources;
    show_sources(app, &ui, index);
    update_mix(app);
}

fn show_sources(app: &App, ui: &MainWindow, index: usize) {
    let sources = app.player.sources.borrow();
    let labels: Vec<SharedString> = [ALL_TICKED.into()]
        .into_iter()
        .chain(sources.iter().map(|source| source.label.as_str().into()))
        .collect();
    let state = ui.global::<PlayerState>();
    state.set_listen(ModelRc::new(VecModel::from(labels)));
    state.set_listen_index(index as i32);
}

/// The single source chosen in "Listen", or `None` for the ticked channels.
fn chosen_source(app: &App) -> Option<Source> {
    let ui = app.ui()?;
    let index = usize::try_from(ui.global::<PlayerState>().get_listen_index()).ok()?;
    app.player
        .sources
        .borrow()
        .get(index.checked_sub(1)?)
        .cloned()
}

fn chosen_mix(app: &App, channels: u16) -> Mix {
    if let Some(source) = chosen_source(app) {
        return Mix::new(channels, &[&source]);
    }
    let sources = app.player.sources.borrow();
    let ticked: Vec<&Source> = sources.iter().filter(|source| source.extract).collect();
    Mix::new(channels, &ticked)
}

/// Plays what "Listen" says, from where it is now.
fn update_mix(app: &App) {
    let mut playing = app.player.playing.borrow_mut();
    let Some(playing) = &mut *playing else { return };
    let mix = chosen_mix(app, playing.channels);
    if mix == playing.mix {
        return;
    }
    playing.mix = mix.clone();
    playing.send(Command::Mix(mix));
    // Drops what was mixed the old way, so the change is heard at once.
    playing.seek(playing.position());
    show_solo(app);
}

/// Marks the solo button of the source chosen in "Listen".
fn show_solo(app: &App) {
    let Some(ui) = app.ui() else { return };
    let first = chosen_source(app).map_or(0, |source| source.channels[0] + 1);
    ui.global::<PlayerState>().set_solo(first as i32);
}

/// Solos the source that starts at channel `number` (from 1), or goes back to the ticked channels
/// if it is soloed already.
fn solo(app: &App, number: i32) {
    let Some(ui) = app.ui() else { return };
    let Some(channel) = usize::try_from(number - 1).ok() else {
        return;
    };
    let index = {
        let sources = app.player.sources.borrow();
        sources.iter().position(|s| s.channels[0] == channel)
    };
    let Some(index) = index else { return };
    let state = ui.global::<PlayerState>();
    let entry = index as i32 + 1;
    state.set_listen_index(if state.get_listen_index() == entry {
        0
    } else {
        entry
    });
    update_mix(app);
    show_solo(app);
}

/// Moves the solo to the next source (`step` 1) or the one before (-1). Without a solo, starts at
/// the first or the last.
fn move_solo(app: &App, step: i32) {
    let Some(ui) = app.ui() else { return };
    let count = app.player.sources.borrow().len() as i32;
    if count == 0 {
        return;
    }
    let state = ui.global::<PlayerState>();
    let entry = match state.get_listen_index() {
        0 if step > 0 => 1,
        0 => count,
        current => (current + step).clamp(1, count),
    };
    state.set_listen_index(entry);
    update_mix(app);
    show_solo(app);
}

// ----- The reader thread -----

fn read_ahead(
    mut renderer: Renderer,
    output_rate: u32,
    shared: &Shared,
    commands: &Receiver<Command>,
) {
    let ahead = (AHEAD.as_secs_f64() * f64::from(output_rate)) as usize;
    let mut generation = 0;
    let mut samples = Vec::new();
    loop {
        // Commands first, so a seek isn't read past.
        loop {
            match commands.try_recv() {
                Ok(Command::Seek {
                    frame,
                    generation: new,
                }) => {
                    renderer.seek(frame);
                    generation = new;
                }
                Ok(Command::Mix(mix)) => renderer.set_mix(mix),
                Ok(Command::Quit) | Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        {
            let queue = shared.queue();
            if queue.generation != generation || queue.end || queue.frames >= ahead {
                // Waits for room, a command, or at most a moment.
                let _ = shared.wake.wait_timeout(queue, Duration::from_millis(20));
                continue;
            }
        }

        let start = renderer.position();
        samples.clear();
        let frames = match renderer.render(CHUNK_FRAMES, &mut samples) {
            Ok(frames) => frames,
            Err(e) => {
                shared.fail(format!("Reading the session failed: {e}"));
                return;
            }
        };
        {
            let mut peaks = shared.peaks.lock().unwrap_or_else(|e| e.into_inner());
            peaks.clear();
            peaks.extend_from_slice(renderer.peaks());
        }
        let mut queue = shared.queue();
        if queue.generation != generation {
            continue;
        }
        if frames == 0 {
            queue.end = true;
        } else {
            queue.frames += frames;
            queue.chunks.push_back(Chunk {
                start,
                ratio: renderer.ratio(),
                samples: std::mem::take(&mut samples),
            });
        }
    }
}

// ----- The sound card -----

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: &Arc<Shared>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let data = shared.clone();
    let errors = shared.clone();
    device.build_output_stream(
        *config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| fill(out, channels, &data),
        move |e: cpal::Error| {
            use cpal::ErrorKind;
            match e.kind() {
                ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => {
                    tracing::debug!(error = %e, "sound card");
                }
                _ => errors.fail(format!("The sound output stopped: {e}")),
            }
        },
        None,
    )
}

/// The sound card's callback: plays from the queue, or silence.
fn fill<T: SizedSample + FromSample<f32>>(out: &mut [T], channels: usize, shared: &Shared) {
    let silence = T::from_sample(0.0f32);
    if !shared.playing.load(Ordering::Relaxed) {
        out.fill(silence);
        return;
    }
    let gain = f32::from_bits(shared.volume.load(Ordering::Relaxed));
    let mut queue = shared.queue();
    let mut position = None;
    for frame in out.chunks_mut(channels) {
        let Some(chunk) = queue.chunks.front() else {
            frame.fill(silence);
            continue;
        };
        let at = queue.played;
        let left = (chunk.samples[2 * at] * gain).clamp(-1.0, 1.0);
        let right = (chunk.samples[2 * at + 1] * gain).clamp(-1.0, 1.0);
        position = Some(chunk.start + at as f64 * chunk.ratio);
        if let [only] = frame {
            *only = T::from_sample(0.5 * (left + right));
        } else {
            frame[0] = T::from_sample(left);
            frame[1] = T::from_sample(right);
            frame[2..].fill(silence);
        }
        let done = at + 1 == chunk.samples.len() / 2;
        queue.played += 1;
        queue.frames -= 1;
        if done {
            queue.chunks.pop_front();
            queue.played = 0;
        }
    }
    if let Some(position) = position {
        shared.position.store(position as u64, Ordering::Relaxed);
    }
    if queue.chunks.is_empty() && queue.end {
        // Played to the end.
        shared.playing.store(false, Ordering::Relaxed);
    }
    drop(queue);
    shared.wake.notify_one();
}
