import { readFileSync } from 'node:fs'
import { strict as assert } from 'node:assert'
const { packages } = JSON.parse(readFileSync('package-lock.json', 'utf8'))
for (const [name, entry] of Object.entries(packages)) {
	if (!name) continue
	const url = new URL(entry.resolved)
	assert.equal(url.origin, 'https://registry.npmjs.org', name)
	assert.ok(url.pathname.endsWith('-' + entry.version + '.tgz'), name)
	assert.match(entry.integrity, /^sha512-/, name)
}
console.log('Checked ' + (Object.keys(packages).length - 1) + ' locked packages')
