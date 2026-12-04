use std::path::Path;

use super::*;
use crate::fixtures::SessionFixture;
use crate::sample::SampleFormat;
use crate::session::{MAX_MARKERS, Session};
use crate::split::{self, ChannelSetup, MAX_CHANNELS, SessionJob, SplitSettings};
use crate::wav::{BLOCK_BYTES, WavSpec, WavWriter};

fn time() -> NaiveDateTime {
    "2026-08-09T09:27:34".parse().unwrap()
}

/// Writes `samples` (X-Live samples, interleaved) as an integer WAV file.
fn write_wav(path: &Path, channels: u16, sample_rate: u32, format: SampleFormat, samples: &[i32]) {
    let spec = WavSpec {
        channels,
        sample_rate,
        format,
    };
    let mut writer = WavWriter::new(File::create(path).unwrap(), spec).unwrap();
    let mut bytes = Vec::new();
    sample::encode(samples, format, &mut bytes);
    writer.write(&bytes).unwrap();
    writer.finish(&[]).unwrap();
}

/// A 32-bit float WAV file, which [`WavWriter`] doesn't write.
fn write_float(path: &Path, channels: u16, values: &[f32]) {
    let data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x03\0".to_vec();
    bytes.extend(channels.to_le_bytes());
    bytes.extend(48000u32.to_le_bytes());
    bytes.extend((48000 * 4 * u32::from(channels)).to_le_bytes());
    bytes.extend((4 * channels).to_le_bytes());
    bytes.extend(32u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend(data);
    fs::write(path, bytes).unwrap();
}

/// A mono ramp that is different for each `seed`, as X-Live samples.
fn ramp(seed: i32, frames: usize) -> Vec<i32> {
    (0..frames as i32)
        .map(|frame| ((seed << 16) + frame) << 8)
        .collect()
}

fn settings(inputs: &[PathBuf], output: &Path) -> MergeSettings {
    MergeSettings::new(inputs.to_vec(), output.to_owned(), time())
}

fn run(settings: &MergeSettings) -> Result<MergeReport, MergeError> {
    merge(settings, &CancelFlag::default(), &mut |_| {})
}

/// The session's log and all its audio, takes joined, interleaved.
fn read_session(folder: &Path) -> (SeLog, Vec<i32>) {
    let session = Session::open(folder).unwrap();
    let mut samples = Vec::new();
    for take in &session.takes {
        let bytes = fs::read(&take.path).unwrap();
        let (words, _) = bytes[take.data_offset as usize..].as_chunks::<4>();
        samples.extend(words.iter().map(|&w| i32::from_le_bytes(w)));
    }
    (session.log, samples)
}

/// Channel `channel` of interleaved `samples`.
fn channel(samples: &[i32], channels: u16, channel: usize) -> Vec<i32> {
    let frames = samples.chunks_exact(usize::from(channels));
    frames.map(|frame| frame[channel]).collect()
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn converts_every_input_format_and_fills_the_channels() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    let frames = 1500;
    let kick = ramp(1, frames);
    // A stereo file is interleaved left, right.
    let keys: Vec<i32> = ramp(2, frames - 100)
        .into_iter()
        .flat_map(|s| [s, -s])
        .collect();
    write_wav(&path("kick.wav"), 1, 48000, SampleFormat::I24, &kick);
    write_wav(&path("keys.wav"), 2, 48000, SampleFormat::I24, &keys);
    // 16-bit: only the top 16 bits survive.
    write_wav(&path("bass.wav"), 1, 48000, SampleFormat::I16, &kick);
    // 32-bit integer with a non-zero low byte, which is rounded away.
    let mut fine = Vec::new();
    sample::encode(&[0x1234_5680, -0x0000_0081], SampleFormat::I32, &mut fine);
    let spec = WavSpec {
        channels: 1,
        sample_rate: 48000,
        format: SampleFormat::I32,
    };
    let mut writer = WavWriter::new(File::create(path("fine.wav")).unwrap(), spec).unwrap();
    writer.write(&fine).unwrap();
    writer.finish(&[]).unwrap();
    write_float(&path("float.wav"), 1, &[0.5, -1.0, 1.5, -2.0, f32::NAN]);

    let names = ["kick.wav", "keys.wav", "bass.wav", "fine.wav", "float.wav"];
    let inputs: Vec<_> = names.iter().map(|n| path(n)).collect();
    let out = tmp.path().join("X_LIVE");
    let report = run(&settings(&inputs, &out)).unwrap();

    assert_eq!(report.folder, out.join("5D094B71"));
    assert_eq!(names_in(&out), ["5D094B71"]);
    assert_eq!(names_in(&report.folder), ["00000001.WAV", "SE_LOG.BIN"]);
    let (log, samples) = read_session(&report.folder);
    assert_eq!(log, report.log);
    assert_eq!((log.channels, log.sample_rate), (8, 48000));
    // 1500 frames, padded to two blocks of 1024.
    assert_eq!(
        (log.frames, log.takes.as_slice()),
        (2048, [16384].as_slice())
    );
    assert_eq!(report.used_channels, 6);

    let padded = |mut samples: Vec<i32>| {
        samples.resize(2048, 0);
        samples
    };
    assert_eq!(channel(&samples, 8, 0), padded(kick.clone()));
    let left = ramp(2, frames - 100);
    assert_eq!(channel(&samples, 8, 1), padded(left.clone()));
    let right = left.iter().map(|s| -s).collect();
    assert_eq!(channel(&samples, 8, 2), padded(right));
    let bass = kick.iter().map(|s| (s + 0x8000) & !0xFFFF).collect();
    assert_eq!(channel(&samples, 8, 3), padded(bass));
    assert_eq!(channel(&samples, 8, 4), padded(vec![0x1234_5700, -0x100]));
    let float = vec![0x4000_0000, i32::MIN, 0x7FFF_FF00, i32::MIN, 0];
    assert_eq!(channel(&samples, 8, 5), padded(float));
    for silent in 6..8 {
        assert!(channel(&samples, 8, silent).iter().all(|&s| s == 0));
    }

    let clipped: Vec<_> = report.inputs.iter().map(|i| i.clipped).collect();
    assert_eq!(clipped, [0, 0, 0, 0, 3]);
    let padding: Vec<_> = report.inputs.iter().map(|i| i.padded_frames).collect();
    assert_eq!(padding, [548, 648, 548, 2046, 2043]);
    let text = report.to_string();
    assert!(text.contains("2-3    keys.wav"), "{text}");
    assert!(text.contains("(3 float samples clipped)"), "{text}");
    assert!(text.contains("7-8    silent"), "{text}");
}

#[test]
fn inputs_that_cant_be_converted_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    let good = path("good.wav");
    write_wav(&good, 1, 48000, SampleFormat::I24, &ramp(1, 10));
    write_wav(&path("8bit.wav"), 1, 48000, SampleFormat::U8, &ramp(1, 10));
    write_wav(&path("3ch.wav"), 3, 48000, SampleFormat::I24, &ramp(1, 30));
    write_wav(&path("96k.wav"), 1, 96000, SampleFormat::I24, &ramp(1, 10));
    write_wav(&path("44k.wav"), 1, 44100, SampleFormat::I24, &ramp(1, 10));
    write_wav(&path("empty.wav"), 1, 48000, SampleFormat::I24, &[]);
    fs::write(path("text.wav"), "not audio").unwrap();

    let out = tmp.path().join("X_LIVE");
    let refuse = |names: &[&str]| {
        let mut inputs = vec![good.clone()];
        inputs.extend(names.iter().map(|n| path(n)));
        run(&settings(&inputs, &out)).unwrap_err()
    };
    let input_error = |name: &str| match refuse(&[name]) {
        MergeError::Input { file, source } => {
            assert_eq!(file, name);
            source
        }
        e => panic!("{name}: {e}"),
    };
    assert!(matches!(input_error("8bit.wav"), InputError::EightBit));
    assert!(matches!(input_error("3ch.wav"), InputError::Channels(3)));
    assert!(matches!(
        input_error("96k.wav"),
        InputError::SampleRate(96000)
    ));
    assert!(matches!(input_error("empty.wav"), InputError::Empty));
    assert!(matches!(input_error("text.wav"), InputError::Read(_)));
    assert!(matches!(input_error("missing.wav"), InputError::Open(_)));
    assert!(matches!(
        refuse(&["44k.wav"]),
        MergeError::Plan(PlanError::MixedRates { .. })
    ));
    let many = vec!["good.wav"; 32];
    assert!(matches!(
        refuse(&many),
        MergeError::Plan(PlanError::TooManyChannels(33))
    ));
    // Nothing was written.
    assert!(!out.exists());
}

#[test]
fn long_sessions_are_divided_into_takes() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("long.wav");
    // 8 channels: 1024 frames per block. 5 blocks and a bit.
    let samples = ramp(3, 1024 * 5 + 10);
    write_wav(&input, 1, 44100, SampleFormat::I24, &samples);
    let out = tmp.path().join("X_LIVE");
    let mut settings = settings(&[input], &out);
    settings.max_take_bytes = 2 * BLOCK_BYTES;
    let report = run(&settings).unwrap();

    let names = names_in(&report.folder);
    assert_eq!(
        names,
        ["00000001.WAV", "00000002.WAV", "00000003.WAV", "SE_LOG.BIN"]
    );
    let (log, audio) = read_session(&report.folder);
    let block = BLOCK_BYTES / 4;
    assert_eq!(log.takes, [2 * block, 2 * block, 2 * block]);
    assert_eq!((log.sample_rate, log.frames), (44100, 6144));
    let mut expected = samples;
    expected.resize(6144, 0);
    assert_eq!(channel(&audio, 8, 0), expected);
}

#[test]
fn name_and_markers_are_written() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("a.wav");
    write_wav(&input, 1, 48000, SampleFormat::I24, &ramp(1, 48000));
    let out = tmp.path().join("X_LIVE");
    let mut settings = settings(&[input], &out);
    settings.name = SessionName::new("Sunday 9:30").unwrap();
    settings.markers = vec![0.75, 0.0, 0.5];
    let report = run(&settings).unwrap();
    let (log, _) = read_session(&report.folder);
    assert_eq!(log.name.to_string(), "Sunday 9:30");
    assert_eq!(log.markers, [0, 24000, 36000]);
    assert!(
        report
            .to_string()
            .contains("Session: 2026-08-09 09:27:34 Sunday 9:30")
    );

    // The session is 48128 frames long: 1.0 s is inside, 1.003 s (frame 48144) isn't.
    settings.markers = vec![1.003];
    assert!(matches!(
        run(&settings),
        Err(MergeError::Markers(MarkerError::PastEnd { .. }))
    ));
    settings.markers = vec![0.1; MAX_MARKERS + 1];
    assert!(matches!(
        run(&settings),
        Err(MergeError::Markers(MarkerError::TooMany(101)))
    ));
    assert_eq!(names_in(&out), ["5D094B71"]);
}

#[test]
fn a_taken_session_id_moves_on_by_two_seconds() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("a.wav");
    write_wav(&input, 1, 48000, SampleFormat::I24, &ramp(1, 10));
    let out = tmp.path().join("X_LIVE");
    fs::create_dir_all(out.join("5D094B71")).unwrap();
    fs::create_dir_all(out.join("5D094B72.part")).unwrap();
    let report = run(&settings(&[input], &out)).unwrap();
    assert_eq!(report.log.id, SessionId(0x5D09_4B73));
    assert_eq!(report.folder, out.join("5D094B73"));
}

#[test]
fn cancelling_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("a.wav");
    write_wav(&input, 1, 48000, SampleFormat::I24, &ramp(1, 100_000));
    let out = tmp.path().join("X_LIVE");
    let cancel = CancelFlag::default();
    let mut progress = |_| cancel.cancel();
    let result = merge(&settings(&[input], &out), &cancel, &mut progress);
    assert!(matches!(result, Err(MergeError::Cancelled)));
    assert!(names_in(&out).is_empty());
}

#[test]
fn the_self_check_rejects_damaged_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("a.wav");
    write_wav(&input, 1, 48000, SampleFormat::I24, &ramp(1, 3000));
    let out = tmp.path().join("X_LIVE");
    let mut settings = settings(&[input], &out);
    settings.markers = vec![0.01, 0.02];
    settings.max_take_bytes = 2 * BLOCK_BYTES;
    let good = run(&settings).unwrap();
    let log = good.log.clone();
    check::check(&good.folder, &log).unwrap();

    let damaged = |name: &str, damage: &dyn Fn(&Path)| {
        let folder = tmp.path().join(name);
        fs::create_dir(&folder).unwrap();
        for file in names_in(&good.folder) {
            fs::copy(good.folder.join(&file), folder.join(&file)).unwrap();
        }
        damage(&folder);
        check::check(&folder, &log).unwrap_err()
    };
    let take = |folder: &Path| folder.join("00000002.WAV");
    let edit = |path: PathBuf, at: usize, value: u8| {
        let mut bytes = fs::read(&path).unwrap();
        bytes[at] = value;
        fs::write(path, bytes).unwrap();
    };

    // The filler in the JUNK area: allowed in console recordings, but not in ours.
    let error = damaged("filler", &|f| edit(take(f), 1000, 0));
    assert!(matches!(error, CheckError::TakeHeader(name) if name == "00000002.WAV"));
    let error = damaged("inner data", &|f| edit(take(f), 504, b'D'));
    assert!(matches!(error, CheckError::TakeHeader(_)));
    let error = damaged("tail", &|f| {
        let mut bytes = fs::read(take(f)).unwrap();
        bytes.extend([0; 3]);
        fs::write(take(f), bytes).unwrap();
    });
    assert!(matches!(error, CheckError::TakeEnd(_)));
    let error = damaged("lower case", &|f| {
        fs::rename(take(f), f.join("tmp")).unwrap();
        fs::rename(f.join("tmp"), f.join("00000002.wav")).unwrap();
    });
    assert!(matches!(error, CheckError::ExtraFile(name) if name == "00000002.wav"));
    let error = damaged("extra", &|f| fs::write(f.join("notes.txt"), "x").unwrap());
    assert!(matches!(error, CheckError::ExtraFile(name) if name == "notes.txt"));
    let error = damaged("missing take", &|f| fs::remove_file(take(f)).unwrap());
    assert!(matches!(error, CheckError::Session(_)));
    let error = damaged("renamed", &|f| edit(f.join(SE_LOG_NAME), 1552, b'X'));
    assert!(matches!(error, CheckError::Log));

    let unsorted = SeLog {
        markers: vec![960, 480],
        ..log.clone()
    };
    let folder = tmp.path().join("unsorted");
    fs::create_dir(&folder).unwrap();
    for file in names_in(&good.folder) {
        fs::copy(good.folder.join(&file), folder.join(&file)).unwrap();
    }
    fs::write(folder.join(SE_LOG_NAME), unsorted.encode().unwrap()).unwrap();
    let error = check::check(&folder, &unsorted).unwrap_err();
    assert!(matches!(error, CheckError::MarkerOrder));
}

/// What `X32Wav_Xlive.c` writes for `ch_1.wav` to `ch_<n>.wav`, worked out from its source
/// (`MergeWavFiles`). Its input must be 24-bit mono files of `frames` frames, where the audio is a
/// whole number of 32 KB blocks, so that its trimming and our padding agree.
fn c_tool_output(
    inputs: &[Vec<i32>],
    frames: u32,
    id: u32,
    name: &[u8],
    markers: &[f32],
) -> (Vec<u8>, Vec<u8>) {
    let numb_chls = inputs.len() as u32;
    let num_channels = match numb_chls {
        0..=8 => 8,
        9..=16 => 16,
        _ => 32,
    };
    let take_samples = frames * num_channels;

    let mut log = Vec::new();
    for value in [
        id,
        num_channels,
        48000,
        id,
        1,
        markers.len() as u32,
        frames,
        take_samples,
    ] {
        log.extend(value.to_le_bytes());
    }
    log.extend([0; 255 * 4]);
    for &marker in markers {
        log.extend(((marker * 48000.0) as i32 as u32).to_le_bytes());
    }
    log.extend(vec![0; (125 - markers.len()) * 4]);
    let mut name16 = [0; 16];
    name16[..name.len()].copy_from_slice(name);
    log.extend(name16);
    log.extend([0; 480]);

    let data_bytes = take_samples * 4;
    let mut take = Vec::new();
    take.extend(b"RIFF");
    take.extend((data_bytes + 44 + 32716).to_le_bytes());
    take.extend(b"WAVEfmt ");
    take.extend(16u32.to_le_bytes());
    take.extend(1u16.to_le_bytes());
    take.extend((num_channels as u16).to_le_bytes());
    take.extend(48000u32.to_le_bytes());
    take.extend((48000 * num_channels * 4).to_le_bytes());
    take.extend((num_channels as u16 * 4).to_le_bytes());
    take.extend(32u16.to_le_bytes());
    take.extend(b"JUNK");
    take.extend(32716u32.to_le_bytes());
    take.extend([b' '; 460]);
    take.extend(b"data");
    take.extend(data_bytes.to_le_bytes());
    take.extend(vec![b' '; (32716 - 468) / 4 * 4]);
    take.extend(b"data");
    take.extend(data_bytes.to_le_bytes());
    for frame in 0..frames as usize {
        for input in inputs {
            take.extend(input[frame].to_le_bytes());
        }
        take.extend(vec![0; 4 * (num_channels - numb_chls) as usize]);
    }
    (log, take)
}

#[test]
fn output_matches_the_c_tool_worked_out_from_its_source() {
    let tmp = tempfile::tempdir().unwrap();
    for count in [3, 16, 20] {
        // A whole number of blocks for 8, 16 and 32 channels, and long enough for the markers.
        let frames = 32768;
        let inputs: Vec<_> = (0..count).map(|i| ramp(i + 1, frames as usize)).collect();
        let mut paths = Vec::new();
        for (i, samples) in inputs.iter().enumerate() {
            let path = tmp.path().join(format!("ch_{}.wav", i + 1));
            write_wav(&path, 1, 48000, SampleFormat::I24, samples);
            paths.push(path);
        }
        let out = tmp.path().join(format!("out{count}"));
        let mut settings = settings(&paths, &out);
        settings.name = SessionName::new("Test").unwrap();
        // Exact in binary, so the C tool's truncation and our rounding agree.
        settings.markers = vec![0.25, 0.5];
        let report = run(&settings).unwrap();

        let (log, take) = c_tool_output(&inputs, frames, 0x5D09_4B71, b"Test", &[0.25, 0.5]);
        assert!(fs::read(report.folder.join(SE_LOG_NAME)).unwrap() == log);
        assert!(
            fs::read(report.folder.join("00000001.WAV")).unwrap() == take,
            "{count} files"
        );
    }
}

#[test]
fn splitting_and_merging_gives_back_the_samples_and_markers() {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = SessionFixture {
        channels: 16,
        take_blocks: vec![2, 1, 3],
        markers: vec![511, 5, 1000],
        ..SessionFixture::default()
    };
    let original = fixture.write(tmp.path());
    let mut channels = vec![ChannelSetup::default(); MAX_CHANNELS];
    // One stereo pair, so a stereo file goes back into two channels.
    channels[2].stereo = true;
    let split_settings = SplitSettings {
        output: tmp.path().join("split"),
        format: SampleFormat::I24,
        number_names: true,
        silence_dbfs: None,
        markers: true,
        dither: false,
        reaper: false,
    };
    let job = SessionJob {
        folder: original.clone(),
        channels,
    };
    let report = split::split(
        std::slice::from_ref(&job),
        &split_settings,
        &CancelFlag::default(),
        &mut |_| {},
    )
    .unwrap();
    let output = report.sessions.into_iter().next().unwrap().result.unwrap();
    let folder = output.folder.unwrap();
    // `01.wav`, `02.wav`, `03-04.wav`, ...: the names sort in channel order.
    let inputs: Vec<_> = output.files.iter().map(|f| folder.join(f)).collect();
    assert_eq!(inputs.len(), 15);
    let markers = fs::read_to_string(folder.join("markers.txt")).unwrap();

    let mut settings = settings(&inputs, &tmp.path().join("X_LIVE"));
    settings.markers = markers::parse(&markers).unwrap();
    let merged = run(&settings).unwrap();

    let (log, samples) = read_session(&merged.folder);
    let (original_log, original_samples) = read_session(&original);
    assert_eq!(log.channels, 16);
    assert_eq!(log.frames, original_log.frames);
    assert_eq!(log.markers, [5, 511, 1000]);
    assert_eq!(log.takes.len(), 1);
    assert!(samples == original_samples);
}

/// Compares our output with a session written by the real `X32Wav_Xlive.c`. `XLIVE_C_SESSION` is
/// that session's folder; its parent holds the tool's input, `ch_1.wav` onwards, which must be
/// 24-bit mono files whose audio fills whole 32 KB blocks. Run with
/// `cargo test -p xlive-core c_tool_session -- --ignored`.
#[test]
#[ignore = "needs a session from the C tool in XLIVE_C_SESSION"]
fn c_tool_session_matches_ours() {
    let c_session = PathBuf::from(std::env::var_os("XLIVE_C_SESSION").expect("not set"));
    let parent = c_session.parent().unwrap();
    let inputs: Vec<_> = (1..=32)
        .map(|n| parent.join(format!("ch_{n}.wav")))
        .take_while(|path| path.exists())
        .collect();
    // The C tool names its takes in lower case.
    let c_log = SeLog::parse(&fs::read(c_session.join(SE_LOG_NAME)).unwrap()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let mut settings = settings(&inputs, tmp.path());
    settings.time = c_log.id.datetime().unwrap();
    settings.name = c_log.name;
    let rate = f64::from(c_log.sample_rate);
    settings.markers = c_log.markers.iter().map(|&m| f64::from(m) / rate).collect();
    let ours = run(&settings).unwrap();

    assert_eq!(ours.log.id, c_log.id);
    let log = fs::read(ours.folder.join(SE_LOG_NAME)).unwrap();
    assert!(
        log == fs::read(c_session.join(SE_LOG_NAME)).unwrap(),
        "SE_LOG.BIN differs"
    );
    for number in 1..=c_log.takes.len() {
        let name = take_file_name(number);
        let theirs = fs::read(c_session.join(name.to_lowercase())).unwrap();
        assert!(
            fs::read(ours.folder.join(&name)).unwrap() == theirs,
            "{name} differs"
        );
    }
    eprintln!(
        "{} inputs, {} takes: identical",
        inputs.len(),
        c_log.takes.len()
    );
}
