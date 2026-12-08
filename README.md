# PSP-Manager

A file manager for the PSP, for Windows. It shows what is on the PSP's memory stick as games,
homebrew, saves, plugins, music, pictures and videos, with their titles and icons, in place of the
folders File Explorer shows. Drop files on its window and each goes where the PSP looks for it:
an ISO to `ISO`, a save to `PSP/SAVEDATA`, a plugin to `SEPLUGINS` and into the plugin list.

Part of Raven Suite (the app called **Manage** in the hub).

![The overview: how full the memory stick is, where to drop files, and what is on it](docs/screenshots/overview.png)

| File | Runs on |
|---|---|
| `PSP-Manager.exe` | Windows 10 / 11, 64-bit. One file, nothing to install. It needs WebView2, which is part of Windows 11 and of an up-to-date Windows 10 |

The program is on the [releases page](https://github.com/ryukinouu/raven-suite-releases/releases)
(the release named PSP-Manager), and Raven Suite installs it for you.

## Using it

1. Connect the PSP with its USB cable and open **Settings → USB Connection** on it. PSP-Manager
   finds it by itself. A memory stick in a card reader is found too.
2. Look around: **Games**, **Homebrew**, **Saves**, **Plugins**, **Music**, **Pictures**,
   **Videos**, **Themes**, and **All files** for the plain folders. Each thing can be shown in File
   Explorer, copied to the computer, or deleted (after a question; a memory stick has no Recycle
   Bin).
3. Drop files or folders anywhere on the window, or use **Add to PSP**. PSP-Manager shows a plan:
   what each thing is and where it will go. Nothing is copied until you press **Copy**. In the
   plan, each row can be sent to another folder or left out.

![Games, shown with the titles and icons that are inside them](docs/screenshots/games.png)

### What goes where

| Dropped | Recognised by | Goes to |
|---|---|---|
| A PSP game: `.iso`, `.cso`, `.zso`, `.dax`, `.jso` | The disc's own `PSP_GAME/PARAM.SFO` (for ISO, CSO and ZSO, which gives the title and the icon) | `ISO` |
| A UMD film as a disc image | Its `UMD_VIDEO` folder | `ISO/VIDEO` |
| A homebrew app, a PS1 game or a PlayStation Store game: a folder with `EBOOT.PBP` in it | The category in the program's `PARAM.SFO` | `PSP/GAME/<its folder>` |
| The same as a `.pbp` file on its own | The same | `PSP/GAME/<a folder named after it>/EBOOT.PBP` |
| A save: a folder with `PARAM.SFO` | The category "save data" | `PSP/SAVEDATA/<its folder>` |
| A plugin: `.prx`, or a folder that holds them | The file's ending | `SEPLUGINS`, and a line in the plugin list |
| Music, pictures, videos (a file or a folder of them) | The files' endings | `MUSIC`, `PICTURE`, `VIDEO` |
| A theme: `.ptf`, `.ctf` | The file's ending | `PSP/THEME` |
| A `.zip` of any of these | Looking inside | What is recognised is unpacked to its place; the zip itself and the rest of what is in it (a readme, a cover) are not copied |

What is not recognised is not copied unless you choose a folder for it in the plan. A disc image
that is not a PSP game, a `.rar` or a `.7z` is named as such (unpack those first). A system
software update is pointed out, because running one can remove custom firmware.

![The plan for a drop: what each thing is, where it goes, and what it replaces](docs/screenshots/plan.png)

**Recognising files can be switched off** (Settings, or the switch in the plan). Then what is
dropped is copied as it is, into the folder open in **All files** or the one chosen in the plan.

### Plugins

![The plugin list with a switch for each plugin](docs/screenshots/plugins.png)

The **Plugins** page shows every line of the PSP's plugin list with a switch, and the plugin files
that are in no list yet. PSP-Manager reads and writes the lists of the custom firmware itself:

- **ARK-4**: `SEPLUGINS/PLUGINS.TXT`, lines such as `game, ms0:/SEPLUGINS/x.prx, on`.
- **PRO, ME and LME**: `seplugins/game.txt`, `vsh.txt` and `pops.txt`, lines such as
  `ms0:/seplugins/x.prx 1`.

It sees which kind a memory stick has from what is on it; where a stick does not show it, it asks.
A new plugin is added for games unless its name says it is for the home screen; the plan lets you
choose (games, everywhere, the home screen, PS1 games). Comments and lines it does not understand
are left exactly as they are. The first time it changes a list, it keeps the list as it was beside
it, with `.psp-manager-backup` at the end of the name. A plugin list that comes inside a download
is never copied over the PSP's own.

## What it does to the PSP

- It only reads and writes the memory stick, like File Explorer does. It cannot reach the PSP's
  internal flash.
- It shows the plan before a copy and asks before a delete.
- A file is written beside its destination under another name and moved into place when it is
  complete, so a copy that fails or is stopped leaves what was there before.
- The folders the PSP is built around (`PSP`, `PSP/GAME`, `PSP/SAVEDATA`, `ISO`, `SEPLUGINS` and
  the like) and ARK-4's own folder in `SAVEDATA` cannot be deleted from the app.
- A file of 4 GB or more is refused on a FAT32 stick, which cannot hold one.

## Limits

- Archives: `.zip` only. `.rar` and `.7z` have to be unpacked first.
- `.dax` and `.jso` games are recognised by their ending; their titles and icons are not read.
- Nothing is renamed or moved inside the stick; use **Show in File Explorer** for that.
- A memory stick has to have a `PSP` folder to be found (the PSP makes one when it formats a
  stick).
- Settings are kept in `%APPDATA%\PSP-Manager\settings.json`.

## Building and testing

Git Bash; Node, and Rust with cargo in `~/.cargo/bin`.

```sh
npm install
npm run check && npm test                 # types, interface tests
(cd src-tauri && cargo test)              # the core: formats, recognising, plugin lists, copying
npm run tauri dev                         # the app with live reload
npm run dev                               # the interface alone in a browser, with sample data
npm run exe                               # out/PSP-Manager.exe
npm run e2e                               # the built program from end to end, on a stand-in stick
npm run shots                             # retake this page's pictures
```

No PSP is needed for any of these. The tests use made-up files only (`src-tauri/src/testkit.rs`).
To try the app by hand on a stand-in memory stick:

```sh
(cd src-tauri && PSP_MANAGER_STAND_IN=C:/somewhere cargo test stand_in -- --ignored)
out/PSP-Manager.exe --stick C:/somewhere/stick      # then drop things from C:/somewhere/downloads
```

`npm run e2e` does the same by itself and then works the real window through WebView2's debugging
port: it reads each page, drops files, copies, switches plugins and deletes, and checks the stick
after each step. Two things it cannot do, which are for a person to try: dragging from File
Explorer (the drop is handed to the window directly) and the folder dialogs.

`--stick FOLDER` uses a folder as the memory stick and looks for no other; `--drop PATH` plans a
path as if it had been dropped; `--offscreen` keeps the window off the screen.

## How it is made

Tauri 2 (Rust) with a Svelte 5 interface, in Raven Suite's look (`src/theme.css` is the hub's).

| Where | What |
|---|---|
| `src-tauri/src/sfo.rs`, `pbp.rs`, `disc.rs` | The PSP's formats: `PARAM.SFO`, `EBOOT.PBP`, ISO 9660 and the packed CSO and ZSO |
| `source.rs`, `classify.rs` | What was dropped (files, folders, zips), and what each thing is |
| `transfer.rs` | The plan, and the copy with its progress |
| `plugins.rs` | The plugin lists |
| `library.rs`, `stick.rs` | What is on a stick; finding sticks; paths that cannot leave the stick |
| `core.rs`, `commands.rs`, `lib.rs` | The app's state, what the window can ask of it, and startup |
| `src/lib/*.svelte`, `store.svelte.ts` | The window: pages, the plan, the progress bar |
| `src/lib/demo.ts` | A stand-in for the core with sample data, for the browser preview and the pictures |
| `tools/make_icon.py` | The app's icon: its tile in the hub |

A release is `PSP-Manager.exe` in the public `ryukinouu/raven-suite-releases`, tagged
`manage-vX.Y.Z`, with the notes from `release-notes/`.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
