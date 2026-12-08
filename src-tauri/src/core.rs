//! The app without its window: which memory sticks there are, what is on them, and the changes
//! the user asks for. The window's commands (commands.rs) call into this.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::cli::Args;
use crate::library::{self, Cache, Entry, Library};
use crate::plugins::{self, Place, Style};
use crate::settings::{self, Settings};
use crate::stick::{self, Stick};
use crate::transfer::{self, Batch, Decision, PlanItem, Planned, Progress, State};

struct StoredPlan {
    id: u64,
    root: PathBuf,
    items: Vec<Planned>,
}

struct Inner {
    settings: Mutex<Settings>,
    cache: Cache,
    plan: Mutex<Option<StoredPlan>>,
    next_plan: AtomicU64,
    cancel: AtomicBool,
    busy: AtomicBool,
    /// The one folder to use as the stick (`--stick`); then no drive is looked for.
    fixed: Option<PathBuf>,
    /// Paths given with `--drop`, until the window takes them.
    drops: Mutex<Vec<String>>,
}

#[derive(Clone)]
pub struct Core(Arc<Inner>);

/// A stick with all that is on it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub stick: Stick,
    pub library: Library,
}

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
        Core(Arc::new(Inner {
            settings: Mutex::new(settings::load()),
            cache: Cache::default(),
            plan: Mutex::new(None),
            next_plan: AtomicU64::new(1),
            cancel: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            fixed: args.stick,
            drops: Mutex::new(args.drops),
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
            if stick::looks_like_one(&path) && !found.iter().any(|s| s.root.eq_ignore_ascii_case(&folder)) {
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
            if !settings.folders.iter().any(|f| f.eq_ignore_ascii_case(&text)) {
                settings.folders.push(text.clone());
            }
        })?;
        Ok(stick::describe(folder, true))
    }

    pub fn forget_folder(&self, root: &str) -> Result<(), String> {
        self.change_settings(|settings| settings.folders.retain(|f| !f.eq_ignore_ascii_case(root)))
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
        Ok(Scan { library: library::scan(&root, self.style(&root), &self.0.cache), stick: self.describe(&root) })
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

    pub fn delete(&self, named: &str, rels: &[String]) -> Result<(), String> {
        let root = self.root(named)?;
        rels.iter().try_for_each(|rel| library::delete(&root, rel))
    }

    pub fn set_plugin_enabled(&self, named: &str, list: &str, line: usize, enabled: bool) -> Result<(), String> {
        plugins::set_enabled(&self.root(named)?, list, line, enabled).map_err(|e| format!("The plugin list could not be changed: {e}"))
    }

    pub fn remove_plugin_line(&self, named: &str, list: &str, line: usize) -> Result<(), String> {
        plugins::remove_line(&self.root(named)?, list, line).map_err(|e| format!("The plugin list could not be changed: {e}"))
    }

    /// Puts a plugin file that is on the stick into the plugin list.
    pub fn add_plugin(&self, named: &str, rel: &str, place: Place) -> Result<(), String> {
        let root = self.root(named)?;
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
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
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
        if self.0.busy.swap(true, Ordering::SeqCst) {
            return Err("A copy is already running.".into());
        }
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
            core.0.busy.store(false, Ordering::SeqCst);
            debug_assert!(state != State::Running);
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

    /// Copies things from the stick into a folder of this computer.
    pub fn start_copy_out(&self, named: &str, rels: &[String], dest: &Path, report: impl FnMut(Progress) + Send + 'static) -> Result<(), String> {
        let batches = transfer::batches_out(&self.root(named)?, rels, dest)?;
        self.start(batches, true, report)
    }

    pub fn cancel(&self) {
        self.0.cancel.store(true, Ordering::SeqCst);
    }

    pub fn busy(&self) -> bool {
        self.0.busy.load(Ordering::SeqCst)
    }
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
    use crate::testkit::{iso, put, scratch, sfo, stick as make_stick, zip};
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

        let decisions: Vec<Decision> = plan.items.iter().map(|i| Decision { id: i.id, skip: i.skip, folder: None, place: i.place }).collect();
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
    fn sizes_read_well() {
        assert_eq!(size_text(0), "0 KB");
        assert_eq!(size_text(12 * 1024), "12 KB");
        assert_eq!(size_text(1536 * 1024), "1.5 MB");
        assert_eq!(size_text(320 * 1024 * 1024), "320 MB");
        assert_eq!(size_text(1_503_238_553), "1.4 GB");
    }
}
