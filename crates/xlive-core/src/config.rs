//! Settings and presets, kept in `config.json`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sample::SampleFormat;
use crate::split::{ChannelSetup, MAX_CHANNELS};

/// Schema version written by this build.
const CURRENT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    version: u32,
    pub split: SplitConfig,
    pub merge: MergeConfig,
    /// Ordered by name.
    pub presets: Vec<Preset>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            split: SplitConfig::default(),
            merge: MergeConfig::default(),
            presets: Vec::new(),
        }
    }
}

/// The Split tab as the user left it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SplitConfig {
    pub source: String,
    pub output: String,
    /// 8, 16, 24 or 32.
    pub bits: u16,
    pub number_names: bool,
    pub skip_silent: bool,
    pub silence_dbfs: f64,
    pub markers: bool,
    /// TPDF dither when writing 16 or 8 bits.
    pub dither: bool,
    /// Write a REAPER project for each session.
    pub reaper: bool,
    /// The channel setup of each recording that has one, by the name of its folder (such as
    /// `4B3A1C2D`, which the card gives each recording). Always [`MAX_CHANNELS`] entries each
    /// after loading. A recording without one starts with [`ChannelSetup::default`] for every
    /// channel.
    pub recordings: BTreeMap<String, Vec<ChannelSetup>>,
    /// The folder name of the recording whose channels were shown last, or empty.
    pub open_recording: String,
}

impl Default for SplitConfig {
    fn default() -> Self {
        Self {
            source: String::new(),
            output: String::new(),
            bits: 24,
            number_names: true,
            skip_silent: true,
            silence_dbfs: -70.0,
            markers: true,
            dither: true,
            reaper: false,
            recordings: BTreeMap::new(),
            open_recording: String::new(),
        }
    }
}

/// The Merge tab's folders. The files, name and markers belong to one session, so they aren't
/// kept.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MergeConfig {
    /// The `X_LIVE` folder sessions go into.
    pub output: String,
    /// Where files were last added from.
    pub input_folder: String,
}

/// A named channel setup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub channels: Vec<ChannelSetup>,
}

impl Config {
    /// Adds a preset, replacing one with the same name.
    pub fn set_preset(&mut self, name: &str, channels: Vec<ChannelSetup>) {
        self.remove_preset(name);
        self.presets.push(Preset {
            name: name.to_owned(),
            channels,
        });
        self.presets.sort_by_key(|p| p.name.to_lowercase());
    }

    pub fn remove_preset(&mut self, name: &str) {
        self.presets.retain(|p| p.name != name);
    }

    pub fn preset(&self, name: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.name == name)
    }

    /// Repairs values that a hand-edited file can get wrong.
    fn normalize(&mut self) {
        let split = &mut self.split;
        if SampleFormat::from_bits(split.bits).is_none() {
            split.bits = SplitConfig::default().bits;
        }
        let presets = self.presets.iter_mut().map(|p| &mut p.channels);
        for channels in presets.chain(split.recordings.values_mut()) {
            channels.resize_with(MAX_CHANNELS, ChannelSetup::default);
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path} is damaged: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("{path} was written by a newer version of the app")]
    NewerVersion { path: PathBuf },
    #[error("could not encode the settings: {0}")]
    Encode(#[source] serde_json::Error),
}

/// Reads and writes the settings file. A save replaces the file in one step, so it is never
/// half-written, and keeps the previous one as `config.json.bak`.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// A missing file gives the defaults.
    pub fn load(&self) -> Result<Config, ConfigError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(source) => return Err(io_error(&self.path, source)),
        };
        let path = || self.path.clone();
        let parse_error = |source| ConfigError::Parse {
            path: path(),
            source,
        };
        // The version comes first: a newer file may not fit the types of this build.
        #[derive(Deserialize)]
        struct Version {
            #[serde(default)]
            version: u32,
        }
        let Version { version } = serde_json::from_slice(&bytes).map_err(parse_error)?;
        if version > CURRENT_VERSION {
            return Err(ConfigError::NewerVersion { path: path() });
        }
        let mut config: Config = serde_json::from_slice(&bytes).map_err(parse_error)?;
        config.version = CURRENT_VERSION;
        config.normalize();
        Ok(config)
    }

    /// Like [`load`](Self::load), but a file that can't be used is copied to `config.json.bad` and
    /// the defaults are returned with the reason.
    pub fn load_or_default(&self) -> (Config, Option<ConfigError>) {
        match self.load() {
            Ok(config) => (config, None),
            Err(e) => {
                if let Err(copy) = fs::copy(&self.path, self.sibling(".bad")) {
                    tracing::warn!(error = %copy, "could not keep the unusable settings file");
                }
                (Config::default(), Some(e))
            }
        }
    }

    pub fn save(&self, config: &Config) -> Result<(), ConfigError> {
        let mut bytes = serde_json::to_vec_pretty(config).map_err(ConfigError::Encode)?;
        bytes.push(b'\n');
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;
        }
        let temp = self.sibling(".tmp");
        write_synced(&temp, &bytes).map_err(|e| io_error(&temp, e))?;
        if self.path.exists() {
            let backup = self.sibling(".bak");
            fs::copy(&self.path, &backup).map_err(|e| io_error(&backup, e))?;
        }
        fs::rename(&temp, &self.path).map_err(|e| io_error(&self.path, e))
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        let mut path = self.path.clone().into_os_string();
        path.push(suffix);
        path.into()
    }
}

fn io_error(path: &Path, source: io::Error) -> ConfigError {
    ConfigError::Io {
        path: path.to_owned(),
        source,
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, ConfigStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("XLiveRust").join("config.json"));
        (dir, store)
    }

    fn write(store: &ConfigStore, text: &str) {
        fs::create_dir_all(store.path.parent().unwrap()).unwrap();
        fs::write(&store.path, text).unwrap();
    }

    #[test]
    fn settings_and_presets_survive_a_restart() {
        let (_dir, store) = store();
        let mut config = store.load().unwrap();
        assert_eq!(config, Config::default());

        config.split.output = r"E:\Multitracks".to_owned();
        config.merge.output = r"F:\X_LIVE".to_owned();
        let mut channels = vec![ChannelSetup::default(); MAX_CHANNELS];
        channels[4].stereo = true;
        channels[4].name = "Keys".to_owned();
        config
            .split
            .recordings
            .insert("5D094B71".to_owned(), channels.clone());
        config.split.open_recording = "5D094B71".to_owned();
        config.set_preset("sunday", channels);
        config.set_preset("Band", Vec::new());
        config.set_preset("Band", vec![ChannelSetup::default(); MAX_CHANNELS]);
        store.save(&config).unwrap();
        assert_eq!(store.load().unwrap(), config);
        let names: Vec<_> = config.presets.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Band", "sunday"]);

        config.remove_preset("Band");
        store.save(&config).unwrap();
        assert!(store.load().unwrap().preset("Band").is_none());
        let backup = fs::read_to_string(store.sibling(".bak")).unwrap();
        assert!(backup.contains("Band"));
        assert!(!store.sibling(".tmp").exists());
    }

    #[test]
    fn odd_values_are_repaired() {
        let (_dir, store) = store();
        write(
            &store,
            r#"{ "split": { "bits": 12, "recordings": { "5D094B71": [{ "name": "Kick" }] } } }"#,
        );
        let split = store.load().unwrap().split;
        let channels = &split.recordings["5D094B71"];
        assert_eq!((split.bits, channels.len()), (24, MAX_CHANNELS));
        // Settings from before dither existed get the default.
        assert!(split.dither && !split.reaper);
        assert_eq!(channels[0].name, "Kick");
        assert!(channels[0].extract);
    }

    #[test]
    fn an_unusable_file_is_kept_aside() {
        let (_dir, store) = store();
        write(&store, "{ not json");
        let (config, error) = store.load_or_default();
        assert_eq!(config, Config::default());
        assert!(matches!(error, Some(ConfigError::Parse { .. })));
        let kept = fs::read_to_string(store.sibling(".bad")).unwrap();
        assert_eq!(kept, "{ not json");

        write(&store, r#"{ "version": 2, "split": "new" }"#);
        let error = store.load().unwrap_err();
        assert!(matches!(error, ConfigError::NewerVersion { .. }));
    }
}
