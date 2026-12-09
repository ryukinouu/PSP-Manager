//! Working out what a dropped file or folder is, and where on the memory stick it belongs.
//!
//! | What                                   | Where it goes                         |
//! |----------------------------------------|---------------------------------------|
//! | `.iso`, `.cso`, `.zso`, `.dax`, `.jso` | `ISO/` (a UMD film: `ISO/VIDEO/`)     |
//! | a folder with `EBOOT.PBP`, or a `.pbp` | `PSP/GAME/<folder>/`                  |
//! | a folder with a save's `PARAM.SFO`     | `PSP/SAVEDATA/<folder>/`              |
//! | `.prx`, or a folder of them            | `SEPLUGINS/`, and the plugin list     |
//! | music, pictures, videos                | `MUSIC/`, `PICTURE/`, `VIDEO/`        |
//! | `.ptf`, `.ctf`                         | `PSP/THEME/`                          |
//! | `.zip`, `.7z`                          | whatever is recognised inside it      |
//! | `.xdelta`, `.bps`, `.ppf` (a patch)    | nowhere: it is offered for the games  |
//!
//! A folder that is none of these is looked into, so a download with a `PSP/GAME/...` or
//! `seplugins/...` layout lands in the right places too.

use std::path::PathBuf;

use serde::Serialize;

use crate::disc;
use crate::patch;
use crate::pbp;
use crate::plugins;
use crate::sfo::Sfo;
use crate::source::{head, split_name, Node, Problem, Src};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Game,
    UmdVideo,
    Ps1,
    Psn,
    Homebrew,
    Save,
    Plugin,
    Music,
    Picture,
    Video,
    Theme,
    /// A patch for a game's disc image. It is not copied: it is applied to a game.
    Patch,
    Unknown,
}

impl Kind {
    /// What it is, in words.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Game => "PSP game",
            Kind::UmdVideo => "UMD film",
            Kind::Ps1 => "PS1 game",
            Kind::Psn => "PSP game (PlayStation Store)",
            Kind::Homebrew => "Homebrew app",
            Kind::Save => "Save data",
            Kind::Plugin => "Plugin",
            Kind::Music => "Music",
            Kind::Picture => "Pictures",
            Kind::Video => "Video",
            Kind::Theme => "Theme",
            Kind::Patch => "Patch",
            Kind::Unknown => "Not recognised",
        }
    }
}

/// One file to copy: from where, and to which path inside the stick.
#[derive(Debug, Clone, PartialEq)]
pub struct Op {
    pub src: Src,
    pub dest: String,
    pub size: u64,
}

/// One thing that was recognised (or was not: `Kind::Unknown`, with nothing to copy).
#[derive(Debug, Clone)]
pub struct Found {
    pub kind: Kind,
    /// What to call it: a game's title, a file's name.
    pub name: String,
    /// The stick's folder it goes into, and the file or folder it becomes there.
    pub folder: String,
    pub target: String,
    pub ops: Vec<Op>,
    /// Plugin files (paths inside the stick) to put into the plugin list afterwards.
    pub plugins: Vec<String>,
    pub note: Option<String>,
    /// The dropped thing itself on this computer, if it can be copied as it is instead.
    pub raw: Option<PathBuf>,
    /// For a patch: where its bytes are, and how many.
    pub patch: Option<(Src, u64)>,
}

const DISCS: [&str; 5] = ["iso", "cso", "zso", "dax", "jso"];
const MUSIC: [&str; 8] = ["mp3", "m4a", "aac", "wma", "wav", "at3", "oma", "aa3"];
const PICTURES: [&str; 7] = ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff"];
const VIDEOS: [&str; 3] = ["mp4", "m4v", "avi"];
const THEMES: [&str; 2] = ["ptf", "ctf"];
/// Files that come along with media and are not media: left behind.
const BESIDE_MEDIA: [&str; 10] = ["txt", "nfo", "m3u", "m3u8", "cue", "log", "ini", "db", "url", "lrc"];

/// Enough of a PBP or PARAM.SFO to read its values.
const HEAD: usize = 256 * 1024;
/// Enough of a disc image inside an archive to find the game's title: a disc keeps it near
/// its start.
const DISC_HEAD: usize = 8 * 1024 * 1024;
/// How deep a dropped folder is looked into, and how many things one drop can be.
const MAX_DEPTH: usize = 8;
const MAX_ITEMS: usize = 300;

pub fn is_disc(ext: &str) -> bool {
    DISCS.contains(&ext)
}

/// Music, pictures or video by a file's extension, with the stick's folder for it.
pub fn media(ext: &str) -> Option<(Kind, &'static str)> {
    if MUSIC.contains(&ext) {
        Some((Kind::Music, "MUSIC"))
    } else if PICTURES.contains(&ext) {
        Some((Kind::Picture, "PICTURE"))
    } else if VIDEOS.contains(&ext) {
        Some((Kind::Video, "VIDEO"))
    } else {
        None
    }
}

pub fn is_theme(ext: &str) -> bool {
    THEMES.contains(&ext)
}

/// A name that is safe as one part of a path on the stick.
fn clean(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let cleaned = cleaned.trim().trim_end_matches('.').to_string();
    if cleaned.is_empty() {
        "_".into()
    } else {
        cleaned
    }
}

fn clean_path(path: &str) -> String {
    path.split('/').filter(|part| !part.is_empty()).map(clean).collect::<Vec<_>>().join("/")
}

/// A folder name made from a title: letters, digits, `-` and `_` only.
fn folder_from_title(title: &str) -> Option<String> {
    let mut name = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() || c == '-' {
            name.push(c);
        } else if !name.ends_with('_') && !name.is_empty() {
            name.push('_');
        }
        if name.len() >= 32 {
            break;
        }
    }
    let name = name.trim_matches('_').to_string();
    (!name.is_empty()).then_some(name)
}

/// Every file under `node`, to the same place under `base`. `keep` chooses by the file's name.
fn ops_under(node: &Node, base: &str, keep: impl Fn(&str) -> bool) -> Vec<Op> {
    node.files()
        .into_iter()
        .filter(|(_, file)| keep(&file.name))
        .filter_map(|(path, file)| Some(Op { src: file.src.clone()?, dest: clean_path(&format!("{base}/{path}")), size: file.size }))
        .collect()
}

fn unknown(node: &Node, note: &str) -> Found {
    Found {
        kind: Kind::Unknown,
        name: node.name.clone(),
        folder: String::new(),
        target: String::new(),
        ops: Vec::new(),
        plugins: Vec::new(),
        note: (!note.is_empty()).then(|| note.to_string()),
        raw: node.path.clone(),
        patch: None,
    }
}

/// What kind of program a PBP is, by its PARAM.SFO.
fn pbp_kind(sfo: Option<&Sfo>) -> Kind {
    match sfo.map(|s| s.category()) {
        Some("ME") => Kind::Ps1,
        Some("EG") => Kind::Psn,
        _ => Kind::Homebrew,
    }
}

/// The folder in PSP/GAME for a program that comes without one: a game's ID, or an app's title.
fn folder_for(kind: Kind, sfo: Option<&Sfo>, stem: &str) -> String {
    let id = sfo.and_then(|s| s.disc_id()).and_then(folder_from_title);
    let title = sfo.and_then(|s| s.title()).and_then(|t| folder_from_title(&t));
    let stem = (!stem.is_empty() && !stem.eq_ignore_ascii_case("EBOOT")).then(|| clean(stem));
    let named = if kind == Kind::Homebrew { stem.or(title).or(id) } else { id.or(stem).or(title) };
    named.unwrap_or_else(|| "Homebrew".into())
}

/// A warning for the one program that can undo a custom firmware.
fn update_note(sfo: Option<&Sfo>, folder: &str) -> Option<String> {
    let title = sfo.and_then(|s| s.title()).unwrap_or_default().to_ascii_lowercase();
    (folder.eq_ignore_ascii_case("UPDATE") || (title.contains("psp") && title.contains("update")))
        .then(|| "This looks like a system software update. Running it on the PSP can remove custom firmware.".into())
}

/// A folder with EBOOT.PBP in it: an app, or a game that runs from the memory stick.
fn app(node: &Node, eboot: &Node) -> Found {
    let sfo = eboot.src.as_ref().and_then(|src| pbp::sfo_from_head(&head(src, HEAD)));
    let kind = pbp_kind(sfo.as_ref());
    let folder = if node.name.trim().is_empty() { folder_for(kind, sfo.as_ref(), "") } else { clean(&node.name) };
    let target = format!("PSP/GAME/{folder}");
    Found {
        kind,
        name: sfo.as_ref().and_then(|s| s.title()).unwrap_or_else(|| folder.clone()),
        folder: "PSP/GAME".into(),
        ops: ops_under(node, &target, |_| true),
        note: update_note(sfo.as_ref(), &folder),
        target,
        plugins: Vec::new(),
        raw: node.path.clone(),
        patch: None,
    }
}

/// A folder with a save's PARAM.SFO in it; `None` if the PARAM.SFO is not a save's.
fn save(node: &Node, param: &Node) -> Option<Found> {
    let sfo = Sfo::parse(&head(param.src.as_ref()?, HEAD))?;
    if sfo.category() != "MS" {
        return None;
    }
    let named = sfo.get("SAVEDATA_DIRECTORY").map(clean);
    let folder = if node.name.trim().is_empty() { named.unwrap_or_else(|| "SAVE".into()) } else { clean(&node.name) };
    let target = format!("PSP/SAVEDATA/{folder}");
    Some(Found {
        kind: Kind::Save,
        name: sfo.title().unwrap_or_else(|| folder.clone()),
        folder: "PSP/SAVEDATA".into(),
        ops: ops_under(node, &target, |_| true),
        note: sfo.get("SAVEDATA_TITLE").map(crate::sfo::one_line),
        target,
        plugins: Vec::new(),
        raw: node.path.clone(),
        patch: None,
    })
}

fn is_readme(name: &str) -> bool {
    let stem = split_name(name).0.to_ascii_lowercase();
    ["readme", "license", "licence", "changelog", "copying"].iter().any(|word| stem.starts_with(word))
}

fn is_prx(name: &str) -> bool {
    split_name(name).1 == "prx"
}

/// A folder of plugins: its files go into SEPLUGINS as they are laid out, except the plugin
/// lists (the stick's own are changed instead) and the readme.
fn plugin_folder(node: &Node) -> Found {
    let ops = ops_under(node, "SEPLUGINS", |name| !plugins::is_list_name(name) && !is_readme(name));
    let direct: Vec<String> = node.children.iter().filter(|c| !c.folder && is_prx(&c.name)).map(|c| clean_path(&format!("SEPLUGINS/{}", c.name))).collect();
    let listed = if direct.is_empty() { ops.iter().filter(|op| is_prx(&op.dest)).map(|op| op.dest.clone()).collect() } else { direct };
    let name = match &listed[..] {
        [one] => one.rsplit('/').next().unwrap_or(one).to_string(),
        many => format!("{} ({} plugins)", node.name, many.len()),
    };
    Found { kind: Kind::Plugin, name, folder: "SEPLUGINS".into(), target: "SEPLUGINS".into(), ops, plugins: listed, note: None, raw: node.path.clone(), patch: None }
}

/// What a folder holds, if it holds one kind of media and nothing else that matters.
fn media_folder_kind(node: &Node) -> Option<(Kind, &'static str)> {
    let (mut music, mut pictures, mut videos) = (0, 0, 0);
    for (_, file) in node.files() {
        let ext = split_name(&file.name).1;
        if BESIDE_MEDIA.contains(&ext.as_str()) || ext == "thm" {
            continue;
        }
        match media(&ext)?.0 {
            Kind::Music => music += 1,
            Kind::Picture => pictures += 1,
            _ => videos += 1,
        }
    }
    // Pictures beside music are covers, beside videos previews: they come along.
    match (music, videos, pictures) {
        (1.., 0, _) => Some((Kind::Music, "MUSIC")),
        (0, 1.., _) => Some((Kind::Video, "VIDEO")),
        (0, 0, 1..) => Some((Kind::Picture, "PICTURE")),
        _ => None,
    }
}

fn media_folder(node: &Node, kind: Kind, base: &'static str) -> Found {
    // A folder that is named as the stick's own (a dropped "Music" folder) is poured into it.
    let same = match kind {
        Kind::Music => ["music", "music"],
        Kind::Video => ["video", "videos"],
        _ => ["picture", "pictures"],
    };
    let name = node.name.to_ascii_lowercase();
    let target = if same.contains(&name.as_str()) || node.name.trim().is_empty() { base.to_string() } else { format!("{base}/{}", clean(&node.name)) };
    let keep = |name: &str| {
        let ext = split_name(name).1;
        media(&ext).is_some() || (kind == Kind::Video && ext == "thm")
    };
    Found { kind, name: node.name.clone(), folder: base.into(), ops: ops_under(node, &target, keep), target, plugins: Vec::new(), note: None, raw: node.path.clone(), patch: None }
}

/// One file by its extension and, where it matters, by what is in it. `None` for a file that
/// is nothing the PSP uses.
fn file(node: &Node) -> Option<Found> {
    let (stem, ext) = split_name(&node.name);
    let src = node.src.clone()?;
    let one = |kind: Kind, folder: &str, file_name: &str, name: String, note: Option<String>| {
        let dest = clean_path(&format!("{folder}/{file_name}"));
        let plugins = if kind == Kind::Plugin { vec![dest.clone()] } else { Vec::new() };
        Found { kind, name, folder: folder.into(), target: dest.clone(), ops: vec![Op { src: src.clone(), dest, size: node.size }], plugins, note, raw: node.path.clone(), patch: None }
    };
    if is_disc(&ext) {
        // The rarer formats cannot be looked into. An image inside an archive is known by its
        // first bytes, if they are enough.
        let readable = matches!(ext.as_str(), "iso" | "cso" | "zso");
        let looked = match &src {
            Src::File(path) if readable => Some(disc::inspect_file(path)),
            Src::Zip { .. } | Src::SevenZ { .. } if readable => disc::inspect_head(head(&src, DISC_HEAD)).map(Some),
            _ => None,
        };
        return Some(match looked {
            Some(Some(info)) if info.game => {
                one(Kind::Game, "ISO", &node.name, info.sfo.and_then(|s| s.title()).unwrap_or_else(|| stem.to_string()), None)
            }
            Some(Some(info)) if info.video => one(Kind::UmdVideo, "ISO/VIDEO", &node.name, stem.to_string(), None),
            Some(Some(_)) => unknown(node, "This disc image is not a PSP game."),
            Some(None) if ext == "iso" => unknown(node, "This is not a disc image the PSP can use."),
            _ => one(Kind::Game, "ISO", &node.name, stem.to_string(), None),
        });
    }
    if ext == "pbp" {
        let bytes = head(&src, HEAD);
        if !bytes.starts_with(b"\0PBP") {
            return Some(unknown(node, "This is not a PSP program."));
        }
        let sfo = pbp::sfo_from_head(&bytes);
        let kind = pbp_kind(sfo.as_ref());
        let folder = folder_for(kind, sfo.as_ref(), stem);
        let renamed = !node.name.eq_ignore_ascii_case("EBOOT.PBP");
        let note = update_note(sfo.as_ref(), &folder).or_else(|| renamed.then(|| "It will be named EBOOT.PBP, as the PSP expects.".into()));
        let name = sfo.as_ref().and_then(|s| s.title()).unwrap_or_else(|| folder.clone());
        let mut found = one(kind, "PSP/GAME", &format!("{folder}/EBOOT.PBP"), name, note);
        found.target = format!("PSP/GAME/{folder}");
        return Some(found);
    }
    if ext == "prx" {
        return Some(one(Kind::Plugin, "SEPLUGINS", &node.name, node.name.clone(), None));
    }
    if let Some((kind, folder)) = media(&ext) {
        return Some(one(kind, folder, &node.name, node.name.clone(), None));
    }
    if is_theme(&ext) {
        return Some(one(Kind::Theme, "PSP/THEME", &node.name, node.name.clone(), None));
    }
    if patch::is_patch_name(&ext) {
        // By what is in it, not by its name alone: other things are called .delta and .ppf too.
        let start = head(&src, patch::SNIFF);
        // Behind a large file in a 7z archive, its first bytes cannot be had without unpacking
        // that file. Then it is taken by its name, and looked at when it is used.
        let unseen = start.is_empty() && node.size > 0 && matches!(src, Src::SevenZ { .. }) && matches!(ext.as_str(), "xdelta" | "xdelta3" | "vcdiff" | "bps" | "ppf");
        return match patch::sniff(&start) {
            Err(None) if !unseen => None,
            Err(Some(why)) => Some(unknown(node, &why)),
            _ => Some(Found { kind: Kind::Patch, name: node.name.clone(), folder: String::new(), target: String::new(), ops: Vec::new(), plugins: Vec::new(), note: None, raw: node.path.clone(), patch: Some((src, node.size)) }),
        };
    }
    if ext == "rar" {
        return Some(unknown(node, "This app does not open RAR archives. Unpack it first, then drop its folder here."));
    }
    None
}

/// Why an archive is not looked into, for the user.
fn archive_note(problem: &Problem) -> String {
    match problem {
        Problem::Password => "This archive needs a password. Unpack it first, then drop its folder here.".into(),
        Problem::Method(name) => format!("This archive is packed in a way this app cannot unpack ({name}). Unpack it first, then drop its folder here."),
        Problem::Damaged => "This archive could not be opened. It may be damaged, or not complete.".into(),
    }
}

fn walk(node: &Node, depth: usize, out: &mut Vec<Found>, rest: &mut Vec<String>) {
    if out.len() >= MAX_ITEMS {
        rest.push(node.name.clone());
        return;
    }
    if !node.folder {
        let opened = match &node.src {
            Some(Src::File(path)) => Node::from_archive(path, &split_name(&node.name).1),
            _ => None,
        };
        if let Some(opened) = opened {
            // What is recognised inside is taken out of the archive; the archive itself and
            // the rest of what is in it (a readme, a cover) are not copied.
            let before = out.len();
            match opened {
                Ok(inside) => {
                    let mut left = Vec::new();
                    walk(&inside, depth + 1, out, &mut left);
                    let note = match left.len() {
                        0 => format!("Unpacked from {}", node.name),
                        1 => format!("Unpacked from {}; 1 other file in it is not copied", node.name),
                        many => format!("Unpacked from {}; {many} other files in it are not copied", node.name),
                    };
                    for found in &mut out[before..] {
                        found.note.get_or_insert_with(|| note.clone());
                    }
                }
                Err(problem) => out.push(unknown(node, &archive_note(&problem))),
            }
            if out.len() == before {
                out.push(unknown(node, "Nothing in this archive was recognised."));
            }
            return;
        }
        match file(node) {
            Some(found) => out.push(found),
            None => rest.push(node.name.clone()),
        }
        return;
    }
    if let Some(eboot) = node.file("EBOOT.PBP") {
        out.push(app(node, eboot));
        return;
    }
    if let Some(found) = node.file("PARAM.SFO").and_then(|param| save(node, param)) {
        out.push(found);
        return;
    }
    if node.name.eq_ignore_ascii_case("seplugins") || node.children.iter().any(|c| !c.folder && is_prx(&c.name)) {
        let found = plugin_folder(node);
        if found.plugins.is_empty() {
            rest.push(node.name.clone());
        } else {
            out.push(found);
        }
        return;
    }
    if let Some((kind, base)) = media_folder_kind(node) {
        out.push(media_folder(node, kind, base));
        return;
    }
    if depth >= MAX_DEPTH {
        rest.push(node.name.clone());
        return;
    }
    // Pictures lying right beside a game, an app or a plugin are its cover and screenshots,
    // not the user's photos: they are left out with the readme.
    let mut pictures = Vec::new();
    let mut important = false;
    for child in &node.children {
        let before = out.len();
        walk(child, depth + 1, out, rest);
        if !child.folder && out.len() == before + 1 {
            match out[before].kind {
                Kind::Picture => pictures.push(before),
                Kind::Music | Kind::Video | Kind::Unknown => {}
                _ => important = true,
            }
        }
    }
    if important {
        for index in pictures.into_iter().rev() {
            rest.push(out.remove(index).name);
        }
    }
}

/// Everything recognised in what was dropped, and at the end one `Kind::Unknown` for what was
/// not (if anything).
pub fn classify(node: &Node) -> Vec<Found> {
    let mut out = Vec::new();
    let mut rest = Vec::new();
    walk(node, 0, &mut out, &mut rest);
    if out.is_empty() {
        // Nothing in it is known: the dropped thing as a whole is the unknown.
        out.push(unknown(node, ""));
    } else if !rest.is_empty() {
        let mut names = rest.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
        if rest.len() > 4 {
            names.push_str(", ...");
        }
        let mut left = unknown(node, &format!("Left out: {names}"));
        left.name = format!("{} other {} in {}", rest.len(), if rest.len() == 1 { "file" } else { "files" }, node.name);
        left.raw = None;
        out.push(left);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{self, fixture};
    use crate::testkit::{iso, pbp, put, scratch, sevenz, sfo, zip, PNG};
    use std::path::Path;

    fn drop(path: &Path) -> Vec<Found> {
        classify(&Node::from_path(path).unwrap())
    }

    fn dests(found: &Found) -> Vec<&str> {
        found.ops.iter().map(|op| op.dest.as_str()).collect()
    }

    fn app_pbp(title: &str, category: &str, id: &str) -> Vec<u8> {
        pbp(&sfo(&[("TITLE", title), ("CATEGORY", category), ("DISC_ID", id)], &[]), Some(PNG))
    }

    #[test]
    fn games_go_to_iso() {
        let dir = scratch("classify-games");
        let game = iso(Some((&sfo(&[("TITLE", "Lumen Drift"), ("DISC_ID", "ULUS10041")], &[]), None)), false);
        put(&dir, "lumen.iso", &game);
        put(&dir, "film.iso", &iso(None, true));
        put(&dir, "other.iso", &iso(None, false));
        put(&dir, "junk.iso", b"not a disc");
        put(&dir, "packed.cso", b"CISO cut short");
        put(&dir, "old.dax", b"DAX");

        let found = drop(&dir.join("lumen.iso"));
        assert_eq!((found[0].kind, found[0].name.as_str(), found[0].folder.as_str()), (Kind::Game, "Lumen Drift", "ISO"));
        assert_eq!(dests(&found[0]), ["ISO/lumen.iso"]);
        let film = drop(&dir.join("film.iso"));
        assert_eq!((film[0].kind, film[0].target.as_str()), (Kind::UmdVideo, "ISO/VIDEO/film.iso"));
        for (name, kind) in [("other.iso", Kind::Unknown), ("junk.iso", Kind::Unknown), ("packed.cso", Kind::Game), ("old.dax", Kind::Game)] {
            let found = drop(&dir.join(name));
            assert_eq!((found.len(), found[0].kind), (1, kind), "{name}");
        }
        assert!(drop(&dir.join("junk.iso"))[0].ops.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn programs_go_to_psp_game() {
        let dir = scratch("classify-apps");
        put(&dir, "Tiny Tool/EBOOT.PBP", &app_pbp("Tiny Tool", "MG", "UCJS10041"));
        put(&dir, "Tiny Tool/data/font.bin", b"12345");
        put(&dir, "loose/EBOOT.PBP", &app_pbp("Crash Racer", "ME", "SLUS00594"));
        put(&dir, "shooter.pbp", &app_pbp("Sky Shooter!", "MG", ""));
        put(&dir, "fake.pbp", b"MZ not a pbp");

        let tool = drop(&dir.join("Tiny Tool"));
        assert_eq!((tool.len(), tool[0].kind, tool[0].name.as_str(), tool[0].target.as_str()), (1, Kind::Homebrew, "Tiny Tool", "PSP/GAME/Tiny Tool"));
        assert_eq!(dests(&tool[0]), ["PSP/GAME/Tiny Tool/EBOOT.PBP", "PSP/GAME/Tiny Tool/data/font.bin"]);

        // A bare EBOOT.PBP gets a folder of its own: a game's ID, or the app's title.
        let ps1 = drop(&dir.join("loose/EBOOT.PBP"));
        assert_eq!((ps1[0].kind, dests(&ps1[0])), (Kind::Ps1, vec!["PSP/GAME/SLUS00594/EBOOT.PBP"]));
        assert_eq!(ps1[0].note, None);
        let named = drop(&dir.join("shooter.pbp"));
        assert_eq!((named[0].kind, dests(&named[0])), (Kind::Homebrew, vec!["PSP/GAME/shooter/EBOOT.PBP"]));
        assert!(named[0].note.as_deref().unwrap().contains("EBOOT.PBP"));
        assert_eq!(drop(&dir.join("fake.pbp"))[0].kind, Kind::Unknown);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_system_update_comes_with_a_warning() {
        let dir = scratch("classify-update");
        put(&dir, "UPDATE/EBOOT.PBP", &app_pbp("PSP Update ver 6.61", "MG", "MSTKUPDATE"));
        assert!(drop(&dir.join("UPDATE"))[0].note.as_deref().unwrap().contains("custom firmware"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saves_go_to_savedata() {
        let dir = scratch("classify-saves");
        let param = sfo(&[("CATEGORY", "MS"), ("TITLE", "Lumen Drift"), ("SAVEDATA_TITLE", "Chapter 3\n12:40"), ("SAVEDATA_DIRECTORY", "ULUS10041SAVE00")], &[]);
        put(&dir, "ULUS10041SAVE00/PARAM.SFO", &param);
        put(&dir, "ULUS10041SAVE00/DATA.BIN", b"save");
        put(&dir, "not a save/PARAM.SFO", &sfo(&[("CATEGORY", "UG")], &[]));
        let found = drop(&dir.join("ULUS10041SAVE00"));
        assert_eq!((found[0].kind, found[0].name.as_str(), found[0].note.as_deref()), (Kind::Save, "Lumen Drift", Some("Chapter 3 12:40")));
        assert_eq!(dests(&found[0]), ["PSP/SAVEDATA/ULUS10041SAVE00/DATA.BIN", "PSP/SAVEDATA/ULUS10041SAVE00/PARAM.SFO"]);
        assert_eq!(drop(&dir.join("not a save"))[0].kind, Kind::Unknown);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn plugins_go_to_seplugins_and_never_bring_a_list() {
        let dir = scratch("classify-plugins");
        put(&dir, "cheat.prx", b"prx");
        put(&dir, "pack/seplugins/turbo.prx", b"prx");
        put(&dir, "pack/seplugins/turbo/settings.ini", b"x");
        put(&dir, "pack/seplugins/game.txt", b"ms0:/seplugins/turbo.prx 1");
        put(&dir, "pack/seplugins/PLUGINS.TXT", b"game, ms0:/seplugins/turbo.prx, on");
        put(&dir, "pack/readme.txt", b"how to");
        put(&dir, "two/a.prx", b"1");
        put(&dir, "two/b.prx", b"1");
        put(&dir, "two/README.md", b"1");

        let one = drop(&dir.join("cheat.prx"));
        assert_eq!((one[0].kind, dests(&one[0]), one[0].plugins.clone()), (Kind::Plugin, vec!["SEPLUGINS/cheat.prx"], vec!["SEPLUGINS/cheat.prx".to_string()]));

        let pack = drop(&dir.join("pack"));
        assert_eq!((pack[0].kind, pack[0].name.as_str()), (Kind::Plugin, "turbo.prx"));
        assert_eq!(dests(&pack[0]), ["SEPLUGINS/turbo/settings.ini", "SEPLUGINS/turbo.prx"]);
        assert_eq!(pack[0].plugins, ["SEPLUGINS/turbo.prx"]);
        assert_eq!((pack[1].kind, pack[1].name.as_str()), (Kind::Unknown, "1 other file in pack"));

        let two = drop(&dir.join("two"));
        assert_eq!((two.len(), two[0].name.as_str(), two[0].plugins.len(), two[0].ops.len()), (1, "two (2 plugins)", 2, 2));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn media_goes_to_its_folders() {
        let dir = scratch("classify-media");
        put(&dir, "song.MP3", b"1");
        put(&dir, "photo.jpeg", b"1");
        put(&dir, "clip.mp4", b"1");
        put(&dir, "wave.ptf", b"1");
        put(&dir, "Night Drive/01.mp3", b"1");
        put(&dir, "Night Drive/cover.jpg", b"1");
        put(&dir, "Night Drive/list.m3u", b"1");
        put(&dir, "Music/a.mp3", b"1");
        put(&dir, "Holiday/a.jpg", b"1");
        put(&dir, "Holiday/day two/b.png", b"1");
        put(&dir, "Clips/a.mp4", b"1");
        put(&dir, "Clips/a.thm", b"1");

        for (name, kind, dest) in [("song.MP3", Kind::Music, "MUSIC/song.MP3"), ("photo.jpeg", Kind::Picture, "PICTURE/photo.jpeg"), ("clip.mp4", Kind::Video, "VIDEO/clip.mp4"), ("wave.ptf", Kind::Theme, "PSP/THEME/wave.ptf")] {
            let found = drop(&dir.join(name));
            assert_eq!((found[0].kind, dests(&found[0])), (kind, vec![dest]), "{name}");
        }
        let album = drop(&dir.join("Night Drive"));
        assert_eq!((album.len(), album[0].kind, album[0].target.as_str()), (1, Kind::Music, "MUSIC/Night Drive"));
        assert_eq!(dests(&album[0]), ["MUSIC/Night Drive/01.mp3", "MUSIC/Night Drive/cover.jpg"]);
        assert_eq!(dests(&drop(&dir.join("Music"))[0]), ["MUSIC/a.mp3"]);
        assert_eq!(dests(&drop(&dir.join("Holiday"))[0]), ["PICTURE/Holiday/a.jpg", "PICTURE/Holiday/day two/b.png"]);
        assert_eq!(dests(&drop(&dir.join("Clips"))[0]), ["VIDEO/Clips/a.mp4", "VIDEO/Clips/a.thm"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_download_laid_out_like_a_stick_lands_in_the_right_places() {
        let dir = scratch("classify-layout");
        put(&dir, "Pack/PSP/GAME/Tool/EBOOT.PBP", &app_pbp("Tool", "MG", ""));
        put(&dir, "Pack/PSP/GAME/Tool/tool.dat", b"1");
        put(&dir, "Pack/PSP/THEME/night.ptf", b"1");
        put(&dir, "Pack/ISO/racer.cso", b"CISO");
        put(&dir, "Pack/seplugins/boost.prx", b"1");
        put(&dir, "Pack/how to install.txt", b"1");
        put(&dir, "Pack/PSP/COMMON/thing.bin", b"1");
        let found = drop(&dir.join("Pack"));
        let kinds: Vec<(Kind, &str)> = found.iter().map(|f| (f.kind, f.target.as_str())).collect();
        assert_eq!(
            kinds,
            [(Kind::Game, "ISO/racer.cso"), (Kind::Homebrew, "PSP/GAME/Tool"), (Kind::Theme, "PSP/THEME/night.ptf"), (Kind::Plugin, "SEPLUGINS"), (Kind::Unknown, "")]
        );
        assert_eq!(found[4].name, "2 other files in Pack");
        assert_eq!(found[4].note.as_deref(), Some("Left out: thing.bin, how to install.txt"));

        // A cover beside a game is not one of the user's photos; a folder of photos is.
        put(&dir, "Racer/racer.cso", b"CISO");
        put(&dir, "Racer/cover.png", b"1");
        put(&dir, "Racer/Holiday/beach.jpg", b"1");
        let racer = drop(&dir.join("Racer"));
        let kinds: Vec<(Kind, &str)> = racer.iter().map(|f| (f.kind, f.name.as_str())).collect();
        assert_eq!(kinds, [(Kind::Picture, "Holiday"), (Kind::Game, "racer"), (Kind::Unknown, "1 other file in Racer")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn archives_are_looked_into() {
        let dir = scratch("classify-zip");
        let tool = app_pbp("Zip Tool", "MG", "");
        zip(&dir.join("ZipTool_v1.zip"), &[("EBOOT.PBP", &tool), ("data/a.bin", b"1"), ("readme.txt", b"1")]);
        zip(&dir.join("bundle.zip"), &[("bundle/PSP/GAME/Inner/EBOOT.PBP", &tool), ("bundle/seplugins/x.prx", b"1"), ("bundle/ISO/game.iso", b"whatever")]);
        zip(&dir.join("papers.zip"), &[("a.docx", b"1")]);
        put(&dir, "broken.zip", b"nope");
        put(&dir, "pack.rar", b"Rar!");

        let tool = drop(&dir.join("ZipTool_v1.zip"));
        assert_eq!((tool.len(), tool[0].kind, tool[0].name.as_str()), (1, Kind::Homebrew, "Zip Tool"));
        assert_eq!(dests(&tool[0]), ["PSP/GAME/ZipTool_v1/EBOOT.PBP", "PSP/GAME/ZipTool_v1/data/a.bin", "PSP/GAME/ZipTool_v1/readme.txt"]);
        assert!(matches!(tool[0].ops[0].src, Src::Zip { .. }) && tool[0].raw.is_none());

        let bundle = drop(&dir.join("bundle.zip"));
        let kinds: Vec<(Kind, &str)> = bundle.iter().map(|f| (f.kind, f.target.as_str())).collect();
        assert_eq!(kinds, [(Kind::Homebrew, "PSP/GAME/Inner"), (Kind::Plugin, "SEPLUGINS"), (Kind::Game, "ISO/game.iso")]);

        // A game in an archive: only the game is taken, under its real title.
        let game = iso(Some((&sfo(&[("TITLE", "Lumen Drift"), ("DISC_ID", "ULUS10041")], &[]), None)), false);
        zip(&dir.join("Lumen Drift (USA).zip"), &[("Lumen Drift (USA).iso", &game), ("readme.txt", b"1"), ("cover.jpg", b"1")]);
        let zipped = drop(&dir.join("Lumen Drift (USA).zip"));
        assert_eq!((zipped.len(), zipped[0].kind, zipped[0].name.as_str()), (1, Kind::Game, "Lumen Drift"));
        assert_eq!(dests(&zipped[0]), ["ISO/Lumen Drift (USA).iso"]);
        assert_eq!(zipped[0].note.as_deref(), Some("Unpacked from Lumen Drift (USA).zip; 2 other files in it are not copied"));
        // A disc in an archive that is not a PSP game is not taken for one.
        zip(&dir.join("other.zip"), &[("other.iso", &iso(None, false))]);
        assert_eq!(drop(&dir.join("other.zip"))[0].kind, Kind::Unknown);

        for name in ["papers.zip", "broken.zip", "pack.rar"] {
            let found = drop(&dir.join(name));
            assert_eq!((found.len(), found[0].kind), (1, Kind::Unknown), "{name}");
            assert!(found[0].note.is_some() && found[0].raw.is_some(), "{name}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_7z_archive_is_looked_into_like_a_zip() {
        let dir = scratch("classify-7z");
        // As 7-Zip packs a game when asked for nothing: one stream for the game and what
        // lies beside it.
        std::fs::copy(fixture("7z/solid-lzma2.7z"), dir.join("Lumen Drift (USA).7z")).unwrap();
        let game = drop(&dir.join("Lumen Drift (USA).7z"));
        assert_eq!((game.len(), game[0].kind, game[0].name.as_str()), (1, Kind::Game, "Lumen Drift"));
        assert_eq!(dests(&game[0]), ["ISO/Lumen Drift (USA).iso"]);
        assert_eq!(game[0].ops[0].size, fixtures::game().len() as u64);
        assert!(matches!(game[0].ops[0].src, Src::SevenZ { .. }) && game[0].raw.is_none());
        assert_eq!(game[0].note.as_deref(), Some("Unpacked from Lumen Drift (USA).7z; 2 other files in it are not copied"));

        // An app in its folder, with an empty folder and an empty file in it.
        std::fs::copy(fixture("7z/tool.7z"), dir.join("tool.7z")).unwrap();
        let tool = drop(&dir.join("tool.7z"));
        assert_eq!((tool.len(), tool[0].kind, tool[0].name.as_str(), tool[0].target.as_str()), (1, Kind::Homebrew, "Tiny Tool", "PSP/GAME/Tool"));
        assert!(dests(&tool[0]).contains(&"PSP/GAME/Tool/EBOOT.PBP") && dests(&tool[0]).contains(&"PSP/GAME/Tool/data/empty.txt"));

        // A download laid out like a stick; a disc that is no PSP game is not taken for one.
        let app = app_pbp("Seven Tool", "MG", "");
        sevenz(&dir.join("bundle.7z"), &[("bundle/PSP/GAME/Inner/EBOOT.PBP", &app), ("bundle/seplugins/x.prx", b"1"), ("bundle/ISO/other.iso", &iso(None, false))], true);
        let bundle = drop(&dir.join("bundle.7z"));
        let kinds: Vec<(Kind, &str)> = bundle.iter().map(|f| (f.kind, f.target.as_str())).collect();
        assert_eq!(kinds, [(Kind::Homebrew, "PSP/GAME/Inner"), (Kind::Plugin, "SEPLUGINS"), (Kind::Unknown, "")]);
        // A path that leads out of the folder an archive is unpacked into is left out.
        sevenz(&dir.join("sly.7z"), &[("../../outside.prx", b"1"), ("C:/Windows/evil.prx", b"1"), ("fine.prx", b"1")], false);
        let sly = drop(&dir.join("sly.7z"));
        assert_eq!((sly.len(), dests(&sly[0])), (1, vec!["SEPLUGINS/fine.prx"]));

        // What cannot be opened says why, and what to do about it.
        std::fs::copy(fixture("7z/password.7z"), dir.join("locked.7z")).unwrap();
        std::fs::copy(fixture("7z/password-names.7z"), dir.join("locked names.7z")).unwrap();
        let whole = std::fs::read(fixture("7z/solid-lzma2.7z")).unwrap();
        put(&dir, "half.7z", &whole[..whole.len() / 2]);
        put(&dir, "not.7z", b"not an archive at all");
        sevenz(&dir.join("papers.7z"), &[("a.docx", b"1")], true);
        put(&dir, "pack.rar", b"Rar!");
        let password = "This archive needs a password. Unpack it first, then drop its folder here.";
        let damaged = "This archive could not be opened. It may be damaged, or not complete.";
        for (name, note) in [
            ("locked.7z", password),
            ("locked names.7z", password),
            ("half.7z", damaged),
            ("not.7z", damaged),
            ("papers.7z", "Nothing in this archive was recognised."),
            ("pack.rar", "This app does not open RAR archives. Unpack it first, then drop its folder here."),
        ] {
            let found = drop(&dir.join(name));
            assert_eq!((found.len(), found[0].kind, found[0].note.as_deref(), found[0].raw.is_some()), (1, Kind::Unknown, Some(note), true), "{name}");
        }
        // A zip whose files need a password says the same.
        let mut locked = Vec::new();
        zip(&dir.join("plain.zip"), &[("x.prx", b"1")]);
        for (at, byte) in std::fs::read(dir.join("plain.zip")).unwrap().into_iter().enumerate() {
            locked.push(byte);
            // The mark for "locked" is the first bit after a file's header: in front of the
            // file, and in the list at the archive's end.
            let ends = |mark: &[u8], flags: usize| at >= flags && locked[..at + 4 - flags].ends_with(mark);
            if ends(b"PK\x03\x04", 6) || ends(b"PK\x01\x02", 8) {
                *locked.last_mut().unwrap() |= 1;
            }
        }
        put(&dir, "locked.zip", &locked);
        assert_eq!(drop(&dir.join("locked.zip"))[0].note.as_deref(), Some(password));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn patches_are_known_by_what_is_in_them() {
        let dir = scratch("classify-patch");
        let xdelta = fixtures::read("patch/default.xdelta");
        put(&dir, "English v1.0.xdelta", &xdelta);
        put(&dir, "english.VCDIFF", &xdelta);
        put(&dir, "english.ppf", &fixtures::read("patch/plain.ppf"));
        use crate::patch::bps::make::{patch as bps, Do};
        put(&dir, "English.BPS", &bps(b"abc", b"abcd", &[Do::Same(3), Do::New(b"d".to_vec())], b""));
        for name in ["English v1.0.xdelta", "english.VCDIFF", "english.ppf", "English.BPS"] {
            let found = drop(&dir.join(name));
            assert_eq!((found.len(), found[0].kind, found[0].name.as_str(), found[0].ops.len()), (1, Kind::Patch, name, 0), "{name}");
            let size = std::fs::metadata(dir.join(name)).unwrap().len();
            assert_eq!(found[0].patch, Some((Src::File(dir.join(name)), size)), "{name}");
            assert!(found[0].raw.is_some() && found[0].folder.is_empty());
        }
        // The kinds this app does not apply are named, so the user knows what to look for.
        for (name, start, said) in [
            ("old.ips", &b"PATCH\0\0\x10\0\x01\xffEOF"[..], "This is an IPS patch (a kind made for cartridge games), which this app cannot apply. It applies xdelta, BPS and PPF patches."),
            ("old.ups", b"UPS1 and more", "This is a UPS patch (a kind made for cartridge games), which this app cannot apply. It applies xdelta, BPS and PPF patches."),
            ("older.xdelta", b"%XDZ004% and more", "This is a patch made with xdelta 1 (before 2007), which this app cannot apply. It applies xdelta, BPS and PPF patches."),
        ] {
            put(&dir, name, start);
            let found = drop(&dir.join(name));
            assert_eq!((found.len(), found[0].kind, found[0].note.as_deref(), found[0].patch.is_none()), (1, Kind::Unknown, Some(said), true), "{name}");
        }
        // Other things have these names too: they are nothing the PSP uses.
        put(&dir, "notes.delta", b"a list of changes, in words");
        put(&dir, "empty.ppf", b"");
        for name in ["notes.delta", "empty.ppf"] {
            let found = drop(&dir.join(name));
            assert_eq!((found.len(), found[0].kind, found[0].note.as_deref()), (1, Kind::Unknown, None), "{name}");
        }

        // A patch as it is downloaded: in an archive, with a readme and a picture of the game.
        zip(&dir.join("English Patch.zip"), &[("English Patch/readme.txt", b"1"), ("English Patch/english.xdelta", &xdelta), ("English Patch/title.png", PNG)]);
        sevenz(&dir.join("English Patch.7z"), &[("readme.txt", b"1"), ("english.xdelta", &xdelta)], true);
        for (name, others) in [("English Patch.zip", "2 other files in it are"), ("English Patch.7z", "1 other file in it is")] {
            let found = drop(&dir.join(name));
            assert_eq!((found.len(), found[0].kind, found[0].name.as_str()), (1, Kind::Patch, "english.xdelta"), "{name}");
            assert_eq!(found[0].note, Some(format!("Unpacked from {name}; {others} not copied")));
            assert_eq!(found[0].patch.as_ref().map(|(_, size)| *size), Some(xdelta.len() as u64));
        }
        // A folder with the game and its patch: both are found.
        put(&dir, "Both/game.iso", &fixtures::game());
        put(&dir, "Both/english.xdelta", &xdelta);
        let kinds: Vec<Kind> = drop(&dir.join("Both")).iter().map(|f| f.kind).collect();
        assert_eq!(kinds, [Kind::Patch, Kind::Game]);

        // Behind a large game in an archive packed as one stream, a patch's first bytes
        // cannot be had cheaply: it is taken by its name, and looked at when it is applied.
        let mut large = fixtures::game();
        large.extend(fixtures::noise(9, 4 * 1024 * 1024));
        sevenz(&dir.join("far.7z"), &[("game.iso", &large), ("english.xdelta", &xdelta), ("notes.delta", b"words")], true);
        let far: Vec<(Kind, String)> = drop(&dir.join("far.7z")).into_iter().map(|f| (f.kind, f.name)).collect();
        assert_eq!(far, [(Kind::Game, "Lumen Drift".to_string()), (Kind::Patch, "english.xdelta".to_string())]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_is_not_for_the_psp_is_unknown() {
        let dir = scratch("classify-unknown");
        put(&dir, "report.docx", b"1");
        put(&dir, "Work/a.xlsx", b"1");
        put(&dir, "Work/b.pdf", b"1");
        let file = drop(&dir.join("report.docx"));
        assert_eq!((file.len(), file[0].kind, file[0].name.as_str(), file[0].raw.is_some()), (1, Kind::Unknown, "report.docx", true));
        let folder = drop(&dir.join("Work"));
        assert_eq!((folder.len(), folder[0].kind, folder[0].name.as_str(), folder[0].raw.is_some()), (1, Kind::Unknown, "Work", true));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_are_made_safe_for_the_stick() {
        assert_eq!(clean("a:b?c."), "a_b_c");
        assert_eq!(clean("  "), "_");
        assert_eq!(clean_path("PSP/GAME/What?/EBOOT.PBP"), "PSP/GAME/What_/EBOOT.PBP");
        assert_eq!(folder_from_title("Sky Shooter! (v2)").as_deref(), Some("Sky_Shooter_v2"));
        assert_eq!(folder_from_title("!!!"), None);
    }
}
