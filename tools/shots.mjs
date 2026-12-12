// Takes pictures of the interface with its sample data (src/lib/demo.ts): screenshots of the
// browser preview at twice the window's size, taken with Microsoft Edge.
//   npm run shots                 the README's pictures, into docs/screenshots
//   npm run shots -- DIR [NAME=QUERY ...]   other scenes into DIR, to look at while working
// EDGE names Edge's program if it is somewhere unusual.
import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { createServer } from 'vite'

// The picture's name, and the preview's address for it.
const README = {
  overview: '?open=overview',
  games: '?open=games',
  plan: '?scene=plan',
  patch: '?scene=patch&open=games',
  plugins: '?open=plugins',
  check: '?scene=failing',
}
// The window's own size (src-tauri/tauri.conf.json), less its title bar.
const SIZE = '1100,689'
const PORT = 1431

const [dir, ...asked] = process.argv.slice(2)
const out = dir ? resolve(dir) : fileURLToPath(new URL('../docs/screenshots', import.meta.url))
const shots = asked.length > 0 ? Object.fromEntries(asked.map((pair) => [pair.slice(0, pair.indexOf('=')), pair.slice(pair.indexOf('=') + 1)])) : README

const edge = [
  process.env.EDGE,
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
  'C:/Program Files/Microsoft/Edge/Application/msedge.exe',
].find((path) => path && existsSync(path))
if (!edge) {
  console.error('Microsoft Edge was not found. Set EDGE to the path of msedge.exe.')
  process.exit(1)
}

/** Runs a program to its end, for a minute at most. Not spawnSync: the preview's server is in
 *  this process and has to keep answering while Edge loads the page. */
function run(program, args) {
  return new Promise((done) => {
    const child = spawn(program, args, { stdio: 'ignore' })
    const timer = setTimeout(() => child.kill(), 60_000)
    child.on('exit', () => {
      clearTimeout(timer)
      done()
    })
  })
}

const server = await createServer({ server: { port: PORT, strictPort: true }, logLevel: 'error' })
await server.listen()
mkdirSync(out, { recursive: true })
// A profile of its own, so an Edge that is already open is left alone.
const profile = mkdtempSync(join(tmpdir(), 'psp-manager-shots-'))
let failed = false
try {
  for (const [name, query] of Object.entries(shots)) {
    const picture = join(out, `${name}.png`)
    rmSync(picture, { force: true })
    await run(edge, [
      '--headless',
      '--hide-scrollbars',
      '--force-device-scale-factor=2',
      `--window-size=${SIZE}`,
      `--user-data-dir=${profile}`,
      // Long enough for the sample data to arrive and the page to finish drawing.
      '--virtual-time-budget=5000',
      `--screenshot=${picture}`,
      `http://localhost:${PORT}/${query}`,
    ])
    if (existsSync(picture)) console.log(picture)
    else {
      console.error(`Edge did not make ${name}.png.`)
      failed = true
    }
  }
} finally {
  await server.close()
  rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
}
process.exit(failed ? 1 : 0)
