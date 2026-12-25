import {
	constants,
	copyFileSync,
	existsSync,
	lstatSync,
	mkdirSync,
	readFileSync,
	realpathSync,
	renameSync,
	symlinkSync,
	unlinkSync,
	writeFileSync,
} from 'node:fs'
import { homedir } from 'node:os'
import { resolve, dirname } from 'node:path'
import { spawn } from 'node:child_process'
import { once } from 'node:events'

const linkOnly = process.argv.includes('--link')
const prepareOnly = process.argv.includes('--prepare')
const project = resolve('.scratch/notes')
const id = 'local.openidea-wiki'

function linkWiki() {
	if (process.platform !== 'darwin' && !process.env.OPENIDEA_PLUGINS_DIR)
		throw new Error('Set OPENIDEA_PLUGINS_DIR to the OpenIDEA plugins directory.')
	const root = resolve(
		process.env.OPENIDEA_PLUGINS_DIR ||
			resolve(homedir(), 'Library/Application Support/ai.l0ng.openidea/plugins'),
	)
	const plugin = realpathSync('dist/openidea-wiki')
	if (!existsSync(resolve(plugin, 'plugin.toml'))) throw new Error('Run npm run build first.')
	if (existsSync(resolve(root, id))) throw new Error('Uninstall the packaged OpenIDEA Wiki before linking.')

	// Top-level packages are treated as installed. Register the symlink as a reloadable development plugin.
	const link = resolve(root, '.linked', id)
	const file = resolve(root, 'links.json')
	const links = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : { paths: [] }
	if (!Array.isArray(links.paths) || !links.paths.every((path) => typeof path === 'string'))
		throw new Error('Unexpected OpenIDEA links format in ' + file)
	mkdirSync(dirname(link), { recursive: true })
	if (!lstatSync(link, { throwIfNoEntry: false })) symlinkSync(plugin, link, 'dir')
	if (realpathSync(link) !== plugin) throw new Error('Another plugin already exists at ' + link)
	if (!links.paths.some((path) => path === link || (existsSync(path) && realpathSync(path) === plugin))) {
		links.paths.push(link)
		const temp = file + '.' + process.pid + '.tmp'
		writeFileSync(temp, JSON.stringify(links, null, 2) + '\n', { flag: 'wx', mode: 0o600 })
		renameSync(temp, file)
	}

	const old = resolve(project, '.openidea/plugins', id)
	if (
		lstatSync(old, { throwIfNoEntry: false })?.isSymbolicLink() &&
		existsSync(old) &&
		realpathSync(old) === plugin
	)
		unlinkSync(old)
	console.log('Global Wiki plugin:', link, '->', plugin)
}

if (!prepareOnly) linkWiki()
if (!linkOnly) {
	mkdirSync(project, { recursive: true })
	for (const filename of ['python.md', 'module.py']) {
		const dest = resolve(project, filename)
		if (!existsSync(dest)) copyFileSync('examples/' + filename, dest, constants.COPYFILE_EXCL)
	}
	console.log('Demo project at ' + project)
}
if (!linkOnly && !prepareOnly) {
	if (process.platform !== 'darwin')
		throw new Error('This launcher targets macOS. Use the package in dist/ on other platforms.')
	const exe = process.env.OPENIDEA_BIN || '/Applications/OpenIDEA.app/Contents/MacOS/openidea'
	if (!existsSync(exe)) throw new Error('Set OPENIDEA_BIN to the OpenIDEA executable.')
	const child = spawn(exe, [project, '--file', 'python.md'], { stdio: 'inherit' })
	const [code, signal] = await once(child, 'exit')
	if (signal) console.log('OpenIDEA stopped by ' + signal)
	process.exitCode = code ?? 1
}
