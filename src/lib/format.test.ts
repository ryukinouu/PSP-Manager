import assert from 'node:assert/strict'
import { test } from 'node:test'
import { baseName, count, crumbs, formatDate, formatSize, matches, openIn, patchable, percent, showIn } from './format.ts'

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
