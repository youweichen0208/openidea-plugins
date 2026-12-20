import { resolve } from 'node:path'
import { existsSync, readFileSync, mkdirSync } from 'node:fs'
import assert from 'node:assert/strict'
import { host } from './host.mjs'
import { pathToFileURL } from 'node:url'

if (existsSync('.scratch/browsers')) process.env.PLAYWRIGHT_BROWSERS_PATH ??= resolve('.scratch/browsers')
const { webkit, chromium } = await import('playwright-core')
const example = readFileSync('examples/python.md', 'utf8')
mkdirSync('test-results', { recursive: true })

async function select(locator, from = 0, to = from) {
	await locator.evaluate(
		(node, [a, b]) => {
			node.closest('.ProseMirror').focus()
			const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT)
			function endpoint(pos) {
				walker.currentNode = node
				let next
				while ((next = walker.nextNode())) {
					if (pos <= next.length) return [next, pos]
					pos -= next.length
				}
				return [node, node.childNodes.length]
			}
			const sel = getSelection()
			sel.setBaseAndExtent(...endpoint(a), ...endpoint(b))
		},
		[from, to],
	)
}
async function exercise(browser, name) {
	const app = await host(browser, example)
	const { page, frame, editor, until } = app
	const keyboard = page.keyboard
	const shot = (label) => page.screenshot({ path: 'test-results/' + name + '-' + label + '.png' })
	try {
		const nav = frame.locator('.outline-row')
		assert.equal(await editor.locator('h1').count(), 9)
		assert.equal(await nav.count(), 18)
		assert.equal(await editor.locator('.gutter').first().textContent(), '1\n2\n3')
		assert.equal(await editor.locator('.hljs-keyword').first().textContent(), 'import')
		assert.equal(await editor.locator('mark').first().innerText(), 'import 工具箱名')
		assert.equal(app.replaces, 0)
		await shot('document')
		await nav.nth(4).click()
		await frame.locator('.outline-row[aria-current]').filter({ hasText: '2. 列表' }).waitFor()
		await nav.first().click()
		await frame.getByRole('button', { name: '收起大纲' }).click()
		assert.ok(!(await nav.first().isVisible()))
		await frame.getByRole('button', { name: '展开大纲' }).click()
		await select(editor.locator('h1').first(), 3, 9)
		const toolbar = frame.locator('.format-bar')
		await toolbar.waitFor()
		await shot('format')
		await toolbar.getByTitle('黄色高亮').click()
		await until(() => app.text.startsWith('# 1. <mark>module</mark>'), 'highlight')
		await keyboard.press('Meta+z')
		await until(() => app.text === example, 'undo')
		await select(editor.locator('h1').first(), 3, 9)
		await toolbar.getByTitle('选择高亮颜色').click()
		await frame.getByTitle('绿色高亮').click()
		await until(
			() => app.text.includes('<mark style="background-color: #ccebc5">module</mark>'),
			'green highlight',
		)
		await keyboard.press('Meta+z')
		await until(() => app.text === example, 'undo color')
		await select(editor.locator('p').first(), 6)
		await keyboard.insertText('学习')
		await until(() => app.text.includes('python学习'), 'edit Chinese')
		await app.save()
		assert.equal(app.saved, example.replace('python 本身', 'python学习 本身'))
		await app.reopen()
		assert.match(await editor.locator('p').first().textContent(), /^python学习/)
		console.log(name, 'outline, selection, undo, save and reopen OK')
		await app.external('')
		await editor.click({ position: { x: 5, y: 12 } })
		await keyboard.type('/')
		const menu = frame.locator('.slash')
		await menu.waitFor()
		assert.equal(await menu.locator('button').count(), 15)
		await shot('slash')
		await keyboard.insertText('标题')
		await menu.getByRole('option', { name: 'Heading 1' }).waitFor()
		await keyboard.press('ArrowDown')
		await keyboard.press('Enter')
		await keyboard.insertText('阅读记录')
		await until(() => app.text === '## 阅读记录', 'Chinese heading command')
		console.log(name, 'slash OK')
		async function blank() {
			await app.external('')
			await editor.click({ position: { x: 5, y: 12 } })
		}
		async function command(id, filter = id) {
			await blank()
			await keyboard.type('/' + filter)
			await menu.locator('#slash-' + id).click()
		}
		for (const [id, token] of [
			['text', ''],
			['h1', '# '],
			['h2', '## '],
			['h3', '### '],
			['h4', '#### '],
			['numbered', '1. '],
			['bulleted', '- '],
			['quote', '> '],
			['todo', '- [ ] '],
		]) {
			await command(id)
			await keyboard.insertText('读代码')
			await until(() => app.text === token + '读代码', id + ' command')
		}
		await editor.locator('.check').click()
		await until(() => app.text === '- [x] 读代码', 'check task')
		await keyboard.press('Enter')
		await keyboard.insertText('写文档')
		await until(() => app.text.includes('- [ ] 写文档'), 'new unchecked task')
		await command('divider')
		await keyboard.insertText('next')
		await until(() => app.text === '---\n\nnext', 'divider')
		console.log(name, 'list, task, headings, quote, divider OK')
		await command('code')
		await keyboard.insertText('import math\n\nprint(math.pi)')
		const language = editor.locator('select')
		await language.selectOption('python')
		await until(() => app.text === '```python\nimport math\n\nprint(math.pi)\n```', 'code block')
		assert.equal(await editor.locator('.gutter').textContent(), '1\n2\n3')
		assert.equal(await editor.locator('.hljs-keyword').textContent(), 'import')
		await select(editor.locator('pre code'), 4)
		await keyboard.type('/')
		assert.ok(!(await menu.isVisible()))
		await keyboard.press('Backspace')
		await keyboard.press('Meta+Enter')
		await keyboard.insertText('after')
		await until(() => app.text.endsWith('```\n\nafter'), 'exit code block')
		await command('link')
		await frame.getByLabel('显示文字').fill('链接')
		await frame.getByLabel('链接地址').fill('javascript:alert(1)')
		await frame.getByText('确定', { exact: true }).click()
		assert.ok(await frame.locator('dialog').isVisible())
		await frame.getByLabel('链接地址').fill('https://example.org/')
		await frame.getByText('确定', { exact: true }).click()
		await until(() => app.text === '[链接](https://example.org/)', 'link')
		await command('file')
		await frame.getByLabel('显示文字').fill('PDF')
		await frame.getByLabel('链接地址').fill('./docs/test 1.pdf')
		await frame.getByText('确定', { exact: true }).click()
		await until(() => app.text === '[PDF](./docs/test%201.pdf)', 'file')
		await command('image')
		await until(() => app.text.startsWith('![dot.png](data:image/png;base64,'), 'embedded image')
		await editor.locator('img[alt="dot.png"]').waitFor()
		await command('table')
		await keyboard.insertText('方法')
		await keyboard.press('Tab')
		await keyboard.insertText('用途')
		await until(() => app.text.startsWith('| 方法 | 用途 |'), 'table')
		console.log(name, 'code, links, image, file and table OK')
		await blank()
		await keyboard.type('/')
		await menu.waitFor()
		await keyboard.press('Escape')
		assert.equal(await menu.isVisible(), false)
		await keyboard.press('Backspace')
		await keyboard.type('## ')
		await keyboard.insertText('原理')
		await until(() => app.text === '## 原理', 'heading shortcut')
		await keyboard.press('Enter')
		await keyboard.type('```ts')
		await keyboard.press('Enter')
		await keyboard.insertText('const a = 1\nconst b = 2')
		await until(() => app.text.includes('```ts\nconst a = 1\nconst b = 2\n```'), 'fence shortcut')
		await app.save()
		await app.reopen()
		assert.equal(await editor.locator('pre code').textContent(), 'const a = 1\nconst b = 2')
		await app.external('新的正文')
		await select(editor.locator('p'), 4)
		app.delay = 90
		await keyboard.type('123456')
		await app.save()
		assert.equal(app.saved, '新的正文123456')
		app.delay = 0
		console.log(name, 'shortcuts, multi-line input and immediate save OK')
		await blank()
		const fragment = '# 来自剪贴板\n\n- [ ] 整理笔记\n- [x] 查阅 **API**\n\n```ts\nreturn 3\n```'
		await editor.evaluate((el, text) => {
			const data = new DataTransfer()
			data.setData('text/plain', text)
			el.dispatchEvent(
				new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: data }),
			)
		}, fragment)
		await until(() => app.text === fragment, 'paste Markdown as blocks')
		assert.equal(await editor.locator('h1').innerText(), '来自剪贴板')
		assert.equal(await editor.locator('li[data-checked]').count(), 2)
		assert.equal(await editor.locator('pre code').textContent(), 'return 3')
		await keyboard.press('Meta+z')
		await until(() => app.text === '', 'undo pasted Markdown')
		await keyboard.type('**bold** and `inline` and ~~done~~ and ==note==')
		await until(
			() => app.text === '**bold** and `inline` and ~~done~~ and <mark>note</mark>',
			'inline typing shortcuts',
		)
		assert.equal(await editor.locator('strong').innerText(), 'bold')
		assert.equal(await editor.locator('p code').innerText(), 'inline')
		assert.equal(await editor.locator('mark').innerText(), 'note')
		await app.external('新的正文123456')
		await select(editor.locator('p'), 10)
		console.log(name, 'Markdown paste, undo and inline syntax OK')
		app.stale = true
		await keyboard.insertText('草稿')
		await frame.getByText('另存草稿').waitFor()
		assert.equal(app.text, '新的正文123456')
		await frame.getByText('另存草稿').click()
		await until(() => app.draft === '新的正文123456草稿', 'local copy after conflict')
		await app.external('外部文本')
		assert.equal(await editor.textContent(), '新的正文123456草稿')
		app.stale = false
		await frame.getByRole('button', { name: '读取最新版本' }).click()
		await frame.getByText('确认放弃草稿并重新读取').click()
		await editor.getByText('外部文本').waitFor()
		assert.equal(await editor.getAttribute('contenteditable'), 'true')
		await app.external('- [ ] 只读\n\n```ts\nlet n = 3\n```')
		await editor.locator('p').first().click()
		await app.save()
		await app.reopen(true)
		const before = app.replaces
		assert.equal(await editor.getAttribute('contenteditable'), 'false')
		await editor.locator('button.check').click()
		assert.ok(await editor.locator('select').isDisabled())
		await keyboard.insertText('不能写入')
		await keyboard.press('Meta+b')
		assert.equal(app.replaces, before)
		assert.equal(app.text, app.saved)
		await app.reopen(false)
		await app.external(
			'# 标题\n\n<script>alert(1)</script>\n\n![外部图](https://example.org/x.png)\n\n<img src=x onerror=alert(1)>',
		)
		assert.equal(await editor.locator('script,img[src],[onerror]').count(), 0)
		assert.equal(await editor.locator('.image-ref').count(), 1)
		console.log(name, 'stale, external changes, read-only and inert HTML OK')
		await app.external(example)
		await page.setViewportSize({ width: 538, height: 806 })
		await frame.getByTitle('展开大纲').waitFor()
		await frame.locator('#scroll').evaluate((node) => (node.scrollTop = 0))
		await shot('narrow')
		await frame.getByTitle('展开大纲').click()
		await nav.nth(1).click()
		assert.equal(await nav.first().isVisible(), false)
		await app.send({ theme: { dark: true, vars: {} } })
		await frame.locator('html[data-theme="dark"]').waitFor()
		const toggle = await frame.getByTitle('展开大纲').boundingBox()
		const target = await editor.locator('h2').first().boundingBox()
		assert.ok(
			toggle.y + toggle.height <= target.y || toggle.x + toggle.width <= target.x,
			'outline control must not overlap heading',
		)
		await shot('dark-narrow')
		await page.setViewportSize({ width: 1319, height: 925 })
		await frame.getByTitle('收起大纲').waitFor()
		await nav.first().click()
		await shot('dark')
		await page.setViewportSize({ width: 365, height: 520 })
		await blank()
		await keyboard.type('/')
		await menu.waitFor()
		const bounds = await menu.boundingBox()
		assert.ok(
			bounds.x >= 0 && bounds.x + bounds.width <= 365 && bounds.y >= 0 && bounds.y + bounds.height <= 520,
		)
		await shot('dark-slash')
		console.log(name, 'light and dark, narrow and wide OK')
	} finally {
		if (app.errors.length) console.error(app.errors)
		await app.close()
	}
	assert.deepEqual(app.errors, [])
}
async function offline(browser, name) {
	const page = await browser.newPage({ acceptDownloads: true, viewport: { width: 1319, height: 925 } })
	page.setDefaultTimeout(4500)
	const url = pathToFileURL('dist/preview.html').href
	const errors = []
	page.on('pageerror', (error) => errors.push(error.message))
	page.on('request', (req) => {
		if (req.url() !== url && !req.url().startsWith('blob:')) errors.push(req.url().slice(0, 128))
	})
	try {
		await page.goto(url)
		const editor = page.locator('.ProseMirror')
		await editor.locator('h1').first().waitFor()
		await page.getByTitle('新建空白笔记').click()
		await page.keyboard.type('/h1')
		await page.keyboard.press('Enter')
		await page.keyboard.insertText('读代码 📝')
		await page.keyboard.press('Enter')
		await page.keyboard.insertText('我的笔记')
		const downloaded = page.waitForEvent('download')
		await page.keyboard.press('Meta+s')
		const file = await downloaded
		const output = readFileSync(await file.path(), 'utf8')
		assert.equal(output, '# 读代码 📝\n\n我的笔记')
		const open = page.waitForEvent('filechooser')
		await page.getByTitle('打开本地 Markdown').click()
		const picker = await open
		await picker.setFiles({
			name: 'Notes.markdown',
			mimeType: 'text/markdown',
			buffer: Buffer.from(output),
		})
		await page.getByText('Notes', { exact: true }).waitFor()
		assert.equal(await editor.locator('h1').innerText(), '读代码 📝')
		await page.getByTitle('切换明暗主题').click()
		assert.equal(await page.locator('html').getAttribute('data-theme'), 'dark')
		assert.deepEqual(errors, [])
		console.log(name, 'standalone offline preview, file import and download OK')
	} finally {
		await page.close()
	}
}
for (const engine of [webkit, chromium]) {
	if (process.argv[2] && process.argv[2] !== engine.name()) continue
	const browser = await engine.launch(
		engine === webkit ? {} : { channel: process.env.CHROME_CHANNEL || 'chrome' },
	)
	try {
		await exercise(browser, engine.name())
		await offline(browser, engine.name())
	} finally {
		await browser.close()
	}
}
