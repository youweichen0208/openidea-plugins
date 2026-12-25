import assert from 'node:assert/strict'
import { host } from './host.mjs'

export async function compare(browser, name, select) {
	const app = await host(browser, '')
	const { editor, page, frame, until } = app
	const key = page.keyboard
	const undo = () => key.press('Meta+z')
	const redo = () => key.press('Meta+Shift+z')
	async function roundtrip() {
		const text = app.text
		await app.save()
		assert.equal(app.saved, text)
		await app.reopen()
		assert.equal(app.text, text)
	}
	async function command(type) {
		await editor.locator('p').last().click()
		await key.type('/' + type)
		await frame.locator('#slash-' + type).click()
	}
	try {
		await command('column')
		const columns = editor.locator('.wiki-column')
		await until(() => app.text.includes('openwiki:columns'), 'columns')
		await undo()
		assert.equal(await columns.count(), 0)
		await until(() => app.text === '', 'undo column')
		await redo()
		await columns.first().click()
		await key.insertText('left')
		await columns.last().click()
		await key.insertText('right')
		await until(() => app.text.includes('right'), 'second column')
		await roundtrip()
		assert.deepEqual(await columns.allTextContents(), ['left', 'right'])
		await columns.last().click()
		await key.press('Meta+Enter')
		await command('callout')
		await key.insertText('注意')
		await until(() => app.text.includes('注意'), 'callout')
		await roundtrip()
		assert.equal(await editor.locator('aside').textContent(), '注意')
		assert.equal(await editor.locator('aside').evaluate((el) => getComputedStyle(el).paddingLeft), '44px')
		assert.equal((await columns.first().boundingBox()).y, (await columns.last().boundingBox()).y)
		await page.screenshot({ path: 'test-results/' + name + '-layouts.png' })
		await page.setViewportSize({ width: 480, height: 830 })
		assert.ok((await columns.last().boundingBox()).y > (await columns.first().boundingBox()).y)
		await page.setViewportSize({ width: 1319, height: 925 })
		await app.external('**粗体**正文')
		const bar = frame.locator('.format-bar')
		async function choose(label) {
			await bar.getByTitle('转换块类型').click()
			await frame.locator('.block-menu').getByText(label, { exact: true }).click()
		}
		await select(editor.locator('p'), 0, 2)
		await choose('二级标题')
		await until(() => app.text === '## **粗体**正文', 'block conversion')
		await undo()
		await until(() => app.text === '**粗体**正文', 'undo conversion')
		await redo()
		await select(editor.locator('h2'), 0, 2)
		await bar.getByTitle('居中对齐').click()
		await until(() => app.text.includes('openwiki:center'), 'center')
		await undo()
		await until(() => app.text === '## **粗体**正文', 'undo alignment')
		await redo()
		await until(() => app.text.includes('openwiki:center'), 'redo alignment')
		await roundtrip()
		assert.equal(await editor.locator('h2').evaluate((h) => getComputedStyle(h).textAlign), 'center')
		await select(editor.locator('h2'), 0, 2)
		await bar.getByTitle('右对齐').click()
		await until(() => app.text.includes('openwiki:right'), 'right')
		await bar.getByTitle('左对齐').click()
		await until(() => app.text === '## **粗体**正文', 'left')
		await choose('提示块')
		await until(() => app.text.includes('openwiki:callout'), 'wrap callout')
		await undo()
		await until(() => app.text === '## **粗体**正文', 'undo callout')
		await app.external('ordinary **bold**')
		await select(editor.locator('p'), 0, 3)
		await bar.getByTitle('转换块类型').click()
		assert.ok(await frame.locator('.block-menu').getByText('代码块', { exact: true }).isDisabled())
		await key.press('Escape')
		await select(editor.locator('p'), 0, 3)
		await choose('待办')
		await until(() => app.text === '- [ ] ordinary **bold**', 'convert to task')
		await select(editor.locator('li p'), 0, 3)
		await choose('正文')
		await until(() => app.text === 'ordinary **bold**', 'lift task')
		await app.external('print(42)')
		await select(editor.locator('p'), 0, 9)
		await choose('代码块')
		await until(() => app.text === '```python\nprint(42)\n```', 'convert to Python block')
		await undo()
		await until(() => app.text === 'print(42)', 'undo code conversion')
		await app.external('')
		await editor.locator('p').click()
		const headings = []
		for (let level = 1; level <= 6; level++) {
			const prefix = '#'.repeat(level) + ' 10.'
			const heading = editor.locator('h' + level)
			await key.type(prefix)
			assert.equal(await heading.locator('.number').count(), 0)
			await key.press('Space')
			assert.equal(await heading.locator('.number').count(), level <= 3 ? 1 : 0)
			await key.type('Node')
			headings.push(prefix + ' Node')
			await until(() => app.text === headings.join('\n\n'), 'keep heading number at level ' + level)
			if (level <= 3) assert.deepEqual(await heading.locator('.number').evaluate((el) => {
				const s = getComputedStyle(el)
				const h = getComputedStyle(el.parentElement)
				return [el.textContent, s.color, s.fontWeight, s.fontSize === h.fontSize, s.color !== h.color]
			}), ['10.', 'rgb(20, 86, 240)', '600', true, true])
			if (level < 6) await key.press('Enter')
		}
		await roundtrip()
		assert.equal(await editor.locator('.number').count(), 3)
		assert.equal(await editor.locator('ol').count(), 0)
		await page.screenshot({ path: 'test-results/' + name + '-heading-numbers.png' })
		await app.external('## 2.1 Section\n\n### 3、 三\n\n1. List')
		assert.deepEqual(await editor.locator('.number').allTextContents(), [])
		assert.equal(await editor.locator('ol').count(), 1)
		console.log(name, 'layouts, toolbar conversions and alignment OK')

		const table = '| A | B |\n| :--- | ---: |\n| one | two |'
		await app.external(table + '\n\n' + table)
		const first = editor.locator('table').first()
		const tool = (id) => frame.locator('.table-tools [data-action="' + id + '"]')
		await first.locator('th').first().click()
		await tool('header').click()
		await until(() => app.text.startsWith('<!-- openwiki:no-header -->'), 'remove header')
		assert.equal(await first.locator('th').count(), 0)
		await undo()
		await until(() => app.text === table + '\n\n' + table, 'undo header')
		await redo()
		await first.locator('td').first().click()
		await tool('row-before').click()
		await until(() => app.text.includes('|  |  |'), 'new body row')
		await roundtrip()
		assert.equal(await first.locator('td').count(), 6)
		assert.equal(
			await first
				.locator('td')
				.nth(1)
				.evaluate((el) => el.style.textAlign),
			'right',
		)
		assert.equal(await editor.locator('th').count(), 2)
		await first.locator('td').first().click()
		await tool('delete-row').click()
		await tool('header').click()
		await until(() => app.text === table + '\n\n' + table, 'restore header')
		console.log(name, 'toggle headers, preserve other table and alignment OK')

		const refs =
			'![local](./docs/a%20b.png) ![web](https://images.example.org/p.png) ![denied](https://bad.example.org/x.png?secret) [file](./docs/test%201.pdf)'
		await app.external(refs)
		await until(async () => (await editor.locator('img[src]').count()) === 2, 'automatic image resolution')
		assert.equal(app.text, refs)
		await editor.locator('a').click()
		await until(
			() => app.requests.some((r) => r.op === 'open' && r.path === './docs/test 1.pdf'),
			'open relative file',
		)
		await editor.locator('a').click({ modifiers: ['Alt'] })
		await frame.locator('dialog').waitFor()
		await key.press('Escape')
		const placeholder = editor.locator('.image-ref:visible')
		await until(async () => (await placeholder.textContent()).includes('请求授权'), 'permission hint')
		assert.ok(!(await placeholder.getAttribute('title')).includes('secret'))
		assert.ok((await placeholder.textContent()).includes('bad.example.org'))
		assert.ok(!app.requests.some((r) => r.op === 'retry'))
		await placeholder.click()
		await until(
			() => app.requests.filter((r) => r.path.includes('bad.example')).length === 2,
			'denied retry',
		)
		const data = await editor.locator('img[src]').first().getAttribute('src')
		const failed = app.requests.filter((r) => r.path.includes('bad.example'))
		assert.deepEqual(
			failed.map((r) => r.op),
			['remote', 'retry'],
		)
		assert.ok(app.requests.some((r) => r.op === 'cancel' && r.id === failed[0].id))
		await until(async () => (await placeholder.textContent()).includes('请求授权'), 'retry denied')
		await app.send({ text: 'wiki:' + failed[0].id + ':ok:' + data })
		assert.equal(await editor.locator('img[src]').count(), 2)
		await app.send({ text: 'wiki:' + failed[1].id + ':ok:' + data })
		await until(async () => (await editor.locator('img[src]').count()) === 3, 'command retry')
		assert.equal(app.text, refs)
		await roundtrip()
		await until(
			async () => (await editor.locator('img[src]').count()) === 2,
			'reopened relative and remote images',
		)
		await app.external(
			'![invalid](http://example.org/a.png) ![local](https://localhost/a.png) ![ip](https://127.0.0.1/a.png) ![bad](./docs/a%252fb.png)',
		)
		assert.equal(await editor.locator('img[src]').count(), 0)
		assert.ok(!app.requests.some((r) => /localhost|127\.0\.0\.1|^http:|%2f/.test(r.path)))
		await app.external('')
		for (const [override, reason] of [
			[{ scope: 'read-denied' }, '宿主拒绝 project.read'],
			[{ scope: 'restricted' }, '隐藏路径'],
			[{ scope: 'sibling' }, '无法确认项目读取环境'],
			[{ scope: 'no-editor' }, '没有传入当前文档'],
			[{ legacy: true }, 'WASM 未响应'],
			[{ backend: '0000000000000000' }, '构建不一致'],
			[{ noSuggestion: true }, '无法核实同目录'],
		]) {
			Object.assign(app.dialogs, override)
			const start = app.requests.length
			await command('screenshot')
			await until(() => app.text.includes('data:image/png;base64,'), 'safe fallback ' + reason)
			assert.ok((await frame.locator('#toast').textContent()).includes(reason))
			assert.equal(app.dialogs.saves, 0)
			if (!override.noSuggestion)
				assert.deepEqual(app.requests.slice(start).map((r) => r.op), ['status'])
			await undo()
			await until(() => app.text === '', 'undo safe fallback')
			if (override.scope === 'restricted' || override.scope === 'read-denied') {
				await redo()
				await until(() => app.text.includes('data:image/png;base64,'), 'redo embedded screenshot')
				await roundtrip()
				await editor.locator('img[src]').waitFor()
				assert.deepEqual(app.requests.slice(start).map((r) => r.op), ['status'])
				await app.external('')
			}
			for (const k of Object.keys(override)) delete app.dialogs[k]
		}
		await frame.getByText('插件诊断', { exact: true }).click()
		const diagnostic = frame.locator('dialog')
		await diagnostic.getByText(/project.read 可用/).waitFor()
		const ids = (await diagnostic.innerText()).match(/[a-f0-9]{16}/g)
		assert.equal(ids.length, 2)
		assert.equal(ids[0], ids[1])
		await diagnostic.getByText('关闭').click()
		assert.equal(app.text, '')
		app.files.set('./dot.png', app.files.get('./docs/a b.png'))
		await command('screenshot')
		await until(() => app.text === '![dot.png](./dot.png)', 'reuse exact sibling')
		assert.equal(app.dialogs.saves, 0)
		await undo()
		await until(() => !app.text, 'undo reuse')
		await redo()
		await until(() => !!app.text, 'redo reuse')
		await roundtrip()
		await editor.locator('img[src]').waitFor()
		app.files.set('./dot.png', 'different')
		await app.external('')
		await command('screenshot')
		await until(() => app.text.includes('screenshot-01.png]('), 'first screenshot')
		assert.ok(!app.text.includes('data:'))
		assert.equal(app.dialogs.saves, 1)
		assert.equal(app.files.get('./dot.png'), 'different')
		app.files.delete('./dot.png')
		await key.press('Enter')
		await command('screenshot')
		await until(() => app.text.includes('screenshot-02.png]('), 'second screenshot')
		await undo()
		await until(() => !app.text.includes('screenshot-02.png'), 'undo screenshot')
		assert.equal([...app.files.keys()].filter((k) => k.includes('screenshot')).length, 2)
		await redo()
		await until(() => app.text.includes('screenshot-02.png'), 'redo screenshot')
		await roundtrip()
		await until(
			async () => (await editor.locator('img[src]').count()) === 2,
			'reopened screenshot references',
		)
		await app.external('')
		await editor.locator('p').click()
		await editor.evaluate((el, base64) => {
			const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0))
			const data = new DataTransfer()
			data.items.add(new File([bytes], 'sample.png', { type: 'image/png' }))
			el.dispatchEvent(
				new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: data }),
			)
		}, app.files.get('./docs/a b.png'))
		await until(() => app.text.includes('data:image/png;base64,'), 'paste PNG')
		const pasted = app.text
		await editor.locator('img[src]').click()
		await editor.locator('.image-save').click()
		await until(() => app.text.includes('screenshot-03.png'), 'export paste to PNG')
		const exported = app.text
		assert.ok(exported.includes('![sample.png](./') && !exported.includes('data:'))
		await undo()
		await until(() => app.text === pasted, 'undo export')
		await redo()
		await until(() => app.text === exported, 'redo export')
		await roundtrip()
		await editor.locator('img[src]').waitFor()
		await app.external('')
		app.dialogs.cancel = true
		await command('screenshot')
		await until(() => app.dialogs.cancelled && app.text === '', 'cancel screenshot')
		app.dialogs.cancel = false
		app.dialogs.mismatch = true
		await command('screenshot')
		await until(() => app.text.includes('data:image/png;base64,'), 'fallback for mismatched bytes')
		assert.ok(!app.text.includes('/project'))
		app.dialogs.mismatch = false
		app.dialogs.outside = true
		await app.external(
			'![invalid](http://example.org/a.png) ![local](https://localhost/a.png) ![ip](https://127.0.0.1/a.png) ![bad](./docs/a%252fb.png)',
		)
		assert.equal(await editor.locator('img[src]').count(), 0)
		assert.ok(!app.requests.some((r) => /localhost|127\.0\.0\.1|^http:|%2f/.test(r.path)))
		await app.external('')
		await command('screenshot')
		await until(() => app.text.includes('data:image/png;base64,'), 'outside project embeds safely')
		assert.ok(!app.text.includes('/outside/'))
		app.dialogs.outside = false
		if (process.platform !== 'win32') {
			for (const directory of [false, true]) {
				const finish = app.outsideLink(directory)
				const { name, refused } = app.dialogs.symlink
				const ref = '![linked](./' + name + ')'
				await app.external(ref)
				await until(() => refused.includes('image'), 'outside symlink requested')
				assert.equal(await editor.locator('img[src]').count(), 0)
				assert.equal(app.text, ref)
				await app.external('')
				await command('screenshot')
				await until(() => app.text.includes('data:image/png;base64,'), 'symlink readback denied')
				assert.ok(refused.includes('saved'))
				assert.ok(!app.text.includes('/project/'))
				await undo()
				await until(() => app.text === '', 'undo after symlink refusal')
				finish()
			}
		}
		app.dialogs.pause = true
		await app.external('')
		await command('screenshot')
		await until(() => !!app.dialogs.resume, 'saving selected PNG')
		await app.external('external change')
		app.dialogs.resume()
		await frame.getByText('正文已变化，未插入截图').waitFor()
		assert.equal(app.text, 'external change')
		await app.reopen(true)
		await frame.locator('#toast').waitFor({ state: 'hidden' })
		console.log(name, 'images, navigation and PNG references OK')
		await app.external(
			'# 9. 示例标题 H1\n\n## 9.1 示例标题 H2\n\n### 三级标题 H3\n\n#### 四级标题 H4\n\n##### 五级标题 H5\n\n###### 六级标题 H6\n\n示例正文 Body 123\n\n- 列表 List\n- [x] 待办 Todo\n\n> 引用 Quote\n\n---\n\n' +
				table +
				'\n\n~~~js\ncode\n~~~',
		)
		for (const width of [1319, 510]) {
			await page.setViewportSize({ width, height: 1000 })
			if (width === 510) await frame.locator('#outline').waitFor({ state: 'hidden' })
			await frame.evaluate(() => document.fonts.ready.then(() => true))
			const metrics = await editor.evaluate((root) => {
				const style = (s, k) => getComputedStyle(root.querySelector(s))[k]
				return [
					...[1, 2, 3, 4, 5, 6].map((i) => style('h' + i, 'fontSize')),
					style('p', 'lineHeight'),
					style('p', 'fontSize'),
					style('p', 'fontWeight'),
					style('p', 'color'),
					style('p', 'fontFamily').includes('PingFang SC'),
					style('pre', 'fontFamily').includes('Menlo'),
					style('pre', 'fontSize'),
					style('h1 .number', 'fontWeight'),
					style('h2', 'fontWeight'),
					style('li', 'marginTop'),
					style('.check', 'width'),
					style('blockquote', 'borderLeftWidth'),
					style('hr', 'borderTopWidth'),
					style('th', 'fontWeight'),
					style('td', 'paddingLeft'),
					style('pre', 'lineHeight'),
				]
			})
			assert.deepEqual(metrics, [
				'26px',
				'22px',
				'20px',
				'18px',
				'16px',
				'16px',
				'26px',
				'16px',
				'400',
				'rgb(31, 35, 41)',
				true,
				true,
				width === 510 ? '13px' : '14px',
				'600',
				'600',
				'4px',
				'16px',
				'3px',
				'1px',
				'600',
				'10px',
				width === 510 ? '22px' : '24px',
			])
			await page.screenshot({ path: 'test-results/' + name + '-blocks-' + width + '.png' })
		}
		// Compare like-for-like paragraph boxes, not pixels in scaled desktop screenshots.
		await app.external('示例正文\n\n# 标题\n\n1. 第一项\n   1. 子项\n2. 第二项\n3. 第三项')
		for (const width of [1319, 510]) {
			await page.setViewportSize({ width, height: 960 })
			await frame.locator('#outline').waitFor({ state: width === 510 ? 'hidden' : 'visible' })
			await frame.evaluate(() => document.fonts.ready.then(() => true))
			const boxes = await editor.locator('ol li > p').evaluateAll((items) =>
				items.map((p, i) => {
					const { height, top } = p.getBoundingClientRect()
					return [
						height,
						i ? top - items[i - 1].getBoundingClientRect().top : 0,
						getComputedStyle(p.parentElement.parentElement).listStyleType,
					]
				}),
			)
			assert.deepEqual(boxes, [
				[26, 0, 'decimal'],
				[26, 31, 'lower-alpha'],
				[26, 30, 'decimal'],
				[26, 30, 'decimal'],
			])
			await page.screenshot({ path: 'test-results/' + name + '-list-' + width + '.png' })
		}
		assert.deepEqual(app.errors, [])
		console.log(name, 'block styles and nested list spacing on wide and narrow screens OK')
	} finally {
		await app.close()
	}
}
