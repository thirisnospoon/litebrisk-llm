use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::atomic;

/// A settings file larger than this is not one the app wrote.
const MAX_SIZE: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    /// Light or dark, as Windows is set.
    #[default]
    System,
    Light,
    Dark,
}

/// The language of the window (ADR 0022).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// The display language of Windows, or English when the app does not speak it.
    #[default]
    System,
    English,
    Russian,
    Ukrainian,
}

/// Where models run (ADR 0009).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunOn {
    /// The graphics card when there is one that works, the processor otherwise.
    #[default]
    Auto,
    Processor,
}

impl RunOn {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            RunOn::Auto => "auto",
            RunOn::Processor => "processor",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(RunOn::Auto),
            "processor" => Some(RunOn::Processor),
            _ => None,
        }
    }
}

/// How much a model that can think is asked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    /// No thinking where it can be turned off; the lowest effort where it cannot.
    Off,
    /// A short look first.
    Low,
    /// The model's own default.
    #[default]
    Normal,
    /// The most thinking the model offers: slower, for hard questions.
    Deep,
}

/// How freely a model writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Sticks to the likeliest words: facts and code.
    Precise,
    #[default]
    Balanced,
    /// More varied: ideas, stories, rewording.
    Creative,
}

impl Style {
    pub fn temperature(self) -> f64 {
        match self {
            Style::Precise => 0.2,
            Style::Balanced => 0.7,
            Style::Creative => 1.0,
        }
    }
}

/// The keys that bring the window up from any program (ADR 0029).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GlobalShortcut {
    #[default]
    Off,
    CtrlAltSpace,
    CtrlShiftSpace,
    #[serde(rename = "ctrl-shift-f11")]
    CtrlShiftF11,
}

/// The order and filters Discover was left with, by name. Names the app does not know
/// are ignored when read.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscoverView {
    pub sort: String,
    pub size: String,
    pub kinds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: Appearance,
    pub language: Language,
    /// Nothing fades or slides, whatever Windows is set to.
    pub reduce_motion: bool,
    /// No network access at all (ADR 0007).
    pub work_offline: bool,
    pub run_on: RunOn,
    /// Memory models may use, in GB; `None` for the default reserve (ADR 0009).
    pub memory_limit_gb: Option<u32>,
    /// The context length, in tokens; `None` for the longest that fits.
    pub context_tokens: Option<u32>,
    pub effort: Effort,
    pub style: Style,
    /// Ask GitHub at start, at most once a day, whether a newer version is out (ADR 0011).
    /// Off until the user turns it on.
    pub check_updates: bool,
    /// When updates were last looked for, in seconds since 1970.
    pub updates_checked_at: Option<u64>,
    /// A version the user chose to skip: a check at start does not offer it again.
    pub skipped_version: Option<String>,
    /// Run models through CUDA on an NVIDIA card instead of Vulkan; experimental (ADR 0003).
    pub cuda: bool,
    /// Serve the local API (ADR 0012). Off until the user turns it on.
    pub api_enabled: bool,
    /// The local API's port; `None` for the default.
    pub api_port: Option<u16>,
    /// Also serve the keyless compatible API on port 11434 (ADR 0017). Off until the user
    /// turns it on.
    pub compat_api: bool,
    /// Tell the user when a long reply is done and another program is in front (ADR 0029).
    /// Off until the user turns it on.
    pub notify_replies: bool,
    pub global_shortcut: GlobalShortcut,
    /// How Discover was last set.
    pub discover: DiscoverView,
    /// The Hugging Face account the saved token belongs to, for showing it without asking
    /// (ADR 0013). The token itself is in Credential Manager.
    pub hf_user: Option<String>,
    /// Keys this version does not know, kept so that saving does not drop what a newer
    /// version wrote.
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

/// Settings as read at startup.
#[derive(Debug)]
pub struct Loaded {
    pub settings: Settings,
    /// Set when the file could not be used and defaults were loaded instead.
    pub problem: Option<SettingsProblem>,
}

/// Why the settings file was not used. The file itself is kept for the user.
#[derive(Debug, thiserror::Error)]
pub enum SettingsProblem {
    #[error(
        "Your settings could not be read, so the defaults are in use. The file was kept as {} \
         in the data folder. ({reason})",
        kept.file_name().unwrap_or_default().display()
    )]
    Invalid { reason: String, kept: PathBuf },
    #[error(
        "Your settings could not be read, so the defaults are in use. The file could not be set \
         aside ({error}), so changing a setting will replace it. ({reason})"
    )]
    InvalidNotMoved { reason: String, error: io::Error },
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("cannot read {}: {error}", path.display())]
    Read { path: PathBuf, error: io::Error },
    #[error("cannot save {}: {error}", path.display())]
    Write { path: PathBuf, error: io::Error },
}

impl Settings {
    /// Reads the settings file. A missing file gives the defaults. A file that is too large
    /// or not valid settings also gives the defaults, and is renamed to
    /// `settings.invalid.json` so that the next save does not overwrite it.
    pub fn load(path: &Path) -> Result<Loaded, SettingsError> {
        let read_error = |error| SettingsError::Read {
            path: path.to_path_buf(),
            error,
        };
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Loaded {
                    settings: Settings::default(),
                    problem: None,
                });
            }
            Err(error) => return Err(read_error(error)),
        };
        let mut bytes = Vec::new();
        file.take(MAX_SIZE + 1)
            .read_to_end(&mut bytes)
            .map_err(read_error)?;
        let parsed = if bytes.len() as u64 > MAX_SIZE {
            Err(format!("larger than {} KB", MAX_SIZE / 1024))
        } else {
            serde_json::from_slice::<Settings>(&bytes).map_err(|e| e.to_string())
        };
        match parsed {
            Ok(settings) => Ok(Loaded {
                settings,
                problem: None,
            }),
            Err(reason) => {
                let kept = path.with_file_name("settings.invalid.json");
                let problem = match fs::rename(path, &kept) {
                    Ok(()) => SettingsProblem::Invalid { reason, kept },
                    Err(error) => SettingsProblem::InvalidNotMoved { reason, error },
                };
                Ok(Loaded {
                    settings: Settings::default(),
                    problem: Some(problem),
                })
            }
        }
    }
}

/// Saves settings from any thread, in the order they were changed.
///
/// Every change gets a generation number on the UI thread. Saves run in the background and
/// may finish in any order; a save older than the last one written is skipped, so a slow
/// write never replaces newer settings.
#[derive(Debug)]
pub struct SettingsWriter {
    path: PathBuf,
    written: Mutex<u64>,
}

impl SettingsWriter {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            written: Mutex::new(0),
        }
    }

    /// Writes `settings` unless a later generation is already on disk. Returns whether it
    /// wrote.
    pub fn save(&self, generation: u64, settings: &Settings) -> Result<bool, SettingsError> {
        let mut written = self
            .written
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if generation <= *written {
            return Ok(false);
        }
        let write_error = |error| SettingsError::Write {
            path: self.path.clone(),
            error,
        };
        let mut bytes = serde_json::to_vec_pretty(settings)
            .map_err(|e| write_error(io::Error::new(io::ErrorKind::InvalidData, e)))?;
        bytes.push(b'\n');
        atomic::write(&self.path, &bytes).map_err(write_error)?;
        *written = generation;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn a_missing_file_gives_defaults() {
        let dir = TestDir::new();
        let loaded = Settings::load(&dir.path().join("settings.json")).unwrap();
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.problem.is_none());
    }

    #[test]
    fn saved_settings_load_back() {
        let dir = TestDir::new();
        let path = dir.path().join("settings.json");
        let settings = Settings {
            appearance: Appearance::Dark,
            ..Settings::default()
        };
        assert!(
            SettingsWriter::new(path.clone())
                .save(1, &settings)
                .unwrap()
        );
        assert_eq!(Settings::load(&path).unwrap().settings, settings);
    }

    #[test]
    fn keys_from_a_newer_version_survive_a_save() {
        let dir = TestDir::new();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"appearance":"light","future_key":{"a":1}}"#).unwrap();
        let mut settings = Settings::load(&path).unwrap().settings;
        settings.appearance = Appearance::Dark;
        SettingsWriter::new(path.clone())
            .save(1, &settings)
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(json["appearance"], "dark");
        assert_eq!(json["future_key"]["a"], 1);
    }

    #[test]
    fn missing_keys_take_their_defaults() {
        let dir = TestDir::new();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{}").unwrap();
        let settings = Settings::load(&path).unwrap().settings;
        assert_eq!(settings.appearance, Appearance::System);
        assert!(!settings.work_offline);
        assert!(!settings.notify_replies);
        assert_eq!(settings.global_shortcut, GlobalShortcut::Off);
        assert_eq!(settings.run_on, RunOn::Auto);
        assert_eq!(settings.memory_limit_gb, None);
        assert_eq!(settings.context_tokens, None);
    }

    #[test]
    fn model_settings_load_back() {
        let dir = TestDir::new();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{"run_on":"processor","memory_limit_gb":12,"context_tokens":16384}"#,
        )
        .unwrap();
        let settings = Settings::load(&path).unwrap().settings;
        assert_eq!(settings.run_on, RunOn::Processor);
        assert_eq!(settings.memory_limit_gb, Some(12));
        assert_eq!(settings.context_tokens, Some(16_384));
        fs::write(&path, r#"{"memory_limit_gb":null}"#).unwrap();
        assert_eq!(
            Settings::load(&path).unwrap().settings.memory_limit_gb,
            None
        );
    }

    #[test]
    fn an_invalid_file_is_kept_aside_and_defaults_are_used() {
        let dir = TestDir::new();
        let path = dir.path().join("settings.json");
        for bad in [&b"{not json"[..], br#"{"appearance":"sepia"}"#, b"\xff\xfe"] {
            fs::write(&path, bad).unwrap();
            let loaded = Settings::load(&path).unwrap();
            assert_eq!(loaded.settings, Settings::default());
            let Some(SettingsProblem::Invalid { kept, .. }) = loaded.problem else {
                panic!("expected the file to be kept aside");
            };
            assert_eq!(fs::read(&kept).unwrap(), bad);
            assert!(!path.exists());
        }
    }

    #[test]
    fn an_oversized_file_is_kept_aside_without_parsing() {
        let dir = TestDir::new();
        let path = dir.path().join("settings.json");
        fs::write(&path, vec![b' '; (MAX_SIZE + 1) as usize]).unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert!(matches!(
            loaded.problem,
            Some(SettingsProblem::Invalid { .. })
        ));
    }

    #[test]
    fn an_older_save_never_replaces_a_newer_one() {
        let dir = TestDir::new();
        let path = dir.path().join("settings.json");
        let writer = SettingsWriter::new(path.clone());
        let dark = Settings {
            appearance: Appearance::Dark,
            ..Settings::default()
        };
        let light = Settings {
            appearance: Appearance::Light,
            ..Settings::default()
        };
        assert!(writer.save(2, &dark).unwrap());
        assert!(!writer.save(1, &light).unwrap());
        assert_eq!(
            Settings::load(&path).unwrap().settings.appearance,
            Appearance::Dark
        );
    }

    #[test]
    fn concurrent_saves_end_with_the_newest() {
        let dir = TestDir::new();
        let path = dir.path().join("settings.json");
        let writer = std::sync::Arc::new(SettingsWriter::new(path.clone()));
        let threads: Vec<_> = (1..=16u64)
            .map(|generation| {
                let writer = writer.clone();
                std::thread::spawn(move || {
                    let appearance = if generation == 16 {
                        Appearance::Dark
                    } else {
                        Appearance::Light
                    };
                    let settings = Settings {
                        appearance,
                        ..Settings::default()
                    };
                    writer.save(generation, &settings).unwrap();
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(
            Settings::load(&path).unwrap().settings.appearance,
            Appearance::Dark
        );
    }

    #[test]
    fn a_failed_save_can_be_retried() {
        let dir = TestDir::new();
        let path = dir.path().join("settings.json");
        fs::create_dir(&path).unwrap();
        let writer = SettingsWriter::new(path.clone());
        assert!(writer.save(1, &Settings::default()).is_err());
        fs::remove_dir(&path).unwrap();
        assert!(writer.save(1, &Settings::default()).unwrap());
    }
}
