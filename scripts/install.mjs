import { copyFileSync, existsSync, lstatSync, mkdirSync, readFileSync, realpathSync, renameSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { ensurePluginSources, npmCommand, plugins, pluginsDirectory, prepareEnvironment, readManifest, run } from './common.mjs'

function sameTarget(path, target) {
  try {
    return existsSync(path) && realpathSync(path) === realpathSync(target)
  } catch {
    return false
  }
}

function readLinks(file) {
  if (!existsSync(file)) return { paths: [] }
  let links
  try {
    links = JSON.parse(readFileSync(file, 'utf8'))
  } catch (error) {
    throw new Error(`Cannot parse ${file}: ${error.message}`)
  }
  if (!links || Array.isArray(links) || !Array.isArray(links.paths) || !links.paths.every(path => typeof path === 'string')) {
    throw new Error(`Unexpected OpenIDEA links format in ${file}`)
  }
  return links
}

function planLinks() {
  const directory = pluginsDirectory()
  const linksFile = resolve(directory, 'links.json')
  const links = readLinks(linksFile)
  const plans = plugins.map(plugin => {
    const installed = resolve(directory, plugin.id)
    if (lstatSync(installed, { throwIfNoEntry: false })) {
      throw new Error(`${plugin.name} is already installed at ${installed}. Uninstall that package before linking the development build.`)
    }

    const link = resolve(directory, '.linked', plugin.id)
    const existingLink = lstatSync(link, { throwIfNoEntry: false })
    if (existingLink && !sameTarget(link, plugin.target)) {
      throw new Error(`Another plugin already occupies ${link}`)
    }

    const registered = links.paths.find(path => sameTarget(path, plugin.target))
    return { plugin, link, registered, createLink: !existingLink && !registered }
  })
  return { directory, linksFile, links, plans }
}

function linkPlugins() {
  const { directory, linksFile, links, plans } = planLinks()
  for (const { plugin, link, createLink } of plans) {
    if (!createLink) continue
    mkdirSync(dirname(link), { recursive: true })
    symlinkSync(plugin.target, link, process.platform === 'win32' ? 'junction' : 'dir')
  }

  let changed = false
  for (const { plugin, link, registered } of plans) {
    const path = registered || link
    if (!links.paths.includes(path)) {
      links.paths.push(path)
      changed = true
    }
    const { version } = readManifest(plugin)
    console.log(`${plugin.name} ${version}: ${path} -> ${plugin.target}`)
  }

  if (changed) {
    mkdirSync(directory, { recursive: true })
    const temporary = `${linksFile}.${process.pid}.tmp`
    try {
      writeFileSync(temporary, `${JSON.stringify(links, null, 2)}\n`, { flag: 'wx', mode: 0o600 })
      renameSync(temporary, linksFile)
    } catch (error) {
      unlinkSync(temporary, { force: true })
      throw error
    }
  }

  console.log(`OpenIDEA plugins directory: ${directory}`)
  console.log('Next: open Settings > Plugins, reload both plugins, and review their permission prompts.')
}

try {
  prepareEnvironment()
  ensurePluginSources()

  const wiki = plugins[0]
  run(npmCommand, ['ci'], { cwd: wiki.source })
  run(npmCommand, ['run', 'build'], { cwd: wiki.source })

  const workspace = plugins[1]
  run('cargo', ['build', '--locked', '--release', '--target', 'wasm32-wasip2'], { cwd: workspace.source })
  const workspaceWasm = resolve(workspace.source, 'target/wasm32-wasip2/release/openidea_plugin_workspace.wasm')
  if (!existsSync(workspaceWasm)) throw new Error(`Workspace build artifact is missing: ${workspaceWasm}`)
  mkdirSync(resolve(workspace.source, 'dist'), { recursive: true })
  copyFileSync(workspaceWasm, resolve(workspace.source, 'dist/plugin.wasm'))

  const wikiVersion = readManifest(wiki).version
  const artifacts = [
    resolve(wiki.target, 'plugin.wasm'),
    resolve(wiki.target, 'web/index.html'),
    resolve(wiki.target, 'web/index.js'),
    resolve(wiki.target, 'web/index.css'),
    resolve(wiki.source, `dist/${wiki.id}-${wikiVersion}.oiplugin`),
    resolve(workspace.target, 'dist/plugin.wasm'),
  ]
  for (const artifact of artifacts) {
    if (!existsSync(artifact)) throw new Error(`Build artifact is missing: ${artifact}`)
  }

  linkPlugins()
} catch (error) {
  console.error(`Plugin installation failed: ${error.message}`)
  process.exitCode = 1
}
