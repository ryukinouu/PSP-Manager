//! Copying: the plan shown before anything is copied, and the copy itself with its progress.
//!
//! A file is written beside its destination under another name and moved into place when it is
//! complete, so a copy that fails or is cancelled leaves what was there before. A game that is
//! patched on the way is written the same way: the game the patch is applied to is only read.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::classify::{classify, Found, Kind};
use crate::disc;
use crate::patch::{self, Patch, Source};
use crate::plugins::{self, Place, Style};
use crate::sevenz;
use crate::source::{split_name, Node, Src};
use crate::stick;
use crate::win;

/// FAT32 cannot hold a file of this size or more.
const FAT32_LIMIT: u64 = 4 * 1024 * 1024 * 1024 - 1;
const PART_SUFFIX: &str = ".psp-manager-part";
/// How many destinations are checked for something already there; more is not worth the wait.
const MAX_CHECKED: usize = 5000;
/// A patch inside an archive is unpacked for the plan if it is no larger than this, so that it
/// can be tried on the games. A larger one is tried when it is applied.
const PLAN_UNPACK: u64 = 64 * 1024 * 1024;

// ---- a place to unpack into -------------------------------------------------------------------

/// A folder on this computer for what has to be unpacked before it can be used: a patch out of
/// an archive, or the game it is for. It is deleted with the last thing that uses it.
pub struct Scratch(PathBuf);

const SCRATCH_PREFIX: &str = "psp-manager-work-";

#[cfg(test)]
thread_local! {
    /// How many of these folders the tests of this thread have made and not yet let go of.
    static LIVE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Scratch {
    pub fn new() -> io::Result<Scratch> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("{SCRATCH_PREFIX}{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir)?;
        #[cfg(test)]
        LIVE.with(|live| live.set(live.get() + 1));
        Ok(Scratch(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Deletes what an earlier run left behind because it was ended in the middle of a copy.
    /// Only folders older than a day: a younger one may be in use.
    pub fn sweep() {
        let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
        for entry in entries.flatten() {
            let old = entry.metadata().and_then(|meta| meta.modified()).is_ok_and(|at| SystemTime::now().duration_since(at).is_ok_and(|age| age > Duration::from_secs(24 * 3600)));
            if old && entry.file_name().to_string_lossy().starts_with(SCRATCH_PREFIX) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        #[cfg(test)]
        LIVE.with(|live| live.set(live.get().saturating_sub(1)));
    }
}

// ---- the plan ---------------------------------------------------------------------------------

/// What is known of whether a patch is for a game, before it is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// It was tried on the game, and what it brings to check it by matches.
    Fits,
    /// It could not be tried yet, because the game or the patch is still inside an archive.
    /// It is tried when it is applied.
    Untried,
    /// It brings nothing to check it by: it is applied to whatever game it is given.
    Unchecked,
}

/// A patch that can be applied to a game of the plan on its way to the PSP.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PatchChoice {
    pub id: usize,
    pub name: String,
    /// How large the patched game is.
    pub size: u64,
    /// The patched game replaces a file that is on the PSP.
    pub replaces: bool,
    pub fit: Fit,
}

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
    /// For a game: the patches dropped with it that can be applied to it, and the one that is
    /// applied unless the user says otherwise.
    pub patches: Vec<PatchChoice>,
    pub patch: Option<usize>,
}

/// A patch file of a plan: where its bytes are.
#[derive(Clone)]
pub struct PatchFile {
    pub id: usize,
    pub name: String,
    pub src: Src,
    /// How large the patch file is.
    pub bytes: u64,
    /// The folder it was unpacked into for the plan, kept for as long as the plan.
    keep: Option<Arc<Scratch>>,
}

/// A row with what it takes to carry it out.
pub struct Planned {
    pub view: PlanItem,
    pub found: Found,
    /// The patches offered for this row (`view.patches`), as files.
    pub patches: Vec<PatchFile>,
}

pub fn too_big(fat32: bool, size: u64) -> Option<String> {
    (fat32 && size > FAT32_LIMIT).then(|| "This file is 4 GB or larger, which a memory stick (FAT32) cannot hold.".to_string())
}

/// What is not sorted into a place of its own: it is copied as it is, or left out.
fn loose(kind: Kind) -> bool {
    matches!(kind, Kind::Unknown | Kind::Patch)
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
                patch: None,
            }]
        };
        for found in found {
            let id = planned.len();
            let unknown = found.kind == Kind::Unknown;
            let is_patch = found.kind == Kind::Patch;
            // What is not recognised can still be copied as it is, if there is somewhere to put it.
            let as_it_is = loose(found.kind) && found.raw.is_some();
            let (size, files, largest) = if as_it_is {
                let files = node.files();
                (files.iter().map(|(_, f)| f.size).sum(), files.len(), files.iter().map(|(_, f)| f.size).max().unwrap_or(0))
            } else if let Some((_, bytes)) = &found.patch {
                (*bytes, 1, *bytes)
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
                // Not recognised and nowhere obvious to put it: the user decides. A patch is
                // not something to copy at all.
                skip: is_patch || (unknown && (!as_it_is || (recognise && here.is_none()))),
                patches: Vec::new(),
                patch: None,
            };
            planned.push(Planned { view, found, patches: Vec::new() });
        }
    }
    offer_patches(root, &mut planned);
    Ok(planned)
}

/// A game a patch can be applied to: one disc image of a kind this app reads.
fn takes_patches(found: &Found) -> bool {
    found.kind == Kind::Game && found.ops.len() == 1 && matches!(split_name(&found.ops[0].dest).1.as_str(), "iso" | "cso" | "zso")
}

/// Where a game's image goes once it is patched: the patched image is a plain ISO, whatever
/// the game was.
fn patched_dest(dest: &str) -> String {
    format!("{}.iso", split_name(dest).0)
}

/// A patch as a file on this computer, if it is one or can be made one quickly: out of an
/// archive it is unpacked into a folder that lives as long as what is returned with it.
fn at_hand(src: &Src, bytes: u64) -> Option<(PathBuf, Option<Arc<Scratch>>)> {
    match src {
        Src::File(path) => return Some((path.clone(), None)),
        _ if bytes > PLAN_UNPACK => return None,
        Src::SevenZ { archive, index } if !sevenz::within_reach(archive, *index) => return None,
        _ => {}
    }
    let scratch = Scratch::new().ok()?;
    let path = scratch.path().join("patch");
    let mut to = File::create(&path).ok()?;
    let never = AtomicBool::new(false);
    let unpacked = match src {
        Src::Zip { archive, index } => Archives::default().open(archive).and_then(|zip| {
            let mut entry = zip.by_index(*index).map_err(io::Error::other)?;
            pump(&mut entry, &mut to, &never, &mut |_| {})
        }),
        Src::SevenZ { archive, index } => sevenz::unpack(archive, &[*index], &never, &mut |_, from| pump(from, &mut to, &never, &mut |_| {})),
        Src::File(_) => Ok(false),
    };
    matches!(unpacked, Ok(true)).then(|| (path, Some(Arc::new(scratch))))
}

/// What came of trying a patch on a game.
enum Tried {
    /// It can be applied, as far as can be told now: how large the patched game is.
    Fits { size: u64, fit: Fit },
    No(patch::Error),
}

/// Tries a patch on a game. Where that cannot be done now (the patch or the game is still
/// inside an archive), it is left to the copy, and the patched game is taken to be about as
/// large as the game.
fn try_on(patch: Option<&Path>, game: &Src, game_size: u64) -> Tried {
    let Some(patch) = patch else { return Tried::Fits { size: game_size, fit: Fit::Untried } };
    let mut patch = match Patch::open(patch) {
        Ok(patch) => patch,
        Err(e) => return Tried::No(e),
    };
    let unchecked = !patch.checked();
    let untried = Tried::Fits { size: patch.size().unwrap_or(game_size), fit: if unchecked { Fit::Unchecked } else { Fit::Untried } };
    let Src::File(game) = game else { return untried };
    let Ok(mut source) = Source::open(game) else { return untried };
    match patch.fit(&mut source) {
        Ok(size) => Tried::Fits { size, fit: if unchecked { Fit::Unchecked } else { Fit::Fits } },
        Err(e) => Tried::No(e),
    }
}

const PATCH_ALONE: &str = "A patch is applied to a game. Drop it together with its game (an ISO or CSO), or use the patch button of a game that is on the PSP (on the Games page).";

/// Pairs the patches that were dropped with the games that were dropped: a patch that can be
/// applied to a game is no row of its own any more, but a choice on that game's row.
fn offer_patches(root: &Path, planned: &mut Vec<Planned>) {
    let rows = |planned: &[Planned], wanted: fn(&Found) -> bool| -> Vec<usize> { (0..planned.len()).filter(|row| wanted(&planned[*row].found)).collect() };
    let patches = rows(planned, |found| found.kind == Kind::Patch && found.patch.is_some());
    let games = rows(planned, takes_patches);
    let mut offered = Vec::new();
    for (id, row) in patches.iter().copied().enumerate() {
        let name = planned[row].view.name.clone();
        let Some((src, bytes)) = planned[row].found.patch.clone() else { continue };
        if games.is_empty() {
            planned[row].view.note = Some(PATCH_ALONE.into());
            continue;
        }
        let hand = at_hand(&src, bytes);
        let file = PatchFile { id, name: name.clone(), src: hand.as_ref().map_or(src, |(path, _)| Src::File(path.clone())), bytes, keep: hand.as_ref().and_then(|(_, keep)| keep.clone()) };
        let mut fits = Vec::new();
        let mut refused = None;
        for game in &games {
            let op = &planned[*game].found.ops[0];
            match try_on(hand.as_ref().map(|(path, _)| path.as_path()), &op.src, op.size) {
                Tried::Fits { size, fit } => {
                    let replaces = stick::resolve(root, &patched_dest(&op.dest)).is_ok_and(|path| path.exists());
                    fits.push((*game, PatchChoice { id, name: name.clone(), size, replaces, fit }));
                }
                Tried::No(e) => refused = refused.or(Some(e)),
            }
        }
        // Where it is known which game the patch is for, it is not offered for the others.
        if fits.iter().any(|(_, choice)| choice.fit == Fit::Fits) {
            fits.retain(|(_, choice)| choice.fit == Fit::Fits);
        }
        if fits.is_empty() {
            planned[row].view.note = Some(match refused {
                Some(patch::Error::Mismatch) if games.len() == 1 => format!("This patch does not fit {}. It is for another version or region of it.", planned[games[0]].view.name),
                Some(patch::Error::Mismatch) => "This patch fits none of the games dropped with it. It is for another version or region.".into(),
                Some(patch::Error::Applied) if games.len() == 1 => format!("{} has this patch already.", planned[games[0]].view.name),
                Some(e) => e.note(),
                None => PATCH_ALONE.into(),
            });
            continue;
        }
        for (game, choice) in fits {
            planned[game].view.patches.push(choice);
            planned[game].patches.push(file.clone());
        }
        offered.push(row);
    }
    for game in &games {
        // Applied unless the user says otherwise: the patch that was found to fit, or the only
        // patch where there is only one game.
        let view = &mut planned[*game].view;
        let only = (games.len() == 1 && view.patches.len() == 1).then(|| view.patches[0].id);
        view.patch = view.patches.iter().find(|choice| choice.fit == Fit::Fits).map(|choice| choice.id).or(only);
    }
    for row in offered.into_iter().rev() {
        planned.remove(row);
    }
    for (id, row) in planned.iter_mut().enumerate() {
        row.view.id = id;
    }
}

/// A patch found in what the user chose for a game that is on the PSP.
pub struct Offer {
    pub file: PatchFile,
    /// How large the patched game is, and whether the patch was found to fit the game.
    pub size: u64,
    pub fit: Fit,
    /// Why it cannot be applied to this game, if it cannot.
    pub problem: Option<String>,
}

/// The patches in `picked` (a patch file, or a folder or archive that holds some), each tried
/// on the game at `game`.
pub fn offers(picked: &Path, game: &Path) -> Result<Vec<Offer>, String> {
    let node = Node::from_path(picked).map_err(|e| format!("{} could not be read: {e}", picked.display()))?;
    let game_size = std::fs::metadata(game).map_err(|e| format!("The game could not be read: {e}"))?.len();
    let found = classify(&node);
    let mut offers = Vec::new();
    for found in &found {
        let Some((src, bytes)) = found.patch.clone().filter(|_| found.kind == Kind::Patch) else { continue };
        let hand = at_hand(&src, bytes);
        let tried = try_on(hand.as_ref().map(|(path, _)| path.as_path()), &Src::File(game.to_path_buf()), game_size);
        let file = PatchFile { id: offers.len(), name: found.name.clone(), src: hand.as_ref().map_or(src, |(path, _)| Src::File(path.clone())), bytes, keep: hand.and_then(|(_, keep)| keep) };
        offers.push(match tried {
            Tried::Fits { size, fit } => Offer { file, size, fit, problem: None },
            Tried::No(e) => Offer { file, size: game_size, fit: Fit::Untried, problem: Some(e.note()) },
        });
    }
    if offers.is_empty() {
        // A patch of a kind this app does not apply was told apart when it was looked at.
        let why = found.iter().find_map(|found| found.note.clone().filter(|note| note.contains("cannot apply")));
        return Err(why.unwrap_or_else(|| format!("There is no patch in {}. This app applies xdelta, BPS and PPF patches.", node.name)));
    }
    Ok(offers)
}

/// The copy that patches the game at `game` (a file on the stick) into `dest`. With `remove`
/// the unpatched game is deleted once the patched one is in place.
pub fn batch_patch(title: &str, game: &Path, dest: &Path, offer: &Offer, remove: bool) -> Batch {
    let patch = PatchJob { src: offer.file.src.clone(), name: offer.file.name.clone(), game_size: 0, patch_size: offer.file.bytes, remove: remove.then(|| game.to_path_buf()), _keep: offer.file.keep.clone() };
    Batch { name: title.to_string(), jobs: vec![Job { src: Src::File(game.to_path_buf()), dest: dest.to_path_buf(), size: offer.size, patch: Some(patch) }], after: None }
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
    /// For a game: the patch to apply on the way (one of the row's `patches`), if any.
    #[serde(default)]
    pub patch: Option<usize>,
}

/// A patch to apply to a file as it is copied.
pub struct PatchJob {
    pub src: Src,
    pub name: String,
    /// How large the game's image and the patch file are, where they are inside an archive:
    /// they are unpacked onto this computer first.
    game_size: u64,
    patch_size: u64,
    /// The unpatched game, to be deleted once the patched one is in place.
    remove: Option<PathBuf>,
    /// The folder the patch was unpacked into for the plan: held so that it is there for as
    /// long as this job, and never looked at.
    _keep: Option<Arc<Scratch>>,
}

/// One file to copy.
pub struct Job {
    pub src: Src,
    pub dest: PathBuf,
    /// How large the file is at its destination.
    pub size: u64,
    pub patch: Option<PatchJob>,
}

impl Job {
    /// How much is unpacked onto this computer before the file can be written.
    fn unpacked_first(&self) -> u64 {
        self.patch.as_ref().map_or(0, |patch| {
            let archived = |src: &Src, size: u64| if matches!(src, Src::File(_)) { 0 } else { size };
            archived(&self.src, patch.game_size) + archived(&patch.src, patch.patch_size)
        })
    }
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
        .filter_map(|(path, file)| Some(Job { src: file.src.clone()?, dest: base.join(path.replace('/', "\\")), size: file.size, patch: None }))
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
        let recognised = !loose(item.found.kind) && decision.folder.is_none();
        let (jobs, after): (Vec<Job>, Option<After>) = if let Some(id) = decision.patch.filter(|_| recognised) {
            // The game goes through the patch on its way.
            let file = item.patches.iter().find(|file| file.id == id).ok_or("The plan has changed. Drop the files again.")?;
            let size = item.view.patches.iter().find(|choice| choice.id == id).map_or(item.view.size, |choice| choice.size);
            let op = &item.found.ops[0];
            let patch = PatchJob { src: file.src.clone(), name: file.name.clone(), game_size: op.size, patch_size: file.bytes, remove: None, _keep: file.keep.clone() };
            (vec![Job { src: op.src.clone(), dest: stick::resolve(root, &patched_dest(&op.dest))?, size, patch: Some(patch) }], None)
        } else if recognised {
            let mut jobs = Vec::new();
            for op in &item.found.ops {
                jobs.push(Job { src: op.src.clone(), dest: stick::resolve(root, &op.dest)?, size: op.size, patch: None });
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
                Some(Job { src: file.src.clone()?, dest: to, size: file.size, patch: None })
            })
            .collect();
        out.push(Batch { name: node.name.clone(), jobs, after: None });
    }
    Ok(out)
}

/// `name`, or `name (2)`, `name (3)`, ... : the first that nothing in `dir` has.
pub fn free_name(dir: &Path, name: &str) -> String {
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
    /// The row is a game that is being patched.
    pub patch: bool,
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

/// Lets a file be written or deleted that is marked as not to be changed.
fn unprotect(path: &Path) -> io::Result<()> {
    let mut permissions = std::fs::metadata(path)?.permissions();
    if permissions.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(path, permissions)?;
    }
    Ok(())
}

/// Writes a file into place: `write` fills it under another name beside `dest`, `check` looks
/// at the result, and only then does it take the place of what was there. `Ok(false)` if
/// `write` says it was cancelled; then, and after a failure, nothing has changed.
fn put(dest: &Path, write: &mut dyn FnMut(&mut File) -> io::Result<bool>, check: &dyn Fn(&Path) -> io::Result<()>) -> io::Result<bool> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if dest.is_dir() {
        return Err(io::Error::other(format!("a folder named {} is in the way", dest.file_name().unwrap_or_default().to_string_lossy())));
    }
    let part = part_path(dest);
    let placed = (|| {
        let mut to = File::create(&part)?;
        if !write(&mut to)? {
            return Ok(false);
        }
        // On the stick before the user leaves USB mode.
        to.sync_all()?;
        drop(to);
        check(&part)?;
        // The move replaces what is there in one step. It is refused for a file marked as not
        // to be changed: then the mark is taken off first.
        if std::fs::rename(&part, dest).is_err() {
            unprotect(dest)?;
            std::fs::rename(&part, dest)?;
        }
        Ok(true)
    })();
    if !matches!(placed, Ok(true)) {
        let _ = std::fs::remove_file(&part);
    }
    placed
}

fn unchecked(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Tells the window how far the copy is, but not more often than it can show.
struct Meter<'a> {
    progress: Progress,
    last: Instant,
    report: &'a mut dyn FnMut(Progress),
}

impl Meter<'_> {
    fn moved(&mut self, bytes: u64) {
        // How large a patched game becomes is not always known beforehand.
        self.progress.done = (self.progress.done + bytes).min(self.progress.total);
        if self.last.elapsed() >= Duration::from_millis(80) {
            self.tell();
        }
    }

    fn tell(&mut self) {
        self.last = Instant::now();
        (self.report)(self.progress.clone());
    }
}

/// What one pass over a 7z archive does with a file in it.
enum Take {
    /// It is a row's file: written into place, and that job is done.
    Place { batch: usize, job: usize },
    /// It is needed whole on this computer before it can be used: unpacked to this path.
    Stage(PathBuf),
}

/// The copy as it goes: what is done, and what was unpacked onto this computer for it.
struct Work<'a> {
    batches: &'a [Batch],
    /// Which jobs are done. A pass over a 7z archive does those of later rows too.
    done: Vec<Vec<bool>>,
    archives: Archives,
    /// Games and patches from inside archives, unpacked because they are read here and there:
    /// what they are and where they were put.
    scratch: Option<Scratch>,
    staged: Vec<(Src, PathBuf)>,
    /// How many files were unpacked there so far: each gets a name of its own.
    unpacked: usize,
    cancel: &'a AtomicBool,
}

impl<'a> Work<'a> {
    /// A new file in the folder for what is unpacked first, after seeing that `size` fits there.
    fn stage(&mut self, size: u64) -> io::Result<PathBuf> {
        if self.scratch.is_none() {
            self.scratch = Some(Scratch::new()?);
        }
        let dir = self.scratch.as_ref().map(|scratch| scratch.path().to_path_buf()).unwrap_or_default();
        if let Some((_, free)) = win::space(&dir) {
            if size > free {
                return Err(io::Error::other(format!(
                    "it has to be unpacked on this computer first, and there is not enough room for that: {} more is needed on the drive of {}",
                    crate::core::size_text(size - free),
                    dir.display()
                )));
            }
        }
        self.unpacked += 1;
        Ok(dir.join(format!("{}", self.unpacked)))
    }

    /// Everything that is still wanted from one 7z archive, taken in one pass: the files of
    /// this row and of later rows, and what a patch needs whole. `Ok(false)` if cancelled.
    fn pass(&mut self, archive: &Path, from: usize, meter: &mut Meter) -> io::Result<bool> {
        let (batches, cancel) = (self.batches, self.cancel);
        let mut takes: HashMap<usize, Take> = HashMap::new();
        let mut room = 0;
        let inside = |src: &Src| match src {
            Src::SevenZ { archive: other, index } if other == archive => Some(*index),
            _ => None,
        };
        for b in from..batches.len() {
            for (j, job) in batches[b].jobs.iter().enumerate() {
                if self.done[b][j] {
                    continue;
                }
                let Some(patch) = &job.patch else {
                    if let Some(index) = inside(&job.src) {
                        takes.entry(index).or_insert(Take::Place { batch: b, job: j });
                    }
                    continue;
                };
                for (src, size) in [(&job.src, patch.game_size), (&patch.src, patch.patch_size)] {
                    let Some(index) = inside(src) else { continue };
                    if !takes.contains_key(&index) && !self.staged.iter().any(|(staged, _)| staged == src) {
                        room += size;
                        takes.insert(index, Take::Stage(self.stage(room)?));
                    }
                }
            }
        }
        let wanted: Vec<usize> = takes.keys().copied().collect();
        let (done, staged) = (&mut self.done, &mut self.staged);
        let shown = (meter.progress.item.clone(), meter.progress.index);
        let complete = sevenz::unpack(archive, &wanted, cancel, &mut |index, bytes| match &takes[&index] {
            Take::Place { batch, job } => {
                // The row this file belongs to, which may be a later one than the row the
                // pass was started for.
                if meter.progress.index != batch + 1 {
                    meter.progress.item = batches[*batch].name.clone();
                    meter.progress.index = batch + 1;
                    meter.tell();
                }
                let placed = put(&batches[*batch].jobs[*job].dest, &mut |to| pump(bytes, to, cancel, &mut |n| meter.moved(n)), &unchecked)?;
                done[*batch][*job] = placed;
                Ok(placed)
            }
            Take::Stage(path) => {
                let mut to = File::create(path)?;
                let whole = pump(bytes, &mut to, cancel, &mut |n| meter.moved(n))?;
                if whole {
                    staged.push((Src::SevenZ { archive: archive.to_path_buf(), index }, path.clone()));
                }
                Ok(whole)
            }
        });
        (meter.progress.item, meter.progress.index) = shown;
        complete
    }

    /// A game or a patch as a whole file on this computer: itself, or unpacked from its
    /// archive. `None` if cancelled on the way.
    fn whole(&mut self, src: &Src, size: u64, from: usize, meter: &mut Meter) -> io::Result<Option<PathBuf>> {
        if let Src::File(path) = src {
            return Ok(Some(path.clone()));
        }
        let staged = |work: &Self| work.staged.iter().find(|(staged, _)| staged == src).map(|(_, path)| path.clone());
        if staged(self).is_none() {
            match src {
                Src::Zip { archive, index } => {
                    let path = self.stage(size)?;
                    let mut to = File::create(&path)?;
                    let mut entry = self.archives.open(archive)?.by_index(*index).map_err(io::Error::other)?;
                    if !pump(&mut entry, &mut to, self.cancel, &mut |n| meter.moved(n))? {
                        return Ok(None);
                    }
                    self.staged.push((src.clone(), path));
                }
                Src::SevenZ { archive, .. } => {
                    if !self.pass(archive, from, meter)? {
                        return Ok(None);
                    }
                }
                Src::File(_) => {}
            }
        }
        staged(self).map(Some).ok_or_else(|| io::Error::other("the archive has changed"))
    }

    /// Carries out one job; `Ok(false)` if cancelled, with nothing changed.
    fn job(&mut self, b: usize, j: usize, meter: &mut Meter) -> io::Result<bool> {
        let batches: &'a [Batch] = self.batches;
        let job = &batches[b].jobs[j];
        let Some(patch) = &job.patch else {
            if let Src::SevenZ { archive, .. } = &job.src {
                // One pass takes this file and all others wanted from the archive.
                let complete = self.pass(archive, b, meter)?;
                return if complete && !self.done[b][j] { Err(io::Error::other("the archive has changed")) } else { Ok(complete) };
            }
            let (archives, cancel) = (&mut self.archives, self.cancel);
            return put(
                &job.dest,
                &mut |to| match &job.src {
                    Src::File(path) => pump(&mut File::open(path)?, to, cancel, &mut |n| meter.moved(n)),
                    Src::Zip { archive, index } => {
                        let mut entry = archives.open(archive)?.by_index(*index).map_err(io::Error::other)?;
                        pump(&mut entry, to, cancel, &mut |n| meter.moved(n))
                    }
                    Src::SevenZ { .. } => Ok(false),
                },
                &unchecked,
            );
        };
        let Some(game) = self.whole(&job.src, patch.game_size, b, meter)? else { return Ok(false) };
        let Some(patch_file) = self.whole(&patch.src, patch.patch_size, b, meter)? else { return Ok(false) };
        let patched = apply(job, patch, &game, &patch_file, self.cancel, meter);
        // What was unpacked for this game is not needed any longer.
        self.staged.retain(|(staged, path)| {
            let used = *staged == job.src || *staged == patch.src;
            if used {
                let _ = std::fs::remove_file(path);
            }
            !used
        });
        patched
    }
}

/// Applies a patch to a game and writes the patched image into place. Both are whole files on
/// this computer or on the stick by now.
fn apply(job: &Job, patch: &PatchJob, game: &Path, patch_file: &Path, cancel: &AtomicBool, meter: &mut Meter) -> io::Result<bool> {
    let mut source = Source::open(game)?;
    let was_game = disc::inspect_file(game).is_some_and(|info| info.game);
    let mut opened = Patch::open(patch_file)?;
    let size = opened.fit(&mut source)?;
    let mut image = Some(opened.apply(source));
    let mut write = |to: &mut File| {
        let Some(patched) = image.as_mut() else { return Ok(false) };
        // What is written can be read back while it is written: a patch may copy from it.
        match File::open(part_path(&job.dest)) {
            Ok(back) => patched.read_back(back),
            Err(e) => {
                image = None;
                return Err(e);
            }
        }
        let whole = pump(patched, to, cancel, &mut |n| meter.moved(n));
        // The game is let go of before the patched image takes its place: it may be the same file.
        image = None;
        whole
    };
    let placed = put(&job.dest, &mut write, &|part: &Path| {
        // The patch's own checks have passed by now. One more, for a patch that brings none:
        // what was a PSP game has to be one still.
        let whole = std::fs::metadata(part)?.len() == size;
        if !whole || (was_game && !disc::inspect_file(part).is_some_and(|info| info.game)) {
            return Err(io::Error::other("what the patch made is not a PSP game any more, so the patch is damaged or for another game"));
        }
        Ok(())
    })?;
    // The patched game may have taken the game's own place: names on a memory stick are the
    // same whether written large or small.
    let same = |old: &Path| old.to_string_lossy().eq_ignore_ascii_case(&job.dest.to_string_lossy());
    if let Some(old) = patch.remove.as_ref().filter(|old| placed && !same(old)) {
        unprotect(old).and_then(|()| std::fs::remove_file(old)).map_err(|e| io::Error::other(format!("the patched game is on the PSP, but the unpatched one could not be deleted: {e}")))?;
    }
    Ok(placed)
}

/// Carries the batches out, one after the other, telling `report` how far it is. It stops at
/// the first failure; what was copied until then stays.
pub fn run(mut batches: Vec<Batch>, out: bool, cancel: &AtomicBool, report: &mut dyn FnMut(Progress)) -> State {
    let total: u64 = batches.iter().flat_map(|batch| &batch.jobs).map(|job| job.size + job.unpacked_first()).sum();
    let count = batches.len();
    let mut afters: Vec<Option<After>> = batches.iter_mut().map(|batch| batch.after.take()).collect();
    let progress = Progress { state: State::Running, done: 0, total, item: String::new(), index: 0, count, error: None, out, patch: false };
    let mut meter = Meter { progress, last: Instant::now(), report };
    let done = batches.iter().map(|batch| vec![false; batch.jobs.len()]).collect();
    let mut work = Work { batches: &batches, done, archives: Archives::default(), scratch: None, staged: Vec::new(), unpacked: 0, cancel };
    let end = |meter: &mut Meter, state: State, error: Option<String>| {
        meter.progress.state = state;
        meter.progress.error = error;
        meter.tell();
        state
    };
    for (index, batch) in batches.iter().enumerate() {
        let patching = batch.jobs.iter().any(|job| job.patch.is_some());
        meter.progress.item = batch.name.clone();
        meter.progress.index = index + 1;
        meter.progress.patch = patching;
        meter.tell();
        for job in 0..batch.jobs.len() {
            if work.done[index][job] {
                continue;
            }
            match work.job(index, job, &mut meter) {
                Ok(true) => work.done[index][job] = true,
                Ok(false) => return end(&mut meter, State::Cancelled, None),
                Err(e) => return end(&mut meter, State::Failed, Some(format!("{} could not be {}: {e}", batch.name, if patching { "patched" } else { "copied" }))),
            }
        }
        if let Some(after) = afters[index].take() {
            if let Err(e) = after() {
                return end(&mut meter, State::Failed, Some(format!("{} was copied, but the plugin list could not be changed: {e}", batch.name)));
            }
        }
    }
    meter.progress.done = total;
    end(&mut meter, State::Done, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{self, fixture};
    use crate::patch::ppf::make::{ppf1, ppf3};
    use crate::patch::vcdiff::simple;
    use crate::testkit::{cso, iso, pbp, put as write, scratch, sevenz as pack, sfo, stick as make_stick, zip};

    fn decide(planned: &[Planned]) -> Vec<Decision> {
        planned.iter().map(|p| Decision { id: p.view.id, skip: p.view.skip, folder: None, place: None, patch: p.view.patch }).collect()
    }

    fn carry_out(root: &Path, planned: &[Planned], decisions: &[Decision]) -> (State, Vec<Progress>) {
        let batches = batches(root, planned, decisions, Style::Ark).unwrap();
        let mut seen = Vec::new();
        let state = run(batches, false, &AtomicBool::new(false), &mut |p| seen.push(p));
        (state, seen)
    }

    /// The folders for unpacking that this test has made and not yet let go of.
    fn scratch_folders() -> usize {
        LIVE.with(|live| live.get())
    }

    #[test]
    fn a_drop_is_planned_and_copied() {
        let from = scratch("transfer-from");
        let root = make_stick("transfer-to");
        let game = iso(Some((&sfo(&[("TITLE", "Lumen Drift")], &[]), None)), false);
        write(&from, "lumen.iso", &game);
        write(&from, "Tool/EBOOT.PBP", &pbp(&sfo(&[("TITLE", "Tool"), ("CATEGORY", "MG")], &[]), None));
        write(&from, "Tool/data/a.bin", b"12345");
        write(&from, "boost.prx", b"plugin");
        write(&from, "notes.docx", b"words");
        write(&root, "ISO/lumen.iso", b"older");
        write(&root, "SEPLUGINS/PLUGINS.TXT", b"game, ms0:/SEPLUGINS/other.prx, on\n");

        let paths: Vec<PathBuf> = ["lumen.iso", "Tool", "boost.prx", "notes.docx"].iter().map(|n| from.join(n)).collect();
        let planned = plan(&root, true, &paths, None, true).unwrap();
        let rows: Vec<(&str, &str, usize, bool)> = planned.iter().map(|p| (p.view.what.as_str(), p.view.folder.as_str(), p.view.replaces, p.view.skip)).collect();
        assert_eq!(
            rows,
            [("PSP game", "ISO", 1, false), ("Homebrew app", "PSP/GAME", 0, false), ("Plugin", "SEPLUGINS", 0, false), ("Not recognised", "", 0, true)]
        );
        assert_eq!((planned[1].view.files, planned[1].view.size > 5), (2, true));
        assert_eq!(planned[2].view.place, Some(Place::Game));
        assert!(planned.iter().all(|p| p.view.patches.is_empty() && p.view.patch.is_none()));

        let (state, seen) = carry_out(&root, &planned, &decide(&planned));
        assert_eq!(state, State::Done);
        let last = seen.last().unwrap();
        assert_eq!((last.state, last.done, last.count), (State::Done, last.total, 3));
        assert_eq!(seen.iter().map(|p| p.index).max(), Some(3), "rows are counted from 1");
        assert!(seen.iter().all(|p| !p.patch));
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
        write(&from, "boost.prx", b"plugin");
        write(&from, "Stuff/a/b.txt", b"text");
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
        write(&from, "song.mp3", b"la");
        write(&from, "notes.docx", b"words");
        write(&from, "cheat.prx", b"plugin");
        let paths: Vec<PathBuf> = ["song.mp3", "notes.docx", "cheat.prx"].iter().map(|n| from.join(n)).collect();
        // In the Files view: what is not recognised goes into the open folder.
        let planned = plan(&root, true, &paths, Some("PSP/COMMON"), true).unwrap();
        assert_eq!((planned[1].view.folder.as_str(), planned[1].view.skip), ("PSP/COMMON", false));
        let decisions = vec![
            Decision { id: 0, skip: false, folder: Some("PSP/MUSIC".into()), place: None, patch: None },
            Decision { id: 1, skip: true, folder: None, place: None, patch: None },
            Decision { id: 2, skip: false, folder: None, place: Some(Place::Home), patch: None },
        ];
        assert_eq!(carry_out(&root, &planned, &decisions).0, State::Done);
        assert!(root.join("PSP/MUSIC/song.mp3").is_file() && !root.join("MUSIC/song.mp3").exists());
        assert!(!root.join("PSP/COMMON/notes.docx").exists());
        assert_eq!(std::fs::read_to_string(root.join("SEPLUGINS/PLUGINS.TXT")).unwrap(), "vsh, ms0:/SEPLUGINS/cheat.prx, on\r\n");
        // A folder outside the stick is refused.
        let outside = vec![Decision { id: 0, skip: false, folder: Some("../elsewhere".into()), place: None, patch: None }];
        assert!(batches(&root, &planned, &outside, Style::Ark).is_err());
        // A decision as an older window sends it, without a word about patches.
        let old: Decision = serde_json::from_str(r#"{"id":0,"skip":false,"folder":null,"place":null}"#).unwrap();
        assert_eq!(old.patch, None);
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
    fn a_7z_archive_is_unpacked_like_a_zip() {
        let from = scratch("transfer-7z-from");
        let root = make_stick("transfer-7z-to");
        // As 7-Zip made them: the game with a readme and a cover, solid and not.
        for (n, name) in ["solid-lzma2.7z", "each-lzma.7z", "ppmd.7z", "bcj2.7z"].into_iter().enumerate() {
            let archive = from.join(format!("Lumen Drift {n}.7z"));
            std::fs::copy(fixture(&format!("7z/{name}")), &archive).unwrap();
            let planned = plan(&root, true, &[archive], None, true).unwrap();
            let rows: Vec<(Kind, &str, &str, bool)> = planned.iter().map(|p| (p.view.kind, p.view.name.as_str(), p.view.folder.as_str(), p.view.skip)).collect();
            assert_eq!(rows, [(Kind::Game, "Lumen Drift", "ISO", false)], "{name}");
            assert_eq!(planned[0].view.note.as_deref(), Some(format!("Unpacked from Lumen Drift {n}.7z; 2 other files in it are not copied").as_str()));
            assert_eq!((planned[0].view.size, planned[0].view.replaces), (fixtures::game().len() as u64, usize::from(n > 0)));
            let (state, seen) = carry_out(&root, &planned, &decide(&planned));
            assert_eq!(state, State::Done, "{name}: {:?}", seen.last().unwrap().error);
            assert!(seen.iter().all(|p| p.done <= p.total) && seen.last().unwrap().done == fixtures::game().len() as u64);
            assert!(std::fs::read(root.join("ISO/Lumen Drift (USA).iso")).unwrap() == fixtures::game(), "{name}");
        }
        assert_eq!(std::fs::read_dir(root.join("ISO")).unwrap().count(), 1, "only the game is there: no cover, no part file");

        // Several things in one solid archive, in an order of its own: each row gets its
        // files, the plugin is listed, and what is not wanted stays packed.
        let eboot = pbp(&sfo(&[("TITLE", "Seven Tool"), ("CATEGORY", "MG")], &[]), None);
        let game = iso(Some((&sfo(&[("TITLE", "Amber Quest")], &[]), None)), false);
        let big = fixtures::noise(3, 2_000_000);
        let files: [(&str, &[u8]); 8] = [
            ("pack/PSP/GAME/SevenTool/EBOOT.PBP", &eboot),
            ("pack/ISO/amber.iso", &game),
            ("pack/PSP/GAME/SevenTool/data/big.bin", &big),
            ("pack/seplugins/night.prx", b"plugin"),
            ("pack/PSP/GAME/SevenTool/data/empty.cfg", b""),
            ("pack/PSP/GAME/SevenTool/saves/", b""),
            ("pack/manual.pdf", b"not for a PSP"),
            ("pack/MUSIC/song.mp3", b"la"),
        ];
        pack(&from.join("pack.7z"), &files, true);
        let planned = plan(&root, true, &[from.join("pack.7z")], None, true).unwrap();
        let kinds: Vec<Kind> = planned.iter().map(|p| p.view.kind).collect();
        assert_eq!(kinds.iter().filter(|kind| **kind != Kind::Unknown).count(), 4, "{kinds:?}");
        let (state, seen) = carry_out(&root, &planned, &decide(&planned));
        assert_eq!(state, State::Done, "{:?}", seen.last().unwrap().error);
        assert_eq!(std::fs::read(root.join("PSP/GAME/SevenTool/EBOOT.PBP")).unwrap(), eboot);
        assert!(std::fs::read(root.join("PSP/GAME/SevenTool/data/big.bin")).unwrap() == big);
        assert_eq!(std::fs::read(root.join("PSP/GAME/SevenTool/data/empty.cfg")).unwrap(), b"");
        assert_eq!(std::fs::read(root.join("ISO/amber.iso")).unwrap(), game);
        assert_eq!(std::fs::read(root.join("MUSIC/song.mp3")).unwrap(), b"la");
        assert!(std::fs::read_to_string(root.join("SEPLUGINS/PLUGINS.TXT")).unwrap().contains("night.prx"));
        assert!(!root.join("manual.pdf").exists());
        // Every row was named while its files were written, and the count never ran back.
        let named: Vec<&str> = seen.iter().map(|p| p.item.as_str()).collect();
        for row in &planned {
            assert!(row.view.skip || named.contains(&row.view.name.as_str()), "{} in {named:?}", row.view.name);
        }
        assert!(seen.windows(2).all(|pair| pair[0].done <= pair[1].done) && seen.iter().all(|p| p.done <= p.total));

        // Cancelled in the middle of the archive: what was complete stays, nothing is half there.
        let other = make_stick("transfer-7z-cancel");
        let planned = plan(&other, true, &[from.join("pack.7z")], None, true).unwrap();
        let cancel = AtomicBool::new(false);
        let mut reports = 0;
        let state = run(batches(&other, &planned, &decide(&planned), Style::Ark).unwrap(), false, &cancel, &mut |_| {
            reports += 1;
            cancel.store(reports >= 2, Ordering::Relaxed);
        });
        assert_eq!(state, State::Cancelled);
        let left: Vec<PathBuf> = Node::from_path(&other).unwrap().files().into_iter().map(|(path, _)| PathBuf::from(path)).collect();
        assert!(left.iter().all(|path| !path.to_string_lossy().ends_with(PART_SUFFIX)), "{left:?}");
        assert!(!other.join("SEPLUGINS/PLUGINS.TXT").exists());

        // An archive that turns out damaged while it is unpacked: said so, and nothing half there.
        let mut broken = std::fs::read(fixture("7z/solid-lzma2.7z")).unwrap();
        broken[40] ^= 0x55;
        write(&from, "broken.7z", &broken);
        let planned = plan(&other, true, &[from.join("broken.7z")], None, true).unwrap();
        let (state, seen) = carry_out(&other, &planned, &decide(&planned));
        assert_eq!(state, State::Failed);
        assert_eq!(seen.last().unwrap().error.as_deref(), Some("Lumen Drift (USA) could not be copied: the archive is damaged"));
        assert!(!other.join("ISO/Lumen Drift (USA).iso").exists() && !other.join("ISO/Lumen Drift (USA).iso.psp-manager-part").exists());
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn a_cancelled_or_failed_copy_leaves_what_was_there() {
        let from = scratch("transfer-cancel-from");
        let root = make_stick("transfer-cancel-to");
        write(&from, "song.mp3", b"new");
        write(&root, "MUSIC/song.mp3", b"old");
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
    fn a_file_marked_as_not_to_be_changed_is_replaced_all_the_same() {
        let from = scratch("transfer-readonly-from");
        let root = make_stick("transfer-readonly-to");
        write(&from, "song.mp3", b"new");
        let old = write(&root, "MUSIC/song.mp3", b"old");
        let mut permissions = std::fs::metadata(&old).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&old, permissions).unwrap();
        let planned = plan(&root, true, &[from.join("song.mp3")], None, true).unwrap();
        assert_eq!(carry_out(&root, &planned, &decide(&planned)).0, State::Done);
        assert_eq!(std::fs::read(&old).unwrap(), b"new");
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
        write(&from, "song.mp3", b"la");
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
        write(&root, "PSP/SAVEDATA/ULUS10041/PARAM.SFO", b"save");
        write(&root, "PSP/SAVEDATA/ULUS10041/DATA.BIN", b"data");
        write(&root, "MUSIC/song.mp3", b"la");
        write(&to, "song.mp3", b"mine");
        write(&to, "ULUS10041/keep.txt", b"mine");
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

    // ---- patches ------------------------------------------------------------------------------

    /// The row of the one game of a plan, after checking it is the only row but for `others`.
    fn game_row(planned: &[Planned], others: usize) -> &Planned {
        assert_eq!(planned.len(), 1 + others, "{:?}", planned.iter().map(|p| (&p.view.name, &p.view.note)).collect::<Vec<_>>());
        planned.iter().find(|p| p.view.kind == Kind::Game).expect("a game")
    }

    #[test]
    fn a_patch_dropped_with_its_game_is_applied_on_the_way() {
        let from = scratch("transfer-patch-from");
        let root = make_stick("transfer-patch-to");
        let game = write(&from, "Rumen Dorifuto (Japan).iso", &fixtures::before());
        let english = from.join("English v1.0.xdelta");
        std::fs::copy(fixture("patch/lzma.xdelta"), &english).unwrap();
        write(&root, "ISO/Rumen Dorifuto (Japan).iso", b"an older copy");

        // The patch is no row of its own: it is a choice on the game's row, and chosen.
        let planned = plan(&root, true, &[english.clone(), game.clone()], None, true).unwrap();
        let row = game_row(&planned, 0);
        let offered = PatchChoice { id: 0, name: "English v1.0.xdelta".into(), size: fixtures::after().len() as u64, replaces: true, fit: Fit::Fits };
        assert_eq!((row.view.name.as_str(), &row.view.patches, row.view.patch), ("Rumen Dorifuto", &vec![offered], Some(0)));
        assert_eq!((row.view.id, row.view.size), (0, fixtures::before().len() as u64));

        let (state, seen) = carry_out(&root, &planned, &decide(&planned));
        assert_eq!(state, State::Done, "{:?}", seen.last().unwrap().error);
        assert!(std::fs::read(root.join("ISO/Rumen Dorifuto (Japan).iso")).unwrap() == fixtures::after());
        assert!(seen.iter().all(|p| p.patch && p.done <= p.total && p.total == fixtures::after().len() as u64));
        assert_eq!(disc::inspect_file(&root.join("ISO/Rumen Dorifuto (Japan).iso")).unwrap().sfo.unwrap().title().as_deref(), Some("Lumen Drift"));
        // The game on the computer is as it was, and no patch file went to the PSP.
        assert!(std::fs::read(&game).unwrap() == fixtures::before());
        assert_eq!(std::fs::read_dir(root.join("ISO")).unwrap().count(), 1);

        // The user can still copy the game as it is.
        let planned = plan(&root, true, &[game.clone(), english.clone()], None, true).unwrap();
        let unpatched = vec![Decision { id: 0, skip: false, folder: None, place: None, patch: None }];
        assert_eq!(carry_out(&root, &planned, &unpatched).0, State::Done);
        assert!(std::fs::read(root.join("ISO/Rumen Dorifuto (Japan).iso")).unwrap() == fixtures::before());

        // A packed game comes out as a plain image, beside whatever is there under that name.
        let packed = write(&from, "Rumen Dorifuto (Japan).cso", &cso(&fixtures::before()));
        let ppf = from.join("english.ppf");
        std::fs::copy(fixture("patch/undo.ppf"), &ppf).unwrap();
        let planned = plan(&root, true, &[packed, ppf], None, true).unwrap();
        let row = game_row(&planned, 0);
        assert_eq!((row.view.patches[0].size, row.view.patches[0].replaces, row.view.patches[0].fit), (fixtures::before().len() as u64, true, Fit::Fits));
        assert_eq!(row.view.replaces, 0, "the .cso itself is not on the PSP");
        assert_eq!(carry_out(&root, &planned, &decide(&planned)).0, State::Done);
        assert!(std::fs::read(root.join("ISO/Rumen Dorifuto (Japan).iso")).unwrap() == fixtures::after_in_place());
        assert!(!root.join("ISO/Rumen Dorifuto (Japan).cso").exists());
        assert!(std::fs::read(from.join("Rumen Dorifuto (Japan).cso")).unwrap() == cso(&fixtures::before()), "the game on the computer is as it was");
        assert_eq!(scratch_folders(), 0);
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_patch_that_does_not_fit_is_not_offered() {
        let from = scratch("transfer-misfit-from");
        let root = make_stick("transfer-misfit-to");
        // Another version of the game than the patches were made from.
        let mut other = fixtures::before();
        other[300_000] ^= 1;
        other[0x9320 + 20] ^= 1;
        let game = write(&from, "Rumen Dorifuto (Asia).iso", &other);
        let english = from.join("English v1.0.xdelta");
        std::fs::copy(fixture("patch/djw.xdelta"), &english).unwrap();
        let ppf = from.join("english.ppf");
        std::fs::copy(fixture("patch/plain.ppf"), &ppf).unwrap();
        let cut = write(&from, "cut.xdelta", &std::fs::read(&english).unwrap()[..3000]);
        let ips = write(&from, "old.ips", b"PATCH\0\0\0\0\x01\0EOF");
        write(&from, "notes.delta", b"not a patch at all");

        let planned = plan(&root, true, &[game.clone(), english.clone(), ppf, cut, ips, from.join("notes.delta")], None, true).unwrap();
        let row = game_row(&planned, 5);
        assert!(row.view.patches.is_empty() && row.view.patch.is_none());
        let notes: Vec<(&str, Kind, bool, &str)> = planned.iter().skip(1).map(|p| (p.view.name.as_str(), p.view.kind, p.view.skip, p.view.note.as_deref().unwrap_or(""))).collect();
        let misfit = "This patch does not fit Rumen Dorifuto. It is for another version or region of it.";
        assert_eq!(
            notes,
            [
                ("English v1.0.xdelta", Kind::Patch, true, misfit),
                ("english.ppf", Kind::Patch, true, misfit),
                ("cut.xdelta", Kind::Patch, true, "This patch file is damaged or not complete."),
                ("old.ips", Kind::Unknown, true, "This is an IPS patch (a kind made for cartridge games), which this app cannot apply. It applies xdelta, BPS and PPF patches."),
                ("notes.delta", Kind::Unknown, true, ""),
            ]
        );
        assert!(planned.iter().map(|p| p.view.id).eq(0..6));
        // Nothing is patched; a patch can be copied as a file if the user wants that.
        let mut decisions = decide(&planned);
        decisions[1] = Decision { id: 1, skip: false, folder: Some("PSP/COMMON".into()), place: None, patch: None };
        assert_eq!(carry_out(&root, &planned, &decisions).0, State::Done);
        assert!(std::fs::read(root.join("ISO/Rumen Dorifuto (Asia).iso")).unwrap() == other);
        assert!(root.join("PSP/COMMON/English v1.0.xdelta").is_file());

        // A patch alone, and a patch with something that is no game.
        write(&from, "song.mp3", b"la");
        let alone = plan(&root, true, &[english.clone(), from.join("song.mp3")], None, true).unwrap();
        assert_eq!((alone.len(), alone[0].view.kind, alone[0].view.skip, alone[0].view.note.as_deref()), (2, Kind::Patch, true, Some(PATCH_ALONE)));
        assert!(batches(&root, &alone, &[Decision { id: 0, skip: false, folder: None, place: None, patch: None }], Style::Ark).is_ok(), "as a file into the top folder");

        // The game that has the patch already.
        let done = write(&from, "Lumen Drift.iso", &fixtures::after_in_place());
        let ppf = from.join("undo.ppf");
        std::fs::copy(fixture("patch/undo.ppf"), &ppf).unwrap();
        let again = plan(&root, true, &[done, ppf], None, true).unwrap();
        assert_eq!(again[1].view.note.as_deref(), Some("Lumen Drift has this patch already."));
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn each_patch_goes_to_the_game_it_fits() {
        let from = scratch("transfer-pairs-from");
        let root = make_stick("transfer-pairs-to");
        let rumen = write(&from, "rumen.iso", &fixtures::before());
        let small = iso(Some((&sfo(&[("TITLE", "Amber Quest")], &[]), None)), false);
        let amber = write(&from, "amber.iso", &small);
        let for_rumen = from.join("rumen.xdelta");
        std::fs::copy(fixture("patch/fgk.xdelta"), &for_rumen).unwrap();
        let for_amber = write(&from, "amber.xdelta", &simple(&small, 100, b"patched!", 108));
        // A patch that brings nothing to check it by: it could be for either game.
        let unchecked = write(&from, "unchecked.ppf", &ppf1(&[(100, b"xx".to_vec(), Vec::new())]));

        let planned = plan(&root, true, &[rumen, for_amber, amber, unchecked, for_rumen], None, true).unwrap();
        assert_eq!(planned.len(), 2);
        let names = |row: &Planned| row.view.patches.iter().map(|choice| (choice.name.clone(), choice.fit)).collect::<Vec<_>>();
        assert_eq!(names(&planned[0]), [("unchecked.ppf".to_string(), Fit::Unchecked), ("rumen.xdelta".to_string(), Fit::Fits)]);
        assert_eq!(names(&planned[1]), [("amber.xdelta".to_string(), Fit::Fits), ("unchecked.ppf".to_string(), Fit::Unchecked)]);
        // The one that is known to fit is the one applied.
        assert_eq!((planned[0].view.patch, planned[1].view.patch), (Some(2), Some(0)));
        assert_eq!(carry_out(&root, &planned, &decide(&planned)).0, State::Done);
        assert!(std::fs::read(root.join("ISO/rumen.iso")).unwrap() == fixtures::after());
        assert_eq!(&std::fs::read(root.join("ISO/amber.iso")).unwrap()[100..108], b"patched!");

        // With one game and one patch that cannot be checked, it is offered and chosen, and
        // the window says that nothing tells whether it is the right one.
        let planned = plan(&root, true, &[from.join("rumen.iso"), from.join("unchecked.ppf")], None, true).unwrap();
        let row = game_row(&planned, 0);
        assert_eq!((row.view.patch, row.view.patches[0].fit), (Some(0), Fit::Unchecked));
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn games_and_patches_inside_archives_are_unpacked_first() {
        let from = scratch("transfer-packed-from");
        let root = make_stick("transfer-packed-to");
        let (before, readme) = (fixtures::before(), b"apply with xdelta".to_vec());
        let patch = std::fs::read(fixture("patch/lzma-small-windows.xdelta")).unwrap();

        // As they are found on the web: the game in one archive, the patch in another.
        pack(&from.join("Rumen Dorifuto (Japan).7z"), &[("Rumen Dorifuto (Japan).iso", &before)], true);
        zip(&from.join("English Patch.zip"), &[("English Patch/readme.txt", &readme), ("English Patch/english.xdelta", &patch)]);
        let planned = plan(&root, true, &[from.join("Rumen Dorifuto (Japan).7z"), from.join("English Patch.zip")], None, true).unwrap();
        let row = game_row(&planned, 0);
        // The game cannot be tried while it is packed: the patch is offered, and tried when
        // it is applied. How large the patched game is, the patch says.
        assert_eq!(row.view.patches, [PatchChoice { id: 0, name: "english.xdelta".into(), size: fixtures::after().len() as u64, replaces: false, fit: Fit::Untried }]);
        assert_eq!(row.view.patch, Some(0));
        let (state, seen) = carry_out(&root, &planned, &decide(&planned));
        assert_eq!(state, State::Done, "{:?}", seen.last().unwrap().error);
        assert!(std::fs::read(root.join("ISO/Rumen Dorifuto (Japan).iso")).unwrap() == fixtures::after());
        // The unpacking counts: the game's size once for that, the patched game's for the copy.
        assert_eq!(seen[0].total, (before.len() + fixtures::after().len()) as u64);
        assert!(seen.windows(2).all(|pair| pair[0].done <= pair[1].done) && seen.iter().all(|p| p.done <= p.total));
        drop(planned);
        assert_eq!(scratch_folders(), 0, "what was unpacked on this computer is gone");

        // Both in one solid archive, the patch behind the game: one pass over it.
        pack(&from.join("all.7z"), &[("all/game.iso", &before), ("all/english.xdelta", &patch), ("all/readme.txt", &readme)], true);
        let planned = plan(&root, true, &[from.join("all.7z")], None, true).unwrap();
        assert_eq!(game_row(&planned, 0).view.patch, Some(0));
        assert_eq!(carry_out(&root, &planned, &decide(&planned)).0, State::Done);
        assert!(std::fs::read(root.join("ISO/game.iso")).unwrap() == fixtures::after());
        drop(planned);

        // The patch behind a large game in one stream: it is not unpacked for the plan, which
        // would cost unpacking the game an extra time. The plan can only offer it, and how
        // large the patched game is, is taken from the game.
        let mut large = before.clone();
        large.extend(fixtures::noise(9, 4 * 1024 * 1024));
        let far = simple(&large, 100, b"patched!", 108);
        pack(&from.join("far.7z"), &[("far/large.iso", &large), ("far/english.xdelta", &far)], true);
        let planned = plan(&root, true, &[from.join("far.7z")], None, true).unwrap();
        let row = game_row(&planned, 0);
        assert_eq!(row.view.patches, [PatchChoice { id: 0, name: "english.xdelta".into(), size: large.len() as u64, replaces: false, fit: Fit::Untried }]);
        assert_eq!(scratch_folders(), 0, "nothing was unpacked for the plan");
        let (state, seen) = carry_out(&root, &planned, &decide(&planned));
        assert_eq!(state, State::Done, "{:?}", seen.last().unwrap().error);
        let made = std::fs::read(root.join("ISO/large.iso")).unwrap();
        assert!(made.len() == large.len() && &made[100..108] == b"patched!" && made[108..] == large[108..]);
        assert_eq!(seen[0].total, (2 * large.len() + far.len()) as u64);
        drop(planned);

        // Both in one zip, and the patch is for another game: found when it is applied, and
        // said in so many words. Nothing is left on the stick or on the computer.
        let mut other = before.clone();
        other[1_100_000] ^= 1;
        zip(&from.join("other.zip"), &[("other.iso", &other), ("english.xdelta", &patch)]);
        let planned = plan(&root, true, &[from.join("other.zip")], None, true).unwrap();
        let (state, seen) = carry_out(&root, &planned, &decide(&planned));
        assert_eq!(state, State::Failed);
        assert_eq!(
            seen.last().unwrap().error.as_deref(),
            Some("Rumen Dorifuto could not be patched: the patch does not fit this game (it is for another version or region of it)")
        );
        assert!(!root.join("ISO/other.iso").exists() && !root.join("ISO/other.iso.psp-manager-part").exists());
        drop(planned);
        assert_eq!(scratch_folders(), 0);

        // Cancelled while the game is unpacked.
        let planned = plan(&root, true, &[from.join("all.7z")], None, true).unwrap();
        std::fs::remove_file(root.join("ISO/game.iso")).unwrap();
        let there = std::fs::read_dir(root.join("ISO")).unwrap().count();
        let cancel = AtomicBool::new(false);
        let state = run(batches(&root, &planned, &decide(&planned), Style::Ark).unwrap(), false, &cancel, &mut |_| cancel.store(true, Ordering::Relaxed));
        assert_eq!(state, State::Cancelled);
        assert_eq!(std::fs::read_dir(root.join("ISO")).unwrap().count(), there, "only what was there before");
        drop(planned);
        assert_eq!(scratch_folders(), 0);
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_game_on_the_stick_is_patched_beside_itself_or_in_its_place() {
        let from = scratch("transfer-onstick-from");
        let root = make_stick("transfer-onstick-to");
        let game = write(&root, "ISO/Rumen.iso", &fixtures::before());
        std::fs::copy(fixture("patch/3.1-default.xdelta"), from.join("english.xdelta")).unwrap();
        std::fs::copy(fixture("patch/no-check.ppf"), from.join("unchecked.ppf")).unwrap();
        write(&from, "readme.txt", b"about");
        zip(&from.join("patches.zip"), &[("a/english.xdelta", &std::fs::read(from.join("english.xdelta")).unwrap()), ("a/readme.txt", b"about")]);

        // What the user chose is looked through for patches: a file, an archive, a folder.
        for picked in ["english.xdelta", "patches.zip", ""] {
            let found = offers(&from.join(picked), &game).unwrap();
            let fitting: Vec<(&str, u64, Fit)> = found.iter().filter(|offer| offer.problem.is_none()).map(|offer| (offer.file.name.as_str(), offer.size, offer.fit)).collect();
            let english = ("english.xdelta", fixtures::after().len() as u64, Fit::Fits);
            let unchecked = ("unchecked.ppf", fixtures::before().len() as u64, Fit::Unchecked);
            assert_eq!(fitting, if picked.is_empty() { vec![english, english, unchecked] } else { vec![english] }, "{picked}");
        }
        assert_eq!(offers(&from.join("readme.txt"), &game).err().as_deref(), Some("There is no patch in readme.txt. This app applies xdelta, BPS and PPF patches."));
        write(&from, "old.ups", b"UPS1 and so on");
        assert!(offers(&from.join("old.ups"), &game).err().unwrap().starts_with("This is a UPS patch"));

        // Beside the game: the game stays.
        let offer = &offers(&from.join("patches.zip"), &game).unwrap()[0];
        let beside = root.join("ISO/Rumen (patched).iso");
        let mut seen = Vec::new();
        assert_eq!(run(vec![batch_patch("Rumen Dorifuto", &game, &beside, offer, false)], false, &AtomicBool::new(false), &mut |p| seen.push(p)), State::Done);
        assert!(std::fs::read(&beside).unwrap() == fixtures::after() && std::fs::read(&game).unwrap() == fixtures::before());
        assert!(seen.iter().all(|p| p.patch && p.item == "Rumen Dorifuto" && p.total == fixtures::after().len() as u64));

        // In its place: the patched game is written under another name first, and takes the
        // game's place only when it is whole.
        let cancel = AtomicBool::new(true);
        assert_eq!(run(vec![batch_patch("Rumen Dorifuto", &game, &game, offer, true)], false, &cancel, &mut |_| {}), State::Cancelled);
        assert!(std::fs::read(&game).unwrap() == fixtures::before());
        assert_eq!(run(vec![batch_patch("Rumen Dorifuto", &game, &game, offer, true)], false, &AtomicBool::new(false), &mut |_| {}), State::Done);
        assert!(std::fs::read(&game).unwrap() == fixtures::after());
        // A packed game makes a plain image under the new name; the packed one goes after.
        let packed = write(&root, "ISO/Packed.cso", &cso(&fixtures::before()));
        let offer = &offers(&from.join("english.xdelta"), &packed).unwrap()[0];
        assert!(offer.fit == Fit::Fits && offer.problem.is_none());
        assert_eq!(run(vec![batch_patch("Rumen Dorifuto", &packed, &root.join("ISO/Packed.iso"), offer, true)], false, &AtomicBool::new(false), &mut |_| {}), State::Done);
        assert!(!packed.exists() && std::fs::read(root.join("ISO/Packed.iso")).unwrap() == fixtures::after());

        // The patched game is not the game the patch is for: said when the patch is chosen,
        // and refused if it is applied all the same, with the game left as it is.
        let again = &offers(&from.join("english.xdelta"), &game).unwrap()[0];
        assert_eq!(again.problem.as_deref(), Some("This patch does not fit this game. It is for another version or region of it."));
        let mut seen = Vec::new();
        assert_eq!(run(vec![batch_patch("Lumen Drift", &game, &game, again, true)], false, &AtomicBool::new(false), &mut |p| seen.push(p)), State::Failed);
        assert_eq!(seen.last().unwrap().error.as_deref(), Some("Lumen Drift could not be patched: the patch does not fit this game (it is for another version or region of it)"));
        assert!(std::fs::read(&game).unwrap() == fixtures::after());
        assert_eq!(std::fs::read_dir(root.join("ISO")).unwrap().count(), 3, "no part file is left");
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_patch_that_brings_no_check_cannot_turn_a_game_into_no_game() {
        let from = scratch("transfer-nogame-from");
        let root = make_stick("transfer-nogame-to");
        let image = iso(Some((&sfo(&[("TITLE", "Amber Quest")], &[]), None)), false);
        let game = write(&root, "ISO/amber.iso", &image);
        // A patch of the oldest kind, which says nothing of the game it is for, and which
        // writes over the place where a disc says what it is.
        let wreck = write(&from, "wreck.ppf", &ppf1(&[(16 * 2048, vec![0xee; 200], Vec::new())]));
        let offer = &offers(&wreck, &game).unwrap()[0];
        assert!(offer.fit == Fit::Unchecked && offer.problem.is_none());
        let mut seen = Vec::new();
        assert_eq!(run(vec![batch_patch("Amber Quest", &game, &game, offer, true)], false, &AtomicBool::new(false), &mut |p| seen.push(p)), State::Failed);
        assert!(seen.last().unwrap().error.as_deref().unwrap().contains("is not a PSP game any more"));
        assert!(std::fs::read(&game).unwrap() == image);
        // One that leaves it a game is applied, with what each change replaces checked.
        let list = vec![(300u64, b"new".to_vec(), image[300..303].to_vec())];
        let fine = write(&from, "fine.ppf", &ppf3(&image, &list, false, true, None));
        let offer = &offers(&fine, &game).unwrap()[0];
        assert_eq!(offer.fit, Fit::Fits);
        assert_eq!(run(vec![batch_patch("Amber Quest", &game, &game, offer, true)], false, &AtomicBool::new(false), &mut |_| {}), State::Done);
        assert_eq!(&std::fs::read(&game).unwrap()[298..305], [&image[298..300], b"new", &image[303..305]].concat());
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_bps_patch_is_applied_on_the_way_and_on_the_stick() {
        use crate::patch::bps::make::{patch as bps, result, Do};
        let from = scratch("transfer-bps-from");
        let root = make_stick("transfer-bps-to");
        let before = fixtures::before();
        // New text, then copies of what was made long before (read back from the file being
        // written) and just before.
        let actions = [
            Do::Same(500_000),
            Do::New(b"Lumen Drift, in English.".to_vec()),
            Do::Made { at: 100_000, len: 200_000 },
            Do::Made { at: 700_000, len: 50_000 },
            Do::Game { at: 200_000, len: 400_000 },
            Do::Made { at: 10_000, len: 30_000 },
        ];
        let after = result(&before, &actions);
        assert!(after.len() > 1024 * 1024 + 30_000, "the last copy is made in the second megabyte, from the first");
        let game = write(&from, "Rumen Dorifuto (Japan).iso", &before);
        let patch = write(&from, "English.bps", &bps(&before, &after, &actions, b""));

        // Dropped with its game: tried on it (the whole game is read for its checksum), and
        // applied on the way.
        let planned = plan(&root, true, &[game.clone(), patch.clone()], None, true).unwrap();
        let row = game_row(&planned, 0);
        assert_eq!(row.view.patches, [PatchChoice { id: 0, name: "English.bps".into(), size: after.len() as u64, replaces: false, fit: Fit::Fits }]);
        let (state, seen) = carry_out(&root, &planned, &decide(&planned));
        assert_eq!(state, State::Done, "{:?}", seen.last().unwrap().error);
        assert!(std::fs::read(root.join("ISO/Rumen Dorifuto (Japan).iso")).unwrap() == after);
        assert!(std::fs::read(&game).unwrap() == before);

        // On the stick: the patched game has the patch already, which the patch can tell.
        let on_stick = root.join("ISO/Rumen Dorifuto (Japan).iso");
        let offer = &offers(&patch, &on_stick).unwrap()[0];
        assert_eq!(offer.problem.as_deref(), Some("This game has that patch already."));
        std::fs::write(&on_stick, &before).unwrap();
        let offer = &offers(&patch, &on_stick).unwrap()[0];
        assert_eq!((offer.fit, offer.size, offer.problem.as_deref()), (Fit::Fits, after.len() as u64, None));
        assert_eq!(run(vec![batch_patch("Rumen Dorifuto", &on_stick, &on_stick, offer, true)], false, &AtomicBool::new(false), &mut |_| {}), State::Done);
        assert!(std::fs::read(&on_stick).unwrap() == after);
        assert_eq!(std::fs::read_dir(root.join("ISO")).unwrap().count(), 1, "no part file is left");
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_an_ended_run_left_behind_is_swept_away_when_it_is_old() {
        let young = Scratch::new().unwrap();
        let path = young.path().to_path_buf();
        Scratch::sweep();
        assert!(path.is_dir(), "a folder that may be in use stays");
        drop(young);
        assert!(!path.exists());
    }
}
