//! The app without its window: which memory sticks there are, what is on them, and the changes
//! the user asks for. The window's commands (commands.rs) call into this.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::check;
use crate::cli::Args;
use crate::disc;
use crate::isocache;
use crate::library::{self, Cache, Entry, Library};
use crate::plugins::{self, Place, Style};
use crate::settings::{self, Settings};
use crate::share;
use crate::source::split_name;
use crate::stick::{self, Stick};
use crate::transfer::{self, Batch, Decision, Fit, Offer, PlanItem, Planned, Progress, Scratch, State};

struct StoredPlan {
    id: u64,
    root: PathBuf,
    items: Vec<Planned>,
}

/// A game on the stick and the patches the user chose for it, until one is applied.
struct StoredPatch {
    id: u64,
    root: PathBuf,
    game: PathBuf,
    title: String,
    offers: Vec<Offer>,
}

struct Inner {
    settings: Mutex<Settings>,
    cache: Cache,
    plan: Mutex<Option<StoredPlan>>,
    patch: Mutex<Option<StoredPatch>>,
    next_plan: AtomicU64,
    cancel: AtomicBool,
    /// What runs on a thread of its own: nothing (`IDLE`), a copy or a check of the stick.
    busy: AtomicU8,
    /// The one folder to use as the stick (`--stick`); then no drive is looked for.
    fixed: Option<PathBuf>,
    /// Paths given with `--drop`, until the window takes them.
    drops: Mutex<Vec<String>>,
    /// Where the games of each stick that is read are sent, for Raven Suite (share.rs).
    share: Sender<Vec<share::Game>>,
}

/// One patch among those the user chose for a game, as the window shows it.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PatchOffer {
    pub id: usize,
    pub name: String,
    /// How large the patched game is.
    pub size: u64,
    /// Whether the patch was seen to fit the game. Without that, the unpatched game is always
    /// kept.
    pub fit: Fit,
    /// Why it cannot be applied to this game, if it cannot.
    pub problem: Option<String>,
}

/// What patching a game on the stick would do, shown before anything is written.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchView {
    pub id: u64,
    /// The game: its title, where it is on the stick, and its size.
    pub title: String,
    pub rel: String,
    pub size: u64,
    pub patches: Vec<PatchOffer>,
    /// Room left on the stick.
    pub free: u64,
    /// The file the patched game becomes: beside the game, and in its place.
    pub beside: String,
    pub instead: String,
}

#[derive(Clone)]
pub struct Core(Arc<Inner>);

/// A stick with all that is on it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub stick: Stick,
    pub library: Library,
    /// ARK-4's list of games, if some of its entries are wrong (isocache.rs).
    pub iso_cache: Option<isocache::View>,
}

const IDLE: u8 = 0;
const COPYING: u8 = 1;
const CHECKING: u8 = 2;

const CHECK_RUNNING: &str = "The memory stick is being checked. Wait for the check to finish, or stop it.";

/// The plan for a drop, as the window shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    pub id: u64,
    pub items: Vec<PlanItem>,
    /// Room left on the stick.
    pub free: u64,
    /// Whether things were recognised and sorted, or are copied as they are.
    pub recognise: bool,
    /// The kind of plugin list on the stick, and whether that is only a guess.
    pub style: Option<Style>,
    pub style_unsure: bool,
}

impl Core {
    pub fn new(args: Args) -> Core {
        Core::telling(args, share::writer(settings::raven_suite()))
    }

    /// `new`, with where the games of each stick that is read are sent: to the thread that
    /// writes them into Raven Suite's folder, or to a test.
    fn telling(args: Args, share: Sender<Vec<share::Game>>) -> Core {
        Scratch::sweep();
        Core(Arc::new(Inner {
            settings: Mutex::new(settings::load()),
            cache: Cache::default(),
            plan: Mutex::new(None),
            patch: Mutex::new(None),
            next_plan: AtomicU64::new(1),
            cancel: AtomicBool::new(false),
            busy: AtomicU8::new(IDLE),
            fixed: args.stick,
            drops: Mutex::new(args.drops),
            share,
        }))
    }

    pub fn settings(&self) -> Settings {
        self.0.settings.lock().unwrap().clone()
    }

    fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut settings = self.0.settings.lock().unwrap();
        change(&mut settings);
        settings::save(&settings).map_err(|e| format!("The settings could not be saved: {e}"))
    }

    pub fn set_recognise(&self, on: bool) -> Result<(), String> {
        self.change_settings(|settings| settings.recognise = on)
    }

    /// The memory sticks there are now: drives that are one, then the folders the user opened.
    pub fn sticks(&self) -> Vec<Stick> {
        if let Some(folder) = &self.0.fixed {
            return vec![stick::describe(folder, true)];
        }
        let mut found: Vec<Stick> = stick::drives().iter().map(|root| stick::describe(root, false)).collect();
        for folder in self.settings().folders {
            let path = PathBuf::from(&folder);
            if stick::looks_like_one(&path) && !found.iter().any(|s| stick::same_root(&s.root, &folder)) {
                found.push(stick::describe(&path, true));
            }
        }
        found
    }

    /// The root of the stick the window names. Only a stick that is there is accepted, so the
    /// window cannot point the app at any other folder.
    fn root(&self, named: &str) -> Result<PathBuf, String> {
        self.sticks()
            .into_iter()
            .find(|s| s.root == named)
            .map(|s| PathBuf::from(s.root))
            .ok_or_else(|| "That PSP is no longer connected.".to_string())
    }

    fn describe(&self, root: &Path) -> Stick {
        let folder = self.0.fixed.is_some() || !stick::drives().iter().any(|drive| drive == root);
        stick::describe(root, folder)
    }

    /// Uses a folder as a memory stick from now on.
    pub fn add_folder(&self, folder: &Path) -> Result<Stick, String> {
        if !stick::looks_like_one(folder) {
            return Err("That folder has no PSP folder in it. Choose the folder that holds PSP, ISO and the others (for PPSSPP, its memstick folder).".into());
        }
        let text = folder.to_string_lossy().into_owned();
        self.change_settings(|settings| {
            if !settings.folders.iter().any(|f| stick::same_root(f, &text)) {
                settings.folders.push(text.clone());
            }
        })?;
        Ok(stick::describe(folder, true))
    }

    pub fn forget_folder(&self, root: &str) -> Result<(), String> {
        self.change_settings(|settings| settings.folders.retain(|f| !stick::same_root(f, root)))
    }

    fn style(&self, root: &Path) -> Option<Style> {
        self.settings().plugin_style.get(&root.to_string_lossy().into_owned()).copied()
    }

    pub fn set_plugin_style(&self, named: &str, style: Style) -> Result<(), String> {
        let root = self.root(named)?;
        self.change_settings(|settings| {
            settings.plugin_style.insert(root.to_string_lossy().into_owned(), style);
        })
    }

    pub fn scan(&self, named: &str) -> Result<Scan, String> {
        let root = self.root(named)?;
        let library = library::scan(&root, self.style(&root), &self.0.cache);
        // The games were read for the library just now: their images are not read again.
        let iso_cache = isocache::view(&root, &|path: &Path| library::game(path, &self.0.cache));
        // Raven Suite is told which games these are (share.rs): the list is handed to the thread
        // that writes it down, which the window does not wait for. Not for a stick that was
        // pulled out while it was read, which shows no games: Raven Suite keeps the ones it knows.
        if stick::looks_like_one(&root) {
            let _ = self.0.share.send(share::games(&library.games));
        }
        Ok(Scan { library, iso_cache, stick: self.describe(&root) })
    }

    pub fn list(&self, named: &str, rel: &str) -> Result<Vec<Entry>, String> {
        library::list(&self.root(named)?, rel)
    }

    pub fn image(&self, named: &str, rel: &str) -> Option<(Vec<u8>, &'static str)> {
        library::image(&self.root(named).ok()?, rel)
    }

    /// The path on this computer of something on the stick.
    pub fn path(&self, named: &str, rel: &str) -> Result<PathBuf, String> {
        stick::resolve(&self.root(named)?, rel)
    }

    /// Refuses to change the stick while it is being checked: a file changed meanwhile reads
    /// differently, which the check would have to leave out.
    fn not_checking(&self) -> Result<(), String> {
        if self.0.busy.load(Ordering::SeqCst) == CHECKING {
            Err(CHECK_RUNNING.into())
        } else {
            Ok(())
        }
    }

    pub fn delete(&self, named: &str, rels: &[String]) -> Result<(), String> {
        let root = self.root(named)?;
        self.not_checking()?;
        rels.iter().try_for_each(|rel| library::delete(&root, rel))
    }

    pub fn set_plugin_enabled(&self, named: &str, list: &str, line: usize, enabled: bool) -> Result<(), String> {
        let root = self.root(named)?;
        self.not_checking()?;
        plugins::set_enabled(&root, list, line, enabled).map_err(|e| format!("The plugin list could not be changed: {e}"))
    }

    pub fn remove_plugin_line(&self, named: &str, list: &str, line: usize) -> Result<(), String> {
        let root = self.root(named)?;
        self.not_checking()?;
        plugins::remove_line(&root, list, line).map_err(|e| format!("The plugin list could not be changed: {e}"))
    }

    /// Sets right the entries of ARK-4's list of games that are wrong (isocache.rs), and says how
    /// many there were. The list as it was is kept beside it.
    pub fn repair_iso_cache(&self, named: &str) -> Result<usize, String> {
        let root = self.root(named)?;
        self.not_checking()?;
        isocache::repair(&root, &|path: &Path| library::game(path, &self.0.cache)).map_err(|e| {
            let hint = if e.to_string().contains("did not read back") { " The memory stick may be failing: check it from the Overview." } else { "" };
            format!("ARK-4's list of games could not be repaired: {e}.{hint}")
        })
    }

    /// Puts a plugin file that is on the stick into the plugin list.
    pub fn add_plugin(&self, named: &str, rel: &str, place: Place) -> Result<(), String> {
        let root = self.root(named)?;
        self.not_checking()?;
        if !stick::resolve(&root, rel)?.is_file() {
            return Err("That plugin is no longer on the PSP.".into());
        }
        let style = plugins::detect(&root).or(self.style(&root)).unwrap_or(Style::Ark);
        plugins::add(&root, style, &stick::join(&[rel]), place).map_err(|e| format!("The plugin list could not be changed: {e}"))
    }

    /// The paths given on the command line to try a drop with; given out once.
    pub fn take_drops(&self) -> Vec<String> {
        std::mem::take(&mut self.0.drops.lock().unwrap())
    }

    /// Plans a drop: what each thing is and where it would go. Nothing is copied yet.
    pub fn plan(&self, named: &str, paths: &[String], here: Option<&str>) -> Result<PlanView, String> {
        let root = self.root(named)?;
        let stick = self.describe(&root);
        let recognise = self.settings().recognise;
        let paths: Vec<PathBuf> = paths.iter().map(|path| local_path(path)).collect();
        // What is on the stick already is not dropped onto itself.
        if paths.iter().any(|path| path.starts_with(&root)) {
            return Err("That is already on this PSP.".into());
        }
        let items = transfer::plan(&root, stick.fat32, &paths, here, recognise)?;
        let id = self.0.next_plan.fetch_add(1, Ordering::Relaxed);
        let view = PlanView {
            id,
            items: items.iter().map(|item| item.view.clone()).collect(),
            free: stick.free,
            recognise,
            style: plugins::detect(&root).or(self.style(&root)),
            style_unsure: plugins::detect(&root).is_none(),
        };
        *self.0.plan.lock().unwrap() = Some(StoredPlan { id, root, items });
        Ok(view)
    }

    /// The copies for a plan with the user's decisions, after checking they fit on the stick.
    fn batches_in(&self, named: &str, plan: u64, decisions: &[Decision]) -> Result<Vec<Batch>, String> {
        let root = self.root(named)?;
        let stored = self.0.plan.lock().unwrap().take().filter(|stored| stored.id == plan && stored.root == root);
        let stored = stored.ok_or("The plan has changed. Drop the files again.")?;
        let style = plugins::detect(&root).or(self.style(&root)).unwrap_or(Style::Ark);
        let batches = transfer::batches(&root, &stored.items, decisions, style)?;
        let needed: u64 = batches.iter().flat_map(|batch| &batch.jobs).map(|job| job.size).sum();
        let free = self.describe(&root).free;
        if needed > free {
            return Err(format!("There is not enough room on the PSP: {} more is needed.", size_text(needed - free)));
        }
        Ok(batches)
    }

    /// Starts a copy on a thread of its own; `report` hears how far it is until it ends.
    fn start(&self, batches: Vec<Batch>, out: bool, mut report: impl FnMut(Progress) + Send + 'static) -> Result<(), String> {
        if batches.is_empty() {
            return Err("There is nothing to copy.".into());
        }
        self.claim(COPYING)?;
        self.0.cancel.store(false, Ordering::SeqCst);
        let core = self.clone();
        std::thread::spawn(move || {
            // Not busy any more by the time the window hears the end.
            let mut last = None;
            let state = transfer::run(batches, out, &core.0.cancel, &mut |progress| {
                if progress.state == State::Running {
                    report(progress);
                } else {
                    last = Some(progress);
                }
            });
            core.0.busy.store(IDLE, Ordering::SeqCst);
            debug_assert!(state != State::Running);
            if let Some(progress) = last {
                report(progress);
            }
        });
        Ok(())
    }

    /// Marks `work` (a copy or a check) as running, if nothing else is.
    fn claim(&self, work: u8) -> Result<(), String> {
        match self.0.busy.compare_exchange(IDLE, work, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => Ok(()),
            Err(CHECKING) => Err(CHECK_RUNNING.into()),
            Err(_) => Err("A copy is already running.".into()),
        }
    }

    /// Checks the stick on a thread of its own (check.rs): what is on it is read twice and
    /// compared, a quick check's sample or with `full` all of it. `report` hears how far it is
    /// and, at the end, what was found. Nothing is written to the stick, and the app writes
    /// nothing else to it until the check ends.
    pub fn start_check(&self, named: &str, full: bool, mut report: impl FnMut(check::Progress) + Send + 'static) -> Result<(), String> {
        let root = self.root(named)?;
        self.claim(CHECKING)?;
        self.0.cancel.store(false, Ordering::SeqCst);
        let core = self.clone();
        std::thread::spawn(move || {
            // Not busy any more by the time the window hears the end.
            let mut last = None;
            check::run(&root, full, &core.0.cancel, &mut |progress| {
                if progress.state == State::Running {
                    report(progress);
                } else {
                    last = Some(progress);
                }
            });
            core.0.busy.store(IDLE, Ordering::SeqCst);
            if let Some(progress) = last {
                report(progress);
            }
        });
        Ok(())
    }

    pub fn start_add(&self, named: &str, plan: u64, decisions: &[Decision], report: impl FnMut(Progress) + Send + 'static) -> Result<(), String> {
        let batches = self.batches_in(named, plan, decisions)?;
        self.start(batches, false, report)
    }

    /// The names a patched game can have: beside the game it is made from (a name nothing
    /// has yet), and in its place. A patched game is always a plain ISO, so in the place of a
    /// packed game (a CSO) it is a new file too, and takes no other game's name.
    fn patched_names(game: &Path) -> (String, String) {
        let name = game.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (stem, ext) = split_name(&name);
        let dir = game.parent().unwrap_or(game);
        let instead = if ext == "iso" { name.clone() } else { transfer::free_name(dir, &format!("{stem}.iso")) };
        (transfer::free_name(dir, &format!("{stem} (patched).iso")), instead)
    }

    /// Looks at the patch the user chose for a game that is on the stick: `picked` is a patch
    /// file, or an archive or folder that holds some. Nothing is written yet.
    pub fn plan_patch(&self, named: &str, rel: &str, picked: &Path) -> Result<PatchView, String> {
        let root = self.root(named)?;
        let game = stick::resolve(&root, rel)?;
        let name = game.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (stem, ext) = split_name(&name);
        if !game.is_file() {
            return Err("That game is no longer on the PSP.".into());
        }
        if !matches!(ext.as_str(), "iso" | "cso" | "zso") {
            return Err("Only a game that is an ISO, CSO or ZSO file can be patched.".into());
        }
        let offers = transfer::offers(picked, &game)?;
        let title = disc::inspect_file(&game).and_then(|info| info.sfo).and_then(|sfo| sfo.title()).unwrap_or_else(|| stem.to_string());
        let (beside, instead) = Self::patched_names(&game);
        let id = self.0.next_plan.fetch_add(1, Ordering::Relaxed);
        let view = PatchView {
            id,
            title: title.clone(),
            rel: stick::join(&[rel]),
            size: std::fs::metadata(&game).map(|meta| meta.len()).unwrap_or(0),
            patches: offers.iter().map(|offer| PatchOffer { id: offer.file.id, name: offer.file.name.clone(), size: offer.size, fit: offer.fit, problem: offer.problem.clone() }).collect(),
            free: self.describe(&root).free,
            beside,
            instead,
        };
        *self.0.patch.lock().unwrap() = Some(StoredPatch { id, root, game, title, offers });
        Ok(view)
    }

    /// Patches the game: the patched game is written beside it, or with `replace` takes its
    /// place once it is complete. Either way the game is there until then.
    pub fn start_patch(&self, named: &str, plan: u64, patch: usize, replace: bool, report: impl FnMut(Progress) + Send + 'static) -> Result<(), String> {
        let root = self.root(named)?;
        let mut stored = self.0.patch.lock().unwrap();
        let chosen = stored.as_ref().filter(|stored| stored.id == plan && stored.root == root).ok_or("Choose the patch again.")?;
        let offer = chosen.offers.get(patch).ok_or("Choose the patch again.")?;
        if let Some(problem) = &offer.problem {
            return Err(problem.clone());
        }
        if replace && offer.fit != Fit::Fits {
            return Err("This patch could not be checked against the game beforehand, so the unpatched game has to stay.".into());
        }
        let stick = self.describe(&root);
        if let Some(problem) = transfer::too_big(stick.fat32, offer.size) {
            return Err(problem.replace("This file", "The patched game"));
        }
        if let Some(problem) = no_room(offer.size, stick.free, replace) {
            return Err(problem);
        }
        let (beside, instead) = Self::patched_names(&chosen.game);
        let dest = chosen.game.with_file_name(if replace { instead } else { beside });
        let batch = transfer::batch_patch(&chosen.title, &chosen.game, &dest, offer, replace);
        self.start(vec![batch], false, report)?;
        *stored = None;
        Ok(())
    }

    /// Copies things from the stick into a folder of this computer.
    pub fn start_copy_out(&self, named: &str, rels: &[String], dest: &Path, report: impl FnMut(Progress) + Send + 'static) -> Result<(), String> {
        let batches = transfer::batches_out(&self.root(named)?, rels, dest)?;
        self.start(batches, true, report)
    }

    pub fn cancel(&self) {
        self.0.cancel.store(true, Ordering::SeqCst);
    }

    pub fn busy(&self) -> bool {
        self.0.busy.load(Ordering::SeqCst) != IDLE
    }
}

/// A dropped path as a path of this computer. The window hands over paths; a `file://` address
/// (as some Linux file managers drag) is turned into one, with its `%20` and the like undone.
pub fn local_path(text: &str) -> PathBuf {
    let Some(rest) = text.strip_prefix("file://") else { return PathBuf::from(text) };
    // `file:///home/me/a` or `file://localhost/home/me/a`; on Windows `file:///C:/Users/a`.
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    let path = crate::percent_decode(path);
    let windows_drive = path.len() >= 3 && path.as_bytes()[0] == b'/' && path.as_bytes()[2] == b':' && path.as_bytes()[1].is_ascii_alphabetic();
    PathBuf::from(if cfg!(windows) && windows_drive { path[1..].to_string() } else { path })
}

/// Why a patched game of this size cannot be written with this much room left on the stick,
/// if it cannot. The patched game is written whole before anything is deleted, so it needs
/// its room even where it takes the game's place.
fn no_room(size: u64, free: u64, replace: bool) -> Option<String> {
    let why = if replace { " The unpatched game is only deleted once the patched one is complete, so there has to be room for both." } else { "" };
    (size > free).then(|| format!("There is not enough room on the PSP for the patched game: {} more is needed.{why}", size_text(size - free)))
}

/// A size for people: `1.4 GB`, `320 MB`, `12 KB`.
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 || unit == 0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{self, fixture};
    use crate::testkit::{cso, iso, iso_cache, pbp, put, scratch, sfo, stick as make_stick, zip};
    use std::sync::mpsc;
    use std::time::Duration;

    fn core_for(root: &Path) -> Core {
        crate::testkit::isolate();
        Core::new(Args { stick: Some(root.to_path_buf()), ..Args::default() })
    }

    fn wait(events: &mpsc::Receiver<Progress>) -> Progress {
        loop {
            let progress = events.recv_timeout(Duration::from_secs(20)).expect("the copy ends");
            if progress.state != State::Running {
                return progress;
            }
        }
    }

    #[test]
    fn a_drop_goes_from_plan_to_the_stick() {
        let from = scratch("core-from");
        let root = make_stick("core-to");
        let game = iso(Some((&sfo(&[("TITLE", "Lumen Drift"), ("DISC_ID", "ULUS10041")], &[]), None)), false);
        zip(&from.join("Lumen Drift (USA).zip"), &[("Lumen Drift (USA).iso", &game), ("readme.txt", b"about")]);
        put(&from, "boost.prx", b"plugin");
        let core = core_for(&root);
        let named = root.to_string_lossy().into_owned();

        let paths = [from.join("Lumen Drift (USA).zip"), from.join("boost.prx")].map(|p| p.to_string_lossy().into_owned());
        let plan = core.plan(&named, &paths, None).unwrap();
        assert_eq!(plan.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Lumen Drift", "boost.prx"]);
        assert!(plan.recognise && plan.style_unsure && plan.free > 0);

        let decisions: Vec<Decision> = plan.items.iter().map(|i| Decision { id: i.id, skip: i.skip, folder: None, place: i.place, patch: i.patch }).collect();
        let (send, events) = mpsc::channel();
        core.start_add(&named, plan.id, &decisions, move |p| drop(send.send(p))).unwrap();
        let end = wait(&events);
        assert_eq!((end.state, end.error), (State::Done, None));
        assert!(!core.busy());

        // The game is on the stick under its file name; the archive and its readme are not.
        let scan = core.scan(&named).unwrap();
        assert_eq!(scan.library.games.iter().map(|g| (g.title.as_str(), g.rel.as_str())).collect::<Vec<_>>(), [("Lumen Drift", "ISO/Lumen Drift (USA).iso")]);
        assert_eq!(std::fs::read(root.join("ISO/Lumen Drift (USA).iso")).unwrap(), game);
        assert_eq!(list_names(&core, &named, "ISO"), ["Lumen Drift (USA).iso"]);
        assert_eq!(scan.library.plugins.entries.iter().map(|e| (e.name.as_str(), e.enabled)).collect::<Vec<_>>(), [("boost.prx", true)]);

        // A plan is carried out once.
        assert!(core.start_add(&named, plan.id, &decisions, |_| {}).is_err());
        // Something already on the stick is not dropped onto it.
        assert!(core.plan(&named, &[root.join("ISO").to_string_lossy().into_owned()], None).is_err());
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    fn list_names(core: &Core, named: &str, rel: &str) -> Vec<String> {
        core.list(named, rel).unwrap().into_iter().map(|e| e.name).collect()
    }

    /// The games a stick shows: title and file.
    fn games(core: &Core, named: &str) -> Vec<(String, String)> {
        core.scan(named).unwrap().library.games.into_iter().map(|game| (game.title, game.rel)).collect()
    }

    #[test]
    fn a_game_in_a_7z_archive_goes_to_the_stick_with_its_patch() {
        let from = scratch("core-7z-from");
        let root = make_stick("core-7z-to");
        std::fs::copy(fixture("7z/solid-lzma2.7z"), from.join("Lumen Drift (USA).7z")).unwrap();
        put(&from, "Rumen Dorifuto (Japan).iso", &fixtures::before());
        std::fs::copy(fixture("patch/default.xdelta"), from.join("English.xdelta")).unwrap();
        let core = core_for(&root);
        let named = root.to_string_lossy().into_owned();

        let paths = ["Lumen Drift (USA).7z", "Rumen Dorifuto (Japan).iso", "English.xdelta"].map(|name| from.join(name).to_string_lossy().into_owned());
        let plan = core.plan(&named, &paths, None).unwrap();
        let rows: Vec<(&str, &str, Option<usize>)> = plan.items.iter().map(|i| (i.name.as_str(), i.folder.as_str(), i.patch)).collect();
        assert_eq!(rows, [("Lumen Drift", "ISO", None), ("Rumen Dorifuto", "ISO", Some(0))]);
        let decisions: Vec<Decision> = plan.items.iter().map(|i| Decision { id: i.id, skip: i.skip, folder: None, place: i.place, patch: i.patch }).collect();
        let (send, events) = mpsc::channel();
        core.start_add(&named, plan.id, &decisions, move |p| drop(send.send(p))).unwrap();
        let end = wait(&events);
        assert_eq!((end.state, end.error), (State::Done, None));

        // Both are games the stick shows by the titles inside them: the one out of the
        // archive, and the patched one under the name the patch gave it.
        assert_eq!(games(&core, &named), [("Lumen Drift".to_string(), "ISO/Lumen Drift (USA).iso".to_string()), ("Lumen Drift".to_string(), "ISO/Rumen Dorifuto (Japan).iso".to_string())]);
        assert!(std::fs::read(root.join("ISO/Lumen Drift (USA).iso")).unwrap() == fixtures::game());
        assert!(std::fs::read(root.join("ISO/Rumen Dorifuto (Japan).iso")).unwrap() == fixtures::after());
        assert!(core.image(&named, "ISO/Rumen Dorifuto (Japan).iso").is_some_and(|(_, kind)| kind == "image/png"), "the patched game shows its picture");
        assert_eq!(list_names(&core, &named, "ISO"), ["Lumen Drift (USA).iso", "Rumen Dorifuto (Japan).iso"]);
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_game_on_the_stick_is_patched_and_kept_unless_asked() {
        let from = scratch("core-patch-from");
        let root = make_stick("core-patch-to");
        put(&root, "ISO/Rumen.iso", &fixtures::before());
        put(&root, "ISO/Packed.cso", &cso(&fixtures::before()));
        put(&root, "ISO/Packed.iso", b"another game that has this name");
        put(&root, "PSP/GAME/Tool/EBOOT.PBP", b"not an image");
        std::fs::copy(fixture("patch/default.xdelta"), from.join("English.xdelta")).unwrap();
        std::fs::copy(fixture("patch/no-check.ppf"), from.join("unchecked.ppf")).unwrap();
        put(&from, "notes.txt", b"words");
        let core = core_for(&root);
        let named = root.to_string_lossy().into_owned();
        let english = from.join("English.xdelta");

        // What is shown before anything is written.
        let view = core.plan_patch(&named, "ISO/Rumen.iso", &english).unwrap();
        assert_eq!((view.title.as_str(), view.rel.as_str(), view.size), ("Rumen Dorifuto", "ISO/Rumen.iso", fixtures::before().len() as u64));
        assert_eq!(view.patches, [PatchOffer { id: 0, name: "English.xdelta".into(), size: fixtures::after().len() as u64, fit: Fit::Fits, problem: None }]);
        assert_eq!((view.beside.as_str(), view.instead.as_str()), ("Rumen (patched).iso", "Rumen.iso"));
        assert!(view.free > 0);
        // What cannot be patched, or is no patch, is said.
        assert_eq!(core.plan_patch(&named, "PSP/GAME/Tool/EBOOT.PBP", &english).unwrap_err(), "Only a game that is an ISO, CSO or ZSO file can be patched.");
        assert_eq!(core.plan_patch(&named, "ISO/gone.iso", &english).unwrap_err(), "That game is no longer on the PSP.");
        assert_eq!(core.plan_patch(&named, "ISO/Rumen.iso", &from.join("notes.txt")).unwrap_err(), "There is no patch in notes.txt. This app applies xdelta, BPS and PPF patches.");
        assert!(core.plan_patch(&named, "../elsewhere.iso", &english).is_err());

        // Kept: the patched game is a new file beside the game. Each look takes the place of
        // the one before, which is not carried out any more.
        let earlier = view.id;
        let view = core.plan_patch(&named, "ISO/Rumen.iso", &english).unwrap();
        assert_eq!(core.start_patch(&named, earlier, 0, false, |_| {}).unwrap_err(), "Choose the patch again.");
        assert!(core.start_patch(&named, view.id, 7, false, |_| {}).is_err(), "no such patch");
        let (send, events) = mpsc::channel();
        core.start_patch(&named, view.id, 0, false, move |p| drop(send.send(p))).unwrap();
        let end = wait(&events);
        assert_eq!((end.state, end.error, end.patch, end.item.as_str()), (State::Done, None, true, "Rumen Dorifuto"));
        assert!(std::fs::read(root.join("ISO/Rumen.iso")).unwrap() == fixtures::before());
        assert!(std::fs::read(root.join("ISO/Rumen (patched).iso")).unwrap() == fixtures::after());
        assert!(games(&core, &named).contains(&("Lumen Drift".to_string(), "ISO/Rumen (patched).iso".to_string())));
        assert!(core.image(&named, "ISO/Rumen (patched).iso").is_some());
        assert!(core.start_patch(&named, view.id, 0, false, |_| {}).is_err(), "carried out once");
        // Asked again, the next patched game gets a name of its own.
        assert_eq!(core.plan_patch(&named, "ISO/Rumen.iso", &english).unwrap().beside, "Rumen (patched) (2).iso");

        // A patch that brings nothing to check it by is applied only beside the game.
        let view = core.plan_patch(&named, "ISO/Rumen.iso", &from.join("unchecked.ppf")).unwrap();
        assert_eq!((view.patches[0].fit, view.patches[0].problem.as_deref()), (Fit::Unchecked, None));
        assert_eq!(core.start_patch(&named, view.id, 0, true, |_| {}).unwrap_err(), "This patch could not be checked against the game beforehand, so the unpatched game has to stay.");
        // One that does not fit is not applied at all.
        let view = core.plan_patch(&named, "ISO/Rumen (patched).iso", &english).unwrap();
        let misfit = "This patch does not fit this game. It is for another version or region of it.";
        assert_eq!(view.patches[0].problem.as_deref(), Some(misfit));
        assert_eq!(core.start_patch(&named, view.id, 0, false, |_| {}).unwrap_err(), misfit);

        // In its place: the game's file is the patched game afterwards.
        let view = core.plan_patch(&named, "ISO/Rumen.iso", &english).unwrap();
        let (send, events) = mpsc::channel();
        core.start_patch(&named, view.id, 0, true, move |p| drop(send.send(p))).unwrap();
        assert_eq!(wait(&events).state, State::Done);
        assert!(std::fs::read(root.join("ISO/Rumen.iso")).unwrap() == fixtures::after());
        // A packed game becomes a plain one under a name no other game has, and goes.
        let view = core.plan_patch(&named, "ISO/Packed.cso", &english).unwrap();
        assert_eq!((view.beside.as_str(), view.instead.as_str()), ("Packed (patched).iso", "Packed (2).iso"));
        let (send, events) = mpsc::channel();
        core.start_patch(&named, view.id, 0, true, move |p| drop(send.send(p))).unwrap();
        assert_eq!(wait(&events).state, State::Done);
        assert_eq!(list_names(&core, &named, "ISO"), ["Packed (2).iso", "Packed.iso", "Rumen (patched).iso", "Rumen.iso"]);
        assert!(std::fs::read(root.join("ISO/Packed (2).iso")).unwrap() == fixtures::after());
        assert_eq!(std::fs::read(root.join("ISO/Packed.iso")).unwrap(), b"another game that has this name");
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn arks_list_of_games_is_shown_when_it_is_wrong_and_repaired_when_asked() {
        let root = make_stick("core-isocache");
        let game = iso(Some((&sfo(&[("TITLE", "Dissidia")], &[("HRKGMP_VER", 1)]), None)), false);
        put(&root, "ISO/Dissidia.iso", &game);
        put(&root, "SEPLUGINS/PLUGINS.TXT", b"game, ms0:/SEPLUGINS/a.prx, on\r\n");
        let list = put(&root, isocache::REL, &iso_cache(&[("ms0:/ISO/Dissidia.iso", game.len() as u64, 0xdead_beef, true)]));
        let core = core_for(&root);
        let named = root.to_string_lossy().into_owned();
        let wrong = Some(isocache::View { entries: 1, games: vec!["Dissidia".into()] });
        assert_eq!(core.scan(&named).unwrap().iso_cache, wrong);

        // Nothing is written to the stick while it is checked.
        let before = std::fs::read(&list).unwrap();
        core.0.busy.store(CHECKING, Ordering::SeqCst);
        assert_eq!(core.repair_iso_cache(&named).unwrap_err(), CHECK_RUNNING);
        assert_eq!(core.delete(&named, &["ISO/Dissidia.iso".into()]).unwrap_err(), CHECK_RUNNING);
        assert_eq!(core.set_plugin_enabled(&named, "SEPLUGINS/PLUGINS.TXT", 0, false).unwrap_err(), CHECK_RUNNING);
        assert_eq!(core.start_check(&named, false, |_| {}).unwrap_err(), CHECK_RUNNING);
        assert!(core.busy());
        core.0.busy.store(IDLE, Ordering::SeqCst);
        assert!(std::fs::read(&list).unwrap() == before && root.join("ISO/Dissidia.iso").is_file());

        assert_eq!(core.repair_iso_cache(&named), Ok(1));
        assert_eq!(core.scan(&named).unwrap().iso_cache, None);
        assert_eq!(core.repair_iso_cache(&named), Ok(0));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_stick_is_checked_on_a_thread_of_its_own() {
        let root = make_stick("core-check");
        let size = 3 * check::PIECE + 5;
        put(&root, "ISO/Lumen Drift.iso", &vec![7u8; size as usize]);
        let core = core_for(&root);
        let named = root.to_string_lossy().into_owned();
        let (send, events) = mpsc::channel();
        core.start_check(&named, false, move |p| drop(send.send(p))).unwrap();
        let end = loop {
            let progress: check::Progress = events.recv_timeout(Duration::from_secs(20)).expect("the check ends");
            if progress.state != State::Running {
                break progress;
            }
        };
        assert_eq!((end.state, end.error), (State::Done, None));
        let report = end.report.unwrap();
        assert_eq!((report.compared, report.pieces, report.different, report.whole), (size, 4, 0, true));
        assert!(!core.busy());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_stick_that_is_there_is_worked_on() {
        let root = make_stick("core-only");
        let other = make_stick("core-other");
        let core = core_for(&root);
        let named = other.to_string_lossy().into_owned();
        assert!(core.scan(&named).is_err());
        assert!(core.delete(&named, &["ISO/x.iso".to_string()]).is_err());
        assert!(core.plan(&named, &[], None).is_err());
        assert_eq!(core.sticks().len(), 1);
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn raven_suite_is_told_the_games_of_each_stick_that_is_read() {
        crate::testkit::isolate();
        let root = make_stick("core-share");
        let image = |title: &str, id: &str| iso(Some((&sfo(&[("TITLE", title), ("DISC_ID", id)], &[]), None)), false);
        put(&root, "ISO/Lumen Drift (USA).iso", &image("Lumen Drift", "ULUS10041"));
        put(&root, "ISO/RPG/Amber Quest.cso", &cso(&image("Amber Quest", "ULES01432")));
        put(&root, "ISO/Lumen Drift (patched).iso", &image("Lumen Drift", "ULUS10041"));
        put(&root, "ISO/unknown.dax", b"DAX");
        put(&root, "PSP/GAME/SLUS00594/EBOOT.PBP", &pbp(&sfo(&[("TITLE", "Crash Racer"), ("CATEGORY", "ME"), ("DISC_ID", "SLUS00594")], &[]), None));
        // An app, a save and a plugin, each with a code in it: none of them is a game.
        put(&root, "PSP/GAME/Tool/EBOOT.PBP", &pbp(&sfo(&[("TITLE", "Tiny Tool"), ("CATEGORY", "MG"), ("DISC_ID", "UCJS10041")], &[]), None));
        put(&root, "PSP/SAVEDATA/ULUS10336SAVE/PARAM.SFO", &sfo(&[("TITLE", "Paper Kingdoms"), ("CATEGORY", "MS"), ("DISC_ID", "ULUS10336")], &[]));
        put(&root, "SEPLUGINS/NPJH50465.prx", b"prx");
        let (send, lists) = mpsc::channel();
        let core = Core::telling(Args { stick: Some(root.clone()), ..Args::default() }, send);
        let named = root.to_string_lossy().into_owned();
        let game = |id: &str, title: &str| share::Game { id: id.into(), title: title.into() };

        assert_eq!(core.scan(&named).unwrap().library.games.len(), 5);
        assert_eq!(lists.try_recv().unwrap(), [game("ULES01432", "Amber Quest"), game("SLUS00594", "Crash Racer"), game("ULUS10041", "Lumen Drift")]);
        // Each look at the stick tells of it, once.
        core.delete(&named, &["ISO/RPG/Amber Quest.cso".to_string()]).unwrap();
        core.scan(&named).unwrap();
        assert_eq!(lists.try_recv().unwrap(), [game("SLUS00594", "Crash Racer"), game("ULUS10041", "Lumen Drift")]);
        assert!(lists.try_recv().is_err());

        // A stick that is pulled out shows nothing, and nothing is told of it.
        std::fs::remove_dir_all(&root).unwrap();
        assert!(core.scan(&named).unwrap().library.games.is_empty());
        assert!(lists.try_recv().is_err());
    }

    #[test]
    fn dropped_addresses_become_paths() {
        assert_eq!(local_path("/home/me/Downloads/a b.iso"), PathBuf::from("/home/me/Downloads/a b.iso"));
        assert_eq!(local_path("file:///home/me/Downloads/Lumen%20Drift%20(USA).iso"), PathBuf::from("/home/me/Downloads/Lumen Drift (USA).iso"));
        assert_eq!(local_path("file://localhost/home/me/caf%C3%A9%2C%25.zip"), PathBuf::from("/home/me/café,%.zip"));
        if cfg!(windows) {
            assert_eq!(local_path("file:///C:/Users/me/a%20b.iso"), PathBuf::from("C:/Users/me/a b.iso"));
            assert_eq!(local_path("C:\\Users\\me\\a.iso"), PathBuf::from("C:\\Users\\me\\a.iso"));
        }
    }

    #[test]
    fn a_dropped_file_address_is_planned_like_its_path() {
        let from = scratch("core-uri-from");
        let root = make_stick("core-uri-to");
        put(&from, "Road Songs/01 Dust.mp3", b"la");
        let core = core_for(&root);
        let named = root.to_string_lossy().into_owned();
        let folder = from.join("Road Songs").to_string_lossy().replace('\\', "/");
        let address = format!("file://{}{}", if folder.starts_with('/') { "" } else { "/" }, folder.replace(' ', "%20"));
        let plan = core.plan(&named, &[address], None).unwrap();
        assert_eq!(plan.items.iter().map(|i| (i.name.as_str(), i.folder.as_str())).collect::<Vec<_>>(), [("Road Songs", "MUSIC")]);
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(size_text(0), "0 KB");
        assert_eq!(size_text(12 * 1024), "12 KB");
        assert_eq!(size_text(1536 * 1024), "1.5 MB");
        assert_eq!(size_text(320 * 1024 * 1024), "320 MB");
        assert_eq!(size_text(1_503_238_553), "1.4 GB");
    }

    #[test]
    fn a_patched_game_needs_its_room_before_anything_is_deleted() {
        const GB: u64 = 1024 * 1024 * 1024;
        assert_eq!(no_room(GB, GB, true), None);
        assert_eq!(no_room(GB, 3 * GB, false), None);
        assert_eq!(no_room(2 * GB, GB / 2, false).as_deref(), Some("There is not enough room on the PSP for the patched game: 1.5 GB more is needed."));
        assert_eq!(
            no_room(2 * GB, GB, true).as_deref(),
            Some("There is not enough room on the PSP for the patched game: 1.0 GB more is needed. The unpatched game is only deleted once the patched one is complete, so there has to be room for both.")
        );
    }
}
