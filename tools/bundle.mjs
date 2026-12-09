// Builds the app for Linux or macOS and puts it in out/ under the name it is released as:
//   Linux: out/PSP-Manager-linux-x86_64.AppImage
//   macOS: out/PSP-Manager-macos.zip, PSP-Manager.app for Apple silicon and Intel in one,
//          zipped with ditto (which keeps what a Mac app needs)
// Windows has `npm run exe`. What is built for each system is set in src-tauri/tauri.linux.conf.json
// and tauri.macos.conf.json; the build's folder is cargo's target directory, so cargo is asked
// where that is.
import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, readdirSync, rmSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('..', import.meta.url))
const out = join(root, 'out')
const run = (command, args, env = {}) => execFileSync(command, args, { cwd: root, stdio: 'inherit', env: { ...process.env, ...env } })
const metadata = JSON.parse(
  execFileSync('cargo', ['metadata', '--format-version', '1', '--no-deps'], { cwd: join(root, 'src-tauri'), maxBuffer: 64 * 1024 * 1024 }).toString(),
)
const report = (file) => console.log(`${file} (${(statSync(file).size / (1024 * 1024)).toFixed(1)} MB)`)
mkdirSync(out, { recursive: true })

if (process.platform === 'linux') {
  const bundle = join(metadata.target_directory, 'release', 'bundle', 'appimage')
  rmSync(bundle, { recursive: true, force: true })
  run('npx', ['tauri', 'build'], {
    // linuxdeploy is itself an AppImage; this lets it run where FUSE is not (containers, CI).
    APPIMAGE_EXTRACT_AND_RUN: '1',
    // The Wayland libraries are left to the system: a copy of them in the AppImage that does
    // not match the system's EGL (Mesa, NVIDIA) can keep the window from drawing on Wayland.
    LINUXDEPLOY_EXCLUDED_LIBRARIES: 'libwayland-*',
  })
  const image = readdirSync(bundle).find((name) => name.endsWith('.AppImage'))
  if (!image) throw new Error(`No AppImage was made in ${bundle}.`)
  const file = join(out, 'PSP-Manager-linux-x86_64.AppImage')
  copyFileSync(join(bundle, image), file)
  report(file)
} else if (process.platform === 'darwin') {
  const target = 'universal-apple-darwin'
  run('npx', ['tauri', 'build', '--target', target])
  const app = join(metadata.target_directory, target, 'release', 'bundle', 'macos', 'PSP-Manager.app')
  const file = join(out, 'PSP-Manager-macos.zip')
  rmSync(file, { force: true })
  run('ditto', ['-c', '-k', '--keepParent', app, file])
  report(file)
} else {
  console.error('This makes the Linux and macOS builds. On Windows: npm run exe')
  process.exit(1)
}
