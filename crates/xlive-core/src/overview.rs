//! The loudness of each channel over the course of a session, for drawing waveforms and for the
//! level meters.
//!
//! A session is cut into at most [`COLUMNS`] columns. The scan reads a few short pieces of each
//! column, never the whole session, so it reads about the same amount whatever the session's length,
//! and does so coarse to fine: the whole session's shape is known early, then sharpens. A short
//! session is read whole, so its overview is exact.

use std::io;

use crate::playback::{Levels, SessionAudio};
use crate::session::Session;

/// Columns of a long session. Wider than a seek bar in physical pixels at most window sizes.
pub const COLUMNS: usize = 2048;
/// Pieces read from each column of a long session, spread evenly across it from its start.
const PIECES: usize = 4;
/// Frames in each piece: about 2.7 ms at 48 kHz.
const PIECE_FRAMES: usize = 128;
/// The shortest column: all of its pieces, so a session this short per column is read whole.
const MIN_COLUMN_FRAMES: u64 = (PIECES * PIECE_FRAMES) as u64;
/// The first round reads every this many columns; each round after halves it.
const FIRST_STEP: usize = 64;
/// How far a waveform is raised at most to fill its height: 30 dB.
const MAX_GAIN: f64 = 31.622_776_601_683_793;
/// The full scale of the values kept per column: the top 16 bits of an X-Live sample.
const FULL_SCALE: f64 = 32768.0;
/// The opacity of the peaks beyond the RMS body, which is fully opaque.
const PEAK_ALPHA: f64 = 128.0;

/// The loudness of each channel over the course of a session, in columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    channels: usize,
    /// The session's length.
    frames: u64,
    /// Session frames per column; the last column may be shorter.
    column_frames: u64,
    /// For each column, then each channel: peak and RMS of what was read, as the top 16 bits of
    /// the X-Live sample.
    peak: Vec<u16>,
    rms: Vec<u16>,
    /// For each column: read yet or not.
    read: Vec<bool>,
    /// The exact peak of each channel in what was read.
    channel_peaks: Vec<u32>,
    /// Columns are read whole rather than in pieces.
    whole: bool,
}

impl Overview {
    /// An overview of nothing read yet, for a session of `channels` channels and `frames` frames.
    pub fn new(channels: usize, frames: u64) -> Self {
        let channels = channels.max(1);
        let columns = if frames == 0 {
            0
        } else {
            (frames / MIN_COLUMN_FRAMES).clamp(1, COLUMNS as u64) as usize
        };
        let column_frames = if columns == 0 {
            0
        } else {
            frames.div_ceil(columns as u64)
        };
        Self {
            channels,
            frames,
            column_frames,
            peak: vec![0; columns * channels],
            rms: vec![0; columns * channels],
            read: vec![false; columns],
            channel_peaks: vec![0; channels],
            whole: column_frames <= MIN_COLUMN_FRAMES,
        }
    }

    /// For `session`, with nothing read yet.
    pub fn of(session: &Session) -> Self {
        Self::new(
            usize::from(session.log.channels),
            u64::from(session.log.frames),
        )
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn columns(&self) -> usize {
        self.read.len()
    }

    /// Columns read so far.
    pub fn columns_read(&self) -> usize {
        self.read.iter().filter(|&&r| r).count()
    }

    /// Every column is read.
    pub fn is_finished(&self) -> bool {
        self.read.iter().all(|&r| r)
    }

    /// The frames of column `column`.
    fn column_range(&self, column: usize) -> (u64, u64) {
        let start = column as u64 * self.column_frames;
        (start, (start + self.column_frames).min(self.frames))
    }

    /// The peak of each channel in what was read; `complete` when every frame was read.
    pub fn levels(&self) -> Levels {
        Levels {
            peaks: self.channel_peaks.clone(),
            complete: self.whole && self.is_finished(),
        }
    }

    /// Takes in the columns `other` read and this one didn't. Both must be of the same session.
    pub fn merge(&mut self, other: &Self) {
        if (other.channels, other.frames) != (self.channels, self.frames) {
            return;
        }
        let channels = self.channels;
        for column in 0..self.read.len() {
            if other.read[column] && !self.read[column] {
                let values = column * channels..(column + 1) * channels;
                self.peak[values.clone()].copy_from_slice(&other.peak[values.clone()]);
                self.rms[values.clone()].copy_from_slice(&other.rms[values]);
                self.read[column] = true;
            }
        }
        for (peak, &theirs) in self.channel_peaks.iter_mut().zip(&other.channel_peaks) {
            *peak = (*peak).max(theirs);
        }
    }

    /// Stores what was read of `column`: interleaved samples of all channels.
    fn store(&mut self, column: usize, samples: &[i32]) {
        let channels = self.channels;
        let mut peaks = vec![0u32; channels];
        let mut squares = vec![0f64; channels];
        let mut count = 0usize;
        for frame in samples.chunks_exact(channels) {
            for ((peak, square), &sample) in peaks.iter_mut().zip(&mut squares).zip(frame) {
                *peak = (*peak).max(sample.unsigned_abs());
                let value = f64::from(sample);
                *square += value * value;
            }
            count += 1;
        }
        let base = column * channels;
        for channel in 0..channels {
            self.peak[base + channel] = top_bits(f64::from(peaks[channel]));
            let rms = (squares[channel] / count.max(1) as f64).sqrt();
            self.rms[base + channel] = top_bits(rms);
            self.channel_peaks[channel] = self.channel_peaks[channel].max(peaks[channel]);
        }
        self.read[column] = true;
    }
}

/// The top 16 bits of a 32-bit magnitude, saturated.
fn top_bits(value: f64) -> u16 {
    (value / 65536.0).round().min(f64::from(u16::MAX)) as u16
}

/// The order the columns are read in: every 64th first, then every 32nd not read yet, and so on.
fn coarse_to_fine(columns: usize) -> impl Iterator<Item = usize> {
    let steps = std::iter::successors(Some(FIRST_STEP), |&step| (step > 1).then_some(step / 2));
    steps.flat_map(move |step| {
        (0..columns)
            .step_by(step)
            .filter(move |&column| step == FIRST_STEP || column % (step * 2) != 0)
    })
}

/// Reads `session` into `overview`, coarse to fine, skipping columns read already. Calls `progress`
/// after each column with the overview so far, and returns `false` if `cancelled` says so before
/// the end; the columns read until then are kept.
pub fn scan_overview(
    session: &Session,
    overview: &mut Overview,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&Overview),
) -> io::Result<bool> {
    let mut audio = SessionAudio::new(session);
    let mut samples = Vec::new();
    for column in coarse_to_fine(overview.columns()) {
        if overview.read[column] {
            continue;
        }
        if cancelled() {
            return Ok(false);
        }
        let (start, end) = overview.column_range(column);
        samples.clear();
        if overview.whole {
            audio.read(start, (end - start) as usize, &mut samples)?;
        } else {
            let length = end - start;
            for piece in 0..PIECES as u64 {
                let at = start + piece * length / PIECES as u64;
                let count = PIECE_FRAMES.min((end - at) as usize);
                audio.read(at, count, &mut samples)?;
            }
        }
        overview.store(column, &samples);
        progress(overview);
    }
    Ok(true)
}

/// Draws the waveform of `channels` (from 0) as an alpha mask `width` by `height` pixels, row by
/// row: the RMS body fully opaque and the peaks beyond it half, mirrored around the middle. A pixel
/// column takes the loudest of those channels over the columns it covers, or of the nearest column
/// read if none of them is. The waveform is raised to fill its height from its loudest peak, by at
/// most 30 dB, so silence stays a flat line.
pub fn render_mask(
    overview: &Overview,
    channels: &[usize],
    width: usize,
    height: usize,
) -> Vec<u8> {
    let mut mask = vec![0u8; width * height];
    if width == 0 || height == 0 {
        return mask;
    }
    let channels: Vec<usize> = channels
        .iter()
        .copied()
        .filter(|&c| c < overview.channels)
        .collect();
    let columns = overview.columns();
    let nearest = nearest_read(&overview.read);
    let value = |values: &[u16], column: usize| -> u16 {
        let base = column * overview.channels;
        channels
            .iter()
            .map(|&c| values[base + c])
            .max()
            .unwrap_or(0)
    };
    let loudest = (0..columns)
        .filter(|&c| overview.read[c])
        .map(|c| value(&overview.peak, c))
        .max()
        .unwrap_or(0);
    let gain = if loudest == 0 {
        0.0
    } else {
        (FULL_SCALE / f64::from(loudest)).min(MAX_GAIN)
    };

    let middle = height as f64 / 2.0;
    for x in 0..width {
        let (mut peak, mut rms) = (0u16, 0u16);
        if columns > 0 {
            let first = x * columns / width;
            let last = ((x + 1) * columns / width).max(first + 1).min(columns);
            let mut any = false;
            for column in first..last {
                if overview.read[column] {
                    any = true;
                    peak = peak.max(value(&overview.peak, column));
                    rms = rms.max(value(&overview.rms, column));
                }
            }
            if !any && let Some(column) = nearest[(first + last) / 2] {
                peak = value(&overview.peak, column);
                rms = value(&overview.rms, column);
            }
        }
        let scale = |v: u16| (f64::from(v) / FULL_SCALE * gain).min(1.0) * middle;
        // At least a hairline, so silence shows as a flat line.
        let rms_reach = scale(rms).max(0.75);
        let peak_reach = scale(peak).max(rms_reach);
        for y in 0..height {
            let distance = (y as f64 + 0.5 - middle).abs();
            let body = (rms_reach - distance + 0.5).clamp(0.0, 1.0);
            let edge = (peak_reach - distance + 0.5).clamp(0.0, 1.0);
            let alpha = 255.0 * body + PEAK_ALPHA * (edge - body);
            mask[y * width + x] = alpha.round() as u8;
        }
    }
    mask
}

/// For each column, the nearest column that was read, if any is.
fn nearest_read(read: &[bool]) -> Vec<Option<usize>> {
    let mut before = vec![None; read.len()];
    let mut last = None;
    for (column, &r) in read.iter().enumerate() {
        if r {
            last = Some(column);
        }
        before[column] = last;
    }
    let mut next = None;
    let mut nearest = vec![None; read.len()];
    for column in (0..read.len()).rev() {
        if read[column] {
            next = Some(column);
        }
        nearest[column] = match (before[column], next) {
            (Some(b), Some(n)) => Some(if column - b <= n - column { b } else { n }),
            (b, n) => b.or(n),
        };
    }
    nearest
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::fixtures::SessionFixture;

    fn open(fixture: &SessionFixture) -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::open(&fixture.write(dir.path())).unwrap();
        (dir, session)
    }

    fn scan(session: &Session) -> Overview {
        let mut overview = Overview::of(session);
        assert!(scan_overview(session, &mut overview, &|| false, &mut |_| {}).unwrap());
        overview
    }

    fn true_peak(channel: u16, frames: std::ops::Range<u32>) -> u32 {
        frames
            .map(|frame| SessionFixture::sample(channel, frame).unsigned_abs())
            .max()
            .unwrap()
    }

    #[test]
    fn a_short_session_is_read_whole() {
        // 8 channels of 1024 frames per block: takes of 2, 1 and 2 blocks, 5120 frames, so 10
        // columns of 512, and the column at 2048..2560 spans the end of the first take.
        let fixture = SessionFixture {
            take_blocks: vec![2, 1, 2],
            ..SessionFixture::default()
        };
        let (_dir, session) = open(&fixture);
        let overview = scan(&session);
        assert_eq!(overview.columns(), 10);
        assert!(overview.is_finished());
        for column in 0..10 {
            let (start, end) = overview.column_range(column);
            for channel in 0..8u16 {
                let peak = true_peak(channel, start as u32..end as u32);
                let kept = overview.peak[column * 8 + usize::from(channel)];
                assert_eq!(kept, top_bits(f64::from(peak)), "{column} {channel}");
            }
        }
        let levels = overview.levels();
        assert!(levels.complete);
        let frames = fixture.log().frames;
        let peaks: Vec<u32> = (0..8).map(|c| true_peak(c, 0..frames)).collect();
        assert_eq!(levels.peaks, peaks);
    }

    #[test]
    fn a_long_session_is_read_in_pieces() {
        // 8 channels: 1024 frames per block, so 1126400 frames: 2048 columns of 550.
        let fixture = SessionFixture {
            take_blocks: vec![700, 400],
            ..SessionFixture::default()
        };
        let (_dir, session) = open(&fixture);
        let mut overview = Overview::of(&session);
        assert!(!overview.whole);
        let mut columns_seen = 0;
        assert!(
            scan_overview(&session, &mut overview, &|| false, &mut |o| {
                columns_seen += 1;
                assert_eq!(o.columns_read(), columns_seen);
            })
            .unwrap()
        );
        assert_eq!(overview.columns(), COLUMNS);
        assert_eq!(columns_seen, COLUMNS);
        assert!(overview.is_finished());
        assert!(!overview.levels().complete);

        // Every value is at most the true one. The fixture's samples wrap every 131072 frames.
        let frames = fixture.log().frames;
        for column in 0..COLUMNS {
            let (start, end) = overview.column_range(column);
            for channel in 0..8u16 {
                let peak = true_peak(channel, start as u32..end as u32);
                let kept = overview.peak[column * 8 + usize::from(channel)];
                assert!(kept <= top_bits(f64::from(peak)));
                assert!(overview.rms[column * 8 + usize::from(channel)] <= kept);
            }
        }
        let peaks: Vec<u32> = (0..8).map(|c| true_peak(c, 0..frames)).collect();
        for (found, real) in overview.levels().peaks.iter().zip(peaks) {
            assert!(*found <= real && *found > 0);
        }
    }

    #[test]
    fn a_long_session_reads_within_the_budget() {
        let mut overview = Overview::new(16, 48_000 * 3600);
        assert!(!overview.whole);
        // The pieces of each column fit in it and stay inside the session.
        let mut total = 0u64;
        for column in 0..overview.columns() {
            let (start, end) = overview.column_range(column);
            for piece in 0..PIECES as u64 {
                let at = start + piece * (end - start) / PIECES as u64;
                total += PIECE_FRAMES.min((end - at) as usize) as u64;
                assert!(at + PIECE_FRAMES as u64 <= end);
            }
        }
        assert!(total <= 1 << 20, "{total}");
        overview.read.fill(true);
        assert!(overview.is_finished());
    }

    #[test]
    fn columns_are_read_coarse_to_fine() {
        let order: Vec<usize> = coarse_to_fine(COLUMNS).collect();
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..COLUMNS).collect::<Vec<_>>(), "each column once");
        assert!(order[..32].iter().all(|c| c % 64 == 0));
        assert!(order[32..64].iter().all(|c| c % 64 == 32));

        // After the first round the mask has no gaps. 8 channels of 200 blocks: 400 columns, of
        // which 7 are read first.
        let fixture = SessionFixture {
            take_blocks: vec![200],
            ..SessionFixture::default()
        };
        let (_dir, session) = open(&fixture);
        let mut overview = Overview::of(&session);
        assert_eq!(overview.columns(), 400);
        let done = Cell::new(0);
        let finished = scan_overview(&session, &mut overview, &|| done.get() >= 7, &mut |_| {
            done.set(done.get() + 1);
        })
        .unwrap();
        assert!(!finished);
        assert_eq!(overview.columns_read(), 7);
        assert!((0..400).step_by(64).all(|c| overview.read[c]));
        let mask = render_mask(&overview, &[0, 1], 500, 20);
        for x in 0..500 {
            // The fixture is never silent, so every pixel column reaches beyond the hairline.
            assert_eq!(mask[7 * 500 + x], 255, "column {x}");
        }

        // Scanning again only reads the rest.
        let mut more = 0;
        assert!(scan_overview(&session, &mut overview, &|| false, &mut |_| more += 1).unwrap());
        assert_eq!(more, 400 - 7);
    }

    #[test]
    fn cancelling_keeps_finished_columns() {
        let fixture = SessionFixture {
            take_blocks: vec![3],
            ..SessionFixture::default()
        };
        let (_dir, session) = open(&fixture);
        let mut overview = Overview::of(&session);
        let count = Cell::new(0);
        let finished = scan_overview(&session, &mut overview, &|| count.get() == 2, &mut |_| {
            count.set(count.get() + 1);
        })
        .unwrap();
        assert!(!finished);
        assert_eq!(overview.columns_read(), 2);
        assert!(!overview.levels().complete);

        // Another scan's columns are taken in.
        let full = scan(&session);
        let mut merged = overview.clone();
        merged.merge(&full);
        assert_eq!(merged, full);
        let mut other = Overview::new(8, 99);
        other.merge(&full);
        assert_eq!(other.columns_read(), 0);
    }

    /// An overview with given peak and RMS per column of one channel, all read.
    fn made(peaks: &[u16], rms: &[u16]) -> Overview {
        let mut overview = Overview::new(1, peaks.len() as u64 * 512);
        overview.peak = peaks.to_vec();
        overview.rms = rms.to_vec();
        overview.read.fill(true);
        overview
    }

    fn column(mask: &[u8], width: usize, x: usize) -> Vec<u8> {
        mask.iter().skip(x).step_by(width).copied().collect()
    }

    #[test]
    fn masks_are_mirrored_two_tones() {
        let overview = made(&[32768, 16384], &[16384, 8192]);
        let mask = render_mask(&overview, &[0], 2, 8);
        assert_eq!(mask.len(), 16);
        // Full scale: RMS reaches half way from the middle, the peak to the edges.
        assert_eq!(
            column(&mask, 2, 0),
            [128, 128, 255, 255, 255, 255, 128, 128]
        );
        assert_eq!(column(&mask, 2, 1), [0, 0, 128, 255, 255, 128, 0, 0]);

        // Wider than the columns: each column stretches.
        let wide = render_mask(&overview, &[0], 6, 8);
        assert_eq!(column(&wide, 6, 2), column(&mask, 2, 0));
        assert_eq!(column(&wide, 6, 3), column(&mask, 2, 1));
        // Narrower: the loudest column wins.
        let narrow = render_mask(&overview, &[0], 1, 8);
        assert_eq!(column(&narrow, 1, 0), column(&mask, 2, 0));
        assert!(render_mask(&overview, &[0], 0, 8).is_empty());
    }

    #[test]
    fn masks_are_raised_at_most_30_db() {
        // A quiet channel fills its height.
        let quiet = made(&[2048, 1024], &[2048, 1024]);
        let mask = render_mask(&quiet, &[0], 1, 8);
        assert_eq!(column(&mask, 1, 0), [255; 8]);
        // Quieter than -30 dB is raised 30 dB only: 1000 / 32768 * 31.6 reaches 96.5 % of the way.
        let low = made(&[1000], &[1000]);
        let mask = render_mask(&low, &[0], 1, 100);
        assert_eq!(column(&mask, 1, 0)[..3], [0, 64, 255]);
        // So a channel at -90 dB stays a hairline.
        let silent = made(&[1, 1], &[1, 1]);
        let mask = render_mask(&silent, &[0], 2, 8);
        assert_eq!(column(&mask, 2, 0), [0, 0, 0, 191, 191, 0, 0, 0]);
        // Silence is a flat line.
        let nothing = made(&[0], &[0]);
        let mask = render_mask(&nothing, &[0], 1, 8);
        assert_eq!(column(&mask, 1, 0), [0, 0, 0, 191, 191, 0, 0, 0]);
    }

    #[test]
    fn masks_of_some_channels() {
        let mut overview = Overview::new(2, 512);
        // Channel 0 loud, channel 1 silent.
        overview.peak = vec![32768, 0];
        overview.rms = vec![32768, 0];
        overview.read.fill(true);
        let both = render_mask(&overview, &[0, 1], 1, 4);
        assert_eq!(both, [255; 4]);
        let second = render_mask(&overview, &[1], 1, 4);
        assert_eq!(second, [0, 191, 191, 0]);
        // A channel past the session draws a flat line.
        assert_eq!(render_mask(&overview, &[5], 1, 4), second);
    }

    #[test]
    fn unread_columns_take_the_nearest() {
        assert_eq!(
            nearest_read(&[false, true, false, false, false, true]),
            [Some(1), Some(1), Some(1), Some(1), Some(5), Some(5)]
        );
        assert_eq!(nearest_read(&[false, false]), [None, None]);
    }

    /// How close the quick scan comes to the truth on real recordings: every column of every
    /// channel is read whole and compared. Only reads the folder. Run with
    /// `cargo test --release -p xlive-core console_recordings_overview -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs console recordings in XLIVE_TEST_DATA"]
    fn console_recordings_overview() {
        let root = std::env::var_os("XLIVE_TEST_DATA").expect("XLIVE_TEST_DATA is not set");
        let found = crate::session::scan(std::path::Path::new(&root)).unwrap();
        let (mut near, mut audible) = (0usize, 0usize);
        for found in &found {
            let session = found.session.as_ref().unwrap();
            let started = std::time::Instant::now();
            let quick = scan(session);
            let took = started.elapsed();
            let mut exact = Overview::of(session);
            exact.whole = true;
            assert!(scan_overview(session, &mut exact, &|| false, &mut |_| {}).unwrap());
            let (mut session_near, mut session_audible) = (0usize, 0usize);
            for (&q, &e) in quick.peak.iter().zip(&exact.peak) {
                assert!(q <= e);
                // Columns louder than -50 dBFS: is the quick peak within 6 dB?
                if e > 103 {
                    session_audible += 1;
                    if u32::from(q) * 2 >= u32::from(e) {
                        session_near += 1;
                    }
                }
            }
            for (&q, &e) in quick.channel_peaks.iter().zip(&exact.channel_peaks) {
                assert!(q <= e);
            }
            eprintln!(
                "{}: {} columns of {} frames, scanned in {took:?}; {session_near} of \
                 {session_audible} audible columns within 6 dB of the true peak",
                found.folder.display(),
                quick.columns(),
                quick.column_frames,
            );
            near += session_near;
            audible += session_audible;
        }
        eprintln!("all: {near} of {audible} within 6 dB");
        assert!(near * 10 >= audible * 9, "fewer than 90 % within 6 dB");
    }
}
