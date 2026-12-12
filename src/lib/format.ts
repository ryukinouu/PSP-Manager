// Sizes, dates and counts as text, and what a check of the memory stick found, in words.

import type { CheckReport } from './types.ts'

/** `1.4 GB`, `320 MB`, `12 KB`: one decimal below 100, none above. */
export function formatSize(bytes: number): string {
  const units = ['KB', 'MB', 'GB', 'TB']
  let value = bytes / 1024
  let unit = 0
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024
    unit += 1
  }
  if (unit === 0) return `${bytes === 0 ? 0 : Math.max(1, Math.round(value))} KB`
  return `${value >= 100 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`
}

/** A date from seconds since 1970; empty for an unknown one. */
export function formatDate(seconds: number, locale?: string): string {
  if (!seconds) return ''
  return new Date(seconds * 1000).toLocaleDateString(locale, { month: 'short', day: 'numeric', year: 'numeric' })
}

/** `1 game`, `3 games`. */
export function count(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`
}

/** How full something is, from 0 to 100, never showing a full bar for a stick that has room. */
export function percent(part: number, whole: number): number {
  if (whole <= 0) return 0
  return Math.min(100, Math.max(0, (part / whole) * 100))
}

/** The parts of a path inside the stick, with the path up to each: `PSP/GAME` gives
 *  `[{name: 'PSP', rel: 'PSP'}, {name: 'GAME', rel: 'PSP/GAME'}]`. */
export function crumbs(rel: string): { name: string; rel: string }[] {
  const parts = rel.split('/').filter(Boolean)
  return parts.map((name, i) => ({ name, rel: parts.slice(0, i + 1).join('/') }))
}

/** Whether a patch can be applied to a game on the stick: to a disc image the app reads, not to
 *  a PS1 or PlayStation Store game (a folder) or a film. */
export function patchable(rel: string, tag: string): boolean {
  return /\.(iso|cso|zso)$/i.test(rel) && tag !== 'FILM'
}

/** The last part of a path inside the stick: `ISO/Game.iso` gives `Game.iso`. */
export function baseName(rel: string): string {
  return rel.slice(rel.lastIndexOf('/') + 1)
}

/** "Show in File Explorer", "Show in Finder", "Show in the file manager": `fileManager` is what
 *  the core calls the system's file manager (empty until it has said). */
export function showIn(fileManager: string): string {
  return `Show in ${fileManager || 'the file manager'}`
}

/** The short form for a button: "Open in Explorer", "Open in Finder", "Open in file manager". */
export function openIn(fileManager: string): string {
  const name = fileManager === 'File Explorer' ? 'Explorer' : fileManager.replace(/^the /, '') || 'file manager'
  return `Open in ${name}`
}

/** Names as a sentence would list them: "A, B and C", the rest counted after `most`. */
export function listNames(names: string[], most = 3): string {
  if (names.length > most) return `${names.slice(0, most).join(', ')} and ${names.length - most} more`
  if (names.length < 2) return names.join('')
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`
}

/** How long reading `bytes` twice takes through a PSP's cable, at about 10 MB a second. */
export function checkTime(bytes: number): string {
  const minutes = Math.round((2 * bytes) / (10 * 1024 * 1024) / 60)
  if (minutes <= 1) return 'about a minute'
  if (minutes < 55) return `about ${minutes} minutes`
  const hours = Math.round(minutes / 60)
  return hours === 1 ? 'about an hour' : `about ${hours} hours`
}

export interface Verdict {
  /** `bad`: the stick gave back different data; `warn`: it answered with errors; `good`: no
   *  fault found; `none`: nothing was read. */
  tone: 'bad' | 'warn' | 'good' | 'none'
  title: string
  lines: string[]
}

/** What a check of the memory stick found, and what to do about it. */
export function verdict(r: CheckReport): Verdict {
  const stopped = r.stopped ? ' The check was stopped before the end.' : ''
  const saves = 'Copy your saves to the computer, then replace the memory stick. A brand-name microSD card in a single-slot adapter is a safe choice.'
  if (r.different > 0) {
    return {
      tone: 'bad',
      title: 'This memory stick is failing',
      lines: [
        `It gives back different data when the same file is read twice: of the ${formatSize(r.compared)} checked, ${formatSize(r.differentBytes)} read differently the second time.${stopped}`,
        'Games on it will crash or refuse to start. No plugin, update or setting causes this, and a memory stick does not recover from it.',
        saves,
      ],
    }
  }
  if (r.unreadable > 0) {
    return {
      tone: 'warn',
      title: 'Parts of this memory stick could not be read',
      lines: [
        `The memory stick answered with an error for ${count(r.unreadable, 'part')} of what was checked. Games stored there can crash or refuse to start.${stopped}`,
        'This is often how a failing memory stick starts. Copy your saves to the computer and check it again; if the errors come back, replace it.',
      ],
    }
  }
  if (r.pieces === 0) {
    return {
      tone: 'none',
      title: 'Nothing was checked',
      lines: [r.stopped ? 'The check was stopped before anything was read.' : 'There is nothing on this memory stick to read.'],
    }
  }
  const lines = [
    r.whole && !r.stopped
      ? `All ${formatSize(r.compared)} on it was read twice and came back the same both times.`
      : `${formatSize(r.compared)} of the ${formatSize(r.bytes)} on it was read twice and came back the same both times.${stopped}`,
  ]
  if (!r.whole && !r.full) lines.push('A quick check reads only part of the memory stick, so it cannot prove that every part is good. A full check reads all of it.')
  if (r.skipped > 0) lines.push(`${count(r.skipped, 'file')} could not be opened and ${r.skipped === 1 ? 'was' : 'were'} not read (the system's own, most likely).`)
  return { tone: 'good', title: 'No fault found', lines }
}

/** Whether `text` has every word of `query`, capitals aside. An empty query matches all. */
export function matches(query: string, ...text: string[]): boolean {
  const hay = text.join(' ').toLowerCase()
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((word) => hay.includes(word))
}
