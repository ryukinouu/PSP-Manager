import assert from 'node:assert/strict'
import { test } from 'node:test'
import { baseName, checkTime, count, crumbs, formatDate, formatSize, listNames, matches, openIn, patchable, percent, showIn, verdict } from './format.ts'
import type { CheckReport } from './types.ts'

test('sizes read well at every scale', () => {
  assert.equal(formatSize(0), '0 KB')
  assert.equal(formatSize(300), '1 KB')
  assert.equal(formatSize(12 * 1024), '12 KB')
  assert.equal(formatSize(1536 * 1024), '1.5 MB')
  assert.equal(formatSize(320 * 1024 * 1024), '320 MB')
  assert.equal(formatSize(1_503_238_553), '1.4 GB')
  assert.equal(formatSize(31.9 * 1024 ** 3), '31.9 GB')
})

test('dates and counts', () => {
  assert.equal(formatDate(0), '')
  assert.equal(formatDate(1_796_731_200, 'en-US'), 'Dec 8, 2026')
  assert.equal(count(1, 'game'), '1 game')
  assert.equal(count(3, 'game'), '3 games')
  assert.equal(count(0, 'entry', 'entries'), '0 entries')
})

test('a bar is never fuller than full or emptier than empty', () => {
  assert.equal(percent(1, 4), 25)
  assert.equal(percent(5, 4), 100)
  assert.equal(percent(-1, 4), 0)
  assert.equal(percent(1, 0), 0)
})

test('a path becomes crumbs', () => {
  assert.deepEqual(crumbs(''), [])
  assert.deepEqual(crumbs('PSP/GAME/Tool'), [
    { name: 'PSP', rel: 'PSP' },
    { name: 'GAME', rel: 'PSP/GAME' },
    { name: 'Tool', rel: 'PSP/GAME/Tool' },
  ])
})

test('the filter matches every word, in any order and case', () => {
  assert.ok(matches('', 'anything'))
  assert.ok(matches('drift LUMEN', 'Lumen Drift', 'ULUS10041'))
  assert.ok(matches('ulus', 'Lumen Drift', 'ULUS10041'))
  assert.ok(!matches('lumen quest', 'Lumen Drift'))
})

test('a patch is offered for disc images, and for nothing else', () => {
  assert.ok(patchable('ISO/Lumen Drift (USA).iso', 'ISO'))
  assert.ok(patchable('ISO/Amber Quest.CSO', 'CSO'))
  assert.ok(patchable('ISO/Tidal Echo.zso', 'ZSO'))
  assert.ok(!patchable('ISO/VIDEO/Harbour Lights.iso', 'FILM'))
  assert.ok(!patchable('PSP/GAME/SLUS00594', 'PS1'))
  assert.ok(!patchable('ISO/Old.dax', 'DAX'))
  assert.ok(!patchable('ISO/notes.iso.txt', ''))
  assert.equal(baseName('ISO/Lumen Drift (USA).iso'), 'Lumen Drift (USA).iso')
  assert.equal(baseName('top.txt'), 'top.txt')
})

const MB = 1024 * 1024
const report = (more: Partial<CheckReport>): CheckReport => ({
  full: false,
  whole: false,
  stopped: false,
  files: 900,
  bytes: 28 * 1024 * MB,
  compared: 512 * MB,
  pieces: 512,
  different: 0,
  differentBytes: 0,
  unreadable: 0,
  skipped: 0,
  faulty: [],
  more: 0,
  ...more,
})

test('a stick that reads differently twice is called failing, and says what to do', () => {
  const found = verdict(report({ different: 34, differentBytes: 34 * MB, unreadable: 2 }))
  assert.equal(found.tone, 'bad')
  assert.equal(found.title, 'This memory stick is failing')
  assert.equal(found.lines[0], 'It gives back different data when the same file is read twice: of the 512 MB checked, 34.0 MB read differently the second time.')
  assert.match(found.lines.join(' '), /crash or refuse to start/)
  assert.match(found.lines.join(' '), /Copy your saves to the computer, then replace the memory stick\. A brand-name microSD card in a single-slot adapter/)
  assert.match(verdict(report({ different: 1, differentBytes: MB, stopped: true })).lines[0], /The check was stopped before the end\.$/)
})

test('errors from the stick are a warning; nothing read is no verdict', () => {
  const errors = verdict(report({ unreadable: 3 }))
  assert.equal(errors.tone, 'warn')
  assert.match(errors.lines[0], /^The memory stick answered with an error for 3 parts of what was checked\./)
  assert.deepEqual(verdict(report({ pieces: 0, compared: 0 })), { tone: 'none', title: 'Nothing was checked', lines: ['There is nothing on this memory stick to read.'] })
  assert.equal(verdict(report({ pieces: 0, compared: 0, stopped: true })).lines[0], 'The check was stopped before anything was read.')
})

test('no fault found says how much was checked, and that a quick check proves less', () => {
  const quick = verdict(report({}))
  assert.equal(quick.tone, 'good')
  assert.equal(quick.title, 'No fault found')
  assert.deepEqual(quick.lines, [
    '512 MB of the 28.0 GB on it was read twice and came back the same both times.',
    'A quick check reads only part of the memory stick, so it cannot prove that every part is good. A full check reads all of it.',
  ])
  const all = verdict(report({ full: true, whole: true, compared: 28 * 1024 * MB, skipped: 1 }))
  assert.deepEqual(all.lines, ['All 28.0 GB on it was read twice and came back the same both times.', "1 file could not be opened and was not read (the system's own, most likely)."])
  // A quick check of a stick with little on it reads it all.
  assert.equal(verdict(report({ whole: true, compared: 300 * MB, bytes: 300 * MB })).lines.length, 1)
  assert.match(verdict(report({ full: true, stopped: true })).lines[0], /^512 MB of the 28\.0 GB .* The check was stopped before the end\.$/)
})

test('names are listed as a sentence would, the rest counted', () => {
  assert.equal(listNames([]), '')
  assert.equal(listNames(['Dissidia']), 'Dissidia')
  assert.equal(listNames(['Dissidia', 'Lumines']), 'Dissidia and Lumines')
  assert.equal(listNames(['A', 'B', 'C']), 'A, B and C')
  assert.equal(listNames(['A', 'B', 'C', 'D', 'E']), 'A, B, C and 2 more')
})

test('a check says how long it takes through the cable', () => {
  assert.equal(checkTime(0), 'about a minute')
  assert.equal(checkTime(512 * MB), 'about 2 minutes')
  assert.equal(checkTime(4 * 1024 * MB), 'about 14 minutes')
  assert.equal(checkTime(15 * 1024 * MB), 'about 51 minutes')
  assert.equal(checkTime(20 * 1024 * MB), 'about an hour')
  assert.equal(checkTime(60 * 1024 * MB), 'about 3 hours')
})

test('the file manager is named as the system names it', () => {
  assert.equal(showIn('File Explorer'), 'Show in File Explorer')
  assert.equal(showIn('Finder'), 'Show in Finder')
  assert.equal(showIn('the file manager'), 'Show in the file manager')
  assert.equal(showIn(''), 'Show in the file manager')
  assert.equal(openIn('File Explorer'), 'Open in Explorer')
  assert.equal(openIn('Finder'), 'Open in Finder')
  assert.equal(openIn('the file manager'), 'Open in file manager')
  assert.equal(openIn(''), 'Open in file manager')
})
