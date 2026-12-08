// A stand-in for the Rust core, for `npm run dev` opened in a plain browser. It answers the same
// commands with a made-up memory stick and acts out drops, copies and deletes, so every state of
// the interface can be seen and screenshotted without building the app. Not part of a release
// build (see api.ts).
//
// ?scene= picks the starting state: full (the default: a PSP with things on it), none (no PSP),
// plan (the plan for a drop), copy (a copy running), drop (files held over the window),
// unsure (a stick that does not show its custom firmware).
// ?open= picks the page: overview, games, homebrew, saves, plugins, music, pictures, videos,
// themes, files, settings.
// tools/shots.mjs makes the README's pictures from these.

import type { AppState, Decision, Entry, Item, Library, Place, Plan, PlanItem, PluginEntry, Progress, Scan, Stick } from './types.ts'

const params = new URLSearchParams(location.search)
const scene = params.get('scene') ?? 'full'

const KB = 1024
const MB = 1024 * KB
const GB = 1024 * MB
const DAY = 86_400
const NOW = 1_796_731_200 // 8 December 2026, midday

const ROOT = 'E:\\'
const stick: Stick = { root: ROOT, name: 'PSP', place: 'E:', folder: false, total: 29.7 * GB, free: 0, fat32: true }

const item = (rel: string, title: string, detail: string, tag: string, size: number, days: number, more: Partial<Item> = {}): Item => ({
  rel,
  title,
  detail,
  tag,
  size,
  modified: NOW - days * DAY,
  icon: true,
  folder: false,
  locked: false,
  ...more,
})

const library: Library = {
  games: [
    item('ISO/Amber Quest.cso', 'Amber Quest', 'ULES01432', 'CSO', 0.74 * GB, 40),
    item('ISO/Lumen Drift (USA).iso', 'Lumen Drift', 'ULUS10041', 'ISO', 1.21 * GB, 3),
    item('ISO/Paper Kingdoms.iso', 'Paper Kingdoms', 'ULUS10336', 'ISO', 1.62 * GB, 120),
    item('ISO/Skyline Rally 2.cso', 'Skyline Rally 2', 'ULES00820', 'CSO', 512 * MB, 77),
    item('PSP/GAME/SLUS00594', 'Starfall Tactics', 'SLUS00594', 'PS1', 428 * MB, 210, { folder: true }),
    item('ISO/Tidal Echo.iso', 'Tidal Echo', 'NPJH50465', 'ISO', 0.93 * GB, 14),
    item('ISO/VIDEO/Harbour Lights.iso', 'Harbour Lights', '', 'FILM', 1.38 * GB, 300, { icon: false }),
  ],
  homebrew: [
    item('PSP/GAME/BeatBox', 'Beat Box', 'BeatBox', '', 3.2 * MB, 60, { folder: true }),
    item('PSP/GAME/FileShelf', 'File Shelf', 'FileShelf', '', 1.4 * MB, 400, { folder: true, icon: false }),
    item('PSP/GAME/PocketPaint', 'Pocket Paint', 'PocketPaint', '', 5.8 * MB, 25, { folder: true }),
    item('PSP/GAME/PSPJournal', 'PSP-Journal', 'PSPJournal', '', 2.1 * MB, 1, { folder: true }),
  ],
  saves: [
    item('PSP/SAVEDATA/ULES01432SAVE0', 'Amber Quest', 'Chapter 7 · 31:12', '', 412 * KB, 2, { folder: true }),
    item('PSP/SAVEDATA/ARK_01234', 'ARK-4 custom firmware', 'The PSP needs this folder to start its custom firmware', 'SYSTEM', 3.6 * MB, 90, {
      folder: true,
      icon: false,
      locked: true,
    }),
    item('PSP/SAVEDATA/ULUS10041DATA00', 'Lumen Drift', 'Career 64%', '', 384 * KB, 3, { folder: true }),
    item('PSP/SAVEDATA/ULUS10336GAME', 'Paper Kingdoms', 'Level 22 · The Marsh', '', 1.1 * MB, 130, { folder: true }),
    item('PSP/SAVEDATA/SLUS00594', 'Starfall Tactics', 'Memory card', '', 264 * KB, 200, { folder: true, icon: false }),
  ],
  plugins: {
    style: 'ark',
    unsure: false,
    entries: [
      plugin(0, 'turbo_fire.prx', 'game', 'Games and homebrew', true, 46 * KB),
      plugin(1, 'screenshot.prx', 'always', 'Everywhere', true, 22 * KB),
      plugin(2, 'battery_clock.prx', 'vsh', 'Home screen', false, 18 * KB),
      plugin(3, 'ps1_filter.prx', 'pops', 'PS1 games', true, 31 * KB),
      { ...plugin(4, 'old_overclock.prx', 'game', 'Games and homebrew', false, 0), missing: true },
    ],
    unlisted: [{ rel: 'SEPLUGINS/categories.prx', name: 'categories.prx', size: 64 * KB, guess: 'home' }],
  },
  music: [
    ...['Open Road', 'Glass Tide', 'Night Bus', 'Paper Planes'].map((t, i) => item(`MUSIC/Summer Mix/0${i + 1} ${t}.mp3`, `0${i + 1} ${t}`, 'Summer Mix', 'MP3', (5.2 + i) * MB, 50)),
    ...['Intro', 'Lanterns', 'Quiet Hours'].map((t, i) => item(`MUSIC/Lanterns EP/0${i + 1} ${t}.m4a`, `0${i + 1} ${t}`, 'Lanterns EP', 'M4A', (3.1 + i) * MB, 9)),
  ],
  pictures: [
    ...['Snapshot 001', 'Snapshot 002', 'Snapshot 003'].map((t, i) => item(`PICTURE/${t}.png`, t, '', 'PNG', 180 * KB, 5 + i)),
    ...['Ferry', 'Harbour', 'Market', 'Old Bridge', 'Rooftops'].map((t, i) => item(`PICTURE/Trip/${t}.jpg`, t, 'Trip', 'JPG', (0.9 + i * 0.2) * MB, 20 + i)),
  ],
  videos: [
    item('VIDEO/Concert Clip.mp4', 'Concert Clip', '', 'MP4', 214 * MB, 33, { icon: false }),
    item('VIDEO/Speedrun.mp4', 'Speedrun', '', 'MP4', 96 * MB, 12, { icon: false }),
  ],
  themes: [item('PSP/THEME/Midnight.ptf', 'Midnight', '', 'PTF', 1.9 * MB, 240, { icon: false })],
}

function plugin(line: number, name: string, runlevel: string, place: string, enabled: boolean, size: number): PluginEntry {
  return { list: 'SEPLUGINS/PLUGINS.TXT', line, name, path: `ms0:/SEPLUGINS/${name}`, runlevel, place, enabled, rel: `SEPLUGINS/${name}`, missing: false, size }
}

if (scene === 'unsure') {
  library.plugins = { style: null, unsure: true, entries: [], unlisted: library.plugins.unlisted }
}

const sections = (): Item[][] => [library.games, library.homebrew, library.saves, library.music, library.pictures, library.videos, library.themes]

/** Every file and folder the made-up stick has, as path and size. */
function everything(): { rel: string; size: number; modified: number; folder: boolean }[] {
  const found = sections().flatMap((items) => items.map((i) => ({ rel: i.rel, size: i.size, modified: i.modified, folder: i.folder })))
  for (const e of library.plugins.entries) if (e.rel && !e.missing) found.push({ rel: e.rel, size: e.size, modified: NOW - 30 * DAY, folder: false })
  for (const u of library.plugins.unlisted) found.push({ rel: u.rel, size: u.size, modified: NOW - 4 * DAY, folder: false })
  found.push({ rel: 'SEPLUGINS/PLUGINS.TXT', size: 212, modified: NOW - DAY, folder: false })
  for (const rel of ['PSP/COMMON', 'PSP/SYSTEM']) found.push({ rel, size: 0, modified: NOW - 500 * DAY, folder: true })
  return found
}

function used(): number {
  return everything().reduce((sum, e) => sum + e.size, 0) + 0.42 * GB
}

function scanNow(): Scan {
  return { stick: { ...stick, free: Math.max(0, stick.total - used()) }, library }
}

const KEPT = ['PSP', 'PSP/GAME', 'PSP/SAVEDATA', 'PSP/COMMON', 'PSP/SYSTEM', 'PSP/THEME', 'PSP/SAVEDATA/ARK_01234', 'ISO', 'SEPLUGINS', 'MUSIC', 'PICTURE', 'VIDEO']

function listing(folder: string): Entry[] {
  const prefix = folder === '' ? '' : `${folder}/`
  const found = new Map<string, Entry>()
  for (const e of everything()) {
    if (!e.rel.startsWith(prefix)) continue
    const rest = e.rel.slice(prefix.length)
    const name = rest.split('/')[0]
    const rel = prefix + name
    const deeper = rest.includes('/')
    if (!found.has(name)) {
      found.set(name, { name, rel, folder: deeper || e.folder, size: deeper || e.folder ? 0 : e.size, modified: e.modified, locked: KEPT.includes(rel) })
    }
  }
  return [...found.values()].sort((a, b) => Number(b.folder) - Number(a.folder) || a.name.localeCompare(b.name))
}

// ---- pictures ---------------------------------------------------------------------------------

function hash(text: string): number {
  let h = 7
  for (const c of text) h = (h * 31 + c.charCodeAt(0)) >>> 0
  return h
}

/** A drawn picture in place of the real one: an icon with the title, or a small landscape. */
export function imageUrl(rel: string): string {
  const hue = hash(rel) % 360
  const other = (hue + 48) % 360
  let svg: string
  if (/\.(jpe?g|png|gif|bmp)$/i.test(rel)) {
    svg =
      `<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 480 272'><defs><linearGradient id='s' x1='0' y1='0' x2='0' y2='1'>` +
      `<stop offset='0' stop-color='hsl(${hue} 60% 62%)'/><stop offset='1' stop-color='hsl(${other} 70% 82%)'/></linearGradient></defs>` +
      `<rect width='480' height='272' fill='url(#s)'/><circle cx='${90 + (hue % 300)}' cy='86' r='34' fill='white' fill-opacity='.75'/>` +
      `<path d='M0 200 Q120 ${120 + (hue % 60)} 240 190 T480 170 V272 H0z' fill='hsl(${other} 35% 34%)'/>` +
      `<path d='M0 230 Q160 180 300 232 T480 214 V272 H0z' fill='hsl(${other} 40% 22%)'/></svg>`
  } else {
    const title = sections()
      .flat()
      .find((i) => i.rel === rel)?.title
    const words = (title ?? '').split(' ')
    const half = Math.ceil(words.length / 2)
    const lines = words.length > 2 ? [words.slice(0, half).join(' '), words.slice(half).join(' ')] : [words.join(' ')]
    svg =
      `<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 144 80'><defs><linearGradient id='g' x1='0' y1='0' x2='1' y2='1'>` +
      `<stop offset='0' stop-color='hsl(${hue} 68% 54%)'/><stop offset='1' stop-color='hsl(${other} 62% 20%)'/></linearGradient></defs>` +
      `<rect width='144' height='80' fill='url(#g)'/><circle cx='118' cy='14' r='34' fill='white' fill-opacity='.13'/>` +
      `<circle cx='20' cy='86' r='30' fill='black' fill-opacity='.14'/>` +
      lines
        .map(
          (line, i) =>
            `<text x='10' y='${70 - (lines.length - 1 - i) * 16}' font-family='Segoe UI, sans-serif' font-size='14' font-weight='700' fill='white'>${line}</text>`,
        )
        .join('') +
      `</svg>`
  }
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`
}

// ---- events -----------------------------------------------------------------------------------

const listeners: Record<string, ((payload: unknown) => void)[]> = {}

export function listen<T>(event: string, fn: (payload: T) => void): Promise<() => void> {
  const list = (listeners[event] ??= [])
  list.push(fn as (payload: unknown) => void)
  return Promise.resolve(() => void list.splice(list.indexOf(fn as (payload: unknown) => void), 1))
}

const emit = (event: string, payload: unknown) => listeners[event]?.forEach((fn) => fn(payload))

// ---- adding -----------------------------------------------------------------------------------

const DROPPED = [
  'C:\\Users\\you\\Downloads\\Neon Courier (Europe).zip',
  'C:\\Users\\you\\Downloads\\ULUS10041DATA00',
  'C:\\Users\\you\\Downloads\\rapid_reload.prx',
  'C:\\Users\\you\\Music\\Road Songs',
  'C:\\Users\\you\\Downloads\\notes.docx',
]

let recognise = true
let planId = 0

function planFor(paths: string[], here: string | null): Plan {
  const row = (id: number, more: Partial<PlanItem> & Pick<PlanItem, 'name' | 'kind' | 'what' | 'folder' | 'size'>): PlanItem => ({
    id,
    source: paths[Math.min(id, paths.length - 1)],
    files: 1,
    replaces: 0,
    note: null,
    problem: null,
    movable: true,
    place: null,
    skip: false,
    ...more,
  })
  const name = (path: string) => path.split('\\').pop() ?? path
  const items = recognise
    ? [
        row(0, {
          name: 'Neon Courier',
          kind: 'game',
          what: 'PSP game',
          folder: 'ISO',
          size: 1.08 * GB,
          note: 'Unpacked from Neon Courier (Europe).zip; 2 other files in it are not copied',
          movable: false,
        }),
        row(1, { name: 'Lumen Drift', kind: 'save', what: 'Save data', folder: 'PSP/SAVEDATA', size: 384 * KB, files: 4, replaces: 4, note: 'Career 71%' }),
        row(2, { name: 'rapid_reload.prx', kind: 'plugin', what: 'Plugin', folder: 'SEPLUGINS', size: 38 * KB, place: 'game' }),
        row(3, { name: 'Road Songs', kind: 'music', what: 'Music', folder: 'MUSIC', size: 86 * MB, files: 14 }),
        row(4, { name: 'notes.docx', kind: 'unknown', what: 'Not recognised', folder: here ?? '', size: 24 * KB, skip: here === null }),
      ]
    : paths.map((path, id) => row(id, { name: name(path), kind: 'unknown', what: 'Copied as it is', folder: here ?? '', size: [1.1 * GB, 384 * KB, 38 * KB, 86 * MB, 24 * KB][id % 5] }))
  planId += 1
  return { id: planId, items, free: scanNow().stick.free, recognise, style: library.plugins.style, styleUnsure: library.plugins.unsure }
}

let lastPlan: Plan | null = null
let timer: ReturnType<typeof setInterval> | undefined

/** Acts out a copy: progress for a few seconds, then what `finish` does. */
function copy(names: string[], total: number, out: boolean, finish: () => void, hold = false) {
  let done = hold ? total * 0.62 : 0
  const progress = (state: Progress['state']): Progress => {
    const index = Math.min(names.length - 1, Math.floor((done / Math.max(1, total)) * names.length))
    return { state, done, total, item: names[index] ?? '', index, count: names.length, error: null, out }
  }
  emit('transfer', progress('running'))
  if (hold) return
  clearInterval(timer)
  timer = setInterval(() => {
    done = Math.min(total, done + total / 40)
    if (done < total) return emit('transfer', progress('running'))
    clearInterval(timer)
    finish()
    emit('transfer', progress('done'))
  }, 90)
}

function startAdd(decisions: Decision[]) {
  const rows = (lastPlan?.items ?? []).filter((row) => decisions.some((d) => d.id === row.id && !d.skip))
  copy(
    rows.map((row) => row.name),
    rows.reduce((sum, row) => sum + row.size, 0),
    false,
    () => {
      for (const row of rows) {
        const decision = decisions.find((d) => d.id === row.id)
        if (row.kind === 'game' && !library.games.some((g) => g.title === row.name)) {
          library.games.push(item(`ISO/${row.name}.iso`, row.name, 'ULES01210', 'ISO', row.size, 0))
          library.games.sort((a, b) => a.title.localeCompare(b.title))
        } else if (row.kind === 'plugin' && !library.plugins.entries.some((e) => e.name === row.name)) {
          const place: Place = decision?.place ?? 'game'
          const [runlevel, label] = { game: ['game', 'Games and homebrew'], everywhere: ['always', 'Everywhere'], home: ['vsh', 'Home screen'], ps1: ['pops', 'PS1 games'] }[place]
          library.plugins.entries.push(plugin(library.plugins.entries.length, row.name, runlevel, label, true, row.size))
        } else if (row.kind === 'music' && !library.music.some((m) => m.detail === row.name)) {
          for (let i = 1; i <= 3; i++) library.music.push(item(`MUSIC/${row.name}/0${i} Track ${i}.mp3`, `0${i} Track ${i}`, row.name, 'MP3', row.size / 14, 0))
        }
      }
    },
  )
}

function removeRel(rel: string) {
  for (const items of sections()) {
    for (let i = items.length - 1; i >= 0; i--) if (items[i].rel === rel || items[i].rel.startsWith(`${rel}/`)) items.splice(i, 1)
  }
  library.plugins.unlisted = library.plugins.unlisted.filter((u) => u.rel !== rel)
  for (const entry of library.plugins.entries) if (entry.rel === rel) entry.missing = true
}

// ---- commands ---------------------------------------------------------------------------------

type Args = Record<string, unknown>

function answer(command: string, args: Args): unknown {
  switch (command) {
    case 'get_state':
      return { version: '0.1.0', sticks: scene === 'none' ? [] : [scanNow().stick], recognise, busy: false } satisfies AppState
    case 'scan':
      return scanNow()
    case 'list_dir':
      return listing(args.rel as string)
    case 'open_folder':
      return null
    case 'pick':
      return DROPPED
    case 'take_drops':
      return scene === 'plan' ? DROPPED : []
    case 'plan_add':
      return (lastPlan = planFor(args.paths as string[], args.here as string | null))
    case 'start_add':
      return startAdd(args.decisions as Decision[])
    case 'copy_out': {
      const rels = args.rels as string[]
      copy(
        rels.map((rel) => rel.split('/').pop() ?? rel),
        everything()
          .filter((e) => rels.some((rel) => e.rel === rel || e.rel.startsWith(`${rel}/`)))
          .reduce((sum, e) => sum + e.size, 0),
        true,
        () => {},
      )
      return true
    }
    case 'cancel_transfer':
      clearInterval(timer)
      return emit('transfer', { state: 'cancelled', done: 0, total: 1, item: '', index: 0, count: 1, error: null, out: false } satisfies Progress)
    case 'delete_items':
      return (args.rels as string[]).forEach(removeRel)
    case 'set_plugin_enabled': {
      const entry = library.plugins.entries.find((e) => e.line === args.line)
      if (entry) entry.enabled = args.enabled as boolean
      return
    }
    case 'remove_plugin_line': {
      const at = library.plugins.entries.findIndex((e) => e.line === args.line)
      if (at < 0) return
      const [gone] = library.plugins.entries.splice(at, 1)
      if (gone.rel && !gone.missing) library.plugins.unlisted.push({ rel: gone.rel, name: gone.name, size: gone.size, guess: 'game' })
      return
    }
    case 'add_plugin': {
      const file = library.plugins.unlisted.find((u) => u.rel === args.rel)
      if (!file) return
      library.plugins.unlisted = library.plugins.unlisted.filter((u) => u !== file)
      const [runlevel, label] = { game: ['game', 'Games and homebrew'], everywhere: ['always', 'Everywhere'], home: ['vsh', 'Home screen'], ps1: ['pops', 'PS1 games'] }[args.place as Place]
      library.plugins.entries.push(plugin(Math.max(-1, ...library.plugins.entries.map((e) => e.line)) + 1, file.name, runlevel, label, true, file.size))
      library.plugins.style ??= 'ark'
      return
    }
    case 'set_plugin_style':
      library.plugins.style = args.style as Library['plugins']['style']
      return
    case 'set_recognise':
      recognise = args.on as boolean
      return
    default:
      return
  }
}

export function invoke<T>(command: string, args: Args = {}): Promise<T> {
  // A copy keeps a real stick busy; a short wait here shows the interface's waiting states.
  return new Promise((resolve) => setTimeout(() => resolve(structuredClone(answer(command, args)) as T), 40))
}

// The scenes that start with something happening.
if (scene === 'copy') {
  setTimeout(() => copy(['Neon Courier', 'ULUS10041DATA00', 'Road Songs'], 1.17 * GB, false, () => {}, true), 400)
} else if (scene === 'drop') {
  setTimeout(() => emit('drop', { type: 'over' }), 400)
}
