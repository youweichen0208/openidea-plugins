import { codeMenu } from './code-menu.mjs'
import { tableGeometry } from './table-browser.mjs'
import MarkdownIt from 'markdown-it'
import {compare} from './comparison.mjs'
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
async function clickBelowCode(browser, name) {
	const source = '~~~python\nx\n~~~\n'
	const app = await host(browser, source)
	const { page, editor, until } = app
	try {
		const code = editor.locator('.code-block')
		await code.locator('code').click()
		const { x, y, height } = await code.boundingBox()
		await page.mouse.click(x + 30, y + height + 32)
		assert.ok(
			await editor.evaluate((dom) => {
				const last = dom.lastElementChild
				return last.matches('p') && last.contains(getSelection().anchorNode)
			}),
			'clicking below the final code block should place the caret in a paragraph',
		)
		await page.mouse.click(x + 30, y + height + 100)
		assert.equal(await editor.locator('p').count(), 1)
		assert.equal(app.replaces, 0)
		await page.keyboard.insertText('继续写')
		await until(() => app.text === source + '\n继续写\n', 'type after code')
		await page.keyboard.press('Meta+z')
		await until(() => app.text === source, 'undo typing after code')
		await app.reopen(true)
		await page.mouse.click(x + 30, y + height + 32)
		assert.equal(await editor.locator('p').count(), 0)
		assert.deepEqual(app.errors, [])
		console.log(name, 'click below code, type and undo OK')
	} finally {
		await app.close()
	}
}
async function findInDocument(browser, name) {
  const source = '# Find\n\nAlpha **Be**ta alpha\n\n- alpha\n' + Array.from({ length: 80 }, (_, i) => '\n\nfiller ' + i).join('') + '\n\nfar needle\n'
  const app = await host(browser, source)
  const { page, frame, editor, until } = app
  try {
    const panel = frame.locator('.find-bar')
    const input = panel.locator('input[type=search]')
    const status = panel.locator('[role=status]')
    assert.equal(await panel.isVisible(), false)
    await editor.click()
    await page.keyboard.press('Meta+f')
    await input.waitFor({ state: 'visible' })
    await input.fill('alpha')
    await frame.waitForFunction(() => document.querySelector('.find-bar [role=status]')?.textContent === '1/3')
    assert.equal(await editor.locator('.find-match').count(), 3)
    assert.equal(await editor.locator('.find-match.current').innerText(), 'Alpha')
    await input.press('Enter')
    assert.equal(await status.innerText(), '2/3')
    await input.press('Shift+Enter')
    assert.equal(await status.innerText(), '1/3')
    await input.fill('beta')
    await frame.waitForFunction(() => document.querySelector('.find-bar [role=status]')?.textContent === '1/1')
    assert.equal((await editor.locator('.find-match.current').allTextContents()).join(''), 'Beta')
    await input.fill('needle')
    await frame.waitForFunction(() => { const el = document.querySelector('.find-match.current'); if (!el) return false; const rect = el.getBoundingClientRect(); return rect.top >= 0 && rect.bottom <= window.innerHeight })
    await input.fill('not present')
    await frame.waitForFunction(() => document.querySelector('.find-bar [role=status]')?.textContent === '0/0')
    await input.press('Escape')
    assert.equal(await panel.isVisible(), false)
    assert.equal(await editor.locator('.find-match').count(), 0)
    assert.equal(app.text, source)
    assert.equal(app.replaces, 0)
    await page.keyboard.press('Meta+f')
    await input.fill('alpha')
    await panel.getByRole('button', { name: '显示替换' }).click()
    const replacement = panel.getByLabel('替换为')
    await replacement.fill('omega')
    await panel.getByRole('button', { name: '替换当前' }).click()
    await until(() => app.text.includes('omega **Be**ta alpha'), 'replace current')
    assert.equal(await status.innerText(), '1/2')
    await panel.getByRole('button', { name: '全部替换' }).click()
    await until(() => app.text.includes('omega **Be**ta omega\n\n- omega'), 'replace all')
    assert.equal(await status.innerText(), '0/0')
    await replacement.press('Escape')
    await page.keyboard.press('Meta+z')
    await until(() => app.text.includes('omega **Be**ta alpha\n\n- alpha'), 'undo replace all')
    await page.keyboard.press('Meta+z')
    await until(() => app.text === source, 'undo replace current')
    await page.keyboard.press('Meta+f')
    await input.fill('alpha')
    await panel.getByRole('button', { name: '显示替换' }).click()
    await replacement.fill('omega')
    await panel.getByRole('button', { name: '全部替换' }).click()
    await until(() => app.text.includes('omega **Be**ta omega\n\n- omega'), 'replace all before save')
    await app.save()
    await app.reopen()
    assert.match(app.text, /omega \*\*Be\*\*ta omega/)
    await page.keyboard.press('Meta+f')
    await input.fill('needle')
    await panel.getByRole('button', { name: '显示替换' }).click()
    await replacement.fill('')
    await panel.getByRole('button', { name: '替换当前' }).click()
    await until(() => !app.text.includes('needle'), 'replace with empty text')
    await replacement.press('Escape')
    await page.keyboard.press('Meta+z')
    await until(() => app.text.includes('needle'), 'undo empty replacement')
    assert.deepEqual(app.errors, [])
    console.log(name, 'document find and replace OK')
  } finally {
    await app.close()
  }
}



async function tableAlignment(browser, name) {
  const source = '| A | B |\n| :--- | ---: |\n| one | two |\n'
  const app = await host(browser, source)
  const { page, frame, editor, until } = app
  try {
    const table = editor.locator('table')
    const tools = frame.locator('.table-tools')
    await table.locator('th').first().click()
    await tools.locator('[data-action="row-before"]').click()
    assert.equal(await table.locator('th').nth(0).evaluate(el => el.style.textAlign), 'left')
    assert.equal(await table.locator('th').nth(1).evaluate(el => el.style.textAlign), 'right')
    await until(() => app.text.includes('| :--- | ---: |'), 'preserve table alignment')
    await app.save()
    await app.reopen()
    assert.equal(await table.locator('th').nth(1).evaluate(el => el.style.textAlign), 'right')
    const first = await table.locator('th').nth(0).boundingBox()
    const second = await table.locator('th').nth(1).boundingBox()
    await page.mouse.move(first.x + first.width / 2, first.y + first.height / 2)
    await page.mouse.down()
    await page.mouse.move(second.x + second.width / 2, second.y + second.height / 2, { steps: 8 })
    await page.mouse.up()
    await until(async () => (await table.locator('.selectedCell').count()) === 2, 'drag-select empty cells')
    await table.locator('th').first().click()
    await page.keyboard.insertText('X')
    assert.equal(await table.locator('th').first().innerText(), 'X')
    await page.keyboard.press('Meta+z')
    assert.equal((await table.locator('th').first().innerText()).trim(), '')
    await table.locator('th').first().click()
    await tools.locator('[data-action="delete-row"]').click()
    assert.equal(await table.locator('th').nth(0).evaluate(el => el.style.textAlign), 'left')
    assert.equal(await table.locator('th').nth(1).evaluate(el => el.style.textAlign), 'right')
    await app.save()
    await app.reopen(true)
    await table.locator('th').first().click()
    assert.ok(await tools.isHidden())
    assert.equal(await table.locator('th').nth(1).evaluate(el => el.style.textAlign), 'right')
    assert.deepEqual(app.errors, [])
    console.log(name, 'table alignment and read-only OK')
  } finally {
    await app.close()
  }
}


async function resizeImage(browser, name) {
    const data = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII='
    const source = `![dot](${data})<!-- openwiki-width: 160 -->\n`
    const app = await host(browser, source)
    const { page, editor, until } = app
    try {
        const img = editor.locator('img[alt=dot]')
        await img.waitFor()
        await until(async () => Math.abs((await img.boundingBox()).width - 160) < 1, 'loaded image width')
        await img.click()
        const handle = editor.locator('.image-resize')
        await handle.waitFor({ state: 'visible' })
        const box = await handle.boundingBox()
        await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
        await page.mouse.down()
        await page.mouse.move(box.x + box.width / 2 - 50, box.y + box.height / 2, { steps: 8 })
        await page.mouse.up()
        await until(() => app.text.includes('width="110"'), 'resized image serialized')
        await page.keyboard.press('Meta+z')
        await until(() => app.text === source, 'undo image resize')
        await page.keyboard.press('Meta+Shift+z')
        await until(() => app.text.includes('width="110"'), 'redo image resize')
        await app.save()
        const other = await browser.newPage()
        try {
            await other.setContent(new MarkdownIt({html:true}).render(app.saved))
            assert.equal(await other.locator('img').evaluate(el=>el.getBoundingClientRect().width),110)
        } finally { await other.close() }
        await app.reopen()
        await until(async () => Math.abs((await img.boundingBox()).width - 110) < 1, 'reopened image width')
        await app.reopen(true)
        await img.click()
        assert.ok(await handle.isHidden())
        assert.deepEqual(app.errors, [])
        console.log(name, 'image resize, undo and reopen OK')
    } finally { await app.close() }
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
		await toolbar.getByTitle('选择文字或高亮颜色').click()
		await frame.getByTitle('绿色高亮').click()
		await until(
			() => app.text.includes('<mark style="background-color: #ccebc5">module</mark>'),
			'green highlight',
		)
		await keyboard.press('Meta+z')
		await until(() => app.text === example, 'undo color')
		await select(editor.locator('h1').first(), 3, 9)
		await toolbar.getByTitle('选择文字或高亮颜色').click()
		await frame.getByTitle('红色文字').click()
		await until(() => app.text.includes('<span style="color: #d83931">module</span>'), 'text color')
		await app.save()
		await app.reopen()
		assert.equal(await editor.locator('h1 span[style*="color"]').first().textContent(), 'module')
		await select(editor.locator('h1').first(), 3, 9)
		await toolbar.getByTitle('选择文字或高亮颜色').click()
		await frame.getByTitle('清除文字颜色').click()
		await until(() => app.text === example, 'clear text color')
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
		assert.equal(await menu.locator('button').count(), 18)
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
		await command('numbered')
		await keyboard.insertText('First')
		await keyboard.press('Enter')
		await keyboard.press('Enter')
		await keyboard.insertText('After')
		await until(() => app.text.includes('After'), 'exit empty numbered item')
		assert.equal(await editor.locator('ol > li').count(), 1)
		assert.equal(await editor.locator('ol + p').textContent(), 'After')
		await command('numbered')
		await keyboard.insertText('Parent')
		await keyboard.press('Enter')
		await keyboard.insertText('Child')
		await keyboard.press('Tab')
		await editor.locator('ol ol').waitFor()
		assert.equal(await editor.locator('ol ol').evaluate(el => getComputedStyle(el).listStyleType), 'lower-alpha')
		await command('divider')
		await keyboard.insertText('next')
		await until(() => app.text === '---\n\nnext', 'divider')
		console.log(name, 'list, task, headings, quote, divider OK')
		const language = editor.locator('.code-language')
		const picker = frame.locator('.code-language-popup:visible')
		const languageSearch = picker.getByRole('combobox')
		const option = (name) => picker.getByRole('option', { name, exact: true })
		for (const key of ['Enter', 'Space']) {
			await blank()
			await keyboard.type('```')
			await keyboard.press(key)
			await until(() => app.text.startsWith('```python\n'), 'default language on ' + key)
		}
		await app.external('```\nplain\n```')
		assert.equal(await language.innerText(), '纯文本')
		await language.click()
		await option('纯文本').click()
		assert.equal(app.text, '```\nplain\n```')
		await app.external('```js title=demo\nvalue\n```')
		await language.click()
		await languageSearch.fill('py')
		await languageSearch.press('Enter')
		await until(() => app.text === '```python title=demo\nvalue\n```', 'keep fence metadata')
		await keyboard.press('Meta+z')
		await until(() => app.text === '```js title=demo\nvalue\n```', 'undo language')
		await command('code')
		await keyboard.insertText('import math\n\nprint(math.pi)')
		await until(() => app.text === '```python\nimport math\n\nprint(math.pi)\n```', 'default Python')
		const beforePicker = app.text
		await language.click()
		assert.equal(await picker.getByRole('option', { selected: true }).innerText(), 'Python')
		await shot('language')
		const searchTop = (await languageSearch.boundingBox()).y
		await languageSearch.fill('not-a-language')
		await picker.getByRole('status').waitFor()
		assert.equal((await languageSearch.boundingBox()).y, searchTop)
		await languageSearch.press('Enter')
		assert.ok(await languageSearch.isVisible())
		await languageSearch.press('Escape')
		assert.equal(app.text, beforePicker)
		await language.click()
		await languageSearch.press('ArrowDown')
		assert.equal(await picker.locator('.active').innerText(), 'JavaScript')
		await languageSearch.press('Enter')
		await until(() => app.text.startsWith('```javascript\n'), 'language from keyboard')
		await keyboard.press('Meta+z')
		await until(() => app.text === beforePicker, 'undo language only')
		await language.click()
		await option('纯文本').click()
		await until(() => app.text.startsWith('```\n'), 'switch to plain text')
		await app.save()
		await app.reopen()
		assert.equal(await language.innerText(), '纯文本')
		await language.click()
		await languageSearch.fill('pyth')
		await option('Python').click()
		await until(() => app.text === beforePicker, 'switch back to Python')
		await app.save()
		await app.reopen()
		assert.equal(await language.innerText(), 'Python')
		await page.setViewportSize({ width: 360, height: 340 })
		await language.click()
		const trigger = await language.boundingBox()
		const popup = await picker.boundingBox()
		assert.ok(popup.y >= trigger.y + trigger.height || popup.y + popup.height <= trigger.y)
		assert.ok(popup.x >= 0 && popup.x + popup.width <= 360 && popup.y >= 0 && popup.y + popup.height <= 340)
		await languageSearch.press('ArrowUp')
		assert.equal(await picker.locator('.active').innerText(), 'YAML')
		await languageSearch.press('Escape')
		await page.setViewportSize({ width: 1319, height: 925 })
		await until(async () => (await editor.locator('.gutter').textContent()) === '1\n2\n3', 'reopened code gutter')
		assert.equal(await editor.locator('.hljs-keyword').textContent(), 'import')
		const block = editor.locator('.code-block')
		assert.equal(await block.getByRole('button', { name: /运行|重启/ }).count(), 0)
		const content = editor.locator('pre code')
		const sourceBeforeCollapse = app.text
		await block.hover()
		await block.getByRole('button', { name: '折叠代码' }).click()
		assert.equal(await content.isVisible(), false)
		assert.equal(await block.getByRole('button', { name: '展开代码' }).getAttribute('aria-expanded'), 'false')
		assert.equal(app.text, sourceBeforeCollapse)
		await block.getByRole('button', { name: '展开代码' }).click()
		assert.equal(await content.isVisible(), true)
		await block.getByRole('button', { name: '折叠代码' }).click()
		await page.keyboard.press('Meta+f')
		const codeFind = frame.locator('.find-bar input[type=search]')
		await codeFind.fill('print')
		await content.waitFor({ state: 'visible' })
		assert.equal(await block.getByRole('button', { name: '折叠代码' }).getAttribute('aria-expanded'), 'true')
		await codeFind.press('Escape')
		assert.equal(app.text, sourceBeforeCollapse)
		const codeText = await content.textContent()
		const longLine = 'x'.repeat(400)
		await select(content, codeText.length)
		await page.keyboard.insertText(longLine)
		await until(() => app.text.includes(longLine), 'long code')
		const sourceBeforeWrap = app.text
		const beforeHeight = await content.evaluate(el => el.getBoundingClientRect().height)
		await block.hover()
		const wrap = block.getByRole('button', { name: '自动换行' })
		await wrap.click()
		assert.equal(await wrap.getAttribute('aria-pressed'), 'true')
		assert.equal(await content.evaluate(el => getComputedStyle(el).whiteSpace), 'pre-wrap')
		assert.ok(await content.evaluate(el => el.getBoundingClientRect().height) > beforeHeight)
		assert.equal(await editor.locator('.gutter').isVisible(), true)
		assert.equal(app.text, sourceBeforeWrap)
		await select(content, codeText.length + longLine.length)
		await page.keyboard.insertText('\n\n\nlast')
		await until(() => app.text.includes(longLine + '\n\n\nlast'), 'wrapped logical lines')
		const gutterAlignment = () => block.evaluate(el => {
		  const code = el.querySelector('pre code')
		  const numbers = [...el.querySelectorAll('.gutter > span')]
		  if (numbers.length !== code.textContent.split('\n').length || numbers.length < 4) return false
		  const rectAt = offset => {
		    const walker = document.createTreeWalker(code, NodeFilter.SHOW_TEXT)
		    let node
		    while ((node = walker.nextNode())) {
		      if (offset < node.textContent.length) {
		        const range = document.createRange()
		        range.setStart(node, offset)
		        range.setEnd(node, offset + 1)
		        return range.getBoundingClientRect().top
		      }
		      offset -= node.textContent.length
		    }
		    return NaN
		  }
		  const first = rectAt(0)
		  const last = rectAt(code.textContent.lastIndexOf('last'))
		  const tops = numbers.map(number => number.getBoundingClientRect().top)
		  const lineHeight = parseFloat(getComputedStyle(code).lineHeight)
		  const [longTop, blankTop, blank2Top, lastTop] = tops.slice(-4)
		  return Math.abs((lastTop - tops[0]) - (last - first)) < 2 &&
		    blankTop - longTop > lineHeight * 1.5 &&
		    Math.abs(blank2Top - blankTop - lineHeight) < 2 &&
				Math.abs(lastTop - blank2Top - lineHeight) < 2
		})
		await until(gutterAlignment, 'wrapped logical line alignment')
		const wideWidth = await content.evaluate(el => el.getBoundingClientRect().width)
		await page.setViewportSize({ width: 500, height: 925 })
		await until(async () => await content.evaluate(el => el.getBoundingClientRect().width) < wideWidth, 'narrow code')
		await until(gutterAlignment, 'wrapped line alignment after resize')
		await page.setViewportSize({ width: 1319, height: 925 })
		await until(gutterAlignment, 'wrapped line alignment after restore')
		await select(content, codeText.length + longLine.length + 7)
		await page.keyboard.insertText("\n\n")
		await until(() => block.evaluate(el => {
			const code = el.querySelector('pre code')
			const numbers = [...el.querySelectorAll('.gutter > span')]
			if (numbers.length !== code.textContent.split('\n').length || numbers.length < 3) return false
			const tops = numbers.slice(-3).map(number => number.getBoundingClientRect().top)
			const height = parseFloat(getComputedStyle(code).lineHeight)
			return Math.abs(tops[1] - tops[0] - height) < 2 && Math.abs(tops[2] - tops[1] - height) < 2
		}), 'trailing empty line alignment')
		await select(content, codeText.length + longLine.length, codeText.length + longLine.length + 9)
		await page.keyboard.press('Backspace')
		await until(() => app.text === sourceBeforeWrap, 'remove logical lines')
		await select(content, codeText.length + longLine.length)
		await page.keyboard.insertText('z')
		await until(() => app.text.includes(longLine + 'z'), 'edit wrapped code')
		assert.equal(await wrap.getAttribute('aria-pressed'), 'true')
		await page.keyboard.press('Backspace')
		await until(() => app.text === sourceBeforeWrap, 'restore wrapped code')
		await block.hover()
		await wrap.click()
		assert.equal(await wrap.getAttribute('aria-pressed'), 'false')
		await select(content, codeText.length, codeText.length + longLine.length)
		await page.keyboard.press('Backspace')
		await until(() => app.text.includes('print(math.pi)') && !app.text.includes(longLine), 'remove long code')
		await select(editor.locator('pre code'), 4)
		await keyboard.type('/')
		assert.ok(!(await menu.isVisible()))
		await keyboard.press('Backspace')
		await select(content, codeText.length)
		await keyboard.press('Enter')
		await keyboard.press('Tab')
		await keyboard.insertText('indented')
		await keyboard.press('Meta+Enter')
		await keyboard.insertText('next')
		await until(() => app.text.includes('    indented\n    next'), 'mod enter in code')
		await keyboard.press('Shift+Enter')
		await keyboard.insertText('after')
		await until(() => app.text.endsWith('```\n\nafter'), 'exit code block')
		assert.ok(!app.requests.some(({ op }) => op === 'python'), 'Python highlighting never requests execution')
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
		await command('screenshot')
		await until(() => /^!\[\d{4}-\d{2}-\d{2}-screenshot-01\.png\]\(\.\/\d{4}-\d{2}-\d{2}-screenshot-01\.png\)/.test(app.text), 'named screenshot')
		await editor.locator('img[alt$="-screenshot-01.png"]').waitFor()
		await command('table')
		await keyboard.insertText('方法')
		await keyboard.press('Tab')
		await keyboard.insertText('用途')
		await until(() => app.text.startsWith('| 方法 | 用途 |'), 'table')

        const tableEl = editor.locator('table')
        const tableTools = frame.locator('.table-tools')
        await tableEl.locator('th').first().click()
        await tableTools.waitFor({ state: 'visible' })
        await tableTools.locator('[data-action="row-before"]').click()
        assert.equal(await tableEl.locator('tr').count(), 4)
        assert.equal(await tableEl.locator('tr').nth(0).locator('th').count(), 3)
        assert.equal(await tableEl.locator('tr').nth(1).locator('td').count(), 3)
        assert.equal(await tableEl.locator('tr').nth(1).locator('td').first().innerText(), '\u65b9\u6cd5')
        await app.save()
        await app.reopen()
        assert.equal(await tableEl.locator('tr').count(), 4)
        assert.equal(await tableEl.locator('tr').nth(1).locator('td').first().innerText(), '\u65b9\u6cd5')
        await tableEl.locator('tr').nth(1).locator('td').first().click()
        await tableTools.locator('[data-action="row-after"]').click()
        assert.equal(await tableEl.locator('tr').count(), 5)
        await keyboard.press('Meta+z')
        assert.equal(await tableEl.locator('tr').count(), 4)
        await tableEl.locator('tr').nth(1).locator('td').first().click()
        await tableTools.locator('[data-action="column-before"]').click()
        assert.equal(await tableEl.locator('tr').first().locator('th').count(), 4)
        assert.equal(await tableEl.locator('tr').nth(1).locator('td').nth(1).innerText(), '\u65b9\u6cd5')
        await keyboard.press('Meta+z')
        assert.equal(await tableEl.locator('tr').first().locator('th').count(), 3)
        await tableEl.locator('tr').nth(1).locator('td').first().click()
        await tableTools.locator('[data-action="column-after"]').click()
        assert.equal(await tableEl.locator('tr').first().locator('th').count(), 4)
        await keyboard.press('Meta+z')
        await tableEl.locator('th').first().click()
        await tableTools.locator('[data-action="delete-row"]').click()
        assert.equal(await tableEl.locator('tr').count(), 3)
        assert.equal(await tableEl.locator('th').first().innerText(), '\u65b9\u6cd5')
        await app.save()
        await app.reopen()
        assert.equal(await tableEl.locator('th').first().innerText(), '\u65b9\u6cd5')
        await tableEl.locator('th').first().click()
        await tableTools.locator('[data-action="delete-column"]').click()
        assert.equal(await tableEl.locator('th').count(), 2)
        await keyboard.press('Meta+z')
        assert.equal(await tableEl.locator('th').count(), 3)
        await tableEl.locator('th').first().click()
        await tableTools.locator('[data-action="delete-table"]').click()
        assert.equal(await tableEl.count(), 0)
        await keyboard.press('Meta+z')
        assert.equal(await tableEl.count(), 1)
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
				await blank()
		await editor.evaluate((el) => {
		    const data = new DataTransfer()
		    data.setData('text/plain', 'Red')
		    data.setData('text/html', '<p><span style="color: rgb(216, 57, 49); background-color: rgb(255, 238, 153)">Red</span></p>')
		    el.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: data }))
		})
		await until(() => app.text.includes('#d83931') && app.text.includes('#ffee99'), 'pasted colors')
		await app.save()
		await app.reopen()
		assert.equal(await editor.locator('mark').first().getAttribute('data-color'), '#ffee99')
		assert.equal(await editor.locator('span[style*="color"]').first().textContent(), 'Red')
		console.log(name, 'HTML color paste and reopen OK')
				await blank()
		await editor.evaluate((el) => {
		    const data = new DataTransfer()
		    data.setData('text/plain', 'Feishu')
		    data.setData('text/html', '<p><span style="color: rgb(216, 57, 49); background-color: rgba(255, 246, 122, 0.8)">Feishu</span></p>')
		    el.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: data }))
		})
		await until(() => app.text.includes('#d83931') && app.text.includes('#fff67acc'), 'pasted colors')
		await app.save()
		await app.reopen()
		assert.equal(await editor.locator('mark').first().getAttribute('data-color'), '#fff67acc')
		assert.equal(await editor.locator('span[style*="color"]').first().textContent(), 'Feishu')
		console.log(name, 'RGBA color paste and reopen OK')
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
		await page.keyboard.press('Meta+f')
		const roPanel = frame.locator('.find-bar')
		await roPanel.locator('input[type=search]').fill('只读')
		await roPanel.getByRole('button', { name: '显示替换' }).click()
		assert.equal(await roPanel.getByRole('button', { name: '替换当前' }).isDisabled(), true)
		assert.equal(await roPanel.getByRole('button', { name: '全部替换' }).isDisabled(), true)
		await roPanel.getByLabel('替换为').fill('X')
		await roPanel.getByLabel('替换为').press('Enter')
		await roPanel.getByLabel('替换为').press('Escape')
		await editor.locator('button.check').click()
		assert.ok(await editor.locator('.code-language').isDisabled())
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
		const typography = async () => editor.evaluate(el => {
		  const body = getComputedStyle(el)
		  const heading = getComputedStyle(el.querySelector('h1'))
		  return [body.fontSize, body.lineHeight, body.color, heading.fontSize]
		})
		const expectedTypography = ['16px', '26px', 'rgb(31, 35, 41)', '26px']
		assert.deepEqual(await typography(), expectedTypography)
		await page.setViewportSize({ width: 500, height: 925 })
		assert.deepEqual(await typography(), expectedTypography)
		await page.setViewportSize({ width: 1319, height: 925 })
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
async function externalLinks(browser, name) {
    const app = await host(browser, "[Web](https://example.org/a)\n\n[File](./docs/test.pdf)")
    const { page, frame, editor } = app
    try {
        await page.evaluate(() => {
            window.linkMessages = []
            window.addEventListener("message", e => {
                if (e.data?.tag === "openidea-view" && typeof e.data.text === "string") window.linkMessages.push(e.data.text)
            })
        })
        const web = editor.locator("a").first()
        await web.click()
        await page.waitForFunction(() => window.linkMessages.length === 1)
        assert.deepEqual(await page.evaluate(() => window.linkMessages), ["open-url:https://example.org/a"])
        await web.click({ modifiers: ["Alt"] })
        await frame.locator("dialog").waitFor({ state: "visible" })
        assert.equal(await frame.getByLabel("链接地址").inputValue(), "https://example.org/a")
        await page.keyboard.press("Escape")
        await frame.locator("dialog").waitFor({ state: "detached" })
        // Exercise the unsafe target before ProseMirror reconciles a DOM mutation.
        await web.evaluate(el => {
            el.setAttribute("href", "javascript:alert(1)")
            el.click()
        })
        await frame.locator("dialog").waitFor({ state: "visible" })
        assert.equal(await page.evaluate(() => window.linkMessages.length), 1)
        await page.keyboard.press("Escape")
        await app.reopen(true)
        await editor.locator("a").first().click()
        await page.waitForFunction(() => window.linkMessages.length === 2)
        assert.equal((await page.evaluate(() => window.linkMessages))[1], "open-url:https://example.org/a")
        assert.deepEqual(app.errors, [])
        console.log(name, "external link navigation and edit OK")
    } finally {
        await app.close()
    }
}

for (const engine of [webkit, chromium]) {
	if (process.argv[2] && process.argv[2] !== engine.name()) continue
	const browser = await engine.launch(
		engine === webkit ? {} : { channel: process.env.CHROME_CHANNEL || 'chrome' },
	)
	try {
		await codeMenu(browser, engine.name())
		await tableGeometry(browser, engine.name())
		await compare(browser,engine.name(),select)
		await externalLinks(browser, engine.name())
		await findInDocument(browser, engine.name())
		await clickBelowCode(browser, engine.name())
		await tableAlignment(browser, engine.name())
        await resizeImage(browser, engine.name())
			await exercise(browser, engine.name())
		await offline(browser, engine.name())
	} finally {
		await browser.close()
	}
}
