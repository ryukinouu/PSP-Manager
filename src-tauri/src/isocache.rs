//! ARK-4's list of the ISO games on the stick, `PSP/SYSTEM/ISOCACHE.BIN`: its home screen shows
//! each game from it without opening the image every time (ARK-4's core/vshctrl/virtual_pbp.c).
//! The list is a 4-byte mark, then entries of 284 bytes (32 of them), little-endian:
//!
//! | Byte | What |
//! |---|---|
//! | 0 | 1 if the entry is in use |
//! | 4, 8 | the size of the game as a PBP; the image's size (its low 32 bits) |
//! | 12 | where a read of the PBP is |
//! | 16 | `opnssmp_type` |
//! | 20 | the image's path, such as `ms0:/ISO/Game.iso`, ended by a zero (128 bytes) |
//! | 148 | the PBP's header (40 bytes), then where its 8 parts are on the disc (64) |
//! | 252, 268 | the image's dates (16 bytes each) |
//!
//! ARK-4 makes a new entry in memory that it does not clear first, and sets `opnssmp_type` only
//! for a game whose PARAM.SFO has `HRKGMP_VER`. For any other game the entry keeps whatever was
//! in that memory before (0xDEADBEEF, pieces of names and dates), is saved so, and when the game
//! is started that value is handed to the system as the version of the game's OPNSSMP.BIN, a
//! module some games load as they start. That can stop the game from starting. A repair sets the
//! field to the game's `HRKGMP_VER`, or 0 where it has none, and changes no other byte.

use std::io::{self, Write};
use std::path::Path;

use serde::Serialize;

use crate::check;
use crate::plugins::BACKUP_SUFFIX;
use crate::stick;
use crate::transfer;

/// Where the list is on the stick.
pub const REL: &str = "PSP/SYSTEM/ISOCACHE.BIN";
const MARK: usize = 4;
pub const ENTRY: usize = 284;
const IN_USE: usize = 0;
const SIZE: usize = 8;
const OPNSSMP: usize = 16;
const NAME: std::ops::Range<usize> = 20..148;

/// What the list needs to know of a game image.
#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    /// Its PARAM.SFO's `HRKGMP_VER`, or 0 if it has none.
    pub opnssmp: u32,
    pub title: String,
}

/// An entry whose `opnssmp_type` is not its game's.
#[derive(Debug, Clone, PartialEq)]
pub struct Fix {
    pub slot: usize,
    /// The image, as a path inside the stick.
    pub rel: String,
    pub title: String,
    pub was: u32,
    pub now: u32,
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The path inside the stick that a path of the PSP names: `ms0:/` is the memory stick, `ef0:/`
/// a PSP Go's own storage (which is what its USB mode shows when it is chosen there).
fn inside(name: &str) -> Option<&str> {
    let device = name.get(..4)?;
    (device.eq_ignore_ascii_case("ms0:") || device.eq_ignore_ascii_case("ef0:")).then(|| &name[4..])
}

/// The entries of the list `bytes` that are wrong, for the images on the stick at `root`. Only
/// an entry that is in use, names an image that is on the stick with the size it gives, and
/// whose image `look` can read as a PSP game is looked at; any other is left as it is, as is a
/// list of a size that is not ARK-4's.
pub fn fixes(root: &Path, bytes: &[u8], look: &dyn Fn(&Path) -> Option<Game>) -> Vec<Fix> {
    if bytes.len() < MARK + ENTRY || !(bytes.len() - MARK).is_multiple_of(ENTRY) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (slot, entry) in bytes[MARK..].as_chunks::<ENTRY>().0.iter().enumerate() {
        if u32_at(entry, IN_USE) == 0 {
            continue;
        }
        let name = &entry[NAME];
        let name = String::from_utf8_lossy(&name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())]).into_owned();
        let Some(rel) = inside(&name) else { continue };
        let Ok(path) = stick::resolve(root, rel) else { continue };
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if !meta.is_file() || meta.len() as u32 != u32_at(entry, SIZE) {
            continue;
        }
        let Some(game) = look(&path) else { continue };
        let was = u32_at(entry, OPNSSMP);
        if was != game.opnssmp {
            found.push(Fix { slot, rel: stick::rel(root, &path).unwrap_or_else(|| rel.to_string()), title: game.title, was, now: game.opnssmp });
        }
    }
    found
}

/// What the window shows of a list that has wrong entries.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// How many entries are wrong.
    pub entries: usize,
    /// The games they are for, by title.
    pub games: Vec<String>,
}

/// The list on the stick at `root`, if it has wrong entries; `None` if it has none, or the stick
/// has no list.
pub fn view(root: &Path, look: &dyn Fn(&Path) -> Option<Game>) -> Option<View> {
    let bytes = std::fs::read(stick::find(root, REL)).ok()?;
    let fixes = fixes(root, &bytes, look);
    let mut games: Vec<String> = fixes.iter().map(|fix| fix.title.clone()).collect();
    games.sort_by_key(|title| title.to_lowercase());
    games.dedup();
    (!fixes.is_empty()).then_some(View { entries: fixes.len(), games })
}

/// Sets right the wrong entries of the list on the stick at `root` (see `fixes`), and says how
/// many there were. The list as it was before this app first changed it is kept beside it, with
/// `.psp-manager-backup` at the end of its name.
pub fn repair(root: &Path, look: &dyn Fn(&Path) -> Option<Game>) -> io::Result<usize> {
    let path = stick::find(root, REL);
    let before = std::fs::read(&path)?;
    let fixes = fixes(root, &before, look);
    if fixes.is_empty() {
        return Ok(0);
    }
    let mut after = before.clone();
    for fix in &fixes {
        let at = MARK + fix.slot * ENTRY + OPNSSMP;
        after[at..at + 4].copy_from_slice(&fix.now.to_le_bytes());
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(BACKUP_SUFFIX);
    let backup = path.with_file_name(name);
    if !backup.exists() {
        write(&backup, &before)?;
    }
    write(&path, &after)?;
    Ok(fixes.len())
}

/// Writes a file the way a copy is written (beside its place, then moved into it once complete)
/// and reads it back from the stick itself, past the system's cache.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let wrong = || io::Error::other(format!("{} did not read back from the memory stick as it was written", path.file_name().unwrap_or_default().to_string_lossy()));
    let written = |part: &Path| if std::fs::read(part)? == bytes { Ok(()) } else { Err(wrong()) };
    transfer::put(path, &mut |file| file.write_all(bytes).map(|()| true), &written)?;
    if check::read_uncached(path)? != bytes {
        return Err(wrong());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc;
    use crate::testkit::{cso, iso, iso_cache, put, sfo, stick as make_stick, zso};

    /// How the app reads a game image for the list (library.rs does the same, remembering it).
    fn look(path: &Path) -> Option<Game> {
        let sfo = disc::inspect_file(path)?.sfo?;
        Some(Game { opnssmp: sfo.hrkgmp_ver(), title: sfo.title().unwrap_or_default() })
    }

    fn game(title: &str, hrkgmp: Option<u32>) -> Vec<u8> {
        let numbers: Vec<(&str, u32)> = hrkgmp.map(|v| ("HRKGMP_VER", v)).into_iter().collect();
        iso(Some((&sfo(&[("TITLE", title), ("DISC_ID", "ULUS10041")], &numbers), None)), false)
    }

    const DEADBEEF: u32 = 0xdead_beef;

    #[test]
    fn wrong_entries_are_set_right_and_no_other_byte_changes() {
        let root = make_stick("isocache");
        let size = |rel: &str| std::fs::metadata(root.join(rel)).unwrap().len();
        put(&root, "ISO/Dissidia.iso", &game("Dissidia", Some(1)));
        put(&root, "ISO/Amber Quest.cso", &cso(&game("Amber Quest", None)));
        put(&root, "ISO/RPG/Tidal Echo.zso", &zso(&game("Tidal Echo", Some(2))));
        put(&root, "ISO/Lumen Drift.iso", &game("Lumen Drift", None));
        put(&root, "ISO/Grown.iso", &game("Grown", None));
        put(&root, "ISO/Go Game.iso", &game("Go Game", None));
        put(&root, "ISO/notes.iso", b"not a disc at all, but named like one");
        let entries = [
            // Wrong: garbage where HRKGMP_VER is 1; garbage where there is none (a piece of a
            // name, as on a real stick); a PSP Go's own storage.
            ("ms0:/ISO/Dissidia.iso", size("ISO/Dissidia.iso"), DEADBEEF, true),
            ("ms0:/ISO/Amber Quest.cso", size("ISO/Amber Quest.cso"), u32::from_le_bytes(*b"ms0:"), true),
            ("ef0:/ISO/Go Game.iso", size("ISO/Go Game.iso"), 7, true),
            // Right already.
            ("ms0:/ISO/RPG/Tidal Echo.zso", size("ISO/RPG/Tidal Echo.zso"), 2, true),
            ("MS0:/iso/lumen drift.iso", size("ISO/Lumen Drift.iso"), 0, true),
            // Left alone: another size than the file's, no such file, not a game, not on the
            // stick, not in use.
            ("ms0:/ISO/Grown.iso", size("ISO/Grown.iso") + 2048, DEADBEEF, true),
            ("ms0:/ISO/Gone.iso", 1234, DEADBEEF, true),
            ("ms0:/ISO/notes.iso", size("ISO/notes.iso"), DEADBEEF, true),
            ("host0:/ISO/Dissidia.iso", size("ISO/Dissidia.iso"), DEADBEEF, true),
            ("ms0:/ISO/Lumen Drift.iso", size("ISO/Lumen Drift.iso"), DEADBEEF, false),
            ("ms0:/../outside.iso", 0, DEADBEEF, true),
        ];
        let before = iso_cache(&entries);
        let list = put(&root, REL, &before);

        let wanted = [(0, "ISO/Dissidia.iso", "Dissidia", DEADBEEF, 1), (1, "ISO/Amber Quest.cso", "Amber Quest", u32::from_le_bytes(*b"ms0:"), 0), (2, "ISO/Go Game.iso", "Go Game", 7, 0)];
        let found = fixes(&root, &before, &look);
        assert_eq!(found.iter().map(|f| (f.slot, f.rel.as_str(), f.title.as_str(), f.was, f.now)).collect::<Vec<_>>(), wanted);
        assert_eq!(view(&root, &look), Some(View { entries: 3, games: vec!["Amber Quest".into(), "Dissidia".into(), "Go Game".into()] }));

        assert_eq!(repair(&root, &look).unwrap(), 3);
        let after = std::fs::read(&list).unwrap();
        assert_eq!(after.len(), before.len());
        let changed: Vec<usize> = (0..after.len()).filter(|&i| after[i] != before[i]).collect();
        assert!(changed.iter().all(|&i| [0, 1, 2].contains(&((i - MARK) / ENTRY)) && (i - MARK) % ENTRY >= OPNSSMP && (i - MARK) % ENTRY < OPNSSMP + 4), "{changed:?}");
        for (slot, _, _, _, now) in wanted {
            assert_eq!(u32_at(&after, MARK + slot * ENTRY + OPNSSMP), now);
        }
        let backup = root.join("PSP/SYSTEM/ISOCACHE.BIN.psp-manager-backup");
        assert!(std::fs::read(&backup).unwrap() == before, "the list as it was is kept beside it");
        assert!(!root.join("PSP/SYSTEM/ISOCACHE.BIN.psp-manager-part").exists());

        // Nothing is wrong any more, so nothing is shown or written.
        assert_eq!(view(&root, &look), None);
        assert_eq!(repair(&root, &look).unwrap(), 0);
        // ARK-4 puts garbage in again: the next repair keeps the first list as the backup.
        let mut again = after.clone();
        again[MARK + OPNSSMP..MARK + OPNSSMP + 4].copy_from_slice(&DEADBEEF.to_le_bytes());
        std::fs::write(&list, &again).unwrap();
        assert_eq!(repair(&root, &look).unwrap(), 1);
        assert!(std::fs::read(&list).unwrap() == after);
        assert!(std::fs::read(&backup).unwrap() == before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_list_that_is_not_arks_or_is_not_there_is_left_alone() {
        let root = make_stick("isocache-other");
        put(&root, "ISO/Dissidia.iso", &game("Dissidia", Some(1)));
        assert_eq!(view(&root, &look), None);
        assert!(repair(&root, &look).is_err(), "there is no list to repair");
        let size = std::fs::metadata(root.join("ISO/Dissidia.iso")).unwrap().len();
        let mut odd = iso_cache(&[("ms0:/ISO/Dissidia.iso", size, DEADBEEF, true)]);
        odd.push(0);
        put(&root, REL, &odd);
        assert_eq!(view(&root, &look), None);
        assert_eq!(repair(&root, &look).unwrap(), 0);
        assert!(std::fs::read(root.join(REL)).unwrap() == odd);
        assert!(!root.join("PSP/SYSTEM/ISOCACHE.BIN.psp-manager-backup").exists());
        assert_eq!(inside("ms0:/ISO/a.iso"), Some("/ISO/a.iso"));
        assert_eq!(inside("éé"), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
