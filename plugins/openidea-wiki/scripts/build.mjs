import { build } from 'esbuild'
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { resolve } from 'node:path'
import assert from 'node:assert/strict'

const pkg = JSON.parse(readFileSync('package.json', 'utf8'))
const manifest = readFileSync('plugin.toml', 'utf8')
assert.equal(manifest.match(/^version = "([^"]+)"/m)[1], pkg.version)
const id = manifest.match(/^id = "([^"]+)"/m)[1]
// Version both sides of the bridge together, even for a linked development
// build whose manifest version hasn't changed. Never include user documents.
const digest = createHash('sha256')
for (const file of [
	'plugin.toml', 'package-lock.json', 'scripts/build.mjs', 'backend/Cargo.toml', 'backend/Cargo.lock',
	...['src', 'backend/src'].flatMap(dir => readdirSync(dir).sort().filter(name => /\.(ts|rs|css|html)$/.test(name)).map(name => dir + '/' + name)),
]) digest.update(file + '\0').update(readFileSync(file)).update('\0')
const buildId = digest.digest('hex').slice(0, 16)
console.log('OpenWiki build', buildId)
const plugin = resolve('dist/openidea-wiki')
const web = plugin + '/web'
mkdirSync(web, { recursive: true })
execFileSync('cargo', ['build', '--locked', '--manifest-path', 'backend/Cargo.toml', '--target', 'wasm32-wasip2', '--release'], { stdio: 'inherit', env: { ...process.env, OPENWIKI_BUILD_ID: buildId } })
copyFileSync('backend/target/wasm32-wasip2/release/wiki_link_bridge.wasm', plugin + '/plugin.wasm')
copyFileSync('vendor/openidea-plugin/LICENSE', plugin + '/OPENIDEA_SDK_LICENSE')
const rustPackages = JSON.parse(execFileSync('cargo', ['metadata', '--locked', '--manifest-path', 'backend/Cargo.toml', '--format-version', '1'], { encoding: 'utf8' })).packages
const rustNotices = rustPackages
    .filter((p) => p.name !== 'wiki-link-bridge' && p.name !== 'openidea-plugin')
    .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version))
    .map((p) => {
        const dir = resolve(p.manifest_path, '..')
        const files = readdirSync(dir).filter((f) => /^(license|licence|copying|unlicense)(?:$|[-._])/i.test(f)).sort()
        assert.ok(files.length, p.name + ' is missing its license')
        return p.name + ' ' + p.version + ' (' + p.license + ')\n\n' + files.map((f) => f + '\n' + readFileSync(resolve(dir, f), 'utf8').trim()).join('\n\n')
    }).join('\n\n----------------------------------------\n\n')
writeFileSync(plugin + '/RUST_THIRD_PARTY_NOTICES.txt', rustNotices + '\n')

const bundle = await build({
	entryPoints: ['src/main.ts'],
	outfile: web + '/index.js',
	bundle: true,
	platform: 'browser',
	format: 'iife',
	target: 'es2022',
	minify: true,
	legalComments: 'none',
	metafile: true,
	define: { __OPENWIKI_BUILD_ID__: JSON.stringify(buildId), 'process.env.NODE_ENV': '"production"' },
})
copyFileSync('plugin.toml', plugin + '/plugin.toml')
copyFileSync('src/index.html', web + '/index.html')

const deps = new Set()
for (const output of Object.values(bundle.metafile.outputs)) {
	for (const [path, { bytesInOutput }] of Object.entries(output.inputs)) {
		const mod = path.match(/^node_modules\/((?:@[^/]+\/)?[^/]+)\//)
		if (mod && bytesInOutput > 0) deps.add(mod[1])
	}
}
const notices = [...deps]
	.sort()
	.map((name) => {
		const dir = 'node_modules/' + name
		const { version } = JSON.parse(readFileSync(dir + '/package.json', 'utf8'))
		const license = readdirSync(dir).find((file) => /^license(?:[.-]|$)/i.test(file))
		assert.ok(license, name + ' is missing its license')
		return name + ' ' + version + '\n\n' + readFileSync(dir + '/' + license, 'utf8').trim()
	})
	.join('\n\n---------------------------------\n\n')
writeFileSync(web + '/THIRD_PARTY_NOTICES.txt', notices + '\n')
const archive = resolve('dist/' + id + '-' + pkg.version + '.oiplugin')
rmSync(archive, { force: true })
execFileSync(
	'zip',
	[
		'-Xq',
		archive,
		'plugin.toml',
        'plugin.wasm',
        'OPENIDEA_SDK_LICENSE',
        'RUST_THIRD_PARTY_NOTICES.txt',
		'web/index.html',
		'web/index.js',
		'web/index.css',
		'web/THIRD_PARTY_NOTICES.txt',
	],
	{ cwd: plugin },
)
execFileSync('unzip', ['-t', archive])

// The demo works from a file:// URL and uses the exact editor bundle shipped in the plugin.
const html = readFileSync(web + '/index.html', 'utf8')
const js = readFileSync(web + '/index.js', 'utf8').replace(/<\/script/gi, '<\\/script')
const css = readFileSync(web + '/index.css', 'utf8')
const sample = JSON.stringify(readFileSync('examples/python.md', 'utf8')).replaceAll('<', '\\u003c')
const preview = html
	.replace('<link rel="stylesheet" href="./index.css">', () => '<style>' + css + '</style>')
	.replace(
		'<script src="./index.js"></script>',
		() =>
			'<script type="application/json" id="example">' +
			sample +
			'</script>\n<script>' +
			js +
			'</script>\n<script type="text/plain" id="licenses">' +
			notices.replace(/<\/script/gi, '<\\/script') +
			'</script>',
	)
writeFileSync('dist/preview.html', preview)
console.log('Built ' + archive + ' and dist/preview.html (' + deps.size + ' bundled dependencies)')
