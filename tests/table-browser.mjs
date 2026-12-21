import assert from 'node:assert/strict'
import { host } from './host.mjs'

export async function tableGeometry(browser, name) {
	const source = '| A | B | C |\n| :--- | ---: | --- |\n| **one** | two | 3 |\n| four | five | 6 |'
	const app = await host(browser, source)
	const { editor, frame, page, until } = app
	const key = page.keyboard
	const tool = (id) => frame.locator('.table-tools [data-action="' + id + '"]')
	const cells = editor.locator('td')
	const first = editor.locator('th').first()
	async function resize() {
		const { x, y, width, height } = await first.boundingBox()
		await page.mouse.move(x + width - 2, y + height / 2)
		await page.mouse.down()
		await page.mouse.move(x + width - 56, y + height / 2, { steps: 5 })
		await page.mouse.up()
	}
	try {
		await first.click()
		await resize()
		await until(() => app.text.includes('table-v1'), 'drag column')
		const widths = app.text
		const size = await first.getAttribute('data-colwidth')
		assert.ok(Number(size) > 48)
		await key.press('Meta+z')
		await until(() => app.text === source, 'undo width')
		await key.press('Meta+Shift+z')
		await until(() => app.text === widths, 'redo width')
		await cells.nth(0).dragTo(cells.nth(4))
		await tool('merge').click()
		await until(() => app.text.includes('[1,0,2,2]'), 'merge rectangle')
		assert.ok(app.text.includes('**one**<br>two<br>four<br>five'))
		const merged = app.text
		await key.press('Meta+z')
		await until(() => app.text === widths, 'undo merge')
		await key.press('Meta+Shift+z')
		await until(() => app.text === merged, 'redo merge')
		await app.save()
		await app.reopen()
		assert.equal(await first.getAttribute('data-colwidth'), size)
		assert.ok(Math.abs((await first.boundingBox()).width - Number(size)) <= 1)
		await page.screenshot({ path: 'test-results/' + name + '-merged.png' })
		assert.equal(await editor.locator('td[rowspan="2"][colspan="2"]').count(), 1)
		await cells.first().click()
		await key.insertText('edit')
		await until(() => app.text.includes('edit'), 'type in merged cell')
		await app.save()
		await app.reopen()
		assert.ok((await cells.first().textContent()).includes('edit'))
		await cells.first().click()
		await tool('split').click()
		await until(() => app.text.includes('"spans":[]'), 'split')
		assert.equal(await cells.count(), 6)
		const split = app.text
		await key.press('Meta+z')
		await until(() => app.text.includes('[1,0,2,2]'), 'undo split')
		await key.press('Meta+Shift+z')
		await until(() => app.text === split, 'redo split')
		await tool('reset-width').click()
		await until(() => !app.text.includes('table-v1'), 'reset width')
		assert.ok(app.text.includes('edit'))
		await key.press('Meta+z')
		await until(() => app.text === split, 'undo reset')
		await app.reopen(true)
		const saved = app.text
		await first.click()
		await resize()
		assert.equal(app.text, saved)
		assert.equal(await tool('merge').isVisible(), false)
		assert.deepEqual(app.errors, [])
		console.log(name, 'resize, merge, edit, split, reset, undo, reopen and read-only OK')
	} finally {
		await app.close()
	}
}
