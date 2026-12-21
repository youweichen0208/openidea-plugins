import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import {
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	realpathSync,
	rmSync,
	symlinkSync,
	writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, resolve } from 'node:path'

test('the editor package requests no process permissions', () => {
	for (const file of ['plugin.toml', 'dist/openidea-wiki/plugin.toml']) {
		assert.doesNotMatch(readFileSync(file, 'utf8'), /process:/)
	}
})

test('global Wiki link preserves other plugins and migrates only the matching demo link', (t) => {
	const cwd = realpathSync(mkdtempSync(resolve(tmpdir(), 'wiki-dev-')))
	t.after(() => rmSync(cwd, { recursive: true, force: true }))
	const root = resolve(cwd, 'plugins')
	const plugin = resolve(cwd, 'dist/openidea-wiki')
	const old = resolve(cwd, '.scratch/notes/.openidea/plugins/local.openidea-wiki')
	const file = resolve(root, 'links.json')
	const link = resolve(root, '.linked/local.openidea-wiki')
	for (const dir of [root, plugin, dirname(old)]) mkdirSync(dir, { recursive: true })
	writeFileSync(resolve(plugin, 'plugin.toml'), 'id = "local.openidea-wiki"')
	writeFileSync(file, JSON.stringify({ paths: ['/other/plugin'] }))
	symlinkSync(plugin, old, 'dir')
	const run = () =>
		execFileSync(process.execPath, [resolve('scripts/dev.mjs'), '--link'], {
			cwd,
			env: { ...process.env, OPENIDEA_PLUGINS_DIR: root },
			stdio: 'pipe',
		})
	run()
	assert.equal(existsSync(old), false)
	symlinkSync(root, old, 'dir')
	run()
	assert.equal(realpathSync(old), root)
	assert.equal(realpathSync(link), plugin)
	assert.deepEqual(JSON.parse(readFileSync(file, 'utf8')).paths, ['/other/plugin', link])
	writeFileSync(file, 'malformed')
	assert.throws(run)
	assert.equal(readFileSync(file, 'utf8'), 'malformed')
})
