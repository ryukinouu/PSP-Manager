// Typed wrappers for the Rust core's commands (src-tauri/src/commands.rs) and events.
//
// `npm run dev` opened in a plain browser has no core; a stand-in (demo.ts) answers instead, so
// the interface can be worked on, and its pictures taken, without building the app. A release
// build leaves it out.

import { convertFileSrc, invoke as coreInvoke } from '@tauri-apps/api/core'
import { listen as coreListen, type UnlistenFn } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import type { AppState, CheckProgress, Decision, Entry, PatchPlan, Place, Plan, Progress, Scan, Stick, Style } from './types.ts'

const demo = import.meta.env.DEV && !('__TAURI_INTERNALS__' in window) ? await import('./demo.ts') : null

const invoke = <T>(command: string, args?: Record<string, unknown>): Promise<T> =>
  demo ? demo.invoke<T>(command, args) : coreInvoke<T>(command, args)
const listen = <T>(event: string, fn: (payload: T) => void): Promise<UnlistenFn> =>
  demo ? demo.listen<T>(event, fn) : coreListen<T>(event, (e) => fn(e.payload))

export const getState = () => invoke<AppState>('get_state')
/** Everything on a stick, and the stick's room as it is now. */
export const scan = (root: string) => invoke<Scan>('scan', { root })
export const listDir = (root: string, rel: string) => invoke<Entry[]>('list_dir', { root, rel })

/** Asks for a folder to use as a memory stick; null if the user closed the dialog. */
export const openFolder = () => invoke<Stick | null>('open_folder')
export const forgetFolder = (root: string) => invoke<void>('forget_folder', { root })
/** Asks for files or folders to add; empty if the user closed the dialog. */
export const pick = (folders: boolean) => invoke<string[]>('pick', { folders })
/** Paths given on the command line to try a drop with. */
export const takeDrops = () => invoke<string[]>('take_drops')

/** What each dropped thing is and where it would go. `here`: the folder open in the Files page. */
export const planAdd = (root: string, paths: string[], here: string | null) => invoke<Plan>('plan_add', { root, paths, here })
export const startAdd = (root: string, plan: number, decisions: Decision[]) => invoke<void>('start_add', { root, plan, decisions })
/** Asks for the patch to apply to a game on the PSP; null if the user closed the dialog. */
export const pickPatch = () => invoke<string | null>('pick_patch')
/** Whether the patch at `path` (or one inside that archive) fits the game, and what applying it
 *  would make. Nothing is written yet. */
export const planPatch = (root: string, rel: string, path: string) => invoke<PatchPlan>('plan_patch', { root, rel, path })
/** Patches the game. `replace`: the unpatched game is deleted once the patched one is complete. */
export const startPatch = (root: string, plan: number, patch: number, replace: boolean) => invoke<void>('start_patch', { root, plan, patch, replace })
/** Asks where to, then copies from the PSP to the computer. False if the user closed the dialog. */
export const copyOut = (root: string, rels: string[]) => invoke<boolean>('copy_out', { root, rels })
/** Stops the copy, or the check of the stick, that is running. */
export const cancelTransfer = () => invoke<void>('cancel_transfer')
/** Reads what is on the stick twice and compares; `full`: all of it, not a quick check's sample.
 *  How far it is comes from `onCheck`. Nothing is written to the stick. */
export const startCheck = (root: string, full: boolean) => invoke<void>('start_check', { root, full })
/** Sets right the wrong entries of ARK-4's list of games; how many there were. */
export const repairIsoCache = (root: string) => invoke<number>('repair_iso_cache', { root })

export const deleteItems = (root: string, rels: string[]) => invoke<void>('delete_items', { root, rels })
export const setPluginEnabled = (root: string, list: string, line: number, enabled: boolean) =>
  invoke<void>('set_plugin_enabled', { root, list, line, enabled })
export const removePluginLine = (root: string, list: string, line: number) => invoke<void>('remove_plugin_line', { root, list, line })
export const addPlugin = (root: string, rel: string, place: Place) => invoke<void>('add_plugin', { root, rel, place })
export const setPluginStyle = (root: string, style: Style) => invoke<void>('set_plugin_style', { root, style })
export const setRecognise = (on: boolean) => invoke<void>('set_recognise', { on })
export const reveal = (root: string, rel: string) => invoke<void>('reveal', { root, rel })

export const onSticks = (fn: (sticks: Stick[]) => void) => listen<Stick[]>('sticks', fn)
export const onTransfer = (fn: (progress: Progress) => void) => listen<Progress>('transfer', fn)
export const onCheck = (fn: (progress: CheckProgress) => void) => listen<CheckProgress>('check', fn)

export type DropEvent = { type: 'over' | 'leave' } | { type: 'drop'; paths: string[] }

/** Files dragged from the file manager: `over` while they are above the window, `drop` with
 *  their paths when they are let go, `leave` when they are taken away. */
export const onFileDrop = (fn: (event: DropEvent) => void): Promise<UnlistenFn> =>
  demo
    ? demo.listen<DropEvent>('drop', fn)
    : getCurrentWebview().onDragDropEvent((e) => {
        if (e.payload.type === 'drop') fn({ type: 'drop', paths: e.payload.paths })
        else if (e.payload.type === 'leave') fn({ type: 'leave' })
        else fn({ type: 'over' })
      })

/** Where the core answers for pictures: `http://pspimg.localhost/` on Windows, `pspimg://localhost/`
 *  on Linux and macOS (src-tauri/src/lib.rs). */
const pictures = demo ? '' : convertFileSrc('', 'pspimg')

/** The address of the picture for something on the stick: a game's icon, a save's, a photo.
 *  `version` changes when the file does, so an old picture is not shown for a new file. */
export const imageUrl = (root: string, rel: string, version: number) =>
  demo ? demo.imageUrl(rel) : `${pictures}?root=${encodeURIComponent(root)}&rel=${encodeURIComponent(rel)}&v=${version}`
