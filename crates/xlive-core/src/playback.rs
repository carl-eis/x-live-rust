//! Turns a session into stereo audio for listening: reads the takes from any position, mixes the
//! chosen channels to two and changes the sample rate to the sound card's. Also finds the level of
//! each channel, so the user can see which channels hold anything.
//!
//! There is no sound card code here; the app plays what [`Renderer::render`] gives.

use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::PathBuf;

use crate::session::Session;
use crate::split::{ChannelSetup, right_sides};

/// One thing that can be listened to: a channel, or a stereo pair from the channel setup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Recorded channels, from 0: one, or left and right.
    pub channels: Vec<usize>,
    /// Whether the channel setup extracts it.
    pub extract: bool,
    /// Such as `5-6 Keys`, or `3` without a name.
    pub label: String,
}

/// Every channel of a session with `session_channels` channels, paired as the channel setup pairs
/// them. Rows of `setup` past the session are ignored; channels past `setup` are single.
pub fn sources(setup: &[ChannelSetup], session_channels: u16) -> Vec<Source> {
    let count = usize::from(session_channels);
    let right = right_sides(setup);
    let mut sources = Vec::new();
    let mut index = 0;
    while index < count {
        let channel = setup.get(index);
        let pairs = channel.is_some_and(|c| c.extract && c.stereo)
            && !right.get(index).copied().unwrap_or(false)
            && index + 1 < count;
        let channels = if pairs {
            vec![index, index + 1]
        } else {
            vec![index]
        };
        let numbers = match channels[..] {
            [left, right] => format!("{}-{}", left + 1, right + 1),
            _ => (index + 1).to_string(),
        };
        let name = channel.map_or("", |c| c.name.trim());
        sources.push(Source {
            label: format!("{numbers} {name}").trim_end().to_owned(),
            extract: channel.is_none_or(|c| c.extract),
            channels,
        });
        index += if pairs { 2 } else { 1 };
    }
    sources
}

/// How much of each recorded channel goes to the left and right outputs.
#[derive(Debug, Clone, PartialEq)]
pub struct Mix {
    gains: Vec<[f32; 2]>,
}

impl Mix {
    /// Plays `sources` together: a single channel in the middle, a pair to left and right. Several
    /// sources are turned down so that their sum clips less often.
    pub fn new(session_channels: u16, sources: &[&Source]) -> Self {
        let mut gains = vec![[0.0; 2]; usize::from(session_channels)];
        let gain = 1.0 / (sources.len().max(1) as f32).sqrt();
        for source in sources {
            match source.channels[..] {
                [left, right] => {
                    if let Some(g) = gains.get_mut(left) {
                        g[0] += gain;
                    }
                    if let Some(g) = gains.get_mut(right) {
                        g[1] += gain;
                    }
                }
                [mono] => {
                    if let Some(g) = gains.get_mut(mono) {
                        *g = [g[0] + gain, g[1] + gain];
                    }
                }
                _ => {}
            }
        }
        Self { gains }
    }

    /// Mixes interleaved X-Live samples to stereo frames.
    fn apply(&self, samples: &[i32], out: &mut Vec<[f32; 2]>) {
        let channels = self.gains.len().max(1);
        out.extend(samples.chunks_exact(channels).map(|frame| {
            let mut sum = [0.0f32; 2];
            for (&sample, gain) in frame.iter().zip(&self.gains) {
                let value = sample as f32 / 2_147_483_648.0;
                sum[0] += value * gain[0];
                sum[1] += value * gain[1];
            }
            sum
        }));
    }
}

/// The peak of each channel of a session, or of the part of it that was read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Levels {
    /// The highest absolute X-Live sample value of each channel.
    pub peaks: Vec<u32>,
    /// Every frame was read, so the peaks are exact. Otherwise the real peaks may be higher.
    pub complete: bool,
}

impl Levels {
    fn new(channels: usize) -> Self {
        Self {
            peaks: vec![0; channels],
            complete: false,
        }
    }

    /// Takes in interleaved samples of all channels.
    fn add(&mut self, samples: &[i32]) {
        let channels = self.peaks.len().max(1);
        for frame in samples.chunks_exact(channels) {
            for (peak, &sample) in self.peaks.iter_mut().zip(frame) {
                *peak = (*peak).max(sample.unsigned_abs());
            }
        }
    }

    /// Raises the peaks to those in `peaks`, and returns whether any changed.
    pub fn raise(&mut self, peaks: &[u32]) -> bool {
        let mut changed = false;
        for (peak, &other) in self.peaks.iter_mut().zip(peaks) {
            if other > *peak {
                *peak = other;
                changed = true;
            }
        }
        changed
    }
}

/// Frames read at each place by [`scan_levels`].
const SCAN_FRAMES: usize = 4096;

/// Finds the level of each channel quickly: reads all of a session up to `reads` times
/// [`SCAN_FRAMES`] frames long, or that many evenly spaced pieces of a longer one. Returns `None`
/// if `cancelled` says so before the end.
pub fn scan_levels(
    session: &Session,
    reads: usize,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<Option<Levels>> {
    let mut audio = SessionAudio::new(session);
    let mut levels = Levels::new(audio.channels);
    let wanted = (reads * SCAN_FRAMES) as u64;
    let complete = audio.frames <= wanted;
    let starts: Vec<u64> = if complete {
        (0..audio.frames).step_by(SCAN_FRAMES).collect()
    } else {
        let count = reads.max(1) as u64;
        let last = audio.frames - SCAN_FRAMES as u64;
        (0..count).map(|i| i * last / (count - 1).max(1)).collect()
    };
    let mut samples = Vec::new();
    for start in starts {
        if cancelled() {
            return Ok(None);
        }
        samples.clear();
        audio.read(start, SCAN_FRAMES, &mut samples)?;
        levels.add(&samples);
    }
    levels.complete = complete;
    Ok(Some(levels))
}

/// Reads a session's audio from any frame, across takes.
#[derive(Debug)]
struct SessionAudio {
    /// Path, where the audio starts, and frames, for each take.
    takes: Vec<(PathBuf, u64, u64)>,
    channels: usize,
    /// The length in `SE_LOG.BIN`. The last take may hold padding after it.
    frames: u64,
    /// The open take: its number and file.
    open: Option<(usize, File)>,
    bytes: Vec<u8>,
}

impl SessionAudio {
    fn new(session: &Session) -> Self {
        let channels = usize::from(session.log.channels).max(1);
        let frame_bytes = channels as u64 * 4;
        Self {
            takes: session
                .takes
                .iter()
                .map(|take| {
                    let frames = take.data_bytes / frame_bytes;
                    (take.path.clone(), take.data_offset, frames)
                })
                .collect(),
            channels,
            frames: u64::from(session.log.frames),
            open: None,
            bytes: Vec::new(),
        }
    }

    /// Appends up to `count` frames from `start` to `out`, and returns how many. Fewer only at the
    /// end of the session.
    fn read(&mut self, start: u64, count: usize, out: &mut Vec<i32>) -> io::Result<usize> {
        let end = self.frames.min(start.saturating_add(count as u64));
        let mut frame = start;
        let mut take_start = 0;
        for number in 0..self.takes.len() {
            let (_, offset, take_frames) = self.takes[number];
            let take_end = take_start + take_frames;
            if frame < end && frame < take_end {
                let wanted = (end.min(take_end) - frame) as usize;
                let position = offset + (frame - take_start) * self.channels as u64 * 4;
                self.read_take(number, position, wanted * self.channels * 4)?;
                out.extend(
                    self.bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|&b| i32::from_le_bytes(b)),
                );
                frame += wanted as u64;
            }
            take_start = take_end;
        }
        Ok((frame - start) as usize)
    }

    /// Reads `len` bytes at `position` of take `number` into `self.bytes`.
    fn read_take(&mut self, number: usize, position: u64, len: usize) -> io::Result<()> {
        if self.open.as_ref().is_none_or(|(open, _)| *open != number) {
            let file = File::open(&self.takes[number].0)?;
            self.open = Some((number, file));
        }
        let Some((_, file)) = &mut self.open else {
            unreachable!("opened above");
        };
        file.seek(SeekFrom::Start(position))?;
        self.bytes.resize(len, 0);
        file.read_exact(&mut self.bytes)
    }
}

/// Stereo audio from a session at the sound card's sample rate.
#[derive(Debug)]
pub struct Renderer {
    audio: SessionAudio,
    mix: Mix,
    /// Session frames per output frame.
    ratio: f64,
    /// The session frame the next output frame comes from.
    position: f64,
    samples: Vec<i32>,
    mixed: Vec<[f32; 2]>,
    /// Of everything read so far.
    levels: Levels,
}

impl Renderer {
    /// Opens nothing yet: the takes are opened when they are read.
    pub fn new(session: &Session, output_rate: u32, mix: Mix) -> Self {
        Self {
            audio: SessionAudio::new(session),
            mix,
            ratio: f64::from(session.log.sample_rate) / f64::from(output_rate.max(1)),
            position: 0.0,
            samples: Vec::new(),
            mixed: Vec::new(),
            levels: Levels::new(usize::from(session.log.channels).max(1)),
        }
    }

    /// The peak of each channel in what was played so far.
    pub fn peaks(&self) -> &[u32] {
        &self.levels.peaks
    }

    pub fn set_mix(&mut self, mix: Mix) {
        self.mix = mix;
    }

    /// Session frames per output frame.
    pub fn ratio(&self) -> f64 {
        self.ratio
    }

    /// The session frame the next output frame comes from.
    pub fn position(&self) -> f64 {
        self.position
    }

    /// Continues from session frame `frame`, or the end if it is past it.
    pub fn seek(&mut self, frame: u64) {
        self.position = frame.min(self.audio.frames) as f64;
    }

    /// Appends up to `count` stereo frames (left, right, left, ...) to `out` and returns how many.
    /// Returns 0 at the end of the session.
    pub fn render(&mut self, count: usize, out: &mut Vec<f32>) -> io::Result<usize> {
        let first = self.position.floor() as u64;
        // One extra frame to interpolate towards, and one for rounding.
        let needed = (count as f64 * self.ratio).ceil() as usize + 2;
        self.samples.clear();
        let read = self.audio.read(first, needed, &mut self.samples)?;
        self.levels.add(&self.samples);
        self.mixed.clear();
        self.mix.apply(&self.samples, &mut self.mixed);

        let mut written = 0;
        while written < count {
            let at = self.position - first as f64;
            let index = at as usize;
            let Some(&here) = self.mixed.get(index) else {
                break;
            };
            let fraction = (at - index as f64) as f32;
            // Past the last frame of the session there is nothing to move towards.
            let next = self.mixed.get(index + 1).copied().unwrap_or(here);
            for side in 0..2 {
                out.push(here[side] + (next[side] - here[side]) * fraction);
            }
            self.position += self.ratio;
            written += 1;
        }
        debug_assert!(written == count || read < needed);
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::SessionFixture;

    fn channel(extract: bool, name: &str, stereo: bool) -> ChannelSetup {
        ChannelSetup {
            extract,
            name: name.to_owned(),
            stereo,
        }
    }

    #[test]
    fn sources_follow_the_pairs() {
        let setup = [
            channel(true, "Kick", false),
            channel(true, "Keys", true),
            channel(true, "ignored", false),
            channel(false, "", true),
        ];
        let found = sources(&setup, 8);
        let labels: Vec<_> = found.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["1 Kick", "2-3 Keys", "4", "5", "6", "7", "8"]);
        assert_eq!(found[1].channels, [1, 2]);
        assert!(!found[2].extract);
        assert!(
            found[3].extract,
            "channels past the setup count as extracted"
        );
    }

    #[test]
    fn a_pair_on_the_last_channel_is_single() {
        let setup = vec![channel(true, "", false); 7]
            .into_iter()
            .chain([channel(true, "Last", true)])
            .collect::<Vec<_>>();
        let found = sources(&setup, 8);
        assert_eq!(found.last().unwrap().channels, [7]);
        assert_eq!(found.last().unwrap().label, "8 Last");
    }

    #[test]
    fn mixing() {
        let pair = Source {
            channels: vec![0, 1],
            extract: true,
            label: String::new(),
        };
        let mono = Source {
            channels: vec![2],
            extract: true,
            label: String::new(),
        };
        let half = 1 << 30;
        let mut out = Vec::new();
        Mix::new(4, &[&pair]).apply(&[half, -half, half, half], &mut out);
        assert_eq!(out, [[0.5, -0.5]]);

        out.clear();
        Mix::new(4, &[&mono]).apply(&[half, half, half, half], &mut out);
        assert_eq!(out, [[0.5, 0.5]]);

        out.clear();
        let gain = 1.0 / 2.0f32.sqrt();
        Mix::new(4, &[&pair, &mono]).apply(&[half, 0, half, half], &mut out);
        assert_eq!(out, [[gain, 0.5 * gain]]);
    }

    /// Frames of the fixture as they come out when only `channel` is played, at its own rate.
    fn expected(channel: u16, frames: std::ops::Range<u32>) -> Vec<f32> {
        frames
            .flat_map(|frame| {
                let value = SessionFixture::sample(channel, frame) as f32 / 2_147_483_648.0;
                [value, value]
            })
            .collect()
    }

    /// Also returns the folder, which must live as long as the renderer.
    fn renderer(
        fixture: &SessionFixture,
        rate: u32,
        channel: usize,
    ) -> (tempfile::TempDir, Renderer) {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::open(&fixture.write(dir.path())).unwrap();
        let source = Source {
            channels: vec![channel],
            extract: true,
            label: String::new(),
        };
        let renderer = Renderer::new(&session, rate, Mix::new(fixture.channels, &[&source]));
        (dir, renderer)
    }

    #[test]
    fn reads_across_takes_and_seeks() {
        // 8 channels: 1024 frames per 32 KB block; three takes of 1, 2 and 1 blocks.
        let fixture = SessionFixture {
            take_blocks: vec![1, 2, 1],
            ..SessionFixture::default()
        };
        let (_dir, mut renderer) = renderer(&fixture, 48000, 3);
        let mut out = Vec::new();
        let mut total = 0;
        loop {
            let count = renderer.render(700, &mut out).unwrap();
            if count == 0 {
                break;
            }
            total += count;
        }
        assert_eq!(total, 4096);
        assert_eq!(out, expected(3, 0..4096));

        renderer.seek(3000);
        out.clear();
        assert_eq!(renderer.render(100, &mut out).unwrap(), 100);
        assert_eq!(out, expected(3, 3000..3100));

        renderer.seek(99_999);
        assert_eq!(renderer.render(100, &mut out).unwrap(), 0);
    }

    /// The real peak of each channel of the fixture.
    fn true_peaks(fixture: &SessionFixture) -> Vec<u32> {
        let frames = fixture.log().frames;
        (0..fixture.channels)
            .map(|channel| {
                (0..frames)
                    .map(|frame| SessionFixture::sample(channel, frame).unsigned_abs())
                    .max()
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn levels_of_a_short_session_are_exact() {
        let fixture = SessionFixture {
            take_blocks: vec![2, 1],
            ..SessionFixture::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let session = Session::open(&fixture.write(dir.path())).unwrap();
        let levels = scan_levels(&session, 64, &|| false).unwrap().unwrap();
        assert!(levels.complete);
        assert_eq!(levels.peaks, true_peaks(&fixture));
        assert_eq!(scan_levels(&session, 64, &|| true).unwrap(), None);
    }

    #[test]
    fn levels_of_a_long_session_are_a_sample() {
        // 8 channels of 1024 frames per block: 40960 frames, read 3 times 4096.
        let fixture = SessionFixture {
            take_blocks: vec![30, 10],
            ..SessionFixture::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let session = Session::open(&fixture.write(dir.path())).unwrap();
        let levels = scan_levels(&session, 3, &|| false).unwrap().unwrap();
        assert!(!levels.complete);
        // The last piece ends at the last frame, which holds the highest value of each channel.
        assert_eq!(levels.peaks, true_peaks(&fixture));

        let mut lower = Levels {
            peaks: vec![0, u32::MAX],
            complete: false,
        };
        assert!(lower.raise(&[5, 5]));
        assert_eq!(lower.peaks, [5, u32::MAX]);
        assert!(!lower.raise(&[5, 5]));
    }

    #[test]
    fn the_renderer_measures_what_it_plays() {
        let fixture = SessionFixture::default();
        let (_dir, mut renderer) = renderer(&fixture, 48000, 0);
        assert!(renderer.peaks().iter().all(|&p| p == 0));
        let mut out = Vec::new();
        while renderer.render(500, &mut out).unwrap() > 0 {}
        assert_eq!(renderer.peaks(), true_peaks(&fixture));
    }

    #[test]
    fn changes_the_sample_rate() {
        let fixture = SessionFixture {
            sample_rate: 44100,
            ..SessionFixture::default()
        };
        let (_dir, mut renderer) = renderer(&fixture, 48000, 0);
        assert!((renderer.ratio() - 0.91875).abs() < 1e-12);
        let mut out = Vec::new();
        while renderer.render(333, &mut out).unwrap() > 0 {}
        // 1024 session frames last 1024 / 0.91875 output frames.
        let frames = out.len() / 2;
        assert!((1114..=1115).contains(&frames), "{frames}");

        // Output frame 1 lies between session frames 0 and 1.
        let [a, b] = [0, 1].map(|f| SessionFixture::sample(0, f) as f32 / 2_147_483_648.0);
        let between = a + (b - a) * 0.91875;
        assert!((out[2] - between).abs() < 1e-6);
    }
}
