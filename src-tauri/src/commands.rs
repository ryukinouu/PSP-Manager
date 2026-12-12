//! What the window can ask of the app. Each command is a thin wrapper around core.rs; work
//! that reads or writes the memory stick runs off the window's thread, so the window never
//! freezes while a slow stick answers.

use std::path::PathBuf;

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::DialogExt;

use crate::core::{Core, PatchView, PlanView, Scan};
use crate::library::Entry;
use crate::plugins::{Place, Style};
use crate::stick::Stick;
use crate::transfer::Decision;

async fn off_thread<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    version: &'static str,
    /// The system the app runs on: `windows`, `macos` or `linux`.
    system: &'static str,
    /// What its file manager is called: `File Explorer`, `Finder`, `the file manager`.
    file_manager: &'static str,
    sticks: Vec<Stick>,
    /// Whether dropped files are recognised and sorted (the setting).
    recognise: bool,
    /// A copy is running (the window was reloaded in the middle of one).
    busy: bool,
}

#[tauri::command]
pub async fn get_state(core: State<'_, Core>) -> Result<AppState, String> {
    let core = core.inner().clone();
    off_thread(move || {
        Ok(AppState {
            version: env!("CARGO_PKG_VERSION"),
            system: std::env::consts::OS,
            file_manager: crate::os::FILE_MANAGER,
            sticks: core.sticks(),
            recognise: core.settings().recognise,
            busy: core.busy(),
        })
    })
    .await
}

#[tauri::command]
pub async fn scan(core: State<'_, Core>, root: String) -> Result<Scan, String> {
    let core = core.inner().clone();
    off_thread(move || core.scan(&root)).await
}

#[tauri::command]
pub async fn list_dir(core: State<'_, Core>, root: String, rel: String) -> Result<Vec<Entry>, String> {
    let core = core.inner().clone();
    off_thread(move || core.list(&root, &rel)).await
}

/// Asks for a folder to use as a memory stick. `None` if the user closed the dialog.
#[tauri::command]
pub async fn open_folder(app: AppHandle, core: State<'_, Core>) -> Result<Option<Stick>, String> {
    let core = core.inner().clone();
    let dialog = app.dialog().file().set_title("Choose a memory stick folder (it has a PSP folder in it)");
    off_thread(move || match dialog.blocking_pick_folder().and_then(|folder| folder.into_path().ok()) {
        Some(folder) => core.add_folder(&folder).map(Some),
        None => Ok(None),
    })
    .await
}

#[tauri::command]
pub async fn forget_folder(core: State<'_, Core>, root: String) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.forget_folder(&root)).await
}

/// Asks for files (or, with `folders`, folders) to add. Empty if the user closed the dialog.
#[tauri::command]
pub async fn pick(app: AppHandle, folders: bool) -> Result<Vec<String>, String> {
    let dialog = app.dialog().file().set_title(if folders { "Add folders to the PSP" } else { "Add files to the PSP" });
    off_thread(move || {
        let picked = if folders { dialog.blocking_pick_folders() } else { dialog.blocking_pick_files() };
        Ok(picked.unwrap_or_default().into_iter().filter_map(|path| path.into_path().ok()).map(|path| path.to_string_lossy().into_owned()).collect())
    })
    .await
}

#[tauri::command]
pub fn take_drops(core: State<'_, Core>) -> Vec<String> {
    core.take_drops()
}

#[tauri::command]
pub async fn plan_add(core: State<'_, Core>, root: String, paths: Vec<String>, here: Option<String>) -> Result<PlanView, String> {
    let core = core.inner().clone();
    off_thread(move || core.plan(&root, &paths, here.as_deref())).await
}

#[tauri::command]
pub async fn start_add(app: AppHandle, core: State<'_, Core>, root: String, plan: u64, decisions: Vec<Decision>) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.start_add(&root, plan, &decisions, move |progress| drop(app.emit("transfer", progress)))).await
}

/// Asks for the patch to apply to a game that is on the PSP: a patch file, or an archive that
/// holds one. `None` if the user closed the dialog.
#[tauri::command]
pub async fn pick_patch(app: AppHandle) -> Result<Option<String>, String> {
    let dialog = app
        .dialog()
        .file()
        .set_title("Choose the patch for this game")
        .add_filter("Patches (xdelta, BPS, PPF) and archives with one", &["xdelta", "xdelta3", "vcdiff", "delta", "bps", "ppf", "zip", "7z"])
        .add_filter("All files", &["*"]);
    off_thread(move || Ok(dialog.blocking_pick_file().and_then(|path| path.into_path().ok()).map(|path| path.to_string_lossy().into_owned()))).await
}

/// Looks at a patch for a game that is on the PSP. Nothing is written yet.
#[tauri::command]
pub async fn plan_patch(core: State<'_, Core>, root: String, rel: String, path: String) -> Result<PatchView, String> {
    let core = core.inner().clone();
    off_thread(move || core.plan_patch(&root, &rel, &PathBuf::from(path))).await
}

#[tauri::command]
pub async fn start_patch(app: AppHandle, core: State<'_, Core>, root: String, plan: u64, patch: usize, replace: bool) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.start_patch(&root, plan, patch, replace, move |progress| drop(app.emit("transfer", progress)))).await
}

/// Asks where on this computer to copy things from the PSP, and starts the copy. False if the
/// user closed the dialog.
#[tauri::command]
pub async fn copy_out(app: AppHandle, core: State<'_, Core>, root: String, rels: Vec<String>) -> Result<bool, String> {
    let core = core.inner().clone();
    let dialog = app.dialog().file().set_title("Copy to this folder on your computer");
    off_thread(move || {
        let Some(dest) = dialog.blocking_pick_folder().and_then(|folder| folder.into_path().ok()) else { return Ok(false) };
        core.start_copy_out(&root, &rels, &dest, move |progress| drop(app.emit("transfer", progress))).map(|()| true)
    })
    .await
}

/// Stops the copy or the check of the stick that is running.
#[tauri::command]
pub fn cancel_transfer(core: State<'_, Core>) {
    core.cancel();
}

/// Checks the memory stick: what is on it is read twice and compared (check.rs), a quick
/// check's sample or with `full` all of it. How far it is, and at the end what was found, come
/// as `check` events.
#[tauri::command]
pub async fn start_check(app: AppHandle, core: State<'_, Core>, root: String, full: bool) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.start_check(&root, full, move |progress| drop(app.emit("check", progress)))).await
}

/// Sets right the wrong entries of ARK-4's list of games (isocache.rs); how many there were.
#[tauri::command]
pub async fn repair_iso_cache(core: State<'_, Core>, root: String) -> Result<usize, String> {
    let core = core.inner().clone();
    off_thread(move || core.repair_iso_cache(&root)).await
}

#[tauri::command]
pub async fn delete_items(core: State<'_, Core>, root: String, rels: Vec<String>) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.delete(&root, &rels)).await
}

#[tauri::command]
pub async fn set_plugin_enabled(core: State<'_, Core>, root: String, list: String, line: usize, enabled: bool) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.set_plugin_enabled(&root, &list, line, enabled)).await
}

#[tauri::command]
pub async fn remove_plugin_line(core: State<'_, Core>, root: String, list: String, line: usize) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.remove_plugin_line(&root, &list, line)).await
}

#[tauri::command]
pub async fn add_plugin(core: State<'_, Core>, root: String, rel: String, place: Place) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.add_plugin(&root, &rel, place)).await
}

#[tauri::command]
pub async fn set_plugin_style(core: State<'_, Core>, root: String, style: Style) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.set_plugin_style(&root, style)).await
}

#[tauri::command]
pub async fn set_recognise(core: State<'_, Core>, on: bool) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || core.set_recognise(on)).await
}

/// Shows something on the stick in the file manager (File Explorer, Finder, or the Linux
/// desktop's): a folder opened, a file selected.
#[tauri::command]
pub async fn reveal(core: State<'_, Core>, root: String, rel: String) -> Result<(), String> {
    let core = core.inner().clone();
    off_thread(move || crate::os::reveal(&core.path(&root, &rel)?)).await
}
