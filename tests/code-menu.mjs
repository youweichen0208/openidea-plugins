import assert from 'node:assert/strict'
import { host } from './host.mjs'

export async function codeMenu(browser, name) {
	const fence = '~~~python title=demo\nprint("hello world")\n~~~'
	const source = '# 1. 代码示例\n\n' + fence + '\n\n下一个段落'
	const app = await host(browser, source)
	const { page, frame, editor, until } = app
	const block = editor.locator('.code-block').first()
	const handle = block.getByRole('button', { name: '代码块操作' })
	const menu = frame.getByRole('menu', { name: '代码块操作' })
	const choose = async (label) => {
		await handle.click()
		await menu.getByLabel(label, { exact: true }).click()
	}
	const undo = async () => {
		await page.keyboard.press('Meta+z')
		await until(() => app.text === source, 'undo code menu command')
	}
	try {
		await block.locator('code').click()
		assert.ok(!(await menu.isVisible()))
		await block.hover()
		await handle.click()
		await menu.waitFor()
		assert.ok(await block.evaluate((e) => e.classList.contains('code-managed')))
		assert.equal(await menu.locator('[aria-checked=true]').getAttribute('aria-label'), '代码块')
		await page.screenshot({ path: 'test-results/' + name + '-code-menu.png' })
		await page.keyboard.press('Escape')
		assert.ok(!(await menu.isVisible()))
		assert.equal(app.replaces, 0)
		await choose('增加块缩进')
		await until(() => app.text.includes('<!-- openwiki:code-indent-1 -->'), 'indent block')
		assert.ok(app.text.includes('\nprint("hello world")\n'))
		await app.save()
		await app.reopen()
		assert.equal(await block.evaluate((e) => getComputedStyle(e).marginInlineStart), '24px')
		await choose('减少块缩进')
		await until(() => !app.text.includes('code-indent'), 'outdent block')
		await app.external(source)
		await block.locator('.code-caption').click()
		await menu.getByRole('menuitemradio', { name: '二级标题' }).click()
		await until(() => app.text.includes('## print("hello world")'), 'convert to H2')
		await undo()
		await choose('待办')
		await until(() => app.text.includes('- [ ] print'), 'convert code to task')
		await undo()
		await choose('引用')
		await until(() => app.text.includes('> ```python title=demo'), 'wrap in quote')
		await undo()
		await choose('上移')
		await until(() => app.text.startsWith(fence), 'move up')
		await undo()
		await choose('下移')
		await until(() => app.text.endsWith(fence), 'move down')
		await undo()
		await block.hover()
		const start = await handle.boundingBox()
		const end = await editor.locator('p').last().boundingBox()
		await page.mouse.move(start.x + 10, start.y + 12)
		await page.mouse.down()
		await page.mouse.move(end.x + 55, end.y + end.height - 2, { steps: 7 })
		await page.mouse.up()
		await until(() => app.text.endsWith(fence), 'drag block')
		await undo()
		await choose('创建副本')
		await until(() => app.text.split(fence).length === 3, 'duplicate with metadata')
		await app.save()
		await undo()
		await choose('在下方插入正文')
		await page.keyboard.insertText('正文内容')
		await until(() => app.text.includes(fence + '\n\n正文内容\n\n'), 'insert below')
		await app.external(source)
		await choose('删除代码块')
		await until(() => !app.text.includes('print'), 'delete')
		await undo()

		// Never access the machine clipboard from browser tests.
		await frame.evaluate(() => {
			Object.defineProperty(navigator, 'clipboard', {
				value: {
					writeText: async (value) => {
						if (window.rejectCopy) throw new Error('denied')
						if (window.delayCopy)
							await new Promise((resolve) => {
								window.finishCopy = resolve
							})
						window.copied = value
					},
				},
			})
		})
		await choose('复制代码块')
		assert.equal(
			await frame.evaluate(() => window.copied),
			'```python title=demo\nprint("hello world")\n```',
		)
		assert.equal(app.text, source)
		await frame.evaluate(() => {
			window.rejectCopy = true
		})
		await choose('剪切代码块')
		const fallback = frame.getByRole('dialog', { name: '手动复制代码块' })
		await fallback.waitFor()
		assert.ok((await fallback.locator('textarea').inputValue()).includes('python title=demo'))
		await fallback.getByRole('button', { name: '关闭' }).click()
		assert.equal(app.text, source)
		assert.ok(!(await menu.isVisible()))
		await frame.evaluate(() => {
			window.rejectCopy = false
		})
		await choose('剪切代码块')
		await until(() => !app.text.includes('print'), 'cut after copy')
		await undo()
		await frame.evaluate(() => {
			window.delayCopy = true
		})
		await choose('剪切代码块')
		await page.keyboard.press('Escape')
		await frame.evaluate(() => window.finishCopy())
		assert.equal(app.text, source)
		await block.getByRole('button', { name: '折叠代码' }).click()
		assert.ok(!(await menu.isVisible()))
		await block.getByRole('button', { name: '展开代码' }).click()
		assert.ok(!(await menu.isVisible()))
		await app.reopen()
		assert.equal(await editor.locator('.code-block').count(), 2)
		await page.setViewportSize({ width: 360, height: 405 })
		await handle.click()
		const rect = await menu.boundingBox()
		assert.ok(rect.x >= 0 && rect.x + rect.width <= 360 && rect.y >= 0 && rect.y + rect.height <= 405)
		await page.screenshot({ path: 'test-results/' + name + '-code-short.png' })
		await page.keyboard.press('Escape')
		await app.external(fence)
		await choose('删除代码块')
		await until(() => !app.text.trim(), 'click delete in a short pane')
		await page.keyboard.press('Meta+z')
		await until(() => app.text === fence, 'restore only block')
		// Exercise keyboard access in a short pane, including disabled move buttons.
		await handle.click()
		await page.keyboard.press('ArrowUp')
		await page.keyboard.press('ArrowUp')
		assert.equal(await menu.locator(':focus').getAttribute('aria-label'), '删除代码块')
		await page.keyboard.press('Enter')
		await until(() => !app.text.trim(), 'delete only block')
		await page.keyboard.press('Meta+z')
		await until(() => app.text === fence, 'undo only block deletion')
		const spaces = '~~~py\nif True:\n    print(1)\n~~~'
		await app.external(spaces)
		await choose('正文')
		await frame.getByText('Markdown 无法完整保留这次修改，已保留原内容').waitFor()
		assert.equal(app.text, spaces)
		await app.reopen(true)
		await handle.click()
		assert.equal(await menu.getByRole('menuitem').count(), 1)
		assert.equal(await menu.getByRole('menuitemradio').count(), 0)
		assert.deepEqual(app.errors, [])
		console.log(
			name,
			'code menu, conversion, drag, cut, clipboard denial, undo, reopen, narrow and read-only OK',
		)
	} finally {
		await app.close()
	}
}
