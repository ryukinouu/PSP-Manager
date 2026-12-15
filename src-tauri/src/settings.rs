//! What the app remembers between runs, in `settings.json` in its settings folder (see `dir`):
//! the folders the user opened as memory sticks, and which plugin list each stick was said to
//! use.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::plugins::Style;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub plugin_style: BTreeMap<String, Style>,
    /// Work out what a dropped file is and put it where it belongs. Off: files are copied as
    /// they are, into the folder the user names.
    #[serde(default = "yes")]
    pub recognise: bool,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings { folders: Vec::new(), plugin_style: BTreeMap::new(), recognise: true }
    }
}

/// The settings folder: `%APPDATA%\PSP-Manager` on Windows, `~/Library/Application
/// Support/PSP-Manager` on macOS, `$XDG_CONFIG_HOME/PSP-Manager` (`~/.config/PSP-Manager`) on
/// Linux. `PSP_MANAGER_DATA` names another one, for tests.
pub fn dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PSP_MANAGER_DATA") {
        return PathBuf::from(dir);
    }
    base(|name| std::env::var_os(name)).unwrap_or_else(std::env::temp_dir).join("PSP-Manager")
}

/// The folder Raven Suite keeps its own settings in, beside this app's on each system:
/// `%APPDATA%\Raven Suite`, `~/Library/Application Support/Raven Suite`, `$XDG_CONFIG_HOME/Raven
/// Suite` (`~/.config/Raven Suite`). The app tells Raven Suite of a stick's games there
/// (share.rs). `None` where the system names no folder for settings. With `PSP_MANAGER_DATA`
/// (tests) it is `Raven Suite` inside that folder, so that no test comes near the real one.
pub fn raven_suite() -> Option<PathBuf> {
    raven_suite_from(|name| std::env::var_os(name))
}

/// `raven_suite`, from the environment (`var`).
fn raven_suite_from(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let tests = var("PSP_MANAGER_DATA").map(PathBuf::from);
    tests.or_else(|| base(var)).map(|dir| dir.join("Raven Suite"))
}

/// The folder for programs' settings, from the environment (`var`).
fn base(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let set = |name: &str| var(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        set("APPDATA")
    } else if cfg!(target_os = "macos") {
        set("HOME").map(|home| home.join("Library").join("Application Support"))
    } else {
        set("XDG_CONFIG_HOME").filter(|dir| dir.is_absolute()).or_else(|| set("HOME").map(|home| home.join(".config")))
    }
}

/// The saved settings; the defaults if there are none or they cannot be read.
pub fn load() -> Settings {
    std::fs::read_to_string(dir().join("settings.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

pub fn save(settings: &Settings) -> std::io::Result<()> {
    let dir = dir();
    std::fs::create_dir_all(&dir)?;
    let text = serde_json::to_string_pretty(settings).map_err(std::io::Error::other)?;
    // Written beside the file and moved over it, so a crash cannot leave half a file.
    let new = dir.join("settings.json.new");
    std::fs::write(&new, text)?;
    std::fs::rename(new, dir.join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read_back_and_old_files_still_load() {
        let mut settings = Settings::default();
        settings.folders.push("C:\\Games\\memstick".into());
        settings.plugin_style.insert("E:\\".into(), Style::Classic);
        settings.recognise = false;
        assert!(Settings::default().recognise, "recognising files is on until it is turned off");
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
        // A file from a version that knew fewer things, or more.
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap(), Settings::default());
        assert_eq!(serde_json::from_str::<Settings>(r#"{"folders":["X"],"later":1}"#).unwrap().folders, ["X"]);
    }

    #[test]
    fn settings_are_where_the_system_keeps_them() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.into());
        let all = env(&[("APPDATA", "C:\\Users\\me\\AppData\\Roaming"), ("HOME", "/home/me"), ("XDG_CONFIG_HOME", "/home/me/.cfg")]);
        let home_only = env(&[("HOME", "/home/me"), ("XDG_CONFIG_HOME", "")]);
        if cfg!(windows) {
            assert_eq!(base(all), Some(PathBuf::from("C:\\Users\\me\\AppData\\Roaming")));
            assert_eq!(base(home_only), None);
        } else if cfg!(target_os = "macos") {
            assert_eq!(base(all), Some(PathBuf::from("/home/me/Library/Application Support")));
        } else {
            assert_eq!(base(all), Some(PathBuf::from("/home/me/.cfg")));
            assert_eq!(base(home_only), Some(PathBuf::from("/home/me/.config")));
            assert_eq!(base(env(&[("HOME", "/home/me"), ("XDG_CONFIG_HOME", "relative")])), Some(PathBuf::from("/home/me/.config")));
        }
        assert_eq!(base(env(&[])), None);
    }

    #[test]
    fn raven_suites_folder_is_beside_the_settings() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.into());
        let found = raven_suite_from(env(&[("APPDATA", "C:\\Users\\me\\AppData\\Roaming"), ("HOME", "/home/me"), ("XDG_CONFIG_HOME", "/home/me/.cfg")]));
        if cfg!(windows) {
            assert_eq!(found, Some(PathBuf::from("C:\\Users\\me\\AppData\\Roaming\\Raven Suite")));
        } else if cfg!(target_os = "macos") {
            assert_eq!(found, Some(PathBuf::from("/home/me/Library/Application Support/Raven Suite")));
        } else {
            assert_eq!(found, Some(PathBuf::from("/home/me/.cfg/Raven Suite")));
            assert_eq!(raven_suite_from(env(&[("HOME", "/home/me")])), Some(PathBuf::from("/home/me/.config/Raven Suite")));
        }
        assert_eq!(raven_suite_from(env(&[])), None);
        // In a test it is inside the test's own folder, wherever the system keeps settings.
        let test = raven_suite_from(env(&[("PSP_MANAGER_DATA", "scratch"), ("APPDATA", "C:\\Users\\me\\AppData\\Roaming"), ("HOME", "/home/me")]));
        assert_eq!(test, Some(PathBuf::from("scratch").join("Raven Suite")));
    }
}
