//! X-Live sessions: their ID, `SE_LOG.BIN`, and finding them in a folder (`docs/01-plan.md`,
//! section 2.1).

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

use chrono::{Datelike as _, NaiveDate, NaiveDateTime, Timelike as _};

use crate::sample::SampleFormat;
use crate::wav::{ReadError, WavInfo, WavSpec};

/// Name of the file that describes a session.
pub const SE_LOG_NAME: &str = "SE_LOG.BIN";
/// Size of `SE_LOG.BIN`.
pub const SE_LOG_BYTES: usize = 2048;
/// The most takes a session can have.
pub const MAX_TAKES: usize = 256;
/// The most markers the console uses. `SE_LOG.BIN` has room for a few more.
pub const MAX_MARKERS: usize = 100;

const MARKER_SLOTS: usize = 125;
const TAKES_AT: usize = 28;
const MARKERS_AT: usize = TAKES_AT + 4 * MAX_TAKES;
const NAME_AT: usize = MARKERS_AT + 4 * MARKER_SLOTS;
const NAME_BYTES: usize = 16;

/// A session's ID: its local start time, packed like a FAT timestamp. Also its folder name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u32);

impl SessionId {
    /// `None` if the year is outside 1980 to 2107. Odd seconds are rounded down.
    pub fn from_datetime(time: NaiveDateTime) -> Option<Self> {
        let year = u32::try_from(time.year() - 1980)
            .ok()
            .filter(|&year| year < 128)?;
        Some(Self(
            (year << 25)
                | (time.month() << 21)
                | (time.day() << 16)
                | (time.hour() << 11)
                | (time.minute() << 5)
                | (time.second() / 2),
        ))
    }

    /// `None` if the ID doesn't hold a valid date and time.
    pub fn datetime(self) -> Option<NaiveDateTime> {
        let bits = |shift: u32, count: u32| (self.0 >> shift) & ((1 << count) - 1);
        NaiveDate::from_ymd_opt(1980 + bits(25, 7) as i32, bits(21, 4), bits(16, 5))?.and_hms_opt(
            bits(11, 5),
            bits(5, 6),
            bits(0, 5) * 2,
        )
    }

    /// Reads a folder name: exactly 8 hex digits.
    pub fn from_folder_name(name: &str) -> Option<Self> {
        if name.len() != 8 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(name, 16).ok().map(Self)
    }
}

/// The folder name: 8 upper-case hex digits.
impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:08X}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a session name can have at most 16 characters: unaccented letters, digits, punctuation")]
pub struct InvalidName;

/// A session name as stored in `SE_LOG.BIN`. Empty for an unnamed session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SessionName([u8; NAME_BYTES]);

impl SessionName {
    /// Accepts at most 16 printable ASCII characters.
    pub fn new(name: &str) -> Result<Self, InvalidName> {
        if name.len() > NAME_BYTES || !name.bytes().all(|b| matches!(b, b' '..=b'~')) {
            return Err(InvalidName);
        }
        let mut bytes = [0; NAME_BYTES];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; NAME_BYTES] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0[0] == 0
    }
}

/// The name up to the first NUL. Bytes that aren't text are shown as replacement characters.
impl fmt::Display for SessionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = self.0.split(|&b| b == 0).next().unwrap_or_default();
        f.write_str(&String::from_utf8_lossy(text))
    }
}

/// Why `SE_LOG.BIN` content can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LogError {
    #[error("it is {0} bytes instead of 2048")]
    Size(u64),
    #[error("its two session IDs differ ({0} and {1})")]
    IdMismatch(SessionId, SessionId),
    #[error("it says the session has {0} channels, not 8, 16 or 32")]
    Channels(u32),
    #[error("it says the sample rate is {0}, not 44100 or 48000")]
    SampleRate(u32),
    #[error("it lists {0} takes, not 1 to 256")]
    TakeCount(usize),
    #[error("it lists {0} markers, but there is only room for 125")]
    MarkerCount(usize),
    #[error("the size of take {0} is not a whole number of frames")]
    TakeSize(usize),
    #[error("it gives a length of {listed} frames, but its takes add up to {takes}")]
    Length { listed: u32, takes: u64 },
}

/// The content of `SE_LOG.BIN`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeLog {
    pub id: SessionId,
    pub channels: u16,
    pub sample_rate: u32,
    /// Length in frames.
    pub frames: u32,
    /// Size of each take in 32-bit samples, all channels counted.
    pub takes: Vec<u32>,
    /// Frame positions.
    pub markers: Vec<u32>,
    pub name: SessionName,
}

impl SeLog {
    pub fn parse(bytes: &[u8]) -> Result<Self, LogError> {
        if bytes.len() != SE_LOG_BYTES {
            return Err(LogError::Size(bytes.len() as u64));
        }
        let (words, _) = bytes.as_chunks::<4>();
        let word = |index: usize| u32::from_le_bytes(words[index]);
        let table = |at: usize, count: usize| (0..count).map(|i| word(at / 4 + i)).collect();

        let (id, second_id) = (SessionId(word(0)), SessionId(word(3)));
        if id != second_id {
            return Err(LogError::IdMismatch(id, second_id));
        }
        // Checked before reading the tables, so the counts can't run past them.
        let (take_count, marker_count) = (word(4) as usize, word(5) as usize);
        if take_count > MAX_TAKES {
            return Err(LogError::TakeCount(take_count));
        }
        if marker_count > MARKER_SLOTS {
            return Err(LogError::MarkerCount(marker_count));
        }
        let mut name = SessionName::default();
        name.0
            .copy_from_slice(&bytes[NAME_AT..NAME_AT + NAME_BYTES]);
        let log = Self {
            id,
            channels: u16::try_from(word(1)).map_err(|_| LogError::Channels(word(1)))?,
            sample_rate: word(2),
            frames: word(6),
            takes: table(TAKES_AT, take_count),
            markers: table(MARKERS_AT, marker_count),
            name,
        };
        log.check()?;
        Ok(log)
    }

    /// The file's content. Fails if the values contradict each other or don't fit.
    pub fn encode(&self) -> Result<Vec<u8>, LogError> {
        self.check()?;
        let header = [
            self.id.0,
            u32::from(self.channels),
            self.sample_rate,
            self.id.0,
            self.takes.len() as u32,
            self.markers.len() as u32,
            self.frames,
        ];
        let mut out = Vec::with_capacity(SE_LOG_BYTES);
        out.extend(header.iter().flat_map(|v| v.to_le_bytes()));
        out.extend(self.takes.iter().flat_map(|v| v.to_le_bytes()));
        out.resize(MARKERS_AT, 0);
        out.extend(self.markers.iter().flat_map(|v| v.to_le_bytes()));
        out.resize(NAME_AT, 0);
        out.extend(self.name.0);
        out.resize(SE_LOG_BYTES, 0);
        Ok(out)
    }

    fn check(&self) -> Result<(), LogError> {
        if !matches!(self.channels, 8 | 16 | 32) {
            return Err(LogError::Channels(self.channels.into()));
        }
        if !matches!(self.sample_rate, 44100 | 48000) {
            return Err(LogError::SampleRate(self.sample_rate));
        }
        if self.takes.is_empty() || self.takes.len() > MAX_TAKES {
            return Err(LogError::TakeCount(self.takes.len()));
        }
        if self.markers.len() > MARKER_SLOTS {
            return Err(LogError::MarkerCount(self.markers.len()));
        }
        let channels = u32::from(self.channels);
        if let Some(bad) = self.takes.iter().position(|t| !t.is_multiple_of(channels)) {
            return Err(LogError::TakeSize(bad + 1));
        }
        let takes = self.takes.iter().map(|&t| u64::from(t / channels)).sum();
        if takes != u64::from(self.frames) {
            return Err(LogError::Length {
                listed: self.frames,
                takes,
            });
        }
        Ok(())
    }
}

/// File name of a take, counted from 1: `00000001.WAV`, then on in hex.
pub fn take_file_name(number: usize) -> String {
    format!("{number:08X}.WAV")
}

/// Why a session can't be used.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("{SE_LOG_NAME} is missing")]
    NoLog,
    #[error("{SE_LOG_NAME} is damaged: {0}")]
    Log(#[from] LogError),
    #[error("{0} is missing")]
    MissingTake(String),
    #[error("{0} is not listed in {SE_LOG_NAME}")]
    UnlistedTake(String),
    #[error("{file} is damaged: {source}")]
    Take {
        file: String,
        #[source]
        source: ReadError,
    },
    #[error("the audio format of {0} does not match {SE_LOG_NAME}")]
    TakeFormat(String),
    #[error("{file} holds {actual} bytes of audio, but {SE_LOG_NAME} says {expected}")]
    TakeLength {
        file: String,
        expected: u64,
        actual: u64,
    },
    #[error("could not read {file}: {source}")]
    Io {
        file: String,
        #[source]
        source: io::Error,
    },
}

/// One take file of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Take {
    pub path: PathBuf,
    /// Where the audio starts in the file.
    pub data_offset: u64,
    pub data_bytes: u64,
}

/// A session whose files agree with each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub folder: PathBuf,
    pub log: SeLog,
    pub takes: Vec<Take>,
}

impl Session {
    /// Reads `SE_LOG.BIN` and checks every take's header and size against it.
    pub fn open(folder: &Path) -> Result<Self, SessionError> {
        let log = read_log(&folder.join(SE_LOG_NAME))?;
        let takes = (1..)
            .zip(&log.takes)
            .map(|(number, &samples)| open_take(folder, number, samples, &log))
            .collect::<Result<_, _>>()?;
        // Audio the log doesn't know about must not be dropped silently.
        let next = take_file_name(log.takes.len() + 1);
        if folder.join(&next).exists() {
            return Err(SessionError::UnlistedTake(next));
        }
        Ok(Self {
            folder: folder.to_owned(),
            log,
            takes,
        })
    }
}

fn read_log(path: &Path) -> Result<SeLog, SessionError> {
    let io_error = |source: io::Error| match source.kind() {
        io::ErrorKind::NotFound => SessionError::NoLog,
        _ => SessionError::Io {
            file: SE_LOG_NAME.to_owned(),
            source,
        },
    };
    // Checked first, so a wrong file of any size isn't loaded.
    let size = fs::metadata(path).map_err(io_error)?.len();
    if size != SE_LOG_BYTES as u64 {
        return Err(LogError::Size(size).into());
    }
    Ok(SeLog::parse(&fs::read(path).map_err(io_error)?)?)
}

fn open_take(
    folder: &Path,
    number: usize,
    samples: u32,
    log: &SeLog,
) -> Result<Take, SessionError> {
    let file = take_file_name(number);
    let path = folder.join(&file);
    let mut reader = match File::open(&path) {
        Ok(reader) => reader,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(SessionError::MissingTake(file));
        }
        Err(source) => return Err(SessionError::Io { file, source }),
    };
    let info = match WavInfo::read(&mut reader) {
        Ok(info) => info,
        Err(ReadError::Io(source)) => return Err(SessionError::Io { file, source }),
        Err(source) => return Err(SessionError::Take { file, source }),
    };
    let expected_spec = WavSpec {
        channels: log.channels,
        sample_rate: log.sample_rate,
        format: SampleFormat::I32,
    };
    if info.spec != expected_spec {
        return Err(SessionError::TakeFormat(file));
    }
    let expected = u64::from(samples) * 4;
    if info.data_bytes != expected {
        return Err(SessionError::TakeLength {
            file,
            expected,
            actual: info.data_bytes,
        });
    }
    Ok(Take {
        path,
        data_offset: info.data_offset,
        data_bytes: info.data_bytes,
    })
}

/// Why a session can't be renamed.
#[derive(Debug, thiserror::Error)]
pub enum RenameError {
    #[error("{SE_LOG_NAME} can't be used: {0}")]
    Session(#[from] SessionError),
    #[error(
        "{SE_LOG_NAME} can't be changed. If this is an SD card, check its write-protect switch; \
         otherwise check that the file isn't read-only. ({0})"
    )]
    Protected(#[source] io::Error),
    #[error("could not write {SE_LOG_NAME}: {0}")]
    Io(#[from] io::Error),
    #[error("{SE_LOG_NAME} doesn't contain the new name after writing it. The card may be faulty")]
    NotWritten,
}

/// Changes the name in a session's `SE_LOG.BIN`. Only the 16 bytes of the name are written, and they
/// are read back to check them.
pub fn rename(folder: &Path, name: SessionName) -> Result<(), RenameError> {
    /// `ERROR_WRITE_PROTECT`, for which older Rust versions have no `ErrorKind`.
    const WRITE_PROTECT: i32 = 19;
    let write_error = |e: io::Error| match e.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            RenameError::Protected(e)
        }
        _ if e.raw_os_error() == Some(WRITE_PROTECT) => RenameError::Protected(e),
        _ => RenameError::Io(e),
    };

    let path = folder.join(SE_LOG_NAME);
    // Never write to something that isn't a valid SE_LOG.BIN.
    read_log(&path)?;
    let mut expected = fs::read(&path)?;
    expected[NAME_AT..NAME_AT + NAME_BYTES].copy_from_slice(name.as_bytes());

    let mut file = File::options()
        .read(true)
        .write(true)
        .open(&path)
        .map_err(write_error)?;
    file.seek(SeekFrom::Start(NAME_AT as u64))?;
    file.write_all(name.as_bytes()).map_err(write_error)?;
    file.sync_all().map_err(write_error)?;

    let mut written = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut written)?;
    if written != expected {
        return Err(RenameError::NotWritten);
    }
    Ok(())
}

/// A session folder that was found, usable or not.
#[derive(Debug)]
pub struct FoundSession {
    pub folder: PathBuf,
    pub session: Result<Session, SessionError>,
}

/// Finds the sessions in `path`, which is either an `X_LIVE` folder or a single session, ordered by
/// folder name. Damaged sessions are included with the reason. The result is empty if there are no
/// sessions.
pub fn scan(path: &Path) -> io::Result<Vec<FoundSession>> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(path)? {
        let folder = entry?.path();
        if folder.is_dir() && looks_like_session(&folder) {
            folders.push(folder);
        }
    }
    // A damaged session may have lost its SE_LOG.BIN, so a folder's name counts too.
    if path.join(SE_LOG_NAME).exists() || (folders.is_empty() && looks_like_session(path)) {
        folders = vec![path.to_owned()];
    }
    folders.sort();
    Ok(folders
        .into_iter()
        .map(|folder| FoundSession {
            session: Session::open(&folder),
            folder,
        })
        .collect())
}

fn looks_like_session(folder: &Path) -> bool {
    let name = folder.file_name().and_then(|name| name.to_str());
    name.and_then(SessionId::from_folder_name).is_some() || folder.join(SE_LOG_NAME).exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::SessionFixture;
    use crate::wav::{TAKE_HEADER_BYTES, TakeHeader};

    fn time(text: &str) -> NaiveDateTime {
        text.parse().unwrap()
    }

    fn log() -> SeLog {
        SeLog {
            id: SessionId(0x5D09_4B71),
            channels: 16,
            sample_rate: 48000,
            frames: 3000,
            takes: vec![32000, 16000],
            markers: vec![10, 2999],
            name: SessionName::new("Sunday").unwrap(),
        }
    }

    #[test]
    fn session_id_converts_to_and_from_time() {
        let id = SessionId::from_folder_name("5D094B71").unwrap();
        assert_eq!(id.datetime(), Some(time("2026-08-09T09:27:34")));
        assert_eq!(
            SessionId::from_datetime(time("2026-08-09T09:27:35")),
            Some(id)
        );
        assert_eq!(id.to_string(), "5D094B71");
        assert_eq!(SessionId(0).datetime(), None);
        assert_eq!(SessionId::from_datetime(time("1979-12-31T23:59:59")), None);
        assert_eq!(SessionId::from_datetime(time("2108-01-01T00:00:00")), None);
        for name in ["5D094B7", "5D094B711", "+D094B71", "X_LIVE00"] {
            assert_eq!(SessionId::from_folder_name(name), None, "{name}");
        }
    }

    #[test]
    fn session_names_are_short_printable_ascii() {
        let name = SessionName::new("Sunday 9:30").unwrap();
        assert_eq!(name.to_string(), "Sunday 9:30");
        assert!(SessionName::new("").unwrap().is_empty());
        assert!(SessionName::new("1234567890123456").is_ok());
        for name in ["12345678901234567", "Café", "a\nb"] {
            assert_eq!(SessionName::new(name), Err(InvalidName), "{name}");
        }
    }

    #[test]
    fn se_log_has_the_documented_layout() {
        let bytes = log().encode().unwrap();
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(bytes.len(), 2048);
        assert_eq!((word(0), word(12)), (0x5D09_4B71, 0x5D09_4B71));
        assert_eq!((word(4), word(8)), (16, 48000));
        assert_eq!((word(16), word(20), word(24)), (2, 2, 3000));
        assert_eq!((word(28), word(32), word(36)), (32000, 16000, 0));
        assert_eq!((word(1052), word(1056), word(1060)), (10, 2999, 0));
        assert_eq!(&bytes[1552..1568], b"Sunday\0\0\0\0\0\0\0\0\0\0");
        assert!(bytes[1568..].iter().all(|&b| b == 0));
        assert_eq!(SeLog::parse(&bytes), Ok(log()));
    }

    #[test]
    fn se_log_parse_reports_damage() {
        let good = log().encode().unwrap();
        assert_eq!(SeLog::parse(&good[..2000]), Err(LogError::Size(2000)));
        assert_eq!(SeLog::parse(&[]), Err(LogError::Size(0)));

        let with = |at: usize, value: u32| {
            let mut bytes = good.clone();
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            SeLog::parse(&bytes).unwrap_err()
        };
        assert!(matches!(with(12, 1), LogError::IdMismatch(..)));
        assert_eq!(with(4, 12), LogError::Channels(12));
        assert_eq!(with(4, 0x1_0010), LogError::Channels(0x1_0010));
        assert_eq!(with(8, 96000), LogError::SampleRate(96000));
        assert_eq!(with(16, 0), LogError::TakeCount(0));
        assert_eq!(with(16, 257), LogError::TakeCount(257));
        assert_eq!(with(20, 126), LogError::MarkerCount(126));
        assert_eq!(with(32, 16001), LogError::TakeSize(2));
        let wrong_length = LogError::Length {
            listed: 2000,
            takes: 3000,
        };
        assert_eq!(with(24, 2000), wrong_length);
    }

    #[test]
    fn opens_generated_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let cases = [
            (0x5D09_4B71, 8, vec![1]),
            (0x5D09_4B72, 16, vec![2, 1, 3]),
            (0x5D09_4B73, 32, vec![1; 11]),
        ];
        for (id, channels, take_blocks) in cases {
            let fixture = SessionFixture {
                id: SessionId(id),
                channels,
                take_blocks,
                markers: vec![5, 100],
                name: "Test",
                ..SessionFixture::default()
            };
            let session = Session::open(&fixture.write(tmp.path())).unwrap();
            assert_eq!(session.log, fixture.log());
            assert_eq!(session.takes.len(), fixture.take_blocks.len());
            assert_eq!(session.takes[0].data_offset, 32768);
        }
        // Takes are numbered in hex.
        assert!(tmp.path().join("5D094B73/0000000B.WAV").exists());
    }

    #[test]
    fn open_reports_takes_that_disagree_with_the_log() {
        let tmp = tempfile::tempdir().unwrap();
        let fixture = SessionFixture {
            take_blocks: vec![1, 1],
            ..SessionFixture::default()
        };
        let folder = fixture.write(tmp.path());
        let open = || Session::open(&folder).unwrap_err();
        let second = folder.join("00000002.WAV");
        let third = folder.join("00000003.WAV");
        let good = fs::read(&second).unwrap();

        fs::write(&third, &good).unwrap();
        assert!(matches!(open(), SessionError::UnlistedTake(f) if f == "00000003.WAV"));
        fs::remove_file(&third).unwrap();

        fs::write(&second, &good[..good.len() - 4]).unwrap();
        assert!(matches!(
            open(),
            SessionError::Take {
                source: ReadError::Truncated { .. },
                ..
            }
        ));

        let replace = |channels, data_bytes| {
            let header = TakeHeader {
                channels,
                sample_rate: 48000,
                data_bytes,
            };
            let mut bytes = header.encode().unwrap();
            bytes.resize(TAKE_HEADER_BYTES + data_bytes as usize, 0);
            fs::write(&second, bytes).unwrap();
        };
        replace(32, 32768);
        assert!(matches!(open(), SessionError::TakeFormat(_)));
        replace(8, 65536);
        assert!(matches!(
            open(),
            SessionError::TakeLength {
                expected: 32768,
                actual: 65536,
                ..
            }
        ));

        fs::remove_file(&second).unwrap();
        assert!(matches!(open(), SessionError::MissingTake(f) if f == "00000002.WAV"));
    }

    #[test]
    fn scan_lists_good_and_damaged_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(scan(tmp.path()).unwrap().is_empty());
        let good = SessionFixture::default().write(tmp.path());
        let no_log = tmp.path().join("00000001");
        fs::create_dir(&no_log).unwrap();
        let truncated = tmp.path().join("Renamed by hand");
        fs::create_dir(&truncated).unwrap();
        fs::write(truncated.join(SE_LOG_NAME), [0; 100]).unwrap();
        fs::create_dir(tmp.path().join("Unrelated")).unwrap();
        fs::write(tmp.path().join("12345678"), "a file").unwrap();

        let found = scan(tmp.path()).unwrap();
        let folders: Vec<_> = found.iter().map(|f| &f.folder).collect();
        assert_eq!(folders, [&no_log, &good, &truncated]);
        assert!(matches!(found[0].session, Err(SessionError::NoLog)));
        assert!(found[1].session.is_ok());
        assert!(matches!(
            found[2].session,
            Err(SessionError::Log(LogError::Size(100)))
        ));
    }

    #[test]
    fn scan_accepts_a_single_session() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = SessionFixture::default().write(tmp.path());
        let found = scan(&folder).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].folder, folder);
        assert!(found[0].session.is_ok());

        fs::remove_file(folder.join(SE_LOG_NAME)).unwrap();
        let found = scan(&folder).unwrap();
        assert!(matches!(found[0].session, Err(SessionError::NoLog)));
        assert!(scan(&tmp.path().join("missing")).is_err());
    }

    #[test]
    fn rename_changes_only_the_name() {
        let tmp = tempfile::tempdir().unwrap();
        let fixture = SessionFixture {
            markers: vec![5, 100],
            name: "A longer name",
            ..SessionFixture::default()
        };
        let folder = fixture.write(tmp.path());
        let path = folder.join(SE_LOG_NAME);
        let before = fs::read(&path).unwrap();

        rename(&folder, SessionName::new("Short").unwrap()).unwrap();
        let after = fs::read(&path).unwrap();
        assert_eq!(after.len(), SE_LOG_BYTES);
        assert_eq!(&after[1552..1568], b"Short\0\0\0\0\0\0\0\0\0\0\0");
        assert_eq!(after[..1552], before[..1552]);
        assert_eq!(after[1568..], before[1568..]);
        assert_eq!(
            Session::open(&folder).unwrap().log.name.to_string(),
            "Short"
        );
        rename(&folder, SessionName::default()).unwrap();
        assert!(Session::open(&folder).unwrap().log.name.is_empty());
    }

    #[test]
    fn rename_refuses_protected_and_damaged_files() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = SessionFixture::default().write(tmp.path());
        let path = folder.join(SE_LOG_NAME);
        let name = SessionName::new("New").unwrap();
        let before = fs::read(&path).unwrap();

        let original = fs::metadata(&path).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();
        let result = rename(&folder, name);
        fs::set_permissions(&path, original).unwrap();
        assert!(matches!(result, Err(RenameError::Protected(_))));
        assert_eq!(fs::read(&path).unwrap(), before);

        fs::write(&path, [0; 2048]).unwrap();
        assert!(matches!(
            rename(&folder, name),
            Err(RenameError::Session(_))
        ));
        assert_eq!(fs::read(&path).unwrap(), [0; 2048]);
    }

    /// Only reads the folder, which must be an `X_LIVE` folder of console recordings. Run with
    /// `cargo test -p xlive-core -- --ignored`.
    #[test]
    #[ignore = "needs console recordings in XLIVE_TEST_DATA"]
    fn console_recordings_match_our_format() {
        let root = std::env::var_os("XLIVE_TEST_DATA").expect("XLIVE_TEST_DATA is not set");
        let found = scan(Path::new(&root)).unwrap();
        assert!(!found.is_empty());
        for FoundSession { folder, session } in &found {
            let session = session
                .as_ref()
                .unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
            let log = &session.log;
            assert_eq!(folder.file_name().unwrap(), log.id.to_string().as_str());
            assert!(log.id.datetime().is_some());
            let original = fs::read(folder.join(SE_LOG_NAME)).unwrap();
            assert!(log.encode().unwrap() == original, "{}", folder.display());

            for take in &session.takes {
                let mut header = vec![0; TAKE_HEADER_BYTES];
                let mut file = File::open(&take.path).unwrap();
                file.read_exact(&mut header).unwrap();
                let ours = TakeHeader {
                    channels: log.channels,
                    sample_rate: log.sample_rate,
                    data_bytes: take.data_bytes.try_into().unwrap(),
                };
                assert!(ours.matches(&header), "{}", take.path.display());
                assert_eq!(take.data_offset, TAKE_HEADER_BYTES as u64);
                let expected_len = take.data_offset + take.data_bytes;
                assert_eq!(file.metadata().unwrap().len(), expected_len);
            }
        }
        eprintln!("{} sessions checked", found.len());
    }
}
