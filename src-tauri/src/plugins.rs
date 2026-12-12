//! The lists that tell a custom firmware which plugins to load.
//!
//! ARK-4 has one list, `SEPLUGINS/PLUGINS.TXT`, with lines such as
//! `game, ms0:/SEPLUGINS/name.prx, on`: where the plugin runs, the plugin, and a switch.
//! PRO, ME and LME have three, `seplugins/game.txt`, `vsh.txt` and `pops.txt` (one for each
//! place a plugin can run), with lines such as `ms0:/seplugins/name.prx 1`.
//!
//! A list is changed one line at a time; every other byte of it stays as it was, and the list
//! as it was before this app first changed it is kept beside it.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::stick;

/// Which kind of list a custom firmware reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Ark,
    Classic,
}

/// Where a plugin is to run, as the user chooses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Game,
    Everywhere,
    Home,
    Ps1,
}

impl Place {
    /// A good first guess from the plugin's file name: most plugins are for games.
    pub fn guess(file_name: &str) -> Place {
        let name = file_name.to_ascii_lowercase();
        if ["cxmb", "categor", "xmb", "vsh", "theme", "battery", "clock"].iter().any(|part| name.contains(part)) {
            Place::Home
        } else if ["pops", "cdda", "ps1"].iter().any(|part| name.contains(part)) {
            Place::Ps1
        } else {
            Place::Game
        }
    }

    fn runlevel(self) -> &'static str {
        match self {
            Place::Game => "game",
            Place::Everywhere => "always",
            Place::Home => "vsh",
            Place::Ps1 => "pops",
        }
    }

    /// The classic lists a plugin for this place goes into.
    fn classic_lists(self) -> &'static [&'static str] {
        match self {
            Place::Game => &["game.txt"],
            Place::Everywhere => &["vsh.txt", "game.txt", "pops.txt"],
            Place::Home => &["vsh.txt"],
            Place::Ps1 => &["pops.txt"],
        }
    }
}

/// What a runlevel means, in words. One that is not a known word (a game's ID, a path) is
/// shown as it is.
pub fn place_label(runlevel: &str) -> String {
    match runlevel.to_ascii_lowercase().as_str() {
        "always" | "all" => "Everywhere".into(),
        "game" => "Games and homebrew".into(),
        "umd" | "psp" | "umdemu" => "PSP games".into(),
        "homebrew" | "hbl" => "Homebrew".into(),
        "vsh" | "xmb" => "Home screen".into(),
        "pops" | "psx" | "ps1" => "PS1 games".into(),
        "launcher" => "Launcher".into(),
        _ => runlevel.to_string(),
    }
}

/// What the name of a file this app keeps as it was, before it first changed it, ends with.
pub(crate) const BACKUP_SUFFIX: &str = ".psp-manager-backup";
const CLASSIC_LISTS: [&str; 3] = ["vsh.txt", "game.txt", "pops.txt"];

/// True for the name of a plugin list: these are never copied over from a download.
pub fn is_list_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("PLUGINS.TXT") || CLASSIC_LISTS.iter().any(|list| name.eq_ignore_ascii_case(list))
}

/// The plugins folder as it is spelled on this stick (`SEPLUGINS` if there is none yet).
pub fn folder_name(root: &Path) -> String {
    std::fs::read_dir(root)
        .ok()
        .and_then(|entries| {
            entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|name| name.eq_ignore_ascii_case("SEPLUGINS"))
        })
        .unwrap_or_else(|| "SEPLUGINS".into())
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ListKind {
    Ark,
    /// A classic list, with the runlevel its name stands for.
    Classic(&'static str),
}

fn kind_of(list: &Path) -> Option<ListKind> {
    let name = list.file_name()?.to_string_lossy().to_ascii_lowercase();
    match name.as_str() {
        "plugins.txt" => Some(ListKind::Ark),
        "vsh.txt" => Some(ListKind::Classic("vsh")),
        "game.txt" => Some(ListKind::Classic("game")),
        "pops.txt" => Some(ListKind::Classic("pops")),
        _ => None,
    }
}

/// The plugin lists that exist on the stick.
fn lists(root: &Path) -> Vec<PathBuf> {
    let folder = root.join(folder_name(root));
    let mut all = vec![stick::find(&folder, "PLUGINS.TXT"), stick::find(root, "PSP/SAVEDATA/ARK_01234/PLUGINS.TXT")];
    all.extend(CLASSIC_LISTS.iter().map(|name| stick::find(&folder, name)));
    all.into_iter().filter(|path| path.is_file()).collect()
}

/// Which kind of list this stick's firmware reads, as far as the stick shows it.
pub fn detect(root: &Path) -> Option<Style> {
    let found = lists(root);
    let has = |kind: fn(&ListKind) -> bool| found.iter().filter_map(|l| kind_of(l)).any(|k| kind(&k));
    let game = stick::find(root, "PSP/GAME");
    if has(|k| *k == ListKind::Ark) {
        Some(Style::Ark)
    } else if has(|k| matches!(k, ListKind::Classic(_))) {
        Some(Style::Classic)
    } else if stick::find(root, "PSP/SAVEDATA/ARK_01234").is_dir() || stick::find(&game, "ARK_Loader").is_dir() {
        Some(Style::Ark)
    } else if ["PROUPDATE", "FastRecovery", "CIPL_Flasher"].iter().any(|dir| stick::find(&game, dir).is_dir()) {
        Some(Style::Classic)
    } else {
        None
    }
}

// ---- text ------------------------------------------------------------------------------------

/// A list's bytes as text, one character per byte, so that a list in any encoding is written
/// back exactly as it was read.
fn read_text(path: &Path) -> io::Result<String> {
    Ok(std::fs::read(path)?.into_iter().map(|byte| byte as char).collect())
}

/// Text made by this app (a path, which may have letters beyond ASCII), as `read_text` would
/// have read its UTF-8 bytes.
fn as_read(text: &str) -> String {
    text.bytes().map(|byte| byte as char).collect()
}

fn write_text(path: &Path, text: &str) -> io::Result<()> {
    let bytes: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::File::create(path)?;
    file.write_all(&bytes)?;
    // On the stick before the user leaves USB mode.
    file.sync_all()
}

/// One plugin line of a list.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    index: usize,
    runlevel: String,
    path: String,
    enabled: bool,
}

fn is_on(word: &str) -> bool {
    matches!(word.trim().to_ascii_lowercase().as_str(), "on" | "1" | "true" | "enabled")
}

/// The plugin lines of a list. Empty lines, comments and lines that are not plugins are skipped.
fn parse(text: &str, kind: ListKind) -> Vec<Line> {
    let mut lines = Vec::new();
    for (index, raw) in text.split('\n').enumerate() {
        let line = raw.trim_matches(|c: char| c.is_whitespace() || "\u{ef}\u{bb}\u{bf}".contains(c));
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with("//") {
            continue;
        }
        match kind {
            ListKind::Ark => {
                let parts: Vec<&str> = line.splitn(3, ',').collect();
                if let [runlevel, path, switch] = parts[..] {
                    lines.push(Line { index, runlevel: runlevel.trim().into(), path: path.trim().into(), enabled: is_on(switch) });
                }
            }
            ListKind::Classic(runlevel) => {
                let (path, enabled) = match line.rsplit_once(char::is_whitespace) {
                    Some((path, flag)) if matches!(flag, "0" | "1") => (path.trim_end(), flag == "1"),
                    _ => (line, false),
                };
                if path.to_ascii_lowercase().ends_with(".prx") {
                    lines.push(Line { index, runlevel: runlevel.into(), path: path.into(), enabled });
                }
            }
        }
    }
    lines
}

/// `text` with one line's switch set, and nothing else changed.
fn with_switch(text: &str, kind: ListKind, index: usize, enabled: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    for (i, raw) in text.split('\n').enumerate() {
        let (body, end) = match raw.strip_suffix('\r') {
            Some(body) => (body, "\r"),
            None => (raw, ""),
        };
        let changed = (i == index).then(|| match kind {
            ListKind::Ark => {
                let parts: Vec<&str> = body.splitn(3, ',').collect();
                let [runlevel, path, switch] = parts[..] else { return None };
                let lead: String = switch.chars().take_while(|c| c.is_whitespace()).collect();
                Some(format!("{runlevel},{path},{lead}{}{end}", if enabled { "on" } else { "off" }))
            }
            ListKind::Classic(_) => {
                let trimmed = body.trim_end();
                let path = match trimmed.rsplit_once(char::is_whitespace) {
                    Some((path, "0" | "1")) => path.trim_end(),
                    _ => trimmed,
                };
                Some(format!("{path} {}{end}", if enabled { "1" } else { "0" }))
            }
        });
        out.push(changed.flatten().unwrap_or_else(|| raw.to_string()));
    }
    out.join("\n")
}

/// `text` without one line.
fn without_line(text: &str, index: usize) -> String {
    text.split('\n').enumerate().filter(|(i, _)| *i != index).map(|(_, line)| line).collect::<Vec<_>>().join("\n")
}

/// Two plugin paths name the same file: capitals and the direction of slashes do not matter.
fn same_path(a: &str, b: &str) -> bool {
    a.replace('\\', "/").eq_ignore_ascii_case(&b.replace('\\', "/"))
}

/// `text` with the plugin at `device_path` on: its lines switched on if it has any, or a new
/// line at the end.
fn with_plugin(text: &str, kind: ListKind, runlevel: &str, device_path: &str) -> String {
    let device_path = as_read(device_path);
    let existing: Vec<Line> = parse(text, kind).into_iter().filter(|line| same_path(&line.path, &device_path)).collect();
    if !existing.is_empty() {
        return existing.iter().fold(text.to_string(), |text, line| with_switch(&text, kind, line.index, true));
    }
    let newline = if text.contains("\r\n") || text.is_empty() { "\r\n" } else { "\n" };
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(newline);
    }
    match kind {
        ListKind::Ark => out.push_str(&format!("{runlevel}, {device_path}, on{newline}")),
        ListKind::Classic(_) => out.push_str(&format!("{device_path} 1{newline}")),
    }
    out
}

/// `ms0:` or `ef0:` (a PSP Go's own storage), whichever the list's lines already use.
fn device_of(text: &str, kind: ListKind) -> &'static str {
    let lines = parse(text, kind);
    let internal = lines.iter().filter(|line| line.path.to_ascii_lowercase().starts_with("ef0:")).count();
    if internal * 2 > lines.len() {
        "ef0:"
    } else {
        "ms0:"
    }
}

// ---- the stick's plugins ---------------------------------------------------------------------

/// A plugin line, as the window shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// The list the line is in (a path inside the stick) and the line's number in it.
    pub list: String,
    pub line: usize,
    pub name: String,
    /// The plugin as the list names it, such as `ms0:/SEPLUGINS/name.prx`.
    pub path: String,
    pub runlevel: String,
    /// The runlevel in words.
    pub place: String,
    pub enabled: bool,
    /// The plugin's file inside the stick, if the path leads to the stick.
    pub rel: Option<String>,
    /// The list names a file that is not there.
    pub missing: bool,
    pub size: u64,
}

/// A plugin file that no list names.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Unlisted {
    pub rel: String,
    pub name: String,
    pub size: u64,
    /// Where such a plugin usually runs, to offer first.
    pub guess: Place,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// The kind of list found on the stick, or the one the user chose for it.
    pub style: Option<Style>,
    /// True if the stick itself does not show which kind it uses.
    pub unsure: bool,
    pub entries: Vec<Entry>,
    pub unlisted: Vec<Unlisted>,
}

/// Where a list's path leads inside the stick: `ms0:/x` is `x`, a bare path is beside the list.
fn rel_of(root: &Path, list: &Path, path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    let inside = if lower.starts_with("ms0:") || lower.starts_with("ef0:") {
        path[4..].to_string()
    } else if path.contains(':') {
        return None;
    } else {
        format!("{}/{}", stick::rel(root, list.parent()?)?, path)
    };
    // As it is spelt on the stick, which may be in other capitals than in the list.
    let rel = stick::join(&[&inside]);
    stick::resolve(root, &rel).ok().and_then(|path| stick::rel(root, &path))
}

fn plugin_files(root: &Path, folder: &str) -> Vec<(String, u64)> {
    let mut found = Vec::new();
    let mut visit = |dir: &Path, rel: &str, deeper: &mut Vec<(PathBuf, String)>| {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                deeper.push((entry.path(), format!("{rel}/{name}")));
            } else if name.to_ascii_lowercase().ends_with(".prx") {
                found.push((format!("{rel}/{name}"), meta.len()));
            }
        }
    };
    let mut folders = Vec::new();
    visit(&root.join(folder), folder, &mut folders);
    for (dir, rel) in std::mem::take(&mut folders) {
        visit(&dir, &rel, &mut folders);
    }
    found.sort();
    found
}

/// The stick's plugins: every line of every list, and the plugin files no list names.
pub fn view(root: &Path, chosen: Option<Style>) -> View {
    let found = detect(root);
    let mut view = View { style: found.or(chosen), unsure: found.is_none(), ..View::default() };
    for list in lists(root) {
        let (Some(kind), Ok(text), Some(list_rel)) = (kind_of(&list), read_text(&list), stick::rel(root, &list)) else { continue };
        for line in parse(&text, kind) {
            let rel = rel_of(root, &list, &line.path);
            let size = rel.as_ref().and_then(|rel| std::fs::metadata(stick::find(root, rel)).ok()).map(|meta| meta.len());
            let name = line.path.rsplit(['/', '\\']).next().unwrap_or(&line.path).to_string();
            view.entries.push(Entry {
                list: list_rel.clone(),
                line: line.index,
                name,
                place: place_label(&line.runlevel),
                runlevel: line.runlevel,
                path: line.path,
                enabled: line.enabled,
                missing: size.is_none(),
                size: size.unwrap_or(0),
                rel,
            });
        }
    }
    let listed = |rel: &str| view.entries.iter().any(|entry| entry.rel.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(rel)));
    let unlisted: Vec<Unlisted> = plugin_files(root, &folder_name(root))
        .into_iter()
        .filter(|(rel, _)| !listed(rel))
        .map(|(rel, size)| {
            let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
            Unlisted { guess: Place::guess(&name), rel, name, size }
        })
        .collect();
    view.unlisted = unlisted;
    view
}

/// Keeps the list as it was before this app first changed it.
fn back_up(list: &Path, text: &str) -> io::Result<()> {
    let mut name = list.file_name().unwrap_or_default().to_os_string();
    name.push(BACKUP_SUFFIX);
    let backup = list.with_file_name(name);
    if backup.exists() {
        return Ok(());
    }
    write_text(&backup, text)
}

fn change(list: &Path, edit: impl FnOnce(&str, ListKind) -> String) -> io::Result<()> {
    let kind = kind_of(list).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a plugin list"))?;
    let text = if list.is_file() { read_text(list)? } else { String::new() };
    let new = edit(&text, kind);
    if new == text {
        return Ok(());
    }
    if !text.is_empty() {
        back_up(list, &text)?;
    }
    write_text(list, &new)
}

fn list_path(root: &Path, list_rel: &str) -> io::Result<PathBuf> {
    let path = stick::resolve(root, list_rel).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    if kind_of(&path).is_none() || !path.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "that plugin list is not on the PSP"));
    }
    Ok(path)
}

/// Switches one line of a list on or off.
pub fn set_enabled(root: &Path, list_rel: &str, line: usize, enabled: bool) -> io::Result<()> {
    change(&list_path(root, list_rel)?, |text, kind| with_switch(text, kind, line, enabled))
}

/// Takes one line out of a list. The plugin's file stays.
pub fn remove_line(root: &Path, list_rel: &str, line: usize) -> io::Result<()> {
    change(&list_path(root, list_rel)?, |text, kind| {
        if parse(text, kind).iter().any(|l| l.index == line) {
            without_line(text, line)
        } else {
            text.to_string()
        }
    })
}

/// Puts the plugin file at `rel` (a path inside the stick) into the list, switched on, for
/// `place`. The list is made if there is none.
pub fn add(root: &Path, style: Style, rel: &str, place: Place) -> io::Result<()> {
    let folder = root.join(folder_name(root));
    let add_to = |list: PathBuf, runlevel: &str| {
        change(&list, |text, kind| with_plugin(text, kind, runlevel, &format!("{}/{}", device_of(text, kind), rel)))
    };
    match style {
        Style::Ark => add_to(stick::find(&folder, "PLUGINS.TXT"), place.runlevel()),
        Style::Classic => place.classic_lists().iter().try_for_each(|name| add_to(stick::find(&folder, name), "")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{put, stick};

    const ARK: &str = "# my plugins\r\numd, ms0:/SEPLUGINS/atpro.prx, on\r\n\r\nalways,ms0:/seplugins/psp-projector.prx,off\r\nULUS10041, ms0:/SEPLUGINS/cheat.prx, 1\r\nnot a plugin line\r\n";

    #[test]
    fn reads_an_ark_list() {
        let lines = parse(ARK, ListKind::Ark);
        assert_eq!(lines.len(), 3);
        assert_eq!((lines[0].index, lines[0].runlevel.as_str(), lines[0].enabled), (1, "umd", true));
        assert_eq!((lines[1].path.as_str(), lines[1].enabled), ("ms0:/seplugins/psp-projector.prx", false));
        assert!(lines[2].enabled);
        assert_eq!(place_label("umd"), "PSP games");
        assert_eq!(place_label("ULUS10041"), "ULUS10041");
    }

    #[test]
    fn a_switch_changes_one_line_only() {
        let off = with_switch(ARK, ListKind::Ark, 1, false);
        assert_eq!(off, ARK.replace("atpro.prx, on", "atpro.prx, off"));
        let on = with_switch(ARK, ListKind::Ark, 3, true);
        assert_eq!(on, ARK.replace("projector.prx,off", "projector.prx,on"));
        // A line that is not a plugin is left alone.
        assert_eq!(with_switch(ARK, ListKind::Ark, 5, true), ARK);
        assert_eq!(with_switch(ARK, ListKind::Ark, 0, true), ARK);
    }

    #[test]
    fn reads_and_switches_a_classic_list() {
        let text = "ms0:/seplugins/cwcheat.prx 1\nms0:/seplugins/old.prx 0\nms0:/seplugins/bare.prx\n# note\n";
        let lines = parse(text, ListKind::Classic("game"));
        assert_eq!(lines.iter().map(|l| l.enabled).collect::<Vec<_>>(), [true, false, false]);
        assert_eq!(lines[2].path, "ms0:/seplugins/bare.prx");
        assert_eq!(with_switch(text, ListKind::Classic("game"), 0, false), text.replace("cwcheat.prx 1", "cwcheat.prx 0"));
        assert_eq!(with_switch(text, ListKind::Classic("game"), 2, true), text.replace("bare.prx", "bare.prx 1"));
    }

    #[test]
    fn a_new_plugin_goes_at_the_end_and_a_known_one_is_switched_on() {
        let added = with_plugin(ARK, ListKind::Ark, "game", "ms0:/SEPLUGINS/new.prx");
        assert_eq!(added, format!("{ARK}game, ms0:/SEPLUGINS/new.prx, on\r\n"));
        // Already listed (capitals and slashes aside): switched on, not listed twice.
        let again = with_plugin(ARK, ListKind::Ark, "game", "ms0:\\SEPLUGINS\\PSP-Projector.prx");
        assert_eq!(again, ARK.replace("projector.prx,off", "projector.prx,on"));
        // A list that does not end in a line break, and an empty one.
        assert_eq!(with_plugin("a, ms0:/x.prx, on", ListKind::Ark, "vsh", "ms0:/y.prx"), "a, ms0:/x.prx, on\nvsh, ms0:/y.prx, on\n");
        assert_eq!(with_plugin("", ListKind::Classic("game"), "", "ms0:/seplugins/y.prx"), "ms0:/seplugins/y.prx 1\r\n");
        assert_eq!(without_line("a\nb\nc", 1), "a\nc");
    }

    #[test]
    fn a_psp_go_keeps_its_own_device_name() {
        assert_eq!(device_of("game, ef0:/seplugins/a.prx, on\n", ListKind::Ark), "ef0:");
        assert_eq!(device_of(ARK, ListKind::Ark), "ms0:");
        assert_eq!(device_of("", ListKind::Ark), "ms0:");
    }

    #[test]
    fn a_list_in_another_encoding_is_written_back_as_it_was() {
        let root = stick("plugins-bytes");
        let bytes = b"\x83v\x83\x89\x83O\r\ngame, ms0:/SEPLUGINS/a.prx, off\r\n".to_vec();
        let list = put(&root, "SEPLUGINS/PLUGINS.TXT", &bytes);
        set_enabled(&root, "SEPLUGINS/PLUGINS.TXT", 1, true).unwrap();
        let after = std::fs::read(&list).unwrap();
        assert_eq!(after, [&bytes[..bytes.len() - 5], b"on\r\n"].concat());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_stick_shows_its_plugins() {
        let root = stick("plugins-view");
        put(&root, "SEPLUGINS/PLUGINS.TXT", ARK.as_bytes());
        put(&root, "SEPLUGINS/atpro.prx", b"12345");
        put(&root, "SEPLUGINS/extra.prx", b"123");
        put(&root, "SEPLUGINS/cxmb/cxmb.prx", b"1");
        put(&root, "SEPLUGINS/notes.txt", b"x");
        let found = view(&root, None);
        assert_eq!((found.style, found.unsure), (Some(Style::Ark), false));
        assert_eq!(found.entries.len(), 3);
        let first = &found.entries[0];
        assert_eq!((first.name.as_str(), first.size, first.missing), ("atpro.prx", 5, false));
        assert_eq!(first.rel.as_deref(), Some("SEPLUGINS/atpro.prx"));
        assert_eq!((first.list.as_str(), first.line, first.place.as_str()), ("SEPLUGINS/PLUGINS.TXT", 1, "PSP games"));
        assert!(found.entries[1].missing);
        let unlisted: Vec<_> = found.unlisted.iter().map(|u| (u.rel.as_str(), u.guess)).collect();
        assert_eq!(unlisted, [("SEPLUGINS/cxmb/cxmb.prx", Place::Home), ("SEPLUGINS/extra.prx", Place::Game)]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn changes_keep_the_first_list_beside_the_new_one() {
        let root = stick("plugins-change");
        let list = put(&root, "SEPLUGINS/PLUGINS.TXT", ARK.as_bytes());
        let backup = root.join("SEPLUGINS/PLUGINS.TXT.psp-manager-backup");
        set_enabled(&root, "SEPLUGINS/PLUGINS.TXT", 1, true).unwrap();
        assert!(!backup.exists(), "nothing changed, so nothing is backed up");
        set_enabled(&root, "SEPLUGINS/PLUGINS.TXT", 1, false).unwrap();
        add(&root, Style::Ark, "SEPLUGINS/new.prx", Place::Home).unwrap();
        remove_line(&root, "SEPLUGINS/PLUGINS.TXT", 3).unwrap();
        remove_line(&root, "SEPLUGINS/PLUGINS.TXT", 0).unwrap();
        let text = std::fs::read_to_string(&list).unwrap();
        assert!(text.starts_with("# my plugins\r\numd, ms0:/SEPLUGINS/atpro.prx, off\r\n\r\nULUS10041"), "{text}");
        assert!(text.ends_with("vsh, ms0:/SEPLUGINS/new.prx, on\r\n"), "{text}");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), ARK);
        // Not a list, or not there.
        assert!(set_enabled(&root, "SEPLUGINS/atpro.prx", 0, true).is_err());
        assert!(set_enabled(&root, "../PLUGINS.TXT", 0, true).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn classic_firmware_gets_its_three_lists() {
        let root = stick("plugins-classic");
        std::fs::remove_dir(root.join("SEPLUGINS")).unwrap();
        put(&root, "seplugins/game.txt", b"ms0:/seplugins/a.prx 1\n");
        assert_eq!(detect(&root), Some(Style::Classic));
        assert_eq!(folder_name(&root), "seplugins");
        add(&root, Style::Classic, "seplugins/b.prx", Place::Everywhere).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("seplugins/game.txt")).unwrap(), "ms0:/seplugins/a.prx 1\nms0:/seplugins/b.prx 1\n");
        assert_eq!(std::fs::read_to_string(root.join("seplugins/vsh.txt")).unwrap(), "ms0:/seplugins/b.prx 1\r\n");
        assert!(root.join("seplugins/pops.txt").is_file());
        let found = view(&root, None);
        assert_eq!(found.entries.iter().filter(|e| e.name == "b.prx").count(), 3);
        assert_eq!(found.entries.iter().find(|e| e.list.ends_with("vsh.txt")).unwrap().place, "Home screen");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_stick_without_lists_shows_what_it_can() {
        let root = stick("plugins-none");
        assert_eq!(detect(&root), None);
        let found = view(&root, Some(Style::Classic));
        assert_eq!((found.style, found.unsure), (Some(Style::Classic), true));
        std::fs::create_dir_all(root.join("PSP/SAVEDATA/ARK_01234")).unwrap();
        assert_eq!(detect(&root), Some(Style::Ark));
        add(&root, Style::Ark, "SEPLUGINS/first.prx", Place::Game).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("SEPLUGINS/PLUGINS.TXT")).unwrap(), "game, ms0:/SEPLUGINS/first.prx, on\r\n");
        assert!(!root.join("SEPLUGINS/PLUGINS.TXT.psp-manager-backup").exists(), "there was no list to keep");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn guesses_where_a_plugin_runs() {
        assert_eq!(Place::guess("cxmb.prx"), Place::Home);
        assert_eq!(Place::guess("game_categories_light.prx"), Place::Home);
        assert_eq!(Place::guess("popsloader.prx"), Place::Ps1);
        assert_eq!(Place::guess("cwcheat.prx"), Place::Game);
        assert!(is_list_name("plugins.txt") && is_list_name("GAME.TXT") && !is_list_name("readme.txt"));
    }
}
