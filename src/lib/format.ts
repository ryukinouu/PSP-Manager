// Sizes, dates and counts as text.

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

/** Whether `text` has every word of `query`, capitals aside. An empty query matches all. */
export function matches(query: string, ...text: string[]): boolean {
  const hay = text.join(' ').toLowerCase()
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((word) => hay.includes(word))
}
