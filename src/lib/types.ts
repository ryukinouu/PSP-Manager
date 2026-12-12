// What the Rust core sends and takes (src-tauri/src: stick.rs, library.rs, plugins.rs,
// transfer.rs, check.rs, isocache.rs, core.rs, commands.rs). Keep the two in step.

/** A memory stick, or a folder used as one. `root` is also its name in every command. */
export interface Stick {
  root: string
  name: string
  /** `D:`, the volume's folder (`/media/me/PSP`, `/Volumes/PSP`) or the folder's path. */
  place: string
  folder: boolean
  total: number
  free: number
  fat32: boolean
}

/** One thing on the stick: a game, an app, a save, a song. */
export interface Item {
  /** Its file or folder, as a path inside the stick. */
  rel: string
  title: string
  detail: string
  tag: string
  size: number
  /** Seconds since 1970. */
  modified: number
  icon: boolean
  folder: boolean
  /** The PSP needs it; it cannot be deleted here. */
  locked: boolean
}

/** Where a plugin runs, as the user chooses it. */
export type Place = 'game' | 'everywhere' | 'home' | 'ps1'
/** The kind of plugin list a custom firmware reads. */
export type Style = 'ark' | 'classic'

export interface PluginEntry {
  list: string
  line: number
  name: string
  path: string
  runlevel: string
  /** The runlevel in words. */
  place: string
  enabled: boolean
  rel: string | null
  missing: boolean
  size: number
}

export interface Unlisted {
  rel: string
  name: string
  size: number
  guess: Place
}

export interface Plugins {
  style: Style | null
  /** The stick does not show which kind of list its firmware reads. */
  unsure: boolean
  entries: PluginEntry[]
  unlisted: Unlisted[]
}

export interface Library {
  games: Item[]
  homebrew: Item[]
  saves: Item[]
  plugins: Plugins
  music: Item[]
  pictures: Item[]
  videos: Item[]
  themes: Item[]
}

/** ARK-4's list of games (PSP/SYSTEM/ISOCACHE.BIN), when some of its entries are wrong. */
export interface IsoCache {
  /** How many entries are wrong, and the games they are for, by title. */
  entries: number
  games: string[]
}

export interface Scan {
  stick: Stick
  library: Library
  isoCache: IsoCache | null
}

/** One entry of a folder, in the plain view of the stick. */
export interface Entry {
  name: string
  rel: string
  folder: boolean
  size: number
  modified: number
  locked: boolean
}

export type Kind =
  | 'game'
  | 'umd-video'
  | 'ps1'
  | 'psn'
  | 'homebrew'
  | 'save'
  | 'plugin'
  | 'music'
  | 'picture'
  | 'video'
  | 'theme'
  | 'patch'
  | 'unknown'

/** What is known of whether a patch is for a game before it is applied: it was tried and fits;
 *  it could not be tried yet (the game or the patch is inside an archive) and is tried when it
 *  is applied; or it brings nothing to check it by. */
export type Fit = 'fits' | 'untried' | 'unchecked'

/** A patch that was dropped with a game and can be applied to it on the way to the PSP. */
export interface PatchChoice {
  id: number
  name: string
  /** How large the patched game is. */
  size: number
  /** The patched game replaces a file that is on the PSP. */
  replaces: boolean
  fit: Fit
}

/** One row of the plan for a drop. */
export interface PlanItem {
  id: number
  name: string
  source: string
  kind: Kind
  what: string
  /** The folder on the PSP it goes into; empty for the stick's top folder or "nowhere yet". */
  folder: string
  size: number
  files: number
  replaces: number
  note: string | null
  problem: string | null
  /** It can be copied as it is into another folder instead. */
  movable: boolean
  place: Place | null
  skip: boolean
  /** For a game: the patches that can be applied to it, and the one applied unless the user
   *  says otherwise. */
  patches: PatchChoice[]
  patch: number | null
}

export interface Plan {
  id: number
  items: PlanItem[]
  free: number
  recognise: boolean
  style: Style | null
  styleUnsure: boolean
}

export interface Decision {
  id: number
  skip: boolean
  folder: string | null
  place: Place | null
  /** The patch to apply to a game on the way (one of its row's `patches`), if any. */
  patch: number | null
}

/** One patch among those chosen for a game that is on the PSP. */
export interface PatchOffer {
  id: number
  name: string
  size: number
  /** Only a patch that fits may take the game's place; with any other the game is kept. */
  fit: Fit
  /** Why it cannot be applied to this game, if it cannot. */
  problem: string | null
}

/** What patching a game on the PSP would do, shown before anything is written. */
export interface PatchPlan {
  id: number
  title: string
  rel: string
  size: number
  patches: PatchOffer[]
  free: number
  /** The file the patched game becomes: beside the game, and in its place. */
  beside: string
  instead: string
}

export interface Progress {
  state: 'running' | 'done' | 'cancelled' | 'failed'
  done: number
  total: number
  /** The row being copied, its number (from 1) and how many there are. */
  item: string
  index: number
  count: number
  error: string | null
  /** From the PSP to the computer. */
  out: boolean
  /** The row is a game that is being patched. */
  patch: boolean
}

/** A file with pieces that read differently, or could not be read, in a check of the stick. */
export interface Faulty {
  rel: string
  /** Pieces that read differently, and the bytes in them; pieces that could not be read. */
  different: number
  differentBytes: number
  unreadable: number
}

/** What a check of the memory stick found: its files read twice, in pieces of 1 MiB, and
 *  compared. */
export interface CheckReport {
  /** Every piece of every file was to be read, not a quick check's sample. */
  full: boolean
  /** What was read is all there is on the stick. */
  whole: boolean
  /** Stopped before the end: the numbers are for what was read until then. */
  stopped: boolean
  /** What is on the stick: its files and their bytes. */
  files: number
  bytes: number
  /** Bytes read twice and compared, and in how many pieces. */
  compared: number
  pieces: number
  /** Pieces that read differently the second time, and the bytes in them. */
  different: number
  differentBytes: number
  /** Pieces that could not be read: the stick answered with an error. */
  unreadable: number
  /** Files that could not be opened, and so were not read. */
  skipped: number
  /** The files the faults are in, those with the most first, and how many more there were. */
  faulty: Faulty[]
  more: number
}

/** How far a check of the memory stick is. */
export interface CheckProgress {
  state: Progress['state']
  done: number
  total: number
  /** The file being read. */
  file: string
  full: boolean
  /** What was found, once the check has ended. */
  report: CheckReport | null
  error: string | null
}

export interface AppState {
  version: string
  /** The system the app runs on. */
  system: 'windows' | 'macos' | 'linux' | string
  /** What its file manager is called: "File Explorer", "Finder", "the file manager". */
  fileManager: string
  sticks: Stick[]
  recognise: boolean
  busy: boolean
}

/** The pages of the window. */
export type Section = 'games' | 'homebrew' | 'saves' | 'music' | 'pictures' | 'videos' | 'themes'
export type Page = 'overview' | Section | 'plugins' | 'files' | 'settings'
