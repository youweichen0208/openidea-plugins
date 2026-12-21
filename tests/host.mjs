import { readFileSync, writeFileSync, mkdtempSync, rmSync, mkdirSync, realpathSync, symlinkSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, sep } from 'node:path'
import assert from 'node:assert/strict'

const base = 'http://openidea-plugin.localhost/local.openidea-wiki/test/web/'
const bridge = readFileSync('tests/fixtures/openidea/frame-bridge.js', 'utf8').trim().replace(/;$/, '')
const csp = readFileSync('tests/fixtures/openidea/csp.txt', 'utf8').trim()
const html = readFileSync('dist/openidea-wiki/web/index.html', 'utf8').replace(
	'<head>',
	() => '<head><script>(' + bridge + ')(null)</script>',
)

// Exercise the production files through the actual frame bridge. Only the
// workbench on the other side is simulated. Save writes to an isolated file.
export async function host(browser, example) {
	const dir = mkdtempSync(join(tmpdir(), 'openidea-wiki-'))
	const path = join(dir, 'python.md')
	writeFileSync(path, example)
	const page = await browser.newPage({ viewport: { width: 1319, height: 925 } })
	page.setDefaultTimeout(4500)
	const errors = []
	const requests = []
	const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='
	const files = new Map([
		['./docs/a b.png', png],
		['https://images.example.org/p.png', png],
	])
	const dialogs = { saves: 0, cancel: false, outside: false, mismatch: false }
	await page.exposeFunction('assetRequest', (msg) => {
		const [, id, op, ...rest] = msg.split(':')
		const path = rest.join(':')
		requests.push({ id, op, path })
		let result = null
		if (op === 'status' && !dialogs.legacy)
			result = (dialogs.backend || path) + ':' + (dialogs.scope || 'ready')
		if (op === 'open' && path === './docs/test 1.pdf') result = ''
		if ((op === 'remote' || op === 'retry') && path.startsWith('https://bad.example.org/'))
			return 'wiki:' + id + ':denied'
		if ((op === 'image' || op === 'remote' || op === 'retry') && files.has(path))
			result = 'data:image/png;base64,' + files.get(path)
		if (op === 'next' && !dialogs.noSuggestion) {
			const [date, n] = path.split(':')
			let i = Number(n)
			do {
				result = date + '-screenshot-' + String(i++).padStart(2, '0') + '.png'
			} while (files.has('./' + result))
		}
		if (op === 'saved' && path.startsWith('/project/notes/')) {
			const relative = './' + path.slice('/project/notes/'.length)
			if (files.has(relative)) result = relative + '\n' + files.get(relative)
		}
		// Simulate the host refusing a real file/directory symlink. Never
		// write through the link, or let a request supply the filesystem path.
		if (dialogs.symlink && ((op === 'saved' && path === '/project/notes/' + dialogs.symlink.name) ||
			(op === 'image' && path === './' + dialogs.symlink.name))) {
			const { root, link } = dialogs.symlink
			assert.ok(!realpathSync(link).startsWith(realpathSync(root) + sep))
			dialogs.symlink.refused.push(op)
			result = null
		}
		return 'wiki:' + id + ':' + (result === null ? 'error' : 'ok:' + result)
	})
	page.on('pageerror', (e) => {
		errors.push(e.message)
		console.error(e.message, e.stack?.slice(0, 300))
	})
	page.on('console', (m) => {
		if (m.type() === 'error') errors.push(m.text().slice(0, 160))
	})
	await page.route('**/*', (route) => {
		const url = route.request().url()
		const name = url.slice(base.length)
		if (!url.startsWith(base) || !/^index\.(html|css|js)$/.test(name)) {
			errors.push('Unexpected request ' + url.slice(0, 96))
			return route.abort()
		}
		const headers = { 'Access-Control-Allow-Origin': '*' }
		return name === 'index.html'
			? route.fulfill({
					body: html,
					contentType: 'text/html; charset=UTF-8',
					headers: { ...headers, 'Content-Security-Policy': csp },
				})
			: route.fulfill({ path: 'dist/openidea-wiki/web/' + name, headers })
	})
	let text = example,
		version = 0,
		readOnly = false,
		stale = false,
		delay = 0,
		draft = '',
		saves = 0,
		replaces = 0
	await page.exposeFunction('rpc', async ({ op, args }) => {
		if (op === 'document.get') return { value: { version, text, name: 'python.md', readOnly } }
		if (op === 'document.replace') {
			replaces++
			if (readOnly) return { error: 'read-only' }
			if (stale || args.version !== version) return { error: 'stale' }
			text = args.text
			version++
			const ack = version
			if (delay) await new Promise((done) => setTimeout(done, delay))
			return { value: { version: ack } }
		}
		if (op === 'save') {
			if (!readOnly) {
				writeFileSync(path, text)
				saves++
			}
			return {}
		}
		if (op === 'saveFile') {
			if (args.name.endsWith('.png')) {
				dialogs.saves++
				if (dialogs.cancel) {
					dialogs.cancelled = true
					return { value: null }
				}
				if (dialogs.pause)
					await new Promise((resolve) => {
						dialogs.resume = resolve
					})
				if (dialogs.symlink) return { value: '/project/notes/' + dialogs.symlink.name }
				files.set('./' + args.name, dialogs.mismatch ? 'bad' : args.base64)
				return { value: (dialogs.outside ? '/outside/' : '/project/notes/') + args.name }
			}
			draft = args.data
			return { value: args.name }
		}
		errors.push('Unexpected call ' + op)
		return { error: 'unsupported' }
	})
	await page.setContent(`<style>body{margin:0}iframe{border:none;width:100%;height:100%;position:absolute}</style>
	<script>
		const send=m=>document.querySelector('iframe').contentWindow.postMessage({tag:'openidea-view',...m},'*')
		addEventListener('message',async e=>{
			const m=e.data
			if(e.source!==document.querySelector('iframe').contentWindow||m?.tag!=='openidea-view')return
			if(m.key && (m.key.metaKey||m.key.ctrlKey) && m.key.key.toLowerCase()==='s')return window.rpc({op:'save'})
			if(m.text?.startsWith('wiki:'))return send({text:await window.assetRequest(m.text)})
			if(typeof m.call!=='number')return
			if(m.op==='openFile'){
				const bytes=Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='),c=>c.charCodeAt(0))
				return send({reply:m.call,value:{name:'dot.png',data:bytes}})
			}
			if(m.op==='saveFile') {
				m.args.data=new TextDecoder().decode(m.args.bytes)
				if (m.args.name.endsWith('.png'))m.args.base64=btoa(String.fromCharCode(...m.args.bytes))
			}
			const reply=await window.rpc({op:m.op,args:m.args})
			send({reply:m.call,...reply})
		})
	</script>
	<iframe sandbox="allow-scripts" src="${base}index.html"></iframe>`)
	const frame = page.frames()[1]
	const editor = frame.locator('.ProseMirror')
	await editor.waitFor()
	assert(
		await frame.evaluate(() => {
			try {
				localStorage.getItem('key')
				return false
			} catch {
				return true
			}
		}),
	)
	const until = async (fn, what) => {
		const start = Date.now()
		while (!(await fn())) {
			if (Date.now() - start > 2800) throw new Error('Timeout: ' + what + '; actual ' + text.slice(0, 180))
			await page.waitForTimeout(16)
		}
	}
	return {
		page,
		frame,
		editor,
		errors,
		requests,
		files,
		dialogs,
		outsideLink(directory) {
			const fixture = mkdtempSync(join(dir, 'links-'))
			const root = join(fixture, 'project')
			const notes = join(root, 'notes')
			const outside = join(fixture, 'outside')
			mkdirSync(notes, { recursive: true })
			mkdirSync(outside)
			const source = join(outside, 'dot.png')
			writeFileSync(source, Buffer.from(png, 'base64'), { flag: 'wx' })
			if (directory) symlinkSync(outside, join(notes, 'redirect'), 'dir')
			else symlinkSync(source, join(notes, 'dot.png'))
			const name = directory ? 'redirect/dot.png' : 'dot.png'
			dialogs.symlink = { root, name, link: join(notes, name), refused: [] }
			return () => {
				assert.equal(readFileSync(source).toString('base64'), png)
				delete dialogs.symlink
			}
		},
		until,
		get text() {
			return text
		},
		get saved() {
			return readFileSync(path, 'utf8')
		},
		get draft() {
			return draft
		},
		get replaces() {
			return replaces
		},
		set delay(ms) {
			delay = ms
		},
		set stale(value) {
			stale = value
		},
		async save() {
			const count = saves
			await page.keyboard.press('Meta+s')
			await until(() => saves > count, 'save via bridge')
		},
		async send(message) {
			await page.evaluate(
				(m) =>
					document.querySelector('iframe').contentWindow.postMessage({ tag: 'openidea-view', ...m }, '*'),
				message,
			)
		},
		async external(content) {
			text = content
			version++
			await this.send({ document: { version, text } })
			await frame.evaluate(
				() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))),
			)
		},
		async reopen(locked = false) {
			readOnly = locked
			text = this.saved
			version++
			await frame.goto(base + 'index.html')
			await editor.waitFor()
		},
		async close() {
			await page.close()
			rmSync(dir, { recursive: true })
		},
	}
}
