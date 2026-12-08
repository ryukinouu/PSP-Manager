//! Copying: the plan shown before anything is copied, and the copy itself with its progress.
//!
//! A file is written beside its destination under another name and moved into place when it is
//! complete, so a copy that fails or is cancelled leaves what was there before.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::classify::{classify, Found, Kind};
use crate::plugins::{self, Place, Style};
use crate::source::{Node, Src};
use crate::stick;

/// FAT32 cannot hold a file of this size or more.
const FAT32_LIMIT: u64 = 4 * 1024 * 1024 * 1024 - 1;
const PART_SUFFIX: &str = ".psp-manager-part";
/// How many destinations are checked for something already there; more is not worth the wait.
const MAX_CHECKED: usize = 5000;

// ---- the plan ---------------------------------------------------------------------------------

/// One row of the plan, as the window shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub id: usize,
    pub name: String,
    /// Where it comes from on this computer.
    pub source: String,
    pub kind: Kind,
    /// What it is, in words.
    pub what: String,
    /// The folder on the PSP it goes into; empty if it is not known where it belongs.
    pub folder: String,
    pub size: u64,
    pub files: usize,
    /// How many files that are already on the PSP it replaces.
    pub replaces: usize,
    pub note: Option<String>,
    /// Why it cannot be copied, if it cannot.
    pub problem: Option<String>,
    /// It can be copied as it is into another folder instead.
    pub movable: bool,
    /// For a plugin: where it probably runs.
    pub place: Option<Place>,
    /// Left out unless the user says otherwise.
    pub skip: bool,
}

/// A row with what it takes to carry it out.
pub struct Planned {
    pub view: PlanItem,
    pub found: Found,
}

fn too_big(fat32: bool, size: u64) -> Option<String> {
    (fat32 && size > FAT32_LIMIT).then(|| "This file is 4 GB or larger, which a memory stick (FAT32) cannot hold.".to_string())
}

/// The plan for what was dropped. With `recognise` off, or for what is not recognised,
/// things are copied as they are into `here` (a folder of the stick), if one is given.
pub fn plan(root: &Path, fat32: bool, paths: &[PathBuf], here: Option<&str>, recognise: bool) -> Result<Vec<Planned>, String> {
    let mut planned = Vec::new();
    for path in paths {
        let node = Node::from_path(path).map_err(|e| format!("{} could not be read: {e}", path.display()))?;
        let found = if recognise {
            classify(&node)
        } else {
            vec![Found {
                kind: Kind::Unknown,
                name: node.name.clone(),
                folder: String::new(),
                target: String::new(),
                ops: Vec::new(),
                plugins: Vec::new(),
                note: None,
                raw: Some(path.clone()),
            }]
        };
        for found in found {
            let id = planned.len();
            let unknown = found.kind == Kind::Unknown;
            // What is not recognised can still be copied as it is, if there is somewhere to put it.
            let as_it_is = unknown && found.raw.is_some();
            let (size, files, largest) = if as_it_is {
                let files = node.files();
                (files.iter().map(|(_, f)| f.size).sum(), files.len(), files.iter().map(|(_, f)| f.size).max().unwrap_or(0))
            } else {
                (found.ops.iter().map(|op| op.size).sum(), found.ops.len(), found.ops.iter().map(|op| op.size).max().unwrap_or(0))
            };
            let folder = if as_it_is { here.unwrap_or("").to_string() } else { found.folder.clone() };
            let replaces = if as_it_is {
                let target = stick::resolve(root, &stick::join(&[&folder, &node.name]));
                usize::from(target.is_ok_and(|path| path.exists()))
            } else {
                found.ops.iter().take(MAX_CHECKED).filter(|op| stick::resolve(root, &op.dest).is_ok_and(|path| path.exists())).count()
            };
            let view = PlanItem {
                id,
                name: found.name.clone(),
                source: found.raw.clone().unwrap_or_else(|| path.clone()).to_string_lossy().into_owned(),
                kind: found.kind,
                what: if !unknown {
                    found.kind.label().to_string()
                } else if recognise {
                    "Not recognised".to_string()
                } else {
                    "Copied as it is".to_string()
                },
                folder,
                size,
                files,
                replaces,
                note: found.note.clone(),
                problem: too_big(fat32, largest),
                movable: found.raw.is_some(),
                place: found.plugins.first().map(|rel| Place::guess(rel.rsplit('/').next().unwrap_or(rel))),
                // Not recognised and nowhere obvious to put it: the user decides.
                skip: unknown && (!as_it_is || (recognise && here.is_none())),
            };
            planned.push(Planned { view, found });
        }
    }
    Ok(planned)
}

/// What the user decided for one row of the plan.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub id: usize,
    pub skip: bool,
    /// Copy it as it is into this folder of the stick, instead of where it was recognised to go.
    pub folder: Option<String>,
    pub place: Option<Place>,
}

/// One file to copy.
pub struct Job {
    pub src: Src,
    pub dest: PathBuf,
    pub size: u64,
}

/// The files of one row, and what is done once they are all there.
pub struct Batch {
    pub name: String,
    pub jobs: Vec<Job>,
    pub after: Option<After>,
}

/// What is done after a row's files are copied: putting its plugins into the plugin list.
pub type After = Box<dyn FnOnce() -> io::Result<()> + Send>;

/// A file or folder of this computer, copied as it is into `dir`.
fn as_it_is(raw: &Path, dir: &Path) -> io::Result<Vec<Job>> {
    let node = Node::from_path(raw)?;
    let base = if node.folder { dir.join(&node.name) } else { dir.to_path_buf() };
    Ok(node
        .files()
        .into_iter()
        .filter_map(|(path, file)| Some(Job { src: file.src.clone()?, dest: base.join(path.replace('/', "\\")), size: file.size }))
        .collect())
}

/// The plan with the user's decisions, as the copies to make. `style` says which plugin list
/// new plugins go into.
pub fn batches(root: &Path, planned: &[Planned], decisions: &[Decision], style: Style) -> Result<Vec<Batch>, String> {
    let mut out = Vec::new();
    for decision in decisions.iter().filter(|d| !d.skip) {
        let item = planned.get(decision.id).ok_or("The plan has changed. Drop the files again.")?;
        if let Some(problem) = &item.view.problem {
            return Err(format!("{}: {problem}", item.view.name));
        }
        // "Copied as it is" has no recognised place: its folder is where it goes.
        let recognised = item.found.kind != Kind::Unknown && decision.folder.is_none();
        let (jobs, after): (Vec<Job>, Option<After>) = if recognised {
            let mut jobs = Vec::new();
            for op in &item.found.ops {
                jobs.push(Job { src: op.src.clone(), dest: stick::resolve(root, &op.dest)?, size: op.size });
            }
            let listed = item.found.plugins.clone();
            let place = decision.place.or(item.view.place).unwrap_or(Place::Game);
            let root = root.to_path_buf();
            let after = (!listed.is_empty())
                .then(|| Box::new(move || listed.iter().try_for_each(|rel| plugins::add(&root, style, rel, place))) as After);
            (jobs, after)
        } else {
            let raw = item.found.raw.as_ref().ok_or_else(|| format!("{} cannot be copied as it is.", item.view.name))?;
            let folder = decision.folder.as_deref().unwrap_or(&item.view.folder);
            let dir = stick::resolve(root, folder)?;
            (as_it_is(raw, &dir).map_err(|e| format!("{} could not be read: {e}", raw.display()))?, None)
        };
        out.push(Batch { name: item.view.name.clone(), jobs, after });
    }
    Ok(out)
}

/// Files and folders of the stick, as copies into a folder of this computer. A name that is
/// taken there gets a number, so nothing on the computer is replaced.
pub fn batches_out(root: &Path, rels: &[String], dest: &Path) -> Result<Vec<Batch>, String> {
    let mut out = Vec::new();
    for rel in rels {
        let path = stick::resolve(root, rel)?;
        let node = Node::from_path(&path).map_err(|e| format!("{rel} could not be read: {e}"))?;
        let name = free_name(dest, &node.name);
        let jobs = node
            .files()
            .into_iter()
            .filter_map(|(inside, file)| {
                let to = if node.folder { dest.join(&name).join(inside.replace('/', "\\")) } else { dest.join(&name) };
                Some(Job { src: file.src.clone()?, dest: to, size: file.size })
            })
            .collect();
        out.push(Batch { name: node.name.clone(), jobs, after: None });
    }
    Ok(out)
}

/// `name`, or `name (2)`, `name (3)`, ... : the first that nothing in `dir` has.
fn free_name(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !dir.join(name).is_dir() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (2..).map(|n| format!("{stem} ({n}){ext}")).find(|candidate| !dir.join(candidate).exists()).unwrap_or_else(|| name.to_string())
}

// ---- the copy ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Running,
    Done,
    Cancelled,
    Failed,
}

/// How far a copy is, for the window.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub state: State,
    /// Bytes copied and bytes in all.
    pub done: u64,
    pub total: u64,
    /// The row being copied, its number (from 1) and how many there are.
    pub item: String,
    pub index: usize,
    pub count: usize,
    pub error: Option<String>,
    /// From the PSP to the computer, not the other way.
    pub out: bool,
}

/// An archive is opened once for all the files taken from it.
#[derive(Default)]
struct Archives(Option<(PathBuf, zip::ZipArchive<File>)>);

impl Archives {
    fn open(&mut self, path: &Path) -> io::Result<&mut zip::ZipArchive<File>> {
        if self.0.as_ref().is_none_or(|(open, _)| open != path) {
            self.0 = Some((path.to_path_buf(), zip::ZipArchive::new(File::open(path)?).map_err(io::Error::other)?));
        }
        Ok(&mut self.0.as_mut().unwrap().1)
    }
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(PART_SUFFIX);
    dest.with_file_name(name)
}

/// Copies until the end; `Ok(false)` if cancelled on the way.
fn pump(from: &mut dyn Read, to: &mut File, cancel: &AtomicBool, moved: &mut dyn FnMut(u64)) -> io::Result<bool> {
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let n = from.read(&mut buffer)?;
        if n == 0 {
            return Ok(true);
        }
        to.write_all(&buffer[..n])?;
        moved(n as u64);
    }
}

/// Copies one file into place; `Ok(false)` if cancelled, with nothing changed.
fn copy(job: &Job, archives: &mut Archives, cancel: &AtomicBool, moved: &mut dyn FnMut(u64)) -> io::Result<bool> {
    if let Some(dir) = job.dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if job.dest.is_dir() {
        return Err(io::Error::other(format!("a folder named {} is in the way", job.dest.file_name().unwrap_or_default().to_string_lossy())));
    }
    let part = part_path(&job.dest);
    let written = (|| {
        let mut to = File::create(&part)?;
        let complete = match &job.src {
            Src::File(path) => pump(&mut File::open(path)?, &mut to, cancel, moved)?,
            Src::Zip { archive, index } => {
                let mut entry = archives.open(archive)?.by_index(*index).map_err(io::Error::other)?;
                pump(&mut entry, &mut to, cancel, moved)?
            }
        };
        if complete {
            // On the stick before the user leaves USB mode.
            to.sync_all()?;
        }
        Ok::<bool, io::Error>(complete)
    })();
    let moved_in = written.and_then(|complete| {
        if !complete {
            return Ok(false);
        }
        if let Ok(meta) = std::fs::metadata(&job.dest) {
            let mut permissions = meta.permissions();
            if permissions.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                std::fs::set_permissions(&job.dest, permissions)?;
            }
            std::fs::remove_file(&job.dest)?;
        }
        std::fs::rename(&part, &job.dest).map(|()| true)
    });
    if !matches!(moved_in, Ok(true)) {
        let _ = std::fs::remove_file(&part);
    }
    moved_in
}

/// Carries the batches out, one after the other, telling `report` how far it is. It stops at
/// the first failure; what was copied until then stays.
pub fn run(batches: Vec<Batch>, out: bool, cancel: &AtomicBool, report: &mut dyn FnMut(Progress)) -> State {
    let total: u64 = batches.iter().flat_map(|batch| &batch.jobs).map(|job| job.size).sum();
    let count = batches.len();
    let mut progress = Progress { state: State::Running, done: 0, total, item: String::new(), index: 0, count, error: None, out };
    let mut archives = Archives::default();
    let mut last = Instant::now() - Duration::from_secs(1);
    for (index, batch) in batches.into_iter().enumerate() {
        progress.item = batch.name.clone();
        progress.index = index + 1;
        report(progress.clone());
        for job in &batch.jobs {
            let result = copy(job, &mut archives, cancel, &mut |n| {
                progress.done += n;
                if last.elapsed() >= Duration::from_millis(80) {
                    last = Instant::now();
                    report(progress.clone());
                }
            });
            match result {
                Ok(true) => {}
                Ok(false) => {
                    progress.state = State::Cancelled;
                    report(progress.clone());
                    return State::Cancelled;
                }
                Err(e) => {
                    progress.state = State::Failed;
                    progress.error = Some(format!("{} could not be copied: {e}", batch.name));
                    report(progress.clone());
                    return State::Failed;
                }
            }
        }
        if let Some(after) = batch.after {
            if let Err(e) = after() {
                progress.state = State::Failed;
                progress.error = Some(format!("{} was copied, but the plugin list could not be changed: {e}", batch.name));
                report(progress.clone());
                return State::Failed;
            }
        }
    }
    progress.state = State::Done;
    progress.done = total;
    report(progress.clone());
    State::Done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{iso, pbp, put, scratch, sfo, stick as make_stick, zip};

    fn decide(planned: &[Planned]) -> Vec<Decision> {
        planned.iter().map(|p| Decision { id: p.view.id, skip: p.view.skip, folder: None, place: None }).collect()
    }

    fn carry_out(root: &Path, planned: &[Planned], decisions: &[Decision]) -> (State, Vec<Progress>) {
        let batches = batches(root, planned, decisions, Style::Ark).unwrap();
        let mut seen = Vec::new();
        let state = run(batches, false, &AtomicBool::new(false), &mut |p| seen.push(p));
        (state, seen)
    }

    #[test]
    fn a_drop_is_planned_and_copied() {
        let from = scratch("transfer-from");
        let root = make_stick("transfer-to");
        let game = iso(Some((&sfo(&[("TITLE", "Lumen Drift")], &[]), None)), false);
        put(&from, "lumen.iso", &game);
        put(&from, "Tool/EBOOT.PBP", &pbp(&sfo(&[("TITLE", "Tool"), ("CATEGORY", "MG")], &[]), None));
        put(&from, "Tool/data/a.bin", b"12345");
        put(&from, "boost.prx", b"plugin");
        put(&from, "notes.docx", b"words");
        put(&root, "ISO/lumen.iso", b"older");
        put(&root, "SEPLUGINS/PLUGINS.TXT", b"game, ms0:/SEPLUGINS/other.prx, on\n");

        let paths: Vec<PathBuf> = ["lumen.iso", "Tool", "boost.prx", "notes.docx"].iter().map(|n| from.join(n)).collect();
        let planned = plan(&root, true, &paths, None, true).unwrap();
        let rows: Vec<(&str, &str, usize, bool)> = planned.iter().map(|p| (p.view.what.as_str(), p.view.folder.as_str(), p.view.replaces, p.view.skip)).collect();
        assert_eq!(
            rows,
            [("PSP game", "ISO", 1, false), ("Homebrew app", "PSP/GAME", 0, false), ("Plugin", "SEPLUGINS", 0, false), ("Not recognised", "", 0, true)]
        );
        assert_eq!((planned[1].view.files, planned[1].view.size > 5), (2, true));
        assert_eq!(planned[2].view.place, Some(Place::Game));

        let (state, seen) = carry_out(&root, &planned, &decide(&planned));
        assert_eq!(state, State::Done);
        let last = seen.last().unwrap();
        assert_eq!((last.state, last.done, last.count), (State::Done, last.total, 3));
        assert_eq!(std::fs::read(root.join("ISO/lumen.iso")).unwrap(), game);
        assert_eq!(std::fs::read(root.join("PSP/GAME/Tool/data/a.bin")).unwrap(), b"12345");
        assert!(root.join("SEPLUGINS/boost.prx").is_file() && !root.join("notes.docx").exists());
        let list = std::fs::read_to_string(root.join("SEPLUGINS/PLUGINS.TXT")).unwrap();
        assert_eq!(list, "game, ms0:/SEPLUGINS/other.prx, on\ngame, ms0:/SEPLUGINS/boost.prx, on\n");
        assert!(!root.join("ISO/lumen.iso.psp-manager-part").exists());
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn with_recognition_off_things_are_copied_as_they_are() {
        let from = scratch("transfer-plain-from");
        let root = make_stick("transfer-plain-to");
        put(&from, "boost.prx", b"plugin");
        put(&from, "Stuff/a/b.txt", b"text");
        let paths = [from.join("boost.prx"), from.join("Stuff")];
        let planned = plan(&root, false, &paths, Some("PSP/COMMON"), false).unwrap();
        let rows: Vec<(&str, &str, bool, bool)> = planned.iter().map(|p| (p.view.what.as_str(), p.view.folder.as_str(), p.view.skip, p.view.movable)).collect();
        assert_eq!(rows, [("Copied as it is", "PSP/COMMON", false, true), ("Copied as it is", "PSP/COMMON", false, true)]);
        assert_eq!(planned[1].view.files, 1);
        assert_eq!(carry_out(&root, &planned, &decide(&planned)).0, State::Done);
        assert!(root.join("PSP/COMMON/boost.prx").is_file() && root.join("PSP/COMMON/Stuff/a/b.txt").is_file());
        assert!(!root.join("SEPLUGINS/PLUGINS.TXT").exists(), "no plugin list is touched");

        // Without a folder open, the stick's top folder is offered.
        let top = plan(&root, false, &paths[..1], None, false).unwrap();
        assert_eq!((top[0].view.folder.as_str(), top[0].view.skip), ("", false));
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_user_can_send_a_thing_elsewhere_or_leave_it_out() {
        let from = scratch("transfer-choice-from");
        let root = make_stick("transfer-choice-to");
        put(&from, "song.mp3", b"la");
        put(&from, "notes.docx", b"words");
        put(&from, "cheat.prx", b"plugin");
        let paths: Vec<PathBuf> = ["song.mp3", "notes.docx", "cheat.prx"].iter().map(|n| from.join(n)).collect();
        // In the Files view: what is not recognised goes into the open folder.
        let planned = plan(&root, true, &paths, Some("PSP/COMMON"), true).unwrap();
        assert_eq!((planned[1].view.folder.as_str(), planned[1].view.skip), ("PSP/COMMON", false));
        let decisions = vec![
            Decision { id: 0, skip: false, folder: Some("PSP/MUSIC".into()), place: None },
            Decision { id: 1, skip: true, folder: None, place: None },
            Decision { id: 2, skip: false, folder: None, place: Some(Place::Home) },
        ];
        assert_eq!(carry_out(&root, &planned, &decisions).0, State::Done);
        assert!(root.join("PSP/MUSIC/song.mp3").is_file() && !root.join("MUSIC/song.mp3").exists());
        assert!(!root.join("PSP/COMMON/notes.docx").exists());
        assert_eq!(std::fs::read_to_string(root.join("SEPLUGINS/PLUGINS.TXT")).unwrap(), "vsh, ms0:/SEPLUGINS/cheat.prx, on\r\n");
        // A folder outside the stick is refused.
        let outside = vec![Decision { id: 0, skip: false, folder: Some("../elsewhere".into()), place: None }];
        assert!(batches(&root, &planned, &outside, Style::Ark).is_err());
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn archives_are_unpacked_onto_the_stick() {
        let from = scratch("transfer-zip-from");
        let root = make_stick("transfer-zip-to");
        let eboot = pbp(&sfo(&[("TITLE", "Zip Tool")], &[]), None);
        zip(&from.join("ZipTool.zip"), &[("ZipTool/EBOOT.PBP", &eboot), ("ZipTool/big.bin", &vec![7u8; 3_000_000])]);
        let planned = plan(&root, true, &[from.join("ZipTool.zip")], None, true).unwrap();
        assert_eq!((planned.len(), planned[0].view.kind, planned[0].view.movable), (1, Kind::Homebrew, false));
        let (state, seen) = carry_out(&root, &planned, &decide(&planned));
        assert_eq!(state, State::Done);
        assert_eq!(std::fs::read(root.join("PSP/GAME/ZipTool/EBOOT.PBP")).unwrap(), eboot);
        assert_eq!(std::fs::metadata(root.join("PSP/GAME/ZipTool/big.bin")).unwrap().len(), 3_000_000);
        assert!(seen.iter().all(|p| p.done <= p.total));
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_cancelled_or_failed_copy_leaves_what_was_there() {
        let from = scratch("transfer-cancel-from");
        let root = make_stick("transfer-cancel-to");
        put(&from, "song.mp3", b"new");
        put(&root, "MUSIC/song.mp3", b"old");
        let planned = plan(&root, true, &[from.join("song.mp3")], None, true).unwrap();
        let cancel = AtomicBool::new(true);
        let state = run(batches(&root, &planned, &decide(&planned), Style::Ark).unwrap(), false, &cancel, &mut |_| {});
        assert_eq!(state, State::Cancelled);
        assert_eq!(std::fs::read(root.join("MUSIC/song.mp3")).unwrap(), b"old");
        assert!(!root.join("MUSIC/song.mp3.psp-manager-part").exists());

        // The source disappears between the plan and the copy.
        let batches = batches(&root, &planned, &decide(&planned), Style::Ark).unwrap();
        std::fs::remove_file(from.join("song.mp3")).unwrap();
        let mut seen = Vec::new();
        assert_eq!(run(batches, false, &AtomicBool::new(false), &mut |p| seen.push(p)), State::Failed);
        assert!(seen.last().unwrap().error.as_deref().unwrap().starts_with("song.mp3 could not be copied"));
        assert_eq!(std::fs::read(root.join("MUSIC/song.mp3")).unwrap(), b"old");
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_too_large_for_the_stick_is_refused_before_copying() {
        assert!(too_big(true, FAT32_LIMIT + 1).is_some());
        assert!(too_big(true, FAT32_LIMIT).is_none());
        assert!(too_big(false, FAT32_LIMIT + 1).is_none());
        let from = scratch("transfer-big-from");
        let root = make_stick("transfer-big-to");
        put(&from, "song.mp3", b"la");
        let mut planned = plan(&root, true, &[from.join("song.mp3")], None, true).unwrap();
        planned[0].view.problem = too_big(true, FAT32_LIMIT + 1);
        assert!(batches(&root, &planned, &decide(&planned), Style::Ark).is_err());
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copies_to_the_computer_never_replace_anything() {
        let root = make_stick("transfer-out-from");
        let to = scratch("transfer-out-to");
        put(&root, "PSP/SAVEDATA/ULUS10041/PARAM.SFO", b"save");
        put(&root, "PSP/SAVEDATA/ULUS10041/DATA.BIN", b"data");
        put(&root, "MUSIC/song.mp3", b"la");
        put(&to, "song.mp3", b"mine");
        put(&to, "ULUS10041/keep.txt", b"mine");
        let rels = ["PSP/SAVEDATA/ULUS10041".to_string(), "MUSIC/song.mp3".to_string()];
        let batches = batches_out(&root, &rels, &to).unwrap();
        assert_eq!(run(batches, true, &AtomicBool::new(false), &mut |_| {}), State::Done);
        assert_eq!(std::fs::read(to.join("song.mp3")).unwrap(), b"mine");
        assert_eq!(std::fs::read(to.join("song (2).mp3")).unwrap(), b"la");
        assert!(to.join("ULUS10041/keep.txt").is_file() && to.join("ULUS10041 (2)/DATA.BIN").is_file());
        assert!(batches_out(&root, &["../x".to_string()], &to).is_err());
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(to).unwrap();
    }
}
