use super::*;
use crate::fixtures::SessionFixture;
use crate::session::{SE_LOG_NAME, SessionId, take_file_name};
use crate::wav::{TAKE_HEADER_BYTES, WavInfo};

fn settings(output: &Path) -> SplitSettings {
    SplitSettings {
        output: output.to_owned(),
        format: SampleFormat::I24,
        number_names: true,
        silence_dbfs: None,
        markers: true,
        dither: false,
        reaper: false,
    }
}

/// Every channel, as single files without names.
fn all_channels() -> Vec<ChannelSetup> {
    vec![ChannelSetup::default(); MAX_CHANNELS]
}

/// Each folder with the same channel setup.
fn jobs(folders: &[PathBuf], channels: &[ChannelSetup]) -> Vec<SessionJob> {
    let job = |folder: &PathBuf| SessionJob {
        folder: folder.clone(),
        channels: channels.to_vec(),
    };
    folders.iter().map(job).collect()
}

fn run(folder: &Path, settings: &SplitSettings) -> SplitReport {
    run_with(folder, settings, &all_channels())
}

fn run_with(folder: &Path, settings: &SplitSettings, channels: &[ChannelSetup]) -> SplitReport {
    let jobs = jobs(&[folder.to_owned()], channels);
    split(&jobs, settings, &CancelFlag::default(), &mut |_| {}).unwrap()
}

fn only(report: SplitReport) -> SessionOutput {
    let [session] = <[_; 1]>::try_from(report.sessions).unwrap();
    session.result.unwrap()
}

/// The file's layout, and its audio as X-Live samples.
fn read(path: &Path) -> (WavInfo, Vec<i32>) {
    let bytes = fs::read(path).unwrap();
    let info = WavInfo::read(&mut io::Cursor::new(&bytes)).unwrap();
    let audio = &bytes[info.data_offset as usize..][..info.data_bytes as usize];
    let mut samples = Vec::new();
    sample::decode(audio, info.spec.format, &mut samples);
    (info, samples)
}

fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Overwrites a channel of the session's first take.
fn set_channel(folder: &Path, channels: usize, channel: usize, sample: i32) {
    let path = folder.join(take_file_name(1));
    let mut bytes = fs::read(&path).unwrap();
    for frame in bytes[TAKE_HEADER_BYTES..].chunks_exact_mut(channels * 4) {
        frame[channel * 4..][..4].copy_from_slice(&sample.to_le_bytes());
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn splits_every_session_size_with_one_and_three_takes() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("new").join("out");
    let mut id = 0x5D09_4B71;
    for channels in [8, 16, 32] {
        for take_blocks in [vec![1], vec![2, 1, 3]] {
            id += 1;
            let fixture = SessionFixture {
                id: SessionId(id),
                channels,
                take_blocks,
                ..SessionFixture::default()
            };
            let output = only(run(&fixture.write(tmp.path()), &settings(&out)));
            assert_eq!(output.files.len(), usize::from(channels));
            let folder = output.folder.unwrap();
            assert_eq!(names_in(&folder), output.files);
            for channel in 0..channels {
                let (info, samples) = read(&folder.join(&output.files[usize::from(channel)]));
                assert_eq!((info.spec.channels, info.spec.sample_rate), (1, 48000));
                assert_eq!(info.spec.format, SampleFormat::I24);
                let expected: Vec<_> = (0..fixture.log().frames)
                    .map(|frame| SessionFixture::sample(channel, frame))
                    .collect();
                assert!(samples == expected, "channel {channel} of {channels}");
            }
        }
    }
}

#[test]
fn writes_stereo_pairs_in_every_bit_depth() {
    let tmp = tempfile::tempdir().unwrap();
    let source = SessionFixture::default().write(tmp.path());
    let mut settings = settings(&tmp.path().join("out"));
    let mut channels = all_channels();
    channels[4].stereo = true;
    channels[4].name = "Keys".to_owned();
    for format in [
        SampleFormat::U8,
        SampleFormat::I16,
        SampleFormat::I24,
        SampleFormat::I32,
    ] {
        settings.format = format;
        let output = only(run_with(&source, &settings, &channels));
        assert_eq!(output.files.len(), 7);
        let (info, samples) = read(&output.folder.unwrap().join("05-06_Keys.wav"));
        assert_eq!((info.spec.channels, info.spec.format), (2, format));

        let both = |frame| [4, 5].map(|channel| SessionFixture::sample(channel, frame));
        let original: Vec<_> = (0..1024).flat_map(both).collect();
        let (mut encoded, mut expected) = (Vec::new(), Vec::new());
        sample::encode(&original, format, &mut encoded);
        sample::decode(&encoded, format, &mut expected);
        assert!(samples == expected, "{format:?}");
    }
}

#[test]
fn exports_markers() {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = SessionFixture {
        // 1024 frames.
        markers: vec![480, 48, 5000],
        name: "A/B: take",
        ..SessionFixture::default()
    };
    let source = fixture.write(tmp.path());
    let mut settings = settings(&tmp.path().join("out"));
    let output = only(run(&source, &settings));
    let folder = output.folder.unwrap();
    assert!(folder.ends_with("2026-08-09 09-27-34 A_B_ take"));
    let text = fs::read_to_string(folder.join(MARKERS_FILE)).unwrap();
    assert_eq!(text, "0.001000\n0.010000\n");
    assert_eq!(read(&folder.join("01.wav")).0.cues, [48, 480]);
    assert!(output.warnings.iter().any(|w| w.starts_with("1 markers")));

    settings.markers = false;
    let output = only(run(&source, &settings));
    let folder = output.folder.unwrap();
    // Existing output is kept.
    assert!(folder.ends_with("2026-08-09 09-27-34 A_B_ take (2)"));
    assert!(!folder.join(MARKERS_FILE).exists());
    assert!(read(&folder.join("01.wav")).0.cues.is_empty());
}

#[test]
fn writes_a_reaper_project_for_the_files_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = SessionFixture {
        markers: vec![480],
        name: "Sunday",
        ..SessionFixture::default()
    };
    let source = fixture.write(tmp.path());
    set_channel(&source, 8, 1, 0);
    let mut settings = settings(&tmp.path().join("out"));
    settings.reaper = true;
    settings.silence_dbfs = Some(-70.0);
    let mut channels = all_channels();
    channels[0].name = "Kick".to_owned();
    for _ in 0..2 {
        let output = only(run_with(&source, &settings, &channels));
        let folder = output.folder.unwrap();
        // The project is named like its folder, also when that got a number.
        let name = format!("{}.RPP", folder.file_name().unwrap().to_string_lossy());
        assert_eq!(output.reaper.as_deref(), Some(name.as_str()));
        let text = fs::read_to_string(folder.join(&name)).unwrap();
        assert_eq!(
            text.matches("<TRACK").count(),
            7,
            "the silent file has none"
        );
        assert!(text.contains("FILE \"01_Kick.wav\""));
        assert!(!text.contains("02.wav"));
        assert!(text.contains("MARKER 1 0.010000"));
    }
}

#[test]
fn dithers_16_bit_output() {
    let tmp = tempfile::tempdir().unwrap();
    let source = SessionFixture::default().write(tmp.path());
    let mut settings = settings(&tmp.path().join("out"));
    settings.format = SampleFormat::I16;
    settings.dither = true;
    let output = only(run(&source, &settings));
    let (info, samples) = read(&output.folder.unwrap().join("03.wav"));
    assert_eq!(info.spec.format, SampleFormat::I16);
    let original: Vec<_> = (0..1024).map(|f| SessionFixture::sample(2, f)).collect();
    let mut plain = Vec::new();
    sample::encode(&original, SampleFormat::I16, &mut plain);
    let mut rounded = Vec::new();
    sample::decode(&plain, SampleFormat::I16, &mut rounded);
    assert_ne!(samples, rounded, "dither changes some samples");
    // By at most one 16-bit step, apart from saturation.
    for (dithered, rounded) in samples.iter().zip(&rounded) {
        assert!((i64::from(*dithered) - i64::from(*rounded)).abs() <= 1 << 16);
    }
}

#[test]
fn skips_silent_files() {
    let tmp = tempfile::tempdir().unwrap();
    let source = SessionFixture::default().write(tmp.path());
    let quiet = 0x8000_0000_u32 as f64;
    let level = |dbfs: f64| (quiet * 10f64.powf(dbfs / 20.0)) as i32;
    set_channel(&source, 8, 0, 0);
    set_channel(&source, 8, 1, -level(-80.0));
    set_channel(&source, 8, 2, level(-69.9));
    // A pair is kept if one side has signal.
    set_channel(&source, 8, 4, 0);
    let out = tmp.path().join("out");
    let mut settings = settings(&out);
    let mut channels = all_channels();
    channels[4].stereo = true;
    settings.silence_dbfs = Some(-70.0);

    let report = run_with(&source, &settings, &channels);
    let summary = report.to_string();
    assert!(
        summary.contains("Skipped as silent: 01 (no signal), 02 (peak -80.0 dBFS)"),
        "{summary}"
    );
    let output = only(report);
    let kept = ["03.wav", "04.wav", "05-06.wav", "07.wav", "08.wav"];
    assert_eq!(output.files, kept);
    assert_eq!(names_in(&output.folder.unwrap()), kept);

    // Nothing left at all.
    fs::remove_dir_all(&out).unwrap();
    settings.silence_dbfs = Some(1.0);
    let report = run_with(&source, &settings, &channels);
    assert!(report.to_string().contains("NOTHING WRITTEN"));
    let output = only(report);
    assert_eq!((output.folder, output.skipped.len()), (None, 7));
    assert!(names_in(&out).is_empty());
}

#[test]
fn cancelling_removes_only_the_unfinished_session() {
    let tmp = tempfile::tempdir().unwrap();
    let folders = [1, 2, 3].map(|id| {
        let fixture = SessionFixture {
            id: SessionId(0x5D09_4B71 + id),
            take_blocks: vec![1, 1],
            ..SessionFixture::default()
        };
        fixture.write(tmp.path())
    });
    let out = tmp.path().join("out");
    let cancel = CancelFlag::default();
    let mut part_files_seen = false;
    // Each session gives two reports, so the third comes from the middle of the second session.
    let mut reports = 0;
    let jobs = jobs(&folders, &all_channels());
    let report = split(&jobs, &settings(&out), &cancel, &mut |progress| {
        reports += 1;
        assert_eq!(progress.done_bytes, reports * 32768);
        assert_eq!(progress.total_bytes, 6 * 32768);
        if reports == 3 {
            let unfinished = out.join(&names_in(&out)[1]);
            part_files_seen = names_in(&unfinished).iter().all(|n| n.ends_with(".part"));
            cancel.cancel();
        }
    })
    .unwrap();
    assert!(part_files_seen);
    assert_eq!(reports, 3);
    let results: Vec<_> = report.sessions.iter().map(|s| &s.result).collect();
    assert!(matches!(
        results[..],
        [
            Ok(_),
            Err(SplitError::Cancelled),
            Err(SplitError::Cancelled)
        ]
    ));
    assert_eq!(names_in(&out), ["2026-08-09 09-27-36"]);
    assert_eq!(names_in(&out.join("2026-08-09 09-27-36")).len(), 8);
}

#[test]
fn each_session_has_its_own_channel_setup() {
    let tmp = tempfile::tempdir().unwrap();
    let [first, second] = [1, 2].map(|id| {
        let fixture = SessionFixture {
            id: SessionId(0x5D09_4B71 + id),
            ..SessionFixture::default()
        };
        fixture.write(tmp.path())
    });
    let mut kick = all_channels();
    kick[0].name = "Kick".to_owned();
    let mut keys = all_channels();
    keys[0].stereo = true;
    keys[0].name = "Keys".to_owned();
    keys[7].extract = false;
    let jobs = [
        SessionJob {
            folder: first,
            channels: kick,
        },
        SessionJob {
            folder: second,
            channels: keys,
        },
    ];
    let out = tmp.path().join("out");
    let report = split(&jobs, &settings(&out), &CancelFlag::default(), &mut |_| {}).unwrap();
    let files: Vec<_> = report
        .sessions
        .into_iter()
        .map(|s| s.result.unwrap().files)
        .collect();
    assert_eq!(files[0][..2], ["01_Kick.wav", "02.wav"]);
    assert_eq!(files[0].len(), 8);
    assert_eq!(files[1][..2], ["01-02_Keys.wav", "03.wav"]);
    assert_eq!(files[1].len(), 6);
}

#[test]
fn a_damaged_session_does_not_stop_the_others() {
    let tmp = tempfile::tempdir().unwrap();
    let damaged = tmp.path().join("00000001");
    fs::create_dir(&damaged).unwrap();
    let good = SessionFixture::default().write(tmp.path());
    let settings = settings(&tmp.path().join("out"));
    let jobs = jobs(&[damaged.clone(), good], &all_channels());
    let report = split(&jobs, &settings, &CancelFlag::default(), &mut |_| {}).unwrap();
    assert!(matches!(
        report.sessions[0].result,
        Err(SplitError::Session(SessionError::NoLog))
    ));
    assert!(report.sessions[1].result.is_ok());
    assert!(report.to_string().starts_with("Finished 1 of 2 sessions"));
}

#[test]
fn channels_the_session_does_not_have_are_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let source = SessionFixture::default().write(tmp.path());
    let settings = settings(&tmp.path().join("out"));
    let output = only(run(&source, &settings));
    assert!(output.warnings[0].ends_with("ignored: 9-32"));

    let mut channels = all_channels();
    for channel in &mut channels[..8] {
        channel.extract = false;
    }
    let report = run_with(&source, &settings, &channels);
    assert!(matches!(
        report.sessions[0].result,
        Err(SplitError::NoChannels)
    ));
    assert_eq!(ranges(&[2, 4, 5, 6, 31]), "3, 5-7, 32");
}

#[test]
fn refuses_output_inside_a_session() {
    let tmp = tempfile::tempdir().unwrap();
    let source = SessionFixture::default().write(tmp.path());
    let before = names_in(&source);
    for output in [source.clone(), source.join("a").join("b")] {
        let result = split(
            &jobs(std::slice::from_ref(&source), &all_channels()),
            &settings(&output),
            &CancelFlag::default(),
            &mut |_| {},
        );
        assert!(matches!(result, Err(SplitError::OutputInSession { .. })));
    }
    assert_eq!(names_in(&source), before);
    assert!(before.contains(&SE_LOG_NAME.to_owned()));
    // Next to the sessions is fine.
    only(run(&source, &settings(tmp.path())));
}

#[test]
fn refuses_to_start_without_enough_space() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(prepare_output(tmp.path(), 1).is_ok());
    assert!(matches!(
        prepare_output(tmp.path(), u64::MAX),
        Err(SplitError::NoSpace { .. })
    ));
}

#[test]
fn a_full_fat32_file_is_explained() {
    let full = || WriteError::Io(io::ErrorKind::StorageFull.into());
    let path = Path::new("a.wav");
    let error = write_error(path, 1 << 32, full());
    assert!(matches!(error, SplitError::FileTooLarge { .. }));
    let error = write_error(path, 1 << 31, full());
    assert!(matches!(error, SplitError::Write { .. }));
}

/// Writes 24-bit files of every example session to `XLIVE_TEST_OUTPUT`, to compare with another
/// tool. Only reads the recordings.
#[test]
#[ignore = "needs console recordings in XLIVE_TEST_DATA and a folder in XLIVE_TEST_OUTPUT"]
fn console_recordings_split() {
    let var = |name| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("no {name}")));
    let found = crate::session::scan(&var("XLIVE_TEST_DATA")).unwrap();
    let folders: Vec<_> = found.into_iter().map(|f| f.folder).collect();
    let settings = settings(&var("XLIVE_TEST_OUTPUT"));
    let report = split(
        &jobs(&folders, &all_channels()),
        &settings,
        &CancelFlag::default(),
        &mut |_| {},
    )
    .unwrap();
    eprintln!("{report}");
    assert!(report.sessions.iter().all(|s| s.result.is_ok()));
}
