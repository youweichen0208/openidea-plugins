import { existsSync, copyFileSync, mkdirSync, symlinkSync, realpathSync, constants } from 'node:fs'
import { resolve, dirname, relative } from 'node:path'
import { spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'

const home = resolve('.scratch/dev')
const project = resolve('.scratch/notes')
const plugin = resolve('dist/openidea-wiki')
const link = resolve(project, '.openidea/plugins/local.openidea-wiki')
mkdirSync(dirname(link), { recursive: true })
for (const filename of ['python.md', 'module.py']) {
	const dest = resolve(project, filename)
	if (!existsSync(dest)) copyFileSync('examples/' + filename, dest, constants.COPYFILE_EXCL)
}
// A project plugin works even if OpenIDEA forwards the command to a running
// instance. No changes to global plugin links or permission grants.
if (!existsSync(link)) symlinkSync(relative(dirname(link), plugin), link, 'dir')
if (realpathSync(link) !== realpathSync(plugin)) throw new Error('Another plugin already exists at ' + link)
console.log('Demo project at ' + project)
console.log('Project plugin at ' + link)
if (!process.argv.includes('--prepare')) {
	if (process.platform !== 'darwin')
		throw new Error('This launcher targets macOS. Use the package in dist/ on other platforms.')
	const exe = process.env.OPENIDEA_BIN || '/Applications/OpenIDEA.app/Contents/MacOS/openidea'
	if (!existsSync(exe)) throw new Error('Set OPENIDEA_BIN to the OpenIDEA executable.')
	if (spawnSync('/usr/bin/pgrep', ['-x', 'openidea']).status === 0) {
		console.log('OpenIDEA 已在运行，练习项目将在当前实例中打开。')
	}
	mkdirSync(home, { recursive: true })
	const child = spawn(exe, [project, '--file', 'python.md'], {
		env: {
			...process.env,
			HOME: home,
			OPENIDEA_LOCAL_DATA_DIR: resolve(home, 'local'),
			OPENIDEA_PLUGINS_DIR: resolve(home, 'plugins'),
		},
		stdio: 'inherit',
	})
	const [code, signal] = await once(child, 'exit')
	if (signal) console.log('OpenIDEA stopped by ' + signal)
	process.exitCode = code ?? 1
}
