import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { delimiter, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

export const root = fileURLToPath(new URL('../', import.meta.url))
export const npmCommand = process.platform === 'win32' ? 'npm.cmd' : 'npm'

export const plugins = [
  {
    id: 'local.openidea-wiki',
    name: 'OpenIDEA Wiki',
    relative: 'plugins/openidea-wiki',
    source: resolve(root, 'plugins/openidea-wiki'),
    target: resolve(root, 'plugins/openidea-wiki/dist/openidea-wiki'),
    manifest: resolve(root, 'plugins/openidea-wiki/dist/openidea-wiki/plugin.toml'),
  },
  {
    id: 'youweichen.workspace',
    name: 'Workspace',
    relative: 'plugins/openidea-workspace-plugin',
    source: resolve(root, 'plugins/openidea-workspace-plugin'),
    target: resolve(root, 'plugins/openidea-workspace-plugin'),
    manifest: resolve(root, 'plugins/openidea-workspace-plugin/plugin.toml'),
  },
]

export function run(command, args, { cwd = root, capture = false } = {}) {
  const result = spawnSync(command, args, {
    cwd,
    env: process.env,
    encoding: 'utf8',
    stdio: capture ? 'pipe' : 'inherit',
  })
  if (result.error) throw new Error(`Cannot run ${command}: ${result.error.message}`)
  if (result.status !== 0) {
    if (capture) {
      if (result.stdout) process.stdout.write(result.stdout)
      if (result.stderr) process.stderr.write(result.stderr)
    }
    throw new Error(`${command} ${args.join(' ')} exited with status ${result.status ?? 'unknown'}`)
  }
  return result.stdout?.trim() || ''
}

function assertCommand(command, args = ['--version']) {
  const result = spawnSync(command, args, { env: process.env, stdio: 'ignore' })
  if (result.error || result.status !== 0) throw new Error(`Required command is unavailable: ${command}`)
}

export function prepareEnvironment({ build = true } = {}) {
  const cargoBin = resolve(homedir(), '.cargo', 'bin')
  process.env.PATH = [cargoBin, ...(process.env.PATH || '').split(delimiter).filter(Boolean)].join(delimiter)

  const [major, minor] = process.versions.node.split('.').map(Number)
  if (major < 22 || (major === 22 && minor < 19)) {
    throw new Error(`Node.js 22.19 or newer is required; current version is ${process.versions.node}`)
  }

  assertCommand('git')
  if (!build) return

  assertCommand(npmCommand)
  assertCommand('cargo')
  assertCommand('rustup')
  assertCommand('zip', ['-v'])
  assertCommand('unzip', ['-v'])
  const targets = run('rustup', ['target', 'list', '--installed'], { capture: true }).split('\n')
  if (!targets.includes('wasm32-wasip2')) {
    throw new Error('Missing Rust target. Run: rustup target add wasm32-wasip2')
  }
}

export function ensureSubmodules() {
  for (const plugin of plugins) {
    if (!existsSync(resolve(plugin.source, 'plugin.toml'))) {
      run('git', ['submodule', 'update', '--init', '--recursive', '--', plugin.relative])
    }
    if (!existsSync(resolve(plugin.source, 'plugin.toml'))) {
      throw new Error(`Submodule did not initialize correctly: ${plugin.relative}`)
    }
  }
}

export function readManifest(plugin) {
  const manifest = readFileSync(plugin.manifest, 'utf8')
  const id = manifest.match(/^id = "([^"]+)"/m)?.[1]
  const version = manifest.match(/^version = "([^"]+)"/m)?.[1]
  if (id !== plugin.id || !version) throw new Error(`Invalid plugin manifest: ${plugin.manifest}`)
  return { id, version }
}

export function pluginsDirectory() {
  if (process.env.OPENIDEA_PLUGINS_DIR) return resolve(process.env.OPENIDEA_PLUGINS_DIR)
  if (process.platform === 'darwin') {
    return join(homedir(), 'Library', 'Application Support', 'ai.l0ng.openidea', 'plugins')
  }
  if (process.platform === 'win32') {
    return join(process.env.APPDATA || join(homedir(), 'AppData', 'Roaming'), 'ai.l0ng.openidea', 'plugins')
  }
  return join(process.env.XDG_DATA_HOME || join(homedir(), '.local', 'share'), 'ai.l0ng.openidea', 'plugins')
}
