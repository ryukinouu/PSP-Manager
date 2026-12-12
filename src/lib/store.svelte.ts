// What the window knows and what it can do: the memory sticks, the one being shown and what is
// on it, the plan for a drop, the patch chosen for a game, the copy in progress, and the check
// of the stick. The pages read `app` and call these.

import * as api from './api.ts'
import { count } from './format.ts'
import type {
  CheckProgress,
  CheckReport,
  Decision,
  Entry,
  IsoCache,
  Item,
  Library,
  Page,
  PatchPlan,
  Place,
  Plan,
  Progress,
  Section,
  Stick,
  Style,
} from './types.ts'
import { confirm, errorText, toast } from './ui.svelte.ts'

export const app = $state({
  version: '',
  /** What the system's file manager is called (see format.ts: showIn). */
  fileManager: '',
  /** False until the core has answered for the first time. */
  ready: false,
  sticks: [] as Stick[],
  /** The stick being shown, and what is on it (null while it is read for the first time). */
  stick: null as Stick | null,
  library: null as Library | null,
  /** ARK-4's list of games on the stick, when some of its entries are wrong. */
  isoCache: null as IsoCache | null,
  repairing: false,
  loading: false,
  page: 'overview' as Page,
  /** The folder open in the Files page, as a path inside the stick, and what is in it. */
  folder: '',
  entries: null as Entry[] | null,
  /** Dropped files are recognised and sorted (the setting). */
  recognise: true,
  /** The plan being shown, or true while it is being worked out. */
  plan: null as Plan | null,
  planning: false,
  /** The paths of the plan being shown, to plan them again when the setting changes. */
  planned: [] as string[],
  /** The patch chosen for a game on the stick, being shown; true while it is looked at. */
  patching: null as PatchPlan | null,
  patchPlanning: false,
  transfer: null as Progress | null,
  /** The check of the stick that is running, and what the last one found: shown until it is
   *  closed, and its stick, for the Overview. */
  checking: null as CheckProgress | null,
  checkReport: null as CheckReport | null,
  lastCheck: null as { root: string; report: CheckReport } | null,
  /** Files are being dragged over the window. */
  dragging: false,
})

const failed = (e: unknown) => toast(errorText(e), 'error')

export function go(page: Page) {
  app.page = page
  if (page === 'files') void openFolder(app.folder)
}

/** The items of one of the pages that are lists of things. */
export function itemsOf(section: Section): Item[] {
  return app.library?.[section] ?? []
}

// ---- sticks -----------------------------------------------------------------------------------

function setSticks(sticks: Stick[]) {
  app.sticks = sticks
  const current = app.stick && sticks.find((s) => s.root === app.stick!.root)
  if (current) return
  // The stick that was shown is gone (the PSP left USB mode): show another, or the welcome.
  app.plan = null
  app.patching = null
  app.stick = null
  app.library = null
  app.isoCache = null
  app.entries = null
  app.folder = ''
  if (sticks.length > 0) void select(sticks[0].root)
}

export async function select(root: string) {
  const stick = app.sticks.find((s) => s.root === root)
  if (!stick) return
  app.stick = stick
  app.library = null
  app.isoCache = null
  app.entries = null
  app.folder = ''
  if (app.page === 'settings') app.page = 'overview'
  await refresh()
}

/** Reads the stick again: after every change, and when the user asks. */
export async function refresh() {
  const root = app.stick?.root
  if (!root) return
  app.loading = true
  try {
    const scan = await api.scan(root)
    if (app.stick?.root !== root) return
    app.stick = scan.stick
    app.library = scan.library
    app.isoCache = scan.isoCache
    if (app.page === 'files') await openFolder(app.folder)
  } catch (e) {
    failed(e)
    setSticks(await api.getState().then((s) => s.sticks))
  } finally {
    app.loading = false
  }
}

export async function openFolder(rel: string) {
  const root = app.stick?.root
  if (!root) return
  try {
    const entries = await api.listDir(root, rel)
    app.folder = rel
    app.entries = entries
  } catch (e) {
    // The folder is gone (deleted, or another stick): back to the top.
    if (rel !== '') await openFolder('')
    else failed(e)
  }
}

/** Asks for a folder to use as a memory stick, and shows it. */
export async function useFolder() {
  try {
    const stick = await api.openFolder()
    if (!stick) return
    setSticks((await api.getState()).sticks)
    await select(stick.root)
  } catch (e) {
    failed(e)
  }
}

export async function forgetFolder(root: string) {
  try {
    await api.forgetFolder(root)
    setSticks((await api.getState()).sticks)
  } catch (e) {
    failed(e)
  }
}

// ---- adding -----------------------------------------------------------------------------------

/** Why nothing else can be done with the stick now: a copy or a check of it is running. */
function busyText(): string | null {
  if (app.transfer?.state === 'running') return 'Wait for the copy that is running to finish.'
  if (app.checking) return 'The memory stick is being checked. Wait for the check to finish, or stop it.'
  return null
}

/** Plans a drop and shows the plan. Nothing is copied until the user agrees to it. */
export async function add(paths: string[]) {
  const root = app.stick?.root
  if (paths.length === 0) return
  if (!root) return toast('Connect your PSP first, then drop the files again.', 'error')
  const busy = busyText()
  if (busy) return toast(busy, 'error')
  app.planning = true
  try {
    app.plan = await api.planAdd(root, paths, app.page === 'files' ? app.folder : null)
    app.planned = paths
  } catch (e) {
    failed(e)
  } finally {
    app.planning = false
  }
}

/** Asks for files or folders with a dialog, then plans them like a drop. */
export async function pickAndAdd(folders: boolean) {
  try {
    await add(await api.pick(folders))
  } catch (e) {
    failed(e)
  }
}

export async function setRecognise(on: boolean) {
  try {
    await api.setRecognise(on)
    app.recognise = on
    // The plan on screen was made the other way: make it again.
    if (app.plan) await add(app.planned)
  } catch (e) {
    failed(e)
  }
}

/** Carries out the plan on screen. `style`: the kind of plugin list to write, where the user
 *  was asked because the stick does not show it. */
export async function startAdd(decisions: Decision[], style: Style | null) {
  const root = app.stick?.root
  const plan = app.plan
  if (!root || !plan) return
  app.plan = null
  try {
    if (style) await api.setPluginStyle(root, style)
    await api.startAdd(root, plan.id, decisions)
  } catch (e) {
    failed(e)
  }
}

export function cancelTransfer() {
  void api.cancelTransfer()
}

// ---- patching a game that is on the stick -----------------------------------------------------

/** The patching that is running: the game's title, and what the patched game is called if the
 *  unpatched one is kept. */
let patchRun: { title: string; beside: string | null } | null = null

/** Asks for a patch for a game on the stick (or takes the one at `path`), and shows what
 *  applying it would do. Nothing is written until the user agrees to it. */
export async function patchGame(rel: string, path?: string) {
  const root = app.stick?.root
  if (!root) return
  const busy = busyText()
  if (busy) return toast(busy, 'error')
  try {
    const picked = path ?? (await api.pickPatch())
    if (picked === null) return
    app.patchPlanning = true
    app.patching = await api.planPatch(root, rel, picked)
  } catch (e) {
    failed(e)
  } finally {
    app.patchPlanning = false
  }
}

/** Applies a patch of the plan on screen. `replace`: the unpatched game is deleted once the
 *  patched one is complete; otherwise the patched game is a new file beside it. */
export async function startPatch(patch: number, replace: boolean) {
  const root = app.stick?.root
  const plan = app.patching
  if (!root || !plan) return
  app.patching = null
  patchRun = { title: plan.title, beside: replace ? null : plan.beside }
  try {
    await api.startPatch(root, plan.id, patch, replace)
  } catch (e) {
    patchRun = null
    failed(e)
  }
}

function onTransfer(progress: Progress) {
  if (progress.state === 'running') {
    app.transfer = progress
    return
  }
  const patched = patchRun
  patchRun = null
  if (progress.state === 'done') {
    if (patched) toast(patched.beside ? `Patched ${patched.title}. It is on the PSP as ${patched.beside}; the unpatched game is still there.` : `Patched ${patched.title}.`)
    else toast(progress.out ? `Copied ${count(progress.count, 'thing')} to your computer.` : `Added ${count(progress.count, 'thing')} to the PSP.`)
  } else if (progress.state === 'cancelled') {
    toast(patched ? 'The patching was stopped. The game is as it was.' : 'The copy was stopped. What was already copied stays.')
  } else {
    toast(progress.error ?? 'The copy failed.', 'error')
  }
  app.transfer = null
  if (!progress.out) void refresh()
}

// ---- the memory stick itself ------------------------------------------------------------------

/** The stick being checked. */
let checkRoot = ''

/** Checks the stick: what is on it is read twice and compared, a quick check's sample or with
 *  `full` all of it. What it found is shown when it ends. */
export async function checkStick(full: boolean) {
  const root = app.stick?.root
  if (!root) return
  const busy = busyText()
  if (busy) return toast(busy, 'error')
  checkRoot = root
  // Shown at once; the check's own news follows (and may already be the end, on a small stick).
  app.checking = { state: 'running', done: 0, total: 0, file: '', full, report: null, error: null }
  try {
    await api.startCheck(root, full)
  } catch (e) {
    app.checking = null
    failed(e)
  }
}

function onCheck(progress: CheckProgress) {
  if (progress.state === 'running') {
    app.checking = progress
    return
  }
  app.checking = null
  if (progress.error) toast(progress.error, 'error')
  const report = progress.report
  // A check that failed part way says what it found only if that was a fault.
  if (report && (progress.state !== 'failed' || report.different + report.unreadable > 0)) {
    app.checkReport = report
    app.lastCheck = { root: checkRoot, report }
  }
}

/** Sets right the wrong entries of ARK-4's list of games, when Repair is pressed. */
export async function repairIsoCache() {
  const root = app.stick?.root
  if (!root) return
  app.repairing = true
  try {
    const n = await api.repairIsoCache(root)
    toast(
      n > 0
        ? `Repaired ARK-4's list of games: ${count(n, 'game')} set right. The list as it was is kept beside it.`
        : "ARK-4's list of games has nothing wrong in it any more.",
    )
  } catch (e) {
    failed(e)
  }
  app.repairing = false
  await refresh()
}

// ---- changing what is on the stick ------------------------------------------------------------

export async function remove(items: { rel: string; title: string }[]) {
  const root = app.stick?.root
  if (!root || items.length === 0) return
  const what = items.length === 1 ? items[0].title : count(items.length, 'thing')
  const ok = await confirm({
    title: `Delete ${what}?`,
    body: 'It is deleted from the PSP for good: a memory stick has no Recycle Bin.',
    confirm: 'Delete',
    danger: true,
  })
  if (!ok) return
  try {
    await api.deleteItems(
      root,
      items.map((i) => i.rel),
    )
    toast(`Deleted ${what}.`)
  } catch (e) {
    failed(e)
  }
  await refresh()
}

export async function copyOut(rels: string[]) {
  const root = app.stick?.root
  if (!root) return
  try {
    await api.copyOut(root, rels)
  } catch (e) {
    failed(e)
  }
}

export function reveal(rel: string) {
  const root = app.stick?.root
  if (root) api.reveal(root, rel).catch(failed)
}

async function changePlugins(change: (root: string) => Promise<void>) {
  const root = app.stick?.root
  if (!root) return
  try {
    await change(root)
  } catch (e) {
    failed(e)
  }
  await refresh()
}

export const setPluginEnabled = (list: string, line: number, enabled: boolean) => changePlugins((root) => api.setPluginEnabled(root, list, line, enabled))
export const removePluginLine = (list: string, line: number) => changePlugins((root) => api.removePluginLine(root, list, line))
export const addPlugin = (rel: string, place: Place) => changePlugins((root) => api.addPlugin(root, rel, place))
export const setPluginStyle = (style: Style) => changePlugins((root) => api.setPluginStyle(root, style))

// ---- start ------------------------------------------------------------------------------------

/** Called once when the window opens. Returns what undoes it. */
export function start(): () => void {
  const unlisten = [
    api.onSticks(setSticks),
    api.onTransfer(onTransfer),
    api.onCheck(onCheck),
    api.onFileDrop((event) => {
      app.dragging = event.type === 'over'
      if (event.type === 'drop') void add(event.paths)
    }),
  ]
  api
    .getState()
    .then(async (state) => {
      app.version = state.version
      app.fileManager = state.fileManager
      app.recognise = state.recognise
      setSticks(state.sticks)
      app.ready = true
      // The browser preview can start on any page (?open=plugins); see demo.ts.
      const open = import.meta.env.DEV ? new URLSearchParams(location.search).get('open') : null
      if (open) go(open as Page)
      // Paths given on the command line (--drop), to try a drop without dragging.
      const drops = await api.takeDrops()
      if (drops.length > 0) await add(drops)
    })
    .catch(failed)
  return () => unlisten.forEach((u) => u.then((stop) => stop()))
}

/** For automated tests of the built app: the same as dropping these paths on the window, and
 *  the same as choosing the patch at a path for a game (which a person does in a file dialog).
 *  The sample data's scenes start a check of the stick with the third. */
Object.assign(window, { pspManagerDrop: add, pspManagerPatch: patchGame, pspManagerCheck: checkStick })
