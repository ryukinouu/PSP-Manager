//! Finding the PSP: its memory stick shows up as a drive while the PSP is in USB mode (a drive
//! letter on Windows, a mounted volume on Linux and macOS). A folder laid out the same way (an
//! emulator's memory stick, a backup) can stand in for one.

use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::os;

/// A memory stick, or a folder used as one.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Stick {
    /// Its root folder; also what the rest of the app names it by.
    pub root: String,
    /// What to call it: the volume's name, or the folder's.
    pub name: String,
    /// Where it is, for people: `D:`, the volume's folder (`/media/me/PSP`) or the folder's
    /// path.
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
    find(root, "PSP").is_dir()
}

/// The drives that are memory sticks right now. Network and disc drives are not asked: a dead
/// network drive would hold the search up for a long time.
#[cfg(windows)]
pub fn drives() -> Vec<PathBuf> {
    (b'D'..=b'Z')
        .map(|letter| PathBuf::from(format!("{}:\\", letter as char)))
        .filter(|root| !matches!(os::drive_type(root), os::DRIVE_NO_ROOT_DIR | os::DRIVE_REMOTE | os::DRIVE_CDROM))
        .filter(|root| looks_like_one(root))
        .collect()
}

/// The mounted volumes that are memory sticks right now: on Linux those under /media,
/// /run/media and /mnt, on macOS those in /Volumes (see mounts.rs). Network shares are not
/// asked: a share that is gone would hold the search up for a long time.
#[cfg(unix)]
pub fn drives() -> Vec<PathBuf> {
    os::volumes().into_iter().filter(|root| looks_like_one(root)).collect()
}

/// The root of the volume a path is on: `C:\` for `C:\Users\me`.
#[cfg(windows)]
fn volume_root(path: &Path) -> PathBuf {
    path.ancestors().last().unwrap_or(path).to_path_buf()
}

#[cfg(windows)]
pub fn describe(root: &Path, folder: bool) -> Stick {
    let (label, system) = os::volume(&volume_root(root)).unwrap_or_default();
    let (total, free) = os::space(root).unwrap_or((0, 0));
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

/// On Linux and macOS a volume is named by the folder it is mounted on, which is its label
/// (`/media/me/PSP`); a stick without one is called PSP.
#[cfg(unix)]
pub fn describe(root: &Path, folder: bool) -> Stick {
    let (total, free) = os::space(root).unwrap_or((0, 0));
    let text = root.to_string_lossy();
    let base = root.file_name().map(|n| n.to_string_lossy().into_owned());
    let name = if folder { base.unwrap_or_else(|| text.to_string()) } else { crate::mounts::volume_name(base.as_deref().unwrap_or("")) };
    Stick { root: text.to_string(), name, place: text.to_string(), folder, total, free, fat32: os::is_fat(root) }
}

/// The path of `rel` (a path inside the stick, with `/` or `\`) on this computer. Anything that
/// could lead outside the stick is refused. Each part is spelt as it is on the stick (see
/// `find`).
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf, String> {
    for part in rel.split(['/', '\\']).filter(|part| !part.is_empty()) {
        let plain = matches!(Path::new(part).components().collect::<Vec<_>>()[..], [Component::Normal(_)]);
        if !plain || part.contains(':') || part.chars().any(|c| c.is_control() || "<>\"|?*".contains(c)) {
            return Err(format!("\"{rel}\" is not a path on the PSP."));
        }
    }
    Ok(find(root, rel))
}

/// `rel` (parts with `/` or `\` between them) under `root`, for a name the app knows (`PSP/GAME`,
/// `SEPLUGINS`, `EBOOT.PBP`) or one from the window.
///
/// A memory stick is FAT, which keeps the capitals a name was written with but does not tell
/// names apart by them: the PSP finds `seplugins` when it looks for `SEPLUGINS`. Windows does
/// the same, so there the path is simply joined. Elsewhere a folder used as a stick may be on a
/// disk that does tell them apart, so each part that is not there as written is looked for in
/// any capitals; a part that is not there at all keeps the spelling given (the PSP's), which is
/// what a new folder is made with.
pub fn find(root: &Path, rel: &str) -> PathBuf {
    if cfg!(windows) {
        let mut path = root.to_path_buf();
        path.extend(rel.split(['/', '\\']).filter(|part| !part.is_empty()));
        path
    } else {
        spelt(root, rel)
    }
}

/// `find` for disks that tell capitals apart: each part as it is spelt on the disk.
fn spelt(root: &Path, rel: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    // Once a part is not there, nothing below it is either.
    let mut there = true;
    for part in rel.split(['/', '\\']).filter(|part| !part.is_empty()) {
        if there && std::fs::symlink_metadata(path.join(part)).is_err() {
            match spelling(&path, part) {
                Some(name) => {
                    path.push(name);
                    continue;
                }
                None => there = false,
            }
        }
        path.push(part);
    }
    path
}

/// The name in `dir` that is `name` in other capitals, if there is one.
fn spelling(dir: &Path, name: &str) -> Option<std::ffi::OsString> {
    let wanted = name.to_lowercase();
    std::fs::read_dir(dir).ok()?.flatten().map(|entry| entry.file_name()).find(|found| found.to_string_lossy().to_lowercase() == wanted)
}

/// Whether two paths of sticks are the same: in any capitals on Windows, as written elsewhere.
pub fn same_root(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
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
    use crate::testkit::{put, scratch, stick};

    /// A stick that is not there: paths are only put together.
    fn nowhere() -> PathBuf {
        std::env::temp_dir().join("psp-manager-test-no-such-stick")
    }

    fn under(root: &Path, parts: &[&str]) -> PathBuf {
        parts.iter().fold(root.to_path_buf(), |path, part| path.join(part))
    }

    #[test]
    fn paths_stay_inside_the_stick_on_any_system() {
        let root = nowhere();
        assert_eq!(resolve(&root, "PSP/GAME/Tool").unwrap(), under(&root, &["PSP", "GAME", "Tool"]));
        assert_eq!(resolve(&root, "ISO\\game.iso").unwrap(), under(&root, &["ISO", "game.iso"]));
        assert_eq!(resolve(&root, "").unwrap(), root);
        assert_eq!(resolve(&root, "/MUSIC//a.mp3").unwrap(), under(&root, &["MUSIC", "a.mp3"]));
        for bad in ["..", "PSP/../../etc", "C:/Windows", "PSP/./GAME", "ISO/a?.iso", "ISO/a\u{1}.iso"] {
            assert!(resolve(&root, bad).is_err(), "{bad}");
        }
        assert_eq!(rel(&root, &under(&root, &["PSP", "GAME", "Tool"])).as_deref(), Some("PSP/GAME/Tool"));
        assert_eq!(rel(&root, &nowhere().with_file_name("elsewhere")), None);
    }

    #[cfg(windows)]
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

    #[cfg(windows)]
    #[test]
    fn paths_are_named_from_the_stick() {
        let root = Path::new("D:\\");
        assert_eq!(rel(root, Path::new("D:\\PSP\\GAME\\Tool")).as_deref(), Some("PSP/GAME/Tool"));
        assert_eq!(rel(root, Path::new("E:\\PSP")), None);
    }

    #[test]
    fn paths_inside_the_stick_are_joined_with_slashes() {
        assert_eq!(join(&["PSP/GAME", "Tool", "EBOOT.PBP"]), "PSP/GAME/Tool/EBOOT.PBP");
        assert_eq!(join(&["", "ISO", "a.iso"]), "ISO/a.iso");
        assert_eq!(join(&["PSP\\GAME\\", "Tool"]), "PSP/GAME/Tool");
    }

    /// Whether the disk `dir` is on tells `a` from `A` (Linux, mostly; not Windows, nor macOS
    /// as it comes).
    fn tells_capitals_apart(dir: &Path) -> bool {
        put(dir, "capitals-probe", b"");
        let apart = !dir.join("CAPITALS-PROBE").exists();
        std::fs::remove_file(dir.join("capitals-probe")).unwrap();
        apart
    }

    #[test]
    fn names_are_found_in_any_capitals() {
        let root = scratch("stick-capitals");
        put(&root, "psp/Game/Tool/eboot.pbp", b"tool");
        put(&root, "Iso/Lumen.ISO", b"game");
        put(&root, "seplugins/plugins.txt", b"list");
        assert!(looks_like_one(&root), "a psp folder in small letters is the PSP folder");

        // What is there is found, whatever capitals it was written in.
        let tool = spelt(&root, "PSP/GAME/Tool/EBOOT.PBP");
        assert_eq!(std::fs::read(&tool).unwrap(), b"tool");
        assert_eq!(std::fs::read(spelt(&root, "ISO\\lumen.iso")).unwrap(), b"game");
        assert_eq!(std::fs::read(find(&root, "SEPLUGINS/PLUGINS.TXT")).unwrap(), b"list");
        assert_eq!(std::fs::read(resolve(&root, "iso/LUMEN.iso").unwrap()).unwrap(), b"game");
        // What is not there keeps the PSP's spelling, below the folders that are there.
        let new = spelt(&root, "ISO/RPG/GAME.ISO");
        let music = spelt(&root, "MUSIC/Album");
        assert_eq!(spelt(&root, ""), root);

        if tells_capitals_apart(&root) {
            // The names are the ones on the disk.
            assert_eq!(rel(&root, &tool).as_deref(), Some("psp/Game/Tool/eboot.pbp"));
            assert_eq!(rel(&root, &new).as_deref(), Some("Iso/RPG/GAME.ISO"));
            // A name that is there as written is taken before one in other capitals.
            put(&root, "MUSIC/a.mp3", b"");
            put(&root, "music/a.mp3", b"");
            assert_eq!(rel(&root, &spelt(&root, "MUSIC/a.mp3")).as_deref(), Some("MUSIC/a.mp3"));
            assert_eq!(rel(&root, &spelt(&root, "music/a.mp3")).as_deref(), Some("music/a.mp3"));
        } else {
            // A disk that does not tell them apart opens any spelling: the names stay as asked.
            assert_eq!(rel(&root, &tool).as_deref(), Some("PSP/GAME/Tool/EBOOT.PBP"));
            assert_eq!(rel(&root, &new).as_deref(), Some("ISO/RPG/GAME.ISO"));
        }
        assert_eq!(rel(&root, &music).as_deref(), Some("MUSIC/Album"));
        assert!(!looks_like_one(&root.join("Iso")));
        std::fs::remove_dir_all(root).unwrap();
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
