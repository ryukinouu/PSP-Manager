// What the Rust core sends and takes (src-tauri/src: stick.rs, library.rs, plugins.rs,
// transfer.rs, core.rs, commands.rs). Keep the two in step.

/** A memory stick, or a folder used as one. `root` is also its name in every command. */
export interface Stick {
  root: string
  name: string
  /** `D:` or the folder's path. */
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

export interface Scan {
  stick: Stick
  library: Library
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
  | 'unknown'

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
}

export interface Progress {
  state: 'running' | 'done' | 'cancelled' | 'failed'
  done: number
  total: number
  item: string
  index: number
  count: number
  error: string | null
  /** From the PSP to the computer. */
  out: boolean
}

export interface AppState {
  version: string
  sticks: Stick[]
  recognise: boolean
  busy: boolean
}

/** The pages of the window. */
export type Section = 'games' | 'homebrew' | 'saves' | 'music' | 'pictures' | 'videos' | 'themes'
export type Page = 'overview' | Section | 'plugins' | 'files' | 'settings'
