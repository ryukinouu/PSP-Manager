//! What the app remembers between runs, in `%APPDATA%\PSP-Manager\settings.json`: the folders
//! the user opened as memory sticks, and which plugin list each stick was said to use.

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

/// The settings folder. `PSP_MANAGER_DATA` names another one, for tests.
pub fn dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PSP_MANAGER_DATA") {
        return PathBuf::from(dir);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("PSP-Manager")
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
}
