//! PSP-Manager: shows what is on a PSP's memory stick, and puts what is dropped on it where it
//! belongs. See README.md at the repository root for how the parts fit together.

pub mod check;
pub mod classify;
pub mod cli;
mod commands;
pub mod core;
pub mod disc;
pub mod isocache;
pub mod library;
pub mod mounts;
pub mod patch;
pub mod pbp;
pub mod plugins;
pub mod settings;
pub mod sevenz;
pub mod sfo;
pub mod share;
pub mod source;
pub mod stick;
pub mod transfer;
#[cfg(unix)]
pub mod unix;
#[cfg(windows)]
pub mod win;

/// The calls that differ between Windows (win.rs) and Linux and macOS (unix.rs), under one
/// name: `os::space`, `os::reveal`, `os::unprotect`, `os::Uncached`, `os::FILE_MANAGER` and the
/// like.
pub mod os {
    #[cfg(unix)]
    pub use crate::unix::*;
    #[cfg(windows)]
    pub use crate::win::*;
}

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod standin;
#[cfg(test)]
mod testkit;

use std::time::Duration;

use tauri::http::{Request, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition};

use crate::core::Core;

// The theme's `--ink-0`, `--text-2` and `--ink-4` (src/theme.css), as `0xRRGGBB`: the window's
// title bar, its title and its border (on Windows; elsewhere the desktop draws the frame).
#[cfg_attr(not(windows), allow(dead_code))]
const CAPTION: u32 = 0x07080c;
#[cfg_attr(not(windows), allow(dead_code))]
const TEXT: u32 = 0xadb3c4;
#[cfg_attr(not(windows), allow(dead_code))]
const BORDER: u32 = 0x1e2330;

/// `%41` and the like back into the characters they stand for.
pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One value of a query such as `root=D%3A%5C&rel=ISO%2Fgame.iso`.
fn query_value(query: &str, name: &str) -> Option<String> {
    query.split('&').filter_map(|pair| pair.split_once('=')).find(|(key, _)| *key == name).map(|(_, value)| percent_decode(value))
}

/// Answers the window's requests for pictures (`http://pspimg.localhost/?root=..&rel=..` on
/// Windows, `pspimg://localhost/?root=..&rel=..` on Linux and macOS): a game's icon, a save's, a
/// photo. Only paths inside a memory stick are served.
fn picture(core: &Core, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let query = request.uri().query().unwrap_or("");
    let found = query_value(query, "root").zip(query_value(query, "rel")).and_then(|(root, rel)| core.image(&root, &rel));
    let response = match found {
        Some((bytes, kind)) => Response::builder().header("Content-Type", kind).header("Cache-Control", "max-age=600").body(bytes),
        None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
    };
    response.unwrap_or_default()
}

/// Tells the window when a memory stick appears or goes away.
fn watch_sticks(app: AppHandle, core: Core) {
    std::thread::spawn(move || {
        let roots = |core: &Core| core.sticks().into_iter().map(|stick| stick.root).collect::<Vec<_>>();
        let mut known = roots(&core);
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let now = roots(&core);
            if now != known {
                known = now;
                let _ = app.emit("sticks", core.sticks());
            }
        }
    });
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn run() {
    os::prepare_web_view();
    let args = cli::parse(std::env::args().skip(1));
    let offscreen = args.offscreen;
    let mut builder = tauri::Builder::default();
    if args.stick.is_none() {
        // One copy of the app: starting it again brings its window forward. A copy started on
        // a stand-in folder (a test) keeps to itself.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_window(app)));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("pspimg", |context, request, responder| {
            let core = context.app_handle().state::<Core>().inner().clone();
            // Reading an icon out of a disc image on a slow stick takes a moment.
            std::thread::spawn(move || responder.respond(picture(&core, &request)));
        })
        .setup(move |app| {
            let core = Core::new(args);
            app.manage(core.clone());
            if let Some(window) = app.get_webview_window("main") {
                #[cfg(windows)]
                if let Ok(hwnd) = window.hwnd() {
                    win::tint_frame(hwnd.0 as isize, CAPTION, TEXT, BORDER);
                }
                // Off the screen for automated runs where the system lets a window place itself
                // (Windows, macOS, X11); a Wayland desktop places windows itself.
                if offscreen {
                    let _ = window.set_position(PhysicalPosition::new(-30000, -30000));
                    let _ = window.show();
                } else {
                    show_window(app.handle());
                }
            }
            watch_sticks(app.handle().clone(), core);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::scan,
            commands::list_dir,
            commands::open_folder,
            commands::forget_folder,
            commands::pick,
            commands::take_drops,
            commands::plan_add,
            commands::start_add,
            commands::pick_patch,
            commands::plan_patch,
            commands::start_patch,
            commands::copy_out,
            commands::cancel_transfer,
            commands::start_check,
            commands::repair_iso_cache,
            commands::delete_items,
            commands::set_plugin_enabled,
            commands::remove_plugin_line,
            commands::add_plugin,
            commands::set_plugin_style,
            commands::set_recognise,
            commands::reveal,
        ])
        .run(tauri::generate_context!())
        .expect("PSP-Manager could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A colour of the theme, `--name: #rrggbb;`, as a number.
    fn theme(name: &str) -> u32 {
        let css = include_str!("../../src/theme.css");
        let start = css.find(&format!("{name}: #")).unwrap_or_else(|| panic!("{name} is not in theme.css"));
        u32::from_str_radix(&css[start + name.len() + 3..][..6], 16).unwrap()
    }

    #[test]
    fn the_frame_has_the_themes_colours() {
        assert_eq!(theme("--ink-0"), CAPTION);
        assert_eq!(theme("--text-2"), TEXT);
        assert_eq!(theme("--ink-4"), BORDER);
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["app"]["windows"][0]["backgroundColor"], format!("#{CAPTION:06x}"));
    }

    #[test]
    fn picture_addresses_are_read() {
        let query = "root=D%3A%5C&rel=ISO%2FLumen%20Drift%20%28USA%29.iso&v=3";
        assert_eq!(query_value(query, "root").as_deref(), Some("D:\\"));
        assert_eq!(query_value(query, "rel").as_deref(), Some("ISO/Lumen Drift (USA).iso"));
        assert_eq!(query_value(query, "missing"), None);
        assert_eq!(percent_decode("100%25 %zz caf%C3%A9"), "100% %zz café");
    }
}
