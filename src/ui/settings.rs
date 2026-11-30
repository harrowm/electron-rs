//! The settings that are remembered between runs.
//!
//! They live in `~/.config/electron-rs/settings.json`, as plain JSON you can
//! read or edit. A setting missing from the file takes its default, so a file
//! from an older version still loads. Command-line options win over what is
//! saved.

use std::ffi::OsString;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The user's home folder: `HOME` (macOS and Linux), or `USERPROFILE`, which
/// is what Windows sets instead.
pub fn home_folder() -> Option<PathBuf> {
    home_from(std::env::var_os("HOME"), std::env::var_os("USERPROFILE"))
}

fn home_from(home: Option<OsString>, user_profile: Option<OsString>) -> Option<PathBuf> {
    home.or(user_profile)
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
}

/// `~/.config/electron-rs`
pub fn config_folder() -> Option<PathBuf> {
    Some(home_folder()?.join(".config").join("electron-rs"))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub plus1: bool,
    pub plus3: bool,
    /// With the Plus 3: start in DFS instead of ADFS.
    pub dfs_first: bool,
    /// The SD card (an MMB file) fitted last time, if any.
    pub card: Option<PathBuf>,
    pub volume: f32,
    pub muted: bool,
    /// Run at full speed while a tape is loading.
    pub fast_tape: bool,
    pub joystick_keys: bool,
    /// The speed slider (1.0 is real time).
    pub speed: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            plus1: true,
            plus3: false,
            dfs_first: false,
            card: None,
            volume: 0.5,
            muted: false,
            fast_tape: true,
            joystick_keys: false,
            speed: 1.0,
        }
    }
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        Some(config_folder()?.join("settings.json"))
    }

    /// Load the saved settings, or the defaults if there are none. The error
    /// describes a file that exists but could not be used.
    pub fn load() -> (Settings, Option<String>) {
        let Some(path) = Self::path() else {
            return (Settings::default(), None);
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Settings>(&text) {
                Ok(settings) => (settings, None),
                Err(e) => (
                    Settings::default(),
                    Some(format!(
                        "{} is not valid settings ({e}); using the defaults",
                        path.display()
                    )),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Settings::default(), None),
            Err(e) => (
                Settings::default(),
                Some(format!("cannot read {}: {e}", path.display())),
            ),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("no home folder to save the settings in")?;
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_is_home_or_else_the_windows_user_profile() {
        let os = |s: &str| Some(OsString::from(s));
        assert_eq!(home_from(os("/Users/m"), None), Some("/Users/m".into()));
        assert_eq!(
            home_from(None, os(r"C:\Users\Malcolm")),
            Some(r"C:\Users\Malcolm".into())
        );
        assert_eq!(
            home_from(os("/home/m"), os("ignored")),
            Some("/home/m".into())
        );
        assert_eq!(home_from(os(""), None), None, "an empty HOME is no home");
        assert_eq!(home_from(None, None), None);
    }

    #[test]
    fn settings_survive_a_round_trip_through_json_and_a_file() {
        let settings = Settings {
            plus1: false,
            plus3: true,
            dfs_first: true,
            card: Some(PathBuf::from("/x/card.mmb")),
            volume: 0.7,
            muted: true,
            fast_tape: false,
            joystick_keys: true,
            speed: 2.0,
        };
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
        let dir = std::env::temp_dir().join(format!("electron-rs-settings-{}", std::process::id()));
        let path = dir.join("nested").join("settings.json");
        settings.save_to(&path).unwrap();
        let back: Settings =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back, settings);
        assert!(
            Settings {
                volume: 0.1,
                ..settings
            }
            .save_to(&dir)
            .is_err(),
            "a folder is not a file"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_file_with_missing_or_unknown_settings_still_loads() {
        let loaded: Settings =
            serde_json::from_str(r#"{ "volume": 0.5, "from_the_future": 1 }"#).unwrap();
        assert_eq!(
            loaded,
            Settings {
                volume: 0.5,
                ..Settings::default()
            }
        );
    }

    #[test]
    fn nonsense_is_refused() {
        assert!(serde_json::from_str::<Settings>(r#"{ "volume": "loud" }"#).is_err());
    }

    #[test]
    fn the_defaults_are_a_plain_electron_with_a_plus_1() {
        let defaults = Settings::default();
        assert!(defaults.plus1 && !defaults.plus3);
        assert_eq!(defaults.speed, 1.0);
    }
}
