//! Finding the PSP: its memory stick shows up as a drive while the PSP is in USB mode. A folder
//! laid out the same way (an emulator's memory stick, a backup) can stand in for one.

use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::win;

/// A memory stick, or a folder used as one.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Stick {
    /// Its root folder; also what the rest of the app names it by.
    pub root: String,
    /// What to call it: the volume's name, or the folder's.
    pub name: String,
    /// Where it is, for people: `D:` or the folder's path.
    pub place: String,
    /// A folder the user chose, not a drive that was found.
    pub folder: bool,
    pub total: u64,
    pub free: u64,
    /// Formatted as FAT32, which cannot hold a file of 4 GB or more.
    pub fat32: bool,
}

/// A memory stick has a PSP folder at its top.
pub fn looks_like_one(root: &Path) -> bool {
    root.join("PSP").is_dir()
}

/// The drives that are memory sticks right now. Network and disc drives are not asked: a dead
/// network drive would hold the search up for a long time.
pub fn drives() -> Vec<PathBuf> {
    (b'D'..=b'Z')
        .map(|letter| PathBuf::from(format!("{}:\\", letter as char)))
        .filter(|root| !matches!(win::drive_type(root), win::DRIVE_NO_ROOT_DIR | win::DRIVE_REMOTE | win::DRIVE_CDROM))
        .filter(|root| looks_like_one(root))
        .collect()
}

/// The root of the volume a path is on: `C:\` for `C:\Users\me`.
fn volume_root(path: &Path) -> PathBuf {
    path.ancestors().last().unwrap_or(path).to_path_buf()
}

pub fn describe(root: &Path, folder: bool) -> Stick {
    let (label, system) = win::volume(&volume_root(root)).unwrap_or_default();
    let (total, free) = win::space(root).unwrap_or((0, 0));
    let text = root.to_string_lossy();
    let (name, place) = if folder {
        let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| text.to_string());
        (name, text.to_string())
    } else {
        let name = if label.trim().is_empty() { "PSP".to_string() } else { label.trim().to_string() };
        (name, text.trim_end_matches('\\').to_string())
    };
    Stick { root: text.to_string(), name, place, folder, total, free, fat32: system.eq_ignore_ascii_case("FAT32") }
}

/// The path of `rel` (a path inside the stick, with `/` or `\`) on this computer. Anything that
/// could lead outside the stick is refused.
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    for part in rel.split(['/', '\\']).filter(|part| !part.is_empty()) {
        let plain = matches!(Path::new(part).components().collect::<Vec<_>>()[..], [Component::Normal(_)]);
        if !plain || part.contains(':') || part.chars().any(|c| c.is_control() || "<>\"|?*".contains(c)) {
            return Err(format!("\"{rel}\" is not a path on the PSP."));
        }
        path.push(part);
    }
    Ok(path)
}

/// A path inside the stick from its parts, with `/` between them.
pub fn join(parts: &[&str]) -> String {
    parts.iter().flat_map(|part| part.split(['/', '\\'])).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("/")
}

/// `path` as a path inside the stick; `None` if it is not inside it.
pub fn rel(root: &Path, path: &Path) -> Option<String> {
    let inside = path.strip_prefix(root).ok()?;
    Some(inside.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{scratch, stick};

    #[test]
    fn paths_stay_inside_the_stick() {
        let root = Path::new("D:\\");
        assert_eq!(resolve(root, "PSP/GAME/Tool").unwrap(), PathBuf::from("D:\\PSP\\GAME\\Tool"));
        assert_eq!(resolve(root, "ISO\\game.iso").unwrap(), PathBuf::from("D:\\ISO\\game.iso"));
        assert_eq!(resolve(root, "").unwrap(), PathBuf::from("D:\\"));
        assert_eq!(resolve(root, "/MUSIC//a.mp3").unwrap(), PathBuf::from("D:\\MUSIC\\a.mp3"));
        for bad in ["..", "PSP/../../Windows", "C:/Windows", "PSP/./GAME", "ISO/a?.iso", "ISO/a\u{1}.iso"] {
            assert!(resolve(root, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn paths_are_named_from_the_stick() {
        let root = Path::new("D:\\");
        assert_eq!(rel(root, Path::new("D:\\PSP\\GAME\\Tool")).as_deref(), Some("PSP/GAME/Tool"));
        assert_eq!(rel(root, Path::new("E:\\PSP")), None);
        assert_eq!(join(&["PSP/GAME", "Tool", "EBOOT.PBP"]), "PSP/GAME/Tool/EBOOT.PBP");
        assert_eq!(join(&["", "ISO", "a.iso"]), "ISO/a.iso");
    }

    #[test]
    fn a_folder_with_a_psp_folder_is_a_stick() {
        let root = stick("stick-folder");
        assert!(looks_like_one(&root));
        let found = describe(&root, true);
        assert!(found.folder && found.total > 0 && found.free <= found.total);
        assert_eq!(found.place, root.to_string_lossy());
        assert!(found.name.starts_with("psp-manager-test-"));
        let plain = scratch("stick-not");
        assert!(!looks_like_one(&plain));
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(plain).unwrap();
    }
}
