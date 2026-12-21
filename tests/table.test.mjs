import { test } from 'node:test'
import assert from 'node:assert/strict'
import MarkdownIt from 'markdown-it'
import { EditorState } from 'prosemirror-state'
import { history, undo, redo } from 'prosemirror-history'
import {
	CellSelection,
	TableMap,
	splitCell,
	selectedRect,
	addColumnAfter,
	deleteColumn,
} from 'prosemirror-tables'
import { mergeSelection, normalizeTable, resetWidths } from '../src/table-actions.ts'
import { openMarkdown, printMarkdown } from '../src/markdown.ts'

const grid =
	'| A | B | C |\n| :--- | ---: | :---: |\n| **one** | [two](./a.md) | 3 |\n| ![a](./p.png) | x\\|y | 6 |'
const marker = (data) => '<!-- openwiki:table-v1 ' + JSON.stringify(data) + ' -->\n'
const meta = { header: true, rows: 3, widths: [126, 88, 142], spans: [] }

test('merge across header, preserve inline content, widths, split, structural edits and history', () => {
	const source = marker(meta) + grid
	const { doc, serialize } = openMarkdown(source)
	const map = TableMap.get(doc.firstChild)
	let state = EditorState.create({
		doc,
		plugins: [history()],
		selection: CellSelection.create(doc, 1 + map.map[7], 2),
	})
	function apply(tr) {
		state = state.apply(tr)
		state.doc.check()
	}
	function check() {
		assert.equal(TableMap.get(state.doc.firstChild).problems, null)
		assert.ok(openMarkdown(serialize(state.doc)).doc.eq(state.doc), serialize(state.doc))
	}
	assert.ok(mergeSelection(state, apply))
	check()
	const saved = serialize(state.doc)
	assert.match(saved, /A<br>B<br>\*\*one\*\*<br>\[two\].*<br>!\[a\].*<br>x\\\|y/)
	assert.match(saved, /\[0,0,3,2\]/)
	const html = new MarkdownIt({ html: true }).render(saved)
	assert.match(new MarkdownIt().render(saved), /<table>/)
	assert.match(html, /<table>/)
	assert.match(html, /<strong>one<\/strong>/)
	assert.ok(undo(state, apply))
	assert.equal(serialize(state.doc), source)
	assert.ok(redo(state, apply))
	assert.equal(serialize(state.doc), saved)
	for (const [cmd, action] of [
		[splitCell, 'split'],
		[addColumnAfter, 'column-after'],
		[deleteColumn, 'delete-column'],
	]) {
		const rect = selectedRect(state)
		assert.ok(cmd(state, (tr) => apply(normalizeTable(tr, rect, action))))
		check()
	}
	assert.ok(resetWidths(state, apply))
	assert.ok(!serialize(state.doc).includes('openwiki:'))
	check()
})

test('corrupt or stale table metadata leaves the comment and all external edits visible', () => {
	for (const data of [
		{ ...meta, spans: [[0, 0, 1, 2]] },
		{ ...meta, rows: 5 },
		{ ...meta, widths: [-5, 0, 0] },
		{ ...meta, widths: [null] },
		{ ...meta, spans: [[0, 0, 999999999, 2]] },
		{ ...meta, spans: [[0, 0, 2, 0]] },
		{
			...meta,
			spans: [
				[1, 0, 1, 2],
				[1, 1, 1, 2],
			],
		},
		{ ...meta, other: 1 },
	]) {
		const source = marker(data) + grid
		const { doc, serialize } = openMarkdown(source)
		assert.equal(doc.firstChild.type.name, 'raw_block')
		assert.equal(doc.lastChild.child(1).child(1).textContent, 'two')
		assert.equal(serialize(doc), source)
	}
})

test('full-width rowspan keeps blank grid rows, alignment, BOM and CRLF', () => {
	const table =
		marker({ ...meta, header: true, spans: [[1, 0, 2, 3]] }) +
		grid.split('\n').slice(0, 2).join('\n') +
		'\n| hello |  |  |\n|  |  |  |'
	const source = '\uFEFF' + table.replaceAll('\n', '\r\n') + '\r\n'
	const { doc, serialize } = openMarkdown(source)
	assert.equal(doc.firstChild.lastChild.childCount, 0)
	assert.equal(serialize(doc), source)
	assert.equal(printMarkdown(doc), table)
	assert.ok(openMarkdown(table).doc.eq(doc))
})

test('nested grids and legacy headerless tables survive Markdown serialization', () => {
	const plain = '| a | b |\n| :--- | ---: |\n| first |  |'
	const extended = marker({ header: false, rows: 2, widths: [0, 94], spans: [[1, 0, 1, 2]] }) + plain
	for (const table of [extended, '<!-- openwiki:no-header -->\n' + plain]) {
		for (const source of [
			table.replace(/^/gm, '> '),
			'- item\n\n' + table.replace(/^/gm, '  '),
			'<!-- openwiki:callout -->\n\n' + table + '\n\n<!-- openwiki:end-callout -->',
		]) {
			const { doc } = openMarkdown(source)
			assert.ok(!doc.toString().includes('raw_block'))
			assert.ok(!doc.toString().includes('table_header'))
			assert.ok(openMarkdown(printMarkdown(doc)).doc.eq(doc), printMarkdown(doc))
		}
	}
})

test('covered cells with non-text content are not discarded, overlapping spans are rejected', () => {
	const plain = '| A | B | C |\n| --- | --- | --- |\n|  |  |  |\n|  |  |  |'
	for (const [spans, table] of [
		[[[1, 0, 1, 2]], plain.replace('|  |  |  |', '|  | ![a](./a.png) |  |')],
		[
			[
				[1, 0, 2, 2],
				[1, 1, 2, 2],
			],
			plain,
		],
	]) {
		const source = marker({ ...meta, spans }) + table
		const { doc } = openMarkdown(source)
		assert.equal(doc.firstChild.type.name, 'raw_block')
		assert.equal(printMarkdown(doc), source.replace('-->\n', '-->\n\n'))
	}
})

test('preserve surplus Markdown fields introduced by an external editor as source', () => {
	const input = marker(meta) + grid.replace('3 |', '3 | keep me |')
	const { doc, serialize } = openMarkdown(input)
	assert.equal(doc.lastChild.type.name, 'raw_block')
	assert.match(printMarkdown(doc), /keep me/)
	assert.equal(serialize(doc), input)
})
