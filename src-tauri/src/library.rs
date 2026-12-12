//! What is on the memory stick, sorted the way a person thinks of it: games, homebrew, saves,
//! plugins, music, pictures, videos, themes. Also the plain list of a folder, and the pictures
//! (a game's icon, a photo) the window shows.

use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::classify::{is_disc, is_theme, media, Kind};
use crate::disc;
use crate::isocache;
use crate::pbp;
use crate::plugins::{self, Style};
use crate::sfo::{one_line, Sfo};
use crate::source::split_name;
use crate::stick;

/// One thing on the stick.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Its file or folder, as a path inside the stick.
    pub rel: String,
    pub title: String,
    /// A second line: a game's ID, an app's folder, a save's own title, a song's album.
    pub detail: String,
    /// A short mark: `ISO`, `PS1`, `MP3`.
    pub tag: String,
    pub size: u64,
    /// When it was last changed, in seconds since 1970.
    pub modified: i64,
    /// It has a picture (see `image`).
    pub icon: bool,
    pub folder: bool,
    /// The PSP needs it; it cannot be deleted here.
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub games: Vec<Item>,
    pub homebrew: Vec<Item>,
    pub saves: Vec<Item>,
    pub plugins: plugins::View,
    pub music: Vec<Item>,
    pub pictures: Vec<Item>,
    pub videos: Vec<Item>,
    pub themes: Vec<Item>,
}

/// What was read from inside a game or app, kept so the next look at the stick is quick.
#[derive(Debug, Clone, Default)]
struct Meta {
    title: Option<String>,
    id: Option<String>,
    category: String,
    icon: bool,
    video: bool,
    /// A disc image with a PARAM.SFO: its `HRKGMP_VER`, 0 if it has none (see isocache.rs).
    opnssmp: Option<u32>,
}

/// Remembered `Meta`, by file; a file whose size or date has changed is read again.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<PathBuf, (u64, i64, Meta)>>);

impl Cache {
    fn get(&self, path: &Path, meta: &Metadata, read: impl FnOnce() -> Meta) -> Meta {
        let key = (meta.len(), modified(meta));
        if let Some((size, date, found)) = self.0.lock().unwrap().get(path) {
            if (*size, *date) == key {
                return found.clone();
            }
        }
        let found = read();
        self.0.lock().unwrap().insert(path.to_path_buf(), (key.0, key.1, found.clone()));
        found
    }
}

fn modified(meta: &Metadata) -> i64 {
    meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn folder_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => folder_size(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}

/// The folders and files directly in `dir`, by name.
fn entries(dir: &Path) -> Vec<(String, PathBuf, Metadata)> {
    let mut found: Vec<(String, PathBuf, Metadata)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.file_name().to_string_lossy().into_owned(), entry.path(), entry.metadata().ok()?)))
        .collect();
    found.sort_by_key(|(name, _, _)| name.to_lowercase());
    found
}

/// Every file under `dir`, down to `depth` folders below it.
fn files_under(dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf, Metadata)>) {
    for (name, path, meta) in entries(dir) {
        if !meta.is_dir() {
            out.push((name, path, meta));
        } else if depth > 0 {
            files_under(&path, depth - 1, out);
        }
    }
}

fn by_title(items: &mut [Item]) {
    items.sort_by_key(|item| (item.title.to_lowercase(), item.rel.to_lowercase()));
}

fn disc_meta(path: &Path) -> Meta {
    match disc::inspect_file(path) {
        Some(info) => Meta {
            title: info.sfo.as_ref().and_then(Sfo::title),
            id: info.sfo.as_ref().and_then(|s| s.disc_id()).map(str::to_string),
            category: String::new(),
            icon: info.icon.is_some(),
            video: info.video,
            opnssmp: info.sfo.as_ref().map(Sfo::hrkgmp_ver),
        },
        None => Meta::default(),
    }
}

/// What ARK-4's list of games (isocache.rs) needs to know of the disc image at `path`, read the
/// way the Games page reads it and remembered with it. `None` if it is not a game the app can
/// read.
pub fn game(path: &Path, cache: &Cache) -> Option<isocache::Game> {
    let meta = std::fs::metadata(path).ok()?;
    let found = cache.get(path, &meta, || disc_meta(path));
    let stem = || split_name(&path.file_name().unwrap_or_default().to_string_lossy()).0.to_string();
    Some(isocache::Game { opnssmp: found.opnssmp?, title: found.title.unwrap_or_else(stem) })
}

fn pbp_meta(path: &Path) -> Meta {
    let Ok(mut file) = File::open(path) else { return Meta::default() };
    let sfo = pbp::sfo(&mut file).ok().flatten();
    Meta {
        title: sfo.as_ref().and_then(Sfo::title),
        id: sfo.as_ref().and_then(|s| s.disc_id()).map(str::to_string),
        category: sfo.as_ref().map(|s| s.category().to_string()).unwrap_or_default(),
        icon: pbp::icon(&mut file).ok().flatten().is_some(),
        video: false,
        opnssmp: None,
    }
}

/// The games in ISO (and the folders in it).
fn discs(root: &Path, cache: &Cache) -> Vec<Item> {
    let mut files = Vec::new();
    files_under(&stick::find(root, "ISO"), 3, &mut files);
    files
        .into_iter()
        .filter_map(|(name, path, meta)| {
            let (stem, ext) = split_name(&name);
            if !is_disc(&ext) {
                return None;
            }
            let found = if matches!(ext.as_str(), "iso" | "cso" | "zso") { cache.get(&path, &meta, || disc_meta(&path)) } else { Meta::default() };
            Some(Item {
                rel: stick::rel(root, &path)?,
                title: found.title.unwrap_or_else(|| stem.to_string()),
                detail: found.id.unwrap_or_default(),
                tag: if found.video { "FILM".into() } else { ext.to_uppercase() },
                size: meta.len(),
                modified: modified(&meta),
                icon: found.icon,
                folder: false,
                locked: false,
            })
        })
        .collect()
}

/// What is in PSP/GAME: games that run from the stick (PS1 classics, PlayStation Store games)
/// and homebrew apps. A folder without a program is listed too, as data.
fn programs(root: &Path, cache: &Cache) -> (Vec<Item>, Vec<Item>) {
    // The program in a folder, if it has one, and whether it is a game.
    let program = |dir: &Path, name: &str| -> Option<(bool, Item)> {
        let eboot = stick::find(dir, "EBOOT.PBP");
        let meta = std::fs::metadata(&eboot).ok()?;
        let rel = stick::rel(root, dir)?;
        let found = cache.get(&eboot, &meta, || pbp_meta(&eboot));
        let (game, tag) = match found.category.as_str() {
            "ME" => (true, "PS1"),
            "EG" => (true, "PSN"),
            _ => (false, ""),
        };
        let item = Item {
            rel,
            title: found.title.unwrap_or_else(|| name.to_string()),
            detail: if game { found.id.unwrap_or_else(|| name.to_string()) } else { name.to_string() },
            tag: tag.into(),
            size: folder_size(dir),
            modified: modified(&meta),
            icon: found.icon,
            folder: true,
            locked: false,
        };
        Some((game, item))
    };
    let (mut games, mut apps) = (Vec::new(), Vec::new());
    for (name, path, meta) in entries(&stick::find(root, "PSP/GAME")) {
        if !meta.is_dir() {
            continue;
        }
        // The folder's own program; or it is a folder of folders (people sort their games into
        // categories); or it holds a game's data and no program.
        let mut found: Vec<(bool, Item)> = program(&path, &name).into_iter().collect();
        if found.is_empty() {
            found = entries(&path).into_iter().filter(|(_, _, meta)| meta.is_dir()).filter_map(|(sub, dir, _)| program(&dir, &sub)).collect();
        }
        if found.is_empty() {
            if let Some(rel) = stick::rel(root, &path) {
                let data = Item { rel, title: name.clone(), detail: "No program in this folder".into(), tag: "DATA".into(), size: folder_size(&path), modified: modified(&meta), folder: true, ..Item::default() };
                found.push((false, data));
            }
        }
        for (game, item) in found {
            if game {
                games.push(item);
            } else {
                apps.push(item);
            }
        }
    }
    (games, apps)
}

/// The folder ARK-4 keeps itself in. It looks like a save; deleting it breaks the firmware.
const ARK_FOLDER: &str = "ARK_01234";

fn saves(root: &Path) -> Vec<Item> {
    entries(&stick::find(root, "PSP/SAVEDATA"))
        .into_iter()
        .filter(|(_, _, meta)| meta.is_dir())
        .filter_map(|(name, path, meta)| {
            let param = stick::find(&path, "PARAM.SFO");
            let sfo = std::fs::read(&param).ok().and_then(|bytes| Sfo::parse(&bytes));
            let ark = name.eq_ignore_ascii_case(ARK_FOLDER);
            Some(Item {
                rel: stick::rel(root, &path)?,
                title: if ark { "ARK-4 custom firmware".into() } else { sfo.as_ref().and_then(Sfo::title).unwrap_or_else(|| name.clone()) },
                detail: if ark {
                    "The PSP needs this folder to start its custom firmware".into()
                } else {
                    sfo.as_ref().and_then(|s| s.get("SAVEDATA_TITLE")).map(one_line).unwrap_or_else(|| name.clone())
                },
                tag: if ark { "SYSTEM".into() } else { String::new() },
                size: folder_size(&path),
                modified: std::fs::metadata(&param).map(|m| modified(&m)).unwrap_or_else(|_| modified(&meta)),
                icon: stick::find(&path, "ICON0.PNG").is_file(),
                folder: true,
                locked: ark,
            })
        })
        .collect()
}

/// The files of one kind of media in the stick's folders for it.
fn media_in(root: &Path, folders: &[&str], kind: Kind) -> Vec<Item> {
    let mut items = Vec::new();
    for folder in folders {
        let base = stick::find(root, folder);
        let mut files = Vec::new();
        files_under(&base, 5, &mut files);
        for (name, path, meta) in files {
            let (stem, ext) = split_name(&name);
            if media(&ext).map(|(k, _)| k) != Some(kind) {
                continue;
            }
            let Some(rel) = stick::rel(root, &path) else { continue };
            let album = path.parent().and_then(|dir| stick::rel(&base, dir)).unwrap_or_default();
            items.push(Item { rel, title: stem.to_string(), detail: album, tag: ext.to_uppercase(), size: meta.len(), modified: modified(&meta), icon: kind == Kind::Picture, ..Item::default() });
        }
    }
    items.sort_by_key(|item| (item.detail.to_lowercase(), item.title.to_lowercase()));
    items
}

fn themes(root: &Path) -> Vec<Item> {
    entries(&stick::find(root, "PSP/THEME"))
        .into_iter()
        .filter_map(|(name, path, meta)| {
            let (stem, ext) = split_name(&name);
            (!meta.is_dir() && is_theme(&ext)).then_some(())?;
            Some(Item { rel: stick::rel(root, &path)?, title: stem.to_string(), tag: ext.to_uppercase(), size: meta.len(), modified: modified(&meta), ..Item::default() })
        })
        .collect()
}

/// Everything on the stick. `style` is the kind of plugin list the user chose for a stick
/// that does not show its own.
pub fn scan(root: &Path, style: Option<Style>, cache: &Cache) -> Library {
    let (mut games, mut homebrew) = programs(root, cache);
    games.extend(discs(root, cache));
    by_title(&mut games);
    by_title(&mut homebrew);
    let mut saves = saves(root);
    by_title(&mut saves);
    Library {
        games,
        homebrew,
        saves,
        plugins: plugins::view(root, style),
        music: media_in(root, &["MUSIC", "PSP/MUSIC"], Kind::Music),
        pictures: media_in(root, &["PICTURE", "PSP/PHOTO"], Kind::Picture),
        videos: media_in(root, &["VIDEO", "MP_ROOT"], Kind::Video),
        themes: themes(root),
    }
}

/// One entry of a folder, for the plain view of the stick.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub rel: String,
    pub folder: bool,
    pub size: u64,
    pub modified: i64,
    pub locked: bool,
}

/// What is directly in a folder of the stick: folders first, then files, by name.
pub fn list(root: &Path, rel: &str) -> Result<Vec<Entry>, String> {
    let dir = stick::resolve(root, rel)?;
    if !dir.is_dir() {
        return Err("That folder is no longer on the PSP.".into());
    }
    let mut found: Vec<Entry> = entries(&dir)
        .into_iter()
        .filter_map(|(name, path, meta)| {
            let rel = stick::rel(root, &path)?;
            Some(Entry { name, locked: deletable(&rel).is_err(), rel, folder: meta.is_dir(), size: if meta.is_dir() { 0 } else { meta.len() }, modified: modified(&meta) })
        })
        .collect();
    found.sort_by_key(|entry| !entry.folder);
    Ok(found)
}

/// The folders the PSP itself makes and looks in. Deleting one takes everything of its kind.
const KEPT: [&str; 13] =
    ["PSP", "PSP/GAME", "PSP/SAVEDATA", "PSP/COMMON", "PSP/SYSTEM", "PSP/THEME", "PSP/SAVEDATA/ARK_01234", "ISO", "SEPLUGINS", "MUSIC", "PICTURE", "VIDEO", "MP_ROOT"];

/// Whether this path inside the stick may be deleted: not the stick itself, not the folders
/// the PSP is built around.
pub fn deletable(rel: &str) -> Result<(), String> {
    let rel = stick::join(&[rel]);
    if rel.is_empty() {
        Err("The memory stick itself cannot be deleted.".into())
    } else if KEPT.iter().any(|kept| kept.eq_ignore_ascii_case(&rel)) {
        Err(format!("{rel} is a folder the PSP needs, so it is kept."))
    } else {
        Ok(())
    }
}

/// Deletes a file or a folder with all that is in it.
pub fn delete(root: &Path, rel: &str) -> Result<(), String> {
    deletable(rel)?;
    let path = stick::resolve(root, rel)?;
    let result = match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
        Ok(_) => std::fs::remove_file(&path),
        // Already gone: what was wanted.
        Err(_) => Ok(()),
    };
    result.map_err(|e| format!("{rel} could not be deleted: {e}"))
}

/// Larger than any picture worth showing; a file that is larger is not read.
const MAX_IMAGE: u64 = 24 * 1024 * 1024;

/// The picture for a path inside the stick, with its type: a game's or app's icon (from inside
/// the disc image or EBOOT.PBP), a save's icon, or a picture file itself.
pub fn image(root: &Path, rel: &str) -> Option<(Vec<u8>, &'static str)> {
    let path = stick::resolve(root, rel).ok()?;
    if path.is_dir() {
        if let Ok(bytes) = std::fs::read(stick::find(&path, "ICON0.PNG")) {
            return Some((bytes, "image/png"));
        }
        let mut file = File::open(stick::find(&path, "EBOOT.PBP")).ok()?;
        return Some((pbp::icon(&mut file).ok()??, "image/png"));
    }
    let name = path.file_name()?.to_string_lossy().into_owned();
    let ext = split_name(&name).1;
    match ext.as_str() {
        "iso" | "cso" | "zso" => Some((disc::icon(&path)?, "image/png")),
        "pbp" => Some((pbp::icon(&mut File::open(&path).ok()?).ok()??, "image/png")),
        _ => {
            let kind = match ext.as_str() {
                "jpg" | "jpeg" => "image/jpeg",
                "png" => "image/png",
                "gif" => "image/gif",
                "bmp" => "image/bmp",
                _ => return None,
            };
            let meta = std::fs::metadata(&path).ok()?;
            (meta.len() <= MAX_IMAGE).then(|| std::fs::read(&path).ok()).flatten().map(|bytes| (bytes, kind))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{cso, iso, pbp as make_pbp, put, sfo, stick as make_stick, PNG};

    fn full_stick(name: &str) -> PathBuf {
        let root = make_stick(name);
        let game = iso(Some((&sfo(&[("TITLE", "Lumen Drift"), ("DISC_ID", "ULUS10041")], &[]), Some(PNG))), false);
        put(&root, "ISO/lumen.iso", &game);
        put(&root, "ISO/RPG/quest.cso", &cso(&iso(Some((&sfo(&[("TITLE", "Amber Quest")], &[]), None)), false)));
        put(&root, "ISO/unknown.dax", b"DAX");
        put(&root, "ISO/notes.txt", b"x");
        put(&root, "PSP/GAME/SLUS00594/EBOOT.PBP", &make_pbp(&sfo(&[("TITLE", "Crash Racer"), ("CATEGORY", "ME"), ("DISC_ID", "SLUS00594")], &[]), Some(PNG)));
        put(&root, "PSP/GAME/Tool/EBOOT.PBP", &make_pbp(&sfo(&[("TITLE", "Tiny Tool"), ("CATEGORY", "MG")], &[]), None));
        put(&root, "PSP/GAME/Tool/data.bin", &[0u8; 100]);
        put(&root, "PSP/GAME/CAT_Apps/Paint/EBOOT.PBP", &make_pbp(&sfo(&[("TITLE", "Paint")], &[]), None));
        put(&root, "PSP/GAME/ULUS10041/DLC.EDAT", b"dlc");
        put(&root, "PSP/SAVEDATA/ULUS10041SAVE/PARAM.SFO", &sfo(&[("TITLE", "Lumen Drift"), ("SAVEDATA_TITLE", "Chapter 3"), ("CATEGORY", "MS")], &[]));
        put(&root, "PSP/SAVEDATA/ULUS10041SAVE/ICON0.PNG", PNG);
        put(&root, "PSP/SAVEDATA/ARK_01234/ARK.BIN", b"ark");
        put(&root, "MUSIC/Night Drive/01 Intro.mp3", b"la");
        put(&root, "MUSIC/loose.wma", b"la");
        put(&root, "PICTURE/cat.jpg", b"\xff\xd8jpeg");
        put(&root, "VIDEO/clip.mp4", b"video");
        put(&root, "VIDEO/clip.thm", b"thumb");
        put(&root, "PSP/THEME/night.ptf", b"theme");
        put(&root, "SEPLUGINS/PLUGINS.TXT", b"game, ms0:/SEPLUGINS/boost.prx, on\n");
        put(&root, "SEPLUGINS/boost.prx", b"prx");
        root
    }

    #[test]
    fn the_stick_is_sorted_into_what_people_look_for() {
        let root = full_stick("library-scan");
        let cache = Cache::default();
        let found = scan(&root, None, &cache);

        let games: Vec<(&str, &str, &str, bool)> = found.games.iter().map(|g| (g.title.as_str(), g.detail.as_str(), g.tag.as_str(), g.icon)).collect();
        assert_eq!(
            games,
            [("Amber Quest", "", "CSO", false), ("Crash Racer", "SLUS00594", "PS1", true), ("Lumen Drift", "ULUS10041", "ISO", true), ("unknown", "", "DAX", false)]
        );
        assert_eq!(found.games[0].rel, "ISO/RPG/quest.cso");
        assert_eq!((found.games[1].rel.as_str(), found.games[1].folder), ("PSP/GAME/SLUS00594", true));

        let apps: Vec<(&str, &str, &str)> = found.homebrew.iter().map(|a| (a.title.as_str(), a.rel.as_str(), a.tag.as_str())).collect();
        assert_eq!(apps, [("Paint", "PSP/GAME/CAT_Apps/Paint", ""), ("Tiny Tool", "PSP/GAME/Tool", ""), ("ULUS10041", "PSP/GAME/ULUS10041", "DATA")]);
        assert!(found.homebrew[1].size > 100);

        let saves: Vec<(&str, &str, bool, bool)> = found.saves.iter().map(|s| (s.title.as_str(), s.detail.as_str(), s.icon, s.locked)).collect();
        assert_eq!(saves[0].0, "ARK-4 custom firmware");
        assert!(saves[0].3);
        assert_eq!(saves[1], ("Lumen Drift", "Chapter 3", true, false));

        assert_eq!(found.music.iter().map(|m| (m.title.as_str(), m.detail.as_str(), m.tag.as_str())).collect::<Vec<_>>(), [("loose", "", "WMA"), ("01 Intro", "Night Drive", "MP3")]);
        assert_eq!((found.pictures.len(), found.pictures[0].icon), (1, true));
        assert_eq!(found.videos.iter().map(|v| v.rel.as_str()).collect::<Vec<_>>(), ["VIDEO/clip.mp4"]);
        assert_eq!(found.themes[0].title, "night");
        assert_eq!(found.plugins.entries.len(), 1);

        // A second look gives the same, from what was remembered.
        assert_eq!(scan(&root, None, &cache), found);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pictures_come_from_inside_games_apps_and_saves() {
        let root = full_stick("library-image");
        for rel in ["ISO/lumen.iso", "PSP/GAME/SLUS00594", "PSP/SAVEDATA/ULUS10041SAVE", "PSP/GAME/SLUS00594/EBOOT.PBP"] {
            assert_eq!(image(&root, rel), Some((PNG.to_vec(), "image/png")), "{rel}");
        }
        assert_eq!(image(&root, "PICTURE/cat.jpg").unwrap().1, "image/jpeg");
        for rel in ["PSP/GAME/Tool", "ISO/RPG/quest.cso", "MUSIC/loose.wma", "ISO/none.iso", "../outside.png"] {
            assert_eq!(image(&root, rel), None, "{rel}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_is_listed_and_things_are_deleted() {
        let root = full_stick("library-files");
        let top: Vec<(String, bool, bool)> = list(&root, "").unwrap().into_iter().map(|e| (e.name, e.folder, e.locked)).collect();
        assert_eq!(top.iter().map(|(name, _, _)| name.as_str()).collect::<Vec<_>>(), ["ISO", "MUSIC", "PICTURE", "PSP", "SEPLUGINS", "VIDEO"]);
        assert!(top.iter().all(|(_, folder, locked)| *folder && *locked));
        let iso: Vec<(String, bool)> = list(&root, "ISO").unwrap().into_iter().map(|e| (e.name, e.folder)).collect();
        assert_eq!(iso, [("RPG".to_string(), true), ("lumen.iso".to_string(), false), ("notes.txt".to_string(), false), ("unknown.dax".to_string(), false)]);
        assert!(list(&root, "NOPE").is_err() && list(&root, "..").is_err());

        delete(&root, "ISO/lumen.iso").unwrap();
        delete(&root, "PSP/GAME/Tool").unwrap();
        delete(&root, "PSP/GAME/Tool").unwrap();
        assert!(!root.join("ISO/lumen.iso").exists() && !root.join("PSP/GAME/Tool").exists());
        for kept in ["", "/", "PSP", "psp/game", "PSP\\SAVEDATA\\ARK_01234", "ISO/", "../x"] {
            assert!(delete(&root, kept).is_err(), "{kept}");
        }
        assert!(root.join("PSP/SAVEDATA/ARK_01234/ARK.BIN").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }
}
