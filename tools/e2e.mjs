// Tries the built program from end to end, without a PSP: makes a stand-in memory stick and a
// folder of things to add (src-tauri/src/standin.rs), starts out/PSP-Manager.exe on them with
// its window off the screen, and works it through WebView2's debugging port the way a person
// would: looks at each page, repairs ARK-4's list of games, checks the stick, drops files,
// copies, switches plugins, deletes, patches a game.
//   npm run exe && npm run e2e
// Pictures of what the window showed are left in out/e2e. What it cannot do: drag from File
// Explorer (the drop is handed to the window directly) and the file and folder dialogs (the
// patch a person would choose in one is handed to the window directly too).
import { execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('..', import.meta.url))
const exe = join(root, 'out', 'PSP-Manager.exe')
const shots = join(root, 'out', 'e2e')
const PORT = 9347

if (!existsSync(exe)) {
  console.error('out/PSP-Manager.exe is not there. Build it first: npm run exe')
  process.exit(1)
}

const work = mkdtempSync(join(tmpdir(), 'psp-manager-e2e-'))
const stick = join(work, 'stick')
const downloads = join(work, 'downloads')
const settings = join(work, 'settings')
rmSync(shots, { recursive: true, force: true })
mkdirSync(shots, { recursive: true })

console.log('Making the stand-in memory stick…')
execFileSync('cargo', ['test', '--quiet', 'stand_in', '--', '--ignored'], {
  cwd: join(root, 'src-tauri'),
  env: { ...process.env, PSP_MANAGER_STAND_IN: work },
  stdio: ['ignore', 'ignore', 'inherit'],
})

// ---- the checks -------------------------------------------------------------------------------

let failures = 0
function check(what, ok, detail = '') {
  if (!ok) failures += 1
  console.log(`${ok ? '  ok  ' : 'FAILED'} ${what}${!ok && detail !== '' ? `\n         ${detail}` : ''}`)
}
const same = (what, got, want) => check(what, JSON.stringify(got) === JSON.stringify(want), `got ${JSON.stringify(got)}, wanted ${JSON.stringify(want)}`)
const on = (rel) => join(stick, ...rel.split('/'))
const text = (rel) => readFileSync(on(rel), 'latin1')
const sleep = (ms) => new Promise((done) => setTimeout(done, ms))

/** Every file under a folder, as paths from it with `/`. */
function files(dir, prefix = '') {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory() ? files(join(dir, entry.name), `${prefix}${entry.name}/`) : [`${prefix}${entry.name}`],
  )
}

// ---- the window -------------------------------------------------------------------------------

/** The program while it runs, so that it is closed however the checks end. */
let running = null

/** Starts the program and connects to its window. */
async function open(args, folder = stick) {
  const child = (running = spawn(exe, ['--stick', folder, '--offscreen', ...args], {
    env: {
      ...process.env,
      PSP_MANAGER_DATA: settings,
      WEBVIEW2_USER_DATA_FOLDER: join(work, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
    },
    stdio: 'ignore',
  }))
  let target
  for (let i = 0; i < 100 && !target; i++) {
    await sleep(200)
    try {
      target = (await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json()).find((t) => t.type === 'page')
    } catch {
      // Not listening yet.
    }
  }
  if (!target) {
    child.kill()
    throw new Error('The program did not open a window.')
  }
  const socket = new WebSocket(target.webSocketDebuggerUrl)
  await new Promise((done, fail) => {
    socket.onopen = done
    socket.onerror = fail
  })
  const waiting = new Map()
  let last = 0
  socket.onmessage = (event) => {
    const message = JSON.parse(event.data)
    const pending = waiting.get(message.id)
    if (!pending) return
    waiting.delete(message.id)
    if (message.error) pending.fail(new Error(message.error.message))
    else pending.done(message.result)
  }
  const send = (method, params = {}) =>
    new Promise((done, fail) => {
      last += 1
      waiting.set(last, { done, fail })
      socket.send(JSON.stringify({ id: last, method, params }))
    })

  /** Runs JavaScript in the window and gives its value. */
  async function run(expression) {
    const result = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text)
    return result.result.value
  }
  /** Waits until the expression is true in the window. */
  async function until(expression, what, ms = 20_000) {
    const end = Date.now() + ms
    while (Date.now() < end) {
      if (await run(`Boolean(${expression})`)) return true
      await sleep(100)
    }
    check(`waited for: ${what}`, false, expression)
    return false
  }
  async function shot(name) {
    await sleep(350) // The page's opening animation.
    const { data } = await send('Page.captureScreenshot', { format: 'png' })
    writeFileSync(join(shots, `${name}.png`), Buffer.from(data, 'base64'))
  }
  // Short names for what the checks do in the window.
  await until(`document.querySelector('.side')`, 'the window to draw')
  await run(`window.t = {
    texts: (selector) => [...document.querySelectorAll(selector)].map((e) => e.textContent.replace(/\\s+/g, ' ').trim()),
    find: (selector, has) => [...document.querySelectorAll(selector)].find((e) => !has || e.textContent.replace(/\\s+/g, ' ').includes(has)),
    click(selector, has) {
      const element = this.find(selector, has)
      if (!element) throw new Error('nothing to click: ' + selector + ' ' + (has ?? ''))
      element.click()
    },
    toasts: () => [...document.querySelectorAll('.toast .text')].map((e) => e.textContent.trim()),
  }`)
  const page = {
    run,
    until,
    shot,
    go: async (name) => {
      await run(`t.click('.side .item', ${JSON.stringify(name)})`)
      await sleep(250)
    },
    close: async () => {
      socket.close()
      child.kill()
      await sleep(500)
    },
  }
  return page
}

const d = (name) => join(downloads, name)
const listBefore = text('SEPLUGINS/PLUGINS.TXT')

try {
  let page = await open([])

  console.log('\nThe stick as it is')
  await page.until(`document.querySelector('.page-title')?.textContent === 'stick'`, 'the overview of the stick')
  same('the sidebar counts what is on it', await page.run(`t.texts('.side .item')`), [
    'Overview',
    'Games 5',
    'Homebrew 2',
    'Saves 2',
    'Plugins 5',
    'Music 2',
    'Pictures 2',
    'Videos 1',
    'Themes 1',
    'All files',
    'Settings',
  ])

  console.log('\nARK-4\'s list of games')
  // The stand-in's list has leftover values where 0 belongs for two games (standin.rs).
  const LIST = 'PSP/SYSTEM/ISOCACHE.BIN'
  const notice = '[aria-labelledby=isocache-title]'
  const listWas = readFileSync(on(LIST))
  await page.until(`document.querySelector('${notice}')`, 'the notice about ARK-4\'s list of games')
  same('the Overview says what is wrong with it, for which games', await page.run(`t.texts('${notice} h2, ${notice} p')`), [
    'ARK-4\'s list of games needs a repair',
    'ARK-4 stores wrong values for 2 games in its list of games (Amber Quest and Lumen Drift); this can stop them from starting. Repair sets those values right and changes nothing else. The list as it was is kept beside it.',
  ])
  check('nothing is written before Repair is pressed', readFileSync(on(LIST)).equals(listWas) && !existsSync(on(`${LIST}.psp-manager-backup`)))
  await page.shot('1-overview')
  await page.run(`t.click('${notice} .btn-primary', 'Repair')`)
  await page.until(`t.toasts().some((text) => text.startsWith('Repaired'))`, 'the repair')
  same('it says what it did', await page.run(`t.toasts().filter((text) => text.startsWith('Repaired'))`), [
    'Repaired ARK-4\'s list of games: 2 games set right. The list as it was is kept beside it.',
  ])
  await page.until(`!document.querySelector('${notice}')`, 'the notice to go')
  const listIs = readFileSync(on(LIST))
  const changed = [...listIs].flatMap((byte, at) => (byte === listWas[at] ? [] : [at]))
  // Entries start 4 bytes in and are 284 bytes long; the value is 16 bytes into an entry.
  same('only the two games\' values changed, and nothing else in the list', [listIs.length === listWas.length, changed], [true, [20, 21, 22, 23, 304, 305, 306, 307]])
  same('to 0, as neither game asks for anything else', [listIs.readUInt32LE(20), listIs.readUInt32LE(304)], [0, 0])
  check('the list as it was is kept beside it', readFileSync(on(`${LIST}.psp-manager-backup`)).equals(listWas))

  console.log('\nChecking the memory stick')
  const everything = () => Object.fromEntries(files(stick).map((file) => [file, readFileSync(on(file)).toString('base64')]))
  const unchecked = everything()
  const found = '[aria-labelledby=check-title]'
  await page.run(`t.click('.health .btn', 'Quick check')`)
  await page.until(`document.querySelector('${found}')`, 'what the check found', 60_000)
  const report = await page.run(`t.texts('${found} h2, ${found} .kind, ${found} .body p, ${found} dd')`)
  console.log(`         ${report.join(' | ')}`)
  same('a stick that reads the same twice has no fault found', report.slice(0, 2), ['No fault found', 'Quick check of the memory stick'])
  check('a quick check of a stick with this little on it reads all of it', /^All [\d.]+ [KM]B on it was read twice and came back the same both times\.$/.test(report[2]), report[2])
  same('and nothing read differently', report.at(-1), 'Nothing')
  same('no full check is offered after a check that read it all', await page.run(`t.texts('${found} footer .btn')`), ['Close'])
  await page.shot('1b-check')
  await page.run(`t.click('${found} .btn-primary', 'Close')`)
  await page.until(`!document.querySelector('${found}')`, 'the dialog to close')
  check('the Overview says what the last check found', (await page.run(`t.texts('.health .last')`))[0]?.startsWith('Last check: No fault found in '), JSON.stringify(await page.run(`t.texts('.health .last')`)))
  check('the check wrote nothing to the stick', JSON.stringify(everything()) === JSON.stringify(unchecked))

  console.log('\nWhat is on it')
  await page.go('Games')
  same('games are shown by the titles inside them', await page.run(`t.texts('.card h2')`), ['Amber Quest', 'Harbour Lights', 'Lumen Drift', 'Starfall Tactics', 'Tidal Echo'])
  same('with their IDs', await page.run(`t.texts('.card .detail')`), ['ULES01432', '', 'ULUS10041', 'SLUS00594', 'NPJH50465'])
  same('and kinds', await page.run(`t.texts('.card .tag')`), ['CSO', 'FILM', 'ISO', 'PS1', 'ZSO'])
  await page.until(`[...document.querySelectorAll('.card img')].length === 4 && [...document.querySelectorAll('.card img')].every((i) => i.complete)`, 'the icons to load')
  same('icons come out of ISO, CSO, ZSO and EBOOT.PBP', await page.run(`[...document.querySelectorAll('.card img')].map((i) => i.naturalWidth + 'x' + i.naturalHeight)`), ['144x80', '144x80', '144x80', '144x80'])
  await page.shot('2-games')

  await page.go('Saves')
  same('saves are shown with their game and progress', await page.run(`t.texts('.card h2, .card .detail')`), [
    'ARK-4 custom firmware',
    'The PSP needs this folder to start its custom firmware',
    'Lumen Drift',
    'Career 12%',
  ])
  same('the firmware\'s folder cannot be deleted', await page.run(`[...document.querySelectorAll('.card .danger')].map((b) => b.disabled)`), [true, false])

  await page.go('Pictures')
  await page.until(`[...document.querySelectorAll('.shot img')].length === 2 && [...document.querySelectorAll('.shot img')].every((i) => i.complete)`, 'the pictures to load')
  same('pictures are shown', await page.run(`[...document.querySelectorAll('.shot img')].map((i) => i.naturalWidth)`), [480, 480])

  console.log('\nA drop, recognised')
  const dropped = ['Neon Courier (Europe).zip', 'ULUS10041DATA00', 'rapid_reload.prx', 'Road Songs', 'notes.docx', 'Night Mode 1.2.zip', 'BeatBox', 'Old Game.rar'].map(d)
  await page.go('Overview')
  await page.run(`void pspManagerDrop(${JSON.stringify(dropped)})`)
  await page.until(`document.querySelector('.dialog')`, 'the plan')
  const rows = await page.run(`[...document.querySelectorAll('.dialog .item')].map((row) => ({
    name: row.querySelector('.name').textContent.trim(),
    what: row.querySelector('.sub').textContent.replace(/\\s+/g, ' ').trim(),
    lines: [...row.querySelectorAll('.line')].map((l) => l.textContent.replace(/\\s+/g, ' ').trim()),
    to: row.querySelector('select')?.selectedOptions[0].textContent.trim() ?? row.querySelector('.out')?.textContent.trim(),
    runs: row.querySelectorAll('select')[1]?.selectedOptions[0].textContent.trim() ?? null,
  }))`)
  for (const row of rows) console.log(`         ${row.name} | ${row.what} | ${row.lines.join('; ')} | → ${row.to}${row.runs ? ` | ${row.runs}` : ''}`)
  const row = (name) => rows.find((r) => r.name === name) ?? { what: '', lines: [], to: 'no such row' }
  check('a zipped ISO is the game inside it', row('Neon Courier').what.startsWith('PSP game') && row('Neon Courier').to === 'ISO' && row('Neon Courier').lines.includes('Unpacked from Neon Courier (Europe).zip; 2 other files in it are not copied'), JSON.stringify(row('Neon Courier')))
  check('a save is shown by its game and progress, goes to PSP/SAVEDATA and says what it replaces', row('Lumen Drift').to === 'PSP/SAVEDATA' && row('Lumen Drift').lines.includes('Career 64%') && row('Lumen Drift').lines.some((l) => l.startsWith('Replaces 3 files')), JSON.stringify(row('Lumen Drift')))
  check('a plugin goes to SEPLUGINS, for games', row('rapid_reload.prx').to === 'SEPLUGINS' && row('rapid_reload.prx').runs === 'Runs: in games', JSON.stringify(row('rapid_reload.prx')))
  check('a folder of songs goes to MUSIC', row('Road Songs').what.startsWith('Music') && row('Road Songs').to === 'MUSIC', JSON.stringify(row('Road Songs')))
  check('a zipped plugin is found', rows.some((r) => r.what.startsWith('Plugin') && r.lines.some((l) => l.startsWith('Unpacked from Night Mode 1.2.zip')) && r.to === 'SEPLUGINS'), JSON.stringify(rows.filter((r) => r.name.toLowerCase().includes('night'))))
  check('a homebrew folder goes to PSP/GAME', row('Beat Box').what.startsWith('Homebrew app') && row('Beat Box').to === 'PSP/GAME', JSON.stringify(row('Beat Box')))
  check('what is not for a PSP is not copied unless asked', row('notes.docx').what.startsWith('Not recognised') && row('notes.docx').to === 'Do not copy', JSON.stringify(row('notes.docx')))
  check('a rar is not opened, and says so', row('Old Game.rar').to === 'Do not copy' && row('Old Game.rar').lines.some((l) => l.includes('Unpack')), JSON.stringify(row('Old Game.rar')))
  await page.shot('3-plan')

  const before = files(stick)
  await page.run(`t.click('.dialog .btn-primary')`)
  await page.until(`t.toasts().some((text) => text.startsWith('Added'))`, 'the copy to finish', 60_000)
  same('it says what it added', await page.run(`t.toasts().filter((text) => text.startsWith('Added'))`), ['Added 6 things to the PSP.'])
  const added = files(stick).filter((file) => !before.includes(file)).sort()
  same('exactly these files are new on the stick', added, [
    'ISO/Neon Courier (Europe).iso',
    'MUSIC/Road Songs/01 Dust.mp3',
    'MUSIC/Road Songs/02 Miles.mp3',
    'MUSIC/Road Songs/cover.jpg',
    'PSP/GAME/BeatBox/EBOOT.PBP',
    'PSP/GAME/BeatBox/sounds/kick.wav',
    'SEPLUGINS/PLUGINS.TXT.psp-manager-backup',
    'SEPLUGINS/night_mode.prx',
    'SEPLUGINS/rapid_reload.prx',
  ])
  same('the save was replaced', text('PSP/SAVEDATA/ULUS10041DATA00/DATA.BIN'), 'the new save')
  same('the plugin list has the two new plugins, and its old lines as they were', text('SEPLUGINS/PLUGINS.TXT'), `${listBefore}game, ms0:/SEPLUGINS/rapid_reload.prx, on\r\ngame, ms0:/SEPLUGINS/night_mode.prx, on\r\n`)
  same('the list as it was is kept beside it', text('SEPLUGINS/PLUGINS.TXT.psp-manager-backup'), listBefore)

  await page.go('Games')
  await page.until(`t.texts('.card h2').includes('Neon Courier')`, 'the new game to be listed')
  await page.until(`[...document.querySelectorAll('.card img')].length === 5 && [...document.querySelectorAll('.card img')].every((i) => i.complete && i.naturalWidth === 144)`, 'the new game\'s icon')
  same('the unzipped game is a game the app can read', await page.run(`t.texts('.card').filter((card) => card.startsWith('Neon Courier'))`), ['Neon Courier ULES01210 ISO 966 KB'])
  same('the zip and its other files are not on the stick', files(stick).filter((file) => /\.zip$|readme|ISO\/cover/i.test(file)), [])
  await page.shot('4-after-adding')

  console.log('\nPlugins')
  await page.go('Plugins')
  same('every line of the list is shown', await page.run(`t.texts('.rows .row .name')`), ['turbo_fire.prx', 'screenshot.prx', 'battery_clock.prx', 'gone.prx', 'rapid_reload.prx', 'night_mode.prx', 'categories.prx'])
  same('with whether each is on', await page.run(`[...document.querySelectorAll('.rows .switch')].map((s) => s.getAttribute('aria-checked'))`), ['true', 'true', 'false', 'false', 'true', 'true'])
  same('a plugin whose file is gone is marked', await page.run(`t.texts('.row .missing')`), ['File missing'])
  await page.shot('5-plugins')
  await page.run(`document.querySelectorAll('.rows .switch')[2].click()`)
  await page.until(`document.querySelectorAll('.rows .switch')[2].getAttribute('aria-checked') === 'true'`, 'the switch to turn on')
  check('switching a plugin on rewrites its line', text('SEPLUGINS/PLUGINS.TXT').includes('vsh, ms0:/SEPLUGINS/battery_clock.prx, on\r\n'), text('SEPLUGINS/PLUGINS.TXT'))
  await page.run(`t.click('.row .btn', 'Add to the list')`)
  await page.until(`t.texts('.rows .row .name').length === 7 && !t.find('.row .btn', 'Add to the list')`, 'the plugin to join the list')
  check('a plugin file is put into the list, for the home screen by its name', text('SEPLUGINS/PLUGINS.TXT').endsWith('vsh, ms0:/SEPLUGINS/categories.prx, on\r\n'), text('SEPLUGINS/PLUGINS.TXT'))
  await page.run(`t.find('.rows .row', 'gone.prx').querySelector('[title="Take out of the list"]').click()`)
  await page.until(`document.querySelector('[role=alertdialog]')`, 'the question before a line is removed')
  await page.run(`t.click('[role=alertdialog] .btn-primary')`)
  await page.until(`!t.texts('.rows .row .name').includes('gone.prx')`, 'the line to go')
  check('a line can be taken out', !text('SEPLUGINS/PLUGINS.TXT').includes('gone.prx') && text('SEPLUGINS/PLUGINS.TXT').includes('turbo_fire.prx'), text('SEPLUGINS/PLUGINS.TXT'))
  same('the backup is still the list from before the first change', text('SEPLUGINS/PLUGINS.TXT.psp-manager-backup'), listBefore)

  console.log('\nDeleting')
  await page.go('Games')
  await page.run(`t.find('.card', 'Tidal Echo').querySelector('.danger').click()`)
  await page.until(`document.querySelector('[role=alertdialog]')`, 'the question before a delete')
  same('it asks first', await page.run(`document.querySelector('#dialog-title').textContent`), 'Delete Tidal Echo?')
  check('nothing is deleted before the answer', existsSync(on('ISO/Tidal Echo.zso')))
  await page.run(`t.click('[role=alertdialog] .btn-primary')`)
  await page.until(`!t.texts('.card h2').includes('Tidal Echo')`, 'the game to go')
  check('then the file is gone', !existsSync(on('ISO/Tidal Echo.zso')))

  console.log('\nA game in a 7z archive, and a game with its patch')
  await page.go('Overview')
  const before7z = files(stick)
  await page.run(`void pspManagerDrop(${JSON.stringify(['Paper Kingdoms (USA).7z', 'Hoshi no Michi (Japan).iso', 'Star Road English v1.0.xdelta'].map(d))})`)
  await page.until(`document.querySelector('.dialog')`, 'the plan')
  const packed = await page.run(`[...document.querySelectorAll('.dialog .item')].map((row) => ({
    name: row.querySelector('.name').textContent.trim(),
    what: row.querySelector('.sub').textContent.replace(/\\s+/g, ' ').trim(),
    lines: [...row.querySelectorAll('.line')].map((l) => l.textContent.replace(/\\s+/g, ' ').trim()),
    to: row.querySelector('select')?.selectedOptions[0].textContent.trim(),
    patches: [...(row.querySelectorAll('select')[1]?.options ?? [])].map((o) => (o.selected ? '> ' : '') + o.textContent.trim()),
  }))`)
  for (const row of packed) console.log(`         ${row.name} | ${row.what} | ${row.lines.join('; ')} | → ${row.to}${row.patches.length ? ` | ${row.patches.join(', ')}` : ''}`)
  same('the patch is no row of its own: there is a row for each game', packed.map((r) => r.name), ['Paper Kingdoms', 'Hoshi no Michi'])
  const [kingdoms, hoshi] = packed
  check('a game in a 7z archive is the game inside it', kingdoms?.what.startsWith('PSP game') && kingdoms.to === 'ISO' && kingdoms.lines.includes('Unpacked from Paper Kingdoms (USA).7z; 2 other files in it are not copied') && kingdoms.patches.length === 0, JSON.stringify(kingdoms))
  check('the patch is offered for the game it fits, and chosen', hoshi?.to === 'ISO' && hoshi.lines.includes('Patched with Star Road English v1.0.xdelta. It fits this game.'), JSON.stringify(hoshi))
  same('the game can still be copied without it', hoshi?.patches, ['No patch', '> Patch: Star Road English v1.0.xdelta'])
  await page.shot('5b-plan-7z-and-patch')
  await page.run(`t.click('.dialog .btn-primary')`)
  await page.until(`t.toasts().some((text) => text.startsWith('Added 2'))`, 'the copy to finish', 60_000)
  same('exactly the two games are new on the stick', files(stick).filter((file) => !before7z.includes(file)).sort(), ['ISO/Hoshi no Michi (Japan).iso', 'ISO/Paper Kingdoms (USA).iso'])
  const translated = readFileSync(on('ISO/Hoshi no Michi (Japan).iso'))
  const original = readFileSync(d('Hoshi no Michi (Japan).iso'))
  check('the game was patched on the way: its title is the patch\'s, the rest is the game', translated.length === original.length && translated.includes('Star Road') && !translated.includes('Hoshi no Michi'))
  check('the game on the computer is as it was', original.includes('Hoshi no Michi') && !original.includes('Star Road'))
  await page.go('Games')
  await page.until(`t.texts('.card h2').includes('Star Road') && t.texts('.card h2').includes('Paper Kingdoms')`, 'the new games to be listed')
  same('both are games the app can read, the patched one under its new title', await page.run(`t.texts('.card').filter((card) => /^(Paper Kingdoms|Star Road)/.test(card)).map((card) => card.split(' ISO ')[0])`), ['Paper Kingdoms ULUS10336', 'Star Road ULJM05500'])
  await page.until(`[...document.querySelectorAll('.card img')].every((i) => i.complete && i.naturalWidth === 144)`, 'the new games\' icons')

  console.log('\nPatching a game that is on the stick')
  same('a disc image can be patched; a PS1 game and a film cannot', await page.run(`['Amber Quest', 'Lumen Drift', 'Starfall Tactics', 'Harbour Lights'].map((title) => Boolean(t.find('.card', title).querySelector('[aria-label^="Apply a patch"]')))`), [true, true, false, false])
  // A person presses that button and chooses the patch in a file dialog, which this run cannot
  // work. The path is handed over as the dialog would hand it.
  const patchDialog = '[aria-labelledby=patch-title]'
  const choosePatch = async (name) => {
    await page.run(`void pspManagerPatch('ISO/Amber Quest.cso', ${JSON.stringify(d(name))})`)
    await page.until(`document.querySelector('${patchDialog}')`, 'what the patch would do')
    return page.run(`t.texts('${patchDialog} h2, ${patchDialog} .name, ${patchDialog} .line')`)
  }
  same('a patch for another game is refused before anything is written', await choosePatch('Other Game.xdelta'), [
    'Patch Amber Quest',
    'Other Game.xdelta',
    'This patch does not fit this game. It is for another version or region of it.',
  ])
  same('and cannot be applied', await page.run(`t.find('${patchDialog} .btn-primary').disabled`), true)
  await page.run(`t.click('${patchDialog} .btn-ghost', 'Cancel')`)
  await page.until(`!document.querySelector('${patchDialog}')`, 'the dialog to close')

  const amber = readFileSync(on('ISO/Amber Quest.cso'))
  const shown = await choosePatch('Ember Quest 1.1.zip')
  same('a patch is found in its zip, tried on the packed game, and the game is kept unless asked', shown.slice(0, 4).concat(shown.slice(5)), [
    'Patch Amber Quest',
    'ember quest.ppf',
    'It fits this game.',
    'Amber Quest (patched).iso',
    'Delete the unpatched game afterwards',
    'Amber Quest.cso stays as it is, so you can go back to it.',
  ])
  await page.shot('5c-patch')
  await page.run(`t.click('${patchDialog} .btn-primary')`)
  await page.until(`t.toasts().some((text) => text.startsWith('Patched Amber Quest'))`, 'the patching to finish', 60_000)
  same('it says where the patched game is', await page.run(`t.toasts().filter((text) => text.startsWith('Patched'))`), ['Patched Amber Quest. It is on the PSP as Amber Quest (patched).iso; the unpatched game is still there.'])
  const ember = readFileSync(on('ISO/Amber Quest (patched).iso'))
  check('the patched game is a plain ISO with the patch\'s changes', ember.subarray(0x8001, 0x8006).toString() === 'CD001' && ember.includes('Ember Quest') && !ember.includes('Amber Quest'))
  check('the unpatched game is untouched', readFileSync(on('ISO/Amber Quest.cso')).equals(amber))
  await page.until(`t.texts('.card h2').includes('Ember Quest')`, 'the patched game to be listed')
  same('both are shown, each with its title and kind', await page.run(`t.texts('.card').filter((card) => /^(Amber|Ember) Quest/.test(card)).map((card) => card.split(' ').slice(0, 4).join(' '))`), ['Amber Quest ULES01432 CSO', 'Ember Quest ULES01432 ISO'])
  await page.until(`[...document.querySelectorAll('.card img')].every((i) => i.complete && i.naturalWidth === 144)`, 'the patched game\'s icon')

  // Asked for, the patched game takes the game's place: the packed game goes once the patched
  // one is complete.
  await choosePatch('Ember Quest 1.1.zip')
  await page.run(`t.click('${patchDialog} .switch')`)
  await page.until(`t.find('${patchDialog} .switch').getAttribute('aria-checked') === 'true'`, 'the switch to turn on')
  same('then it says what is deleted, and what the patched game is called', await page.run(`t.texts('${patchDialog} .name, ${patchDialog} .line').filter((text) => text.includes('Amber Quest'))`), [
    'Amber Quest.iso',
    'Amber Quest.cso is deleted once the patched game is complete. Until then both need room on the PSP.',
  ])
  await page.run(`t.click('${patchDialog} .btn-primary')`)
  await page.until(`t.toasts().filter((text) => text.startsWith('Patched Amber Quest')).some((text) => text === 'Patched Amber Quest.')`, 'the patching to finish', 60_000)
  same('the patched game is there and the packed one is gone', files(stick).filter((file) => file.includes('Amber Quest')).sort(), ['ISO/Amber Quest (patched).iso', 'ISO/Amber Quest.iso'])
  check('and it is the same patched game', readFileSync(on('ISO/Amber Quest.iso')).equals(ember))

  console.log('\nAll files, and a drop with recognising off')
  await page.go('All files')
  await page.until(`t.texts('.rows .row .name').length === 6`, 'the top folder')
  same('the top folder', await page.run(`t.texts('.rows .row .name')`), ['ISO', 'MUSIC', 'PICTURE', 'PSP', 'SEPLUGINS', 'VIDEO'])
  same('the PSP\'s own folders cannot be deleted', await page.run(`[...document.querySelectorAll('.rows .danger')].every((b) => b.disabled)`), true)
  await page.go('Settings')
  await page.run(`t.click('.switch')`)
  await page.until(`document.querySelector('.switch').getAttribute('aria-checked') === 'false'`, 'the setting to turn off')
  same('the setting is saved', JSON.parse(readFileSync(join(settings, 'settings.json'), 'utf8')).recognise, false)
  await page.go('All files')
  await page.run(`t.click('.rows button.open', 'PICTURE')`)
  await page.until(`t.texts('.path .crumb').includes('PICTURE')`, 'the PICTURE folder')
  // This drop comes the way a real one does from the window's side: as the events Tauri sends
  // when files are held over the window and let go. (What Windows does before that, from File
  // Explorer to those events, is not something this run can do.)
  const held = { paths: [d('notes.docx'), d('rapid_reload.prx')], position: { x: 400, y: 300 } }
  const drag = (name) => page.run(`window.__TAURI_INTERNALS__.invoke('plugin:event|emit_to', { target: { kind: 'Webview', label: 'main' }, event: 'tauri://drag-${name}', payload: ${JSON.stringify(held)} })`)
  await drag('enter')
  await page.until(`document.querySelector('.overlay')`, 'the overlay while files are held over the window')
  same('files held over the window show where they will go', await page.run(`t.texts('.overlay h2, .overlay p')`), ['Drop to copy to stick', 'Copied as it is into PICTURE. You see the plan first.'])
  await page.shot('6-held-over-the-window')
  await drag('drop')
  await page.until(`document.querySelector('.dialog') && !document.querySelector('.overlay')`, 'the plan, and the overlay gone')
  same('things are copied as they are, into the open folder', await page.run(`[...document.querySelectorAll('.dialog .item')].map((row) => row.querySelector('.sub').textContent.replace(/\\s+/g, ' ').trim().split(' · ')[0] + ' → ' + row.querySelector('select').selectedOptions[0].textContent.trim())`), ['Copied as it is → PICTURE', 'Copied as it is → PICTURE'])
  await page.shot('6b-plan-not-recognising')
  await page.run(`t.click('.dialog .btn-primary')`)
  await page.until(`t.toasts().some((text) => text.startsWith('Added 2'))`, 'the copy to finish', 60_000)
  check('they are in that folder', existsSync(on('PICTURE/notes.docx')) && existsSync(on('PICTURE/rapid_reload.prx')))
  check('and the plugin list was not touched', !text('SEPLUGINS/PLUGINS.TXT').includes('PICTURE'))
  await page.until(`t.texts('.rows .row .name').includes('notes.docx')`, 'the folder to show them')
  await page.shot('7-files')
  await page.go('Settings')
  await page.run(`t.click('.switch')`)
  await page.until(`document.querySelector('.switch').getAttribute('aria-checked') === 'true'`, 'the setting to turn on')
  same('the setting is saved again', JSON.parse(readFileSync(join(settings, 'settings.json'), 'utf8')).recognise, true)
  await page.shot('8-settings')

  same('no half-copied file is left behind', files(stick).filter((file) => file.endsWith('.psp-manager-part')), [])
  await page.close()

  console.log('\nStarted with --drop')
  page = await open(['--drop', d('BeatBox')])
  await page.until(`document.querySelector('.dialog')`, 'the plan to open by itself')
  same('the plan is there, and knows the app is on the stick already', await page.run(`[...document.querySelectorAll('.dialog .item')].map((row) => row.querySelector('.name').textContent.trim() + ': ' + (row.querySelector('.replace')?.textContent.replace(/\\s+/g, ' ').trim() ?? ''))`), ['Beat Box: Replaces 2 files already on the PSP'])
  await page.run(`t.click('.dialog .btn-ghost', 'Cancel')`)
  await page.until(`!document.querySelector('.dialog')`, 'the plan to close')
  await page.close()

  console.log('\nA stick that does not show its custom firmware')
  const bare = join(work, 'bare')
  mkdirSync(join(bare, 'PSP'), { recursive: true })
  page = await open([], bare)
  await page.until(`document.querySelector('.page-title')?.textContent === 'bare'`, 'the overview of the bare stick')
  await page.run(`void pspManagerDrop(${JSON.stringify([d('rapid_reload.prx')])})`)
  await page.until(`document.querySelector('.dialog .firmware')`, 'the question about the custom firmware')
  same('ARK-4 is the first guess', await page.run(`t.texts('.firmware [aria-checked=true]')`), ['ARK-4'])
  await page.run(`t.click('.firmware .style', 'PRO, ME or LME')`)
  await page.shot('9-plan-asks-firmware')
  await page.run(`t.click('.dialog .btn-primary')`)
  await page.until(`t.toasts().some((text) => text.startsWith('Added 1'))`, 'the copy to finish', 60_000)
  same('the files on the stick are the plugin and that firmware\'s list for games', files(bare).sort(), ['SEPLUGINS/game.txt', 'SEPLUGINS/rapid_reload.prx'])
  same('with the plugin switched on in it', readFileSync(join(bare, 'SEPLUGINS', 'game.txt'), 'latin1').trim(), 'ms0:/SEPLUGINS/rapid_reload.prx 1')
  await page.go('Plugins')
  await page.until(`t.texts('.rows .row .name').includes('rapid_reload.prx')`, 'the plugin on the Plugins page')
  check('the stick now shows its firmware, so the question is gone', await page.run(`!document.querySelector('.ask')`))
  await page.close()
} catch (error) {
  failures += 1
  console.error(`\nStopped: ${error.stack ?? error}`)
} finally {
  running?.kill()
  // The program may need a moment to let go of its folders.
  for (let i = 0; i < 10; i++) {
    try {
      rmSync(work, { recursive: true, force: true })
      break
    } catch {
      await sleep(500)
    }
  }
}

console.log(failures === 0 ? `\nAll as expected. Pictures: ${shots}` : `\n${failures} not as expected. Pictures: ${shots}`)
process.exit(failures === 0 ? 0 : 1)
