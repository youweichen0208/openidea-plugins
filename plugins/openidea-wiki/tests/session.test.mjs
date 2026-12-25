import { test } from 'node:test'
import assert from 'node:assert/strict'
import { DocumentSession } from '../src/session.ts'

async function setup(readOnly = false) {
	const calls = [],
		loads = [],
		errors = []
	let external
	const session = new DocumentSession(
		{
			get: async () => ({ version: 0, text: 'first', readOnly, name: 'doc.md' }),
			onChange: (fn) => {
				external = fn
			},
			replace: (version, text) =>
				new Promise((resolve, reject) => calls.push({ version, text, resolve, reject })),
		},
		{ load: (v) => loads.push(v), blocked: (e) => errors.push(e) },
	)
	await session.reload()
	return { session, calls, loads, errors, external }
}
test('serializes edits and coalesces only the unacknowledged intermediate states', async () => {
	const { session, calls, errors } = await setup()
	session.change('one')
	session.change('two')
	session.change('three')
	assert.equal(calls.length, 1)
	calls[0].resolve({ version: 1 })
	await Promise.resolve()
	assert.equal(calls[1].version, 1)
	assert.equal(calls[1].text, 'three')
	calls[1].resolve({ version: 2 })
	assert.ok(await session.synced())
	assert.equal(session.pending, false)
	assert.equal(errors.length, 0)
})
test('external updates are applied only when clean, stale and duplicate events ignored', async () => {
	const { external, loads, calls } = await setup()
	external({ text: 'from source', version: 2 })
	external({ text: 'out of date', version: 1 })
	assert.equal(loads.at(-1).text, 'from source')
	assert.equal(loads.length, 2)
	assert.equal(calls.length, 0)
})
test('does not overwrite an external change that raced a newer local draft', async () => {
	const { session, calls, loads, errors, external } = await setup()
	session.change('mine')
	session.change('my new draft')
	external({ text: 'external', version: 2 })
	calls[0].resolve({ version: 1 })
	assert.equal(await session.synced(), false)
	assert.equal(errors.length, 1)
	assert.equal(loads.length, 1)
	assert.equal(calls.length, 1)
})
test('read only documents are never replaced', async () => {
	const { session, calls } = await setup(true)
	session.change('attempt')
	assert.equal(calls.length, 0)
})
test('stale rejection freezes outgoing writes until explicit reload', async () => {
	const { session, calls, errors, loads, external } = await setup()
	session.change('mine')
	calls[0].reject(new Error('stale'))
	assert.equal(await session.synced(), false)
	assert.match(errors[0], /版本/)
	external({ text: 'newer', version: 2 })
	session.change('a second change')
	assert.equal(calls.length, 1)
	await session.reload()
	assert.equal(loads.at(-1).text, 'newer')
})

test('failed external parsing suspends writes to the unseen revision', async () => {
	let changed
	const errors = []
	const calls = []
	const session = new DocumentSession(
		{
			get: async () => ({ name: 'notes.md', version: 0, text: 'visible', readOnly: false }),
			onChange: (handler) => {
				changed = handler
			},
			replace: async (version, text) => {
				calls.push({ version, text })
				return { version: version + 1 }
			},
		},
		{
			load: (next) => {
				if (next.version > 0) throw new Error('unsupported input')
			},
			blocked: (reason) => errors.push(reason),
		},
	)
	await session.reload()
	changed({ version: 1, text: 'another version' })
	session.change('must not replace unseen document')
	assert.equal(await session.synced(), false)
	assert.equal(errors.length, 1)
	assert.equal(calls.length, 0)
})
