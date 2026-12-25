import { test } from 'node:test'
import assert from 'node:assert/strict'
import { Transform } from 'prosemirror-transform'
import MarkdownIt from 'markdown-it'
import { openMarkdown, printMarkdown } from '../src/markdown.ts'
import { localPath } from '../src/assets.ts'

test('code indentation only affects layout, never Python whitespace or fence metadata', () => {
	const fence = '~~~python title=demo\nif True:\n    print(1)\n~~~'
	for (const indent of [1, 2, 3]) {
		const source = `<!-- openwiki:code-indent-${indent} -->\n\n${fence}`
		const { doc, serialize } = openMarkdown(source)
		assert.equal(doc.firstChild.attrs.indent, indent)
		assert.equal(doc.firstChild.attrs.params, 'python title=demo')
		assert.equal(doc.firstChild.textContent, 'if True:\n    print(1)')
		assert.equal(serialize(doc), source)
		assert.ok(openMarkdown(printMarkdown(doc)).doc.eq(doc))
		assert.match(
			new MarkdownIt({ html: true }).render(printMarkdown(doc)),
			/<code class="language-python">if True:\n    print\(1\)/,
		)
	}
	for (const source of [
		'<!-- openwiki:code-indent-4 -->\n\n' + fence,
		'<!-- openwiki:code-indent-2 -->\n\ntext',
	]) {
		assert.equal(openMarkdown(source).doc.firstChild.type.name, 'raw_block')
	}
})

test('layout groups keep source ranges, column boundaries, empty blocks and marks', () => {
	for (const value of [
		'<!-- openwiki:columns -->\n\n## **left**\n\nsecond\n\n<!-- openwiki:column-break -->\n\n- [x] right\n\n<!-- openwiki:end-columns -->',
		'<!-- openwiki:columns -->\n\n<!-- openwiki:column-break -->\n\n<!-- openwiki:end-columns -->',
		'<!-- openwiki:callout -->\n\n> note\n\n<!-- openwiki:end-callout -->',
		'<!-- openwiki:callout -->\n\n<!-- openwiki:end-callout -->',
		'<!-- openwiki:center -->\n\n## Heading',
		'<!-- openwiki:right -->\n\n**text**',
		'<!-- openwiki:no-header -->\n| a | b |\n| :--- | ---: |\n| x | y |',
	]) {
		const { doc } = openMarkdown(value)
		assert.equal(doc.childCount, 1)
		assert.notEqual(doc.firstChild.type.name, 'raw_block')
		assert.ok(openMarkdown(printMarkdown(doc)).doc.eq(doc), value)
		const source = '\uFEFFstart\r\n\r\n' + value.replaceAll('\n', '\r\n') + '\r\n\r\nend\r\n'
		const model = openMarkdown(source)
		assert.equal(
			model.serialize(new Transform(model.doc).insert(1, model.doc.type.schema.text('a')).doc),
			source.replace('start', 'astart'),
		)
	}
})
test('incomplete layout and code examples remain source', () => {
	const input = '<!-- openwiki:columns -->\n\nHello\n\n<!-- openwiki:end-columns -->'
	const { doc } = openMarkdown(input)
	assert.equal(doc.childCount, 3)
	assert.equal(printMarkdown(doc), input)
	assert.equal(openMarkdown('~~~\n' + input + '\n~~~').doc.firstChild.type.name, 'code_block')
})
test('legacy width migrates on edit to an escaped img understood by markdown-it', () => {
	const source = '![a & b](./pic.png?x=1&y=2 "title")<!-- openwiki-width: 120 -->'
	const { doc, serialize } = openMarkdown(source)
	assert.equal(serialize(doc), source)
	const html = printMarkdown(doc)
	assert.equal(html, '<img src="./pic.png?x=1&amp;y=2" alt="a &amp; b" title="title" width="120">')
	assert.ok(new MarkdownIt({ html: true }).render(html).includes(html))
	assert.ok(openMarkdown(html).doc.eq(doc))
	for (const s of [
		'<img src="javascript:alert(1)" alt="" width="120">',
		'<img src="x" alt="" onerror="oops" width="120">',
		'<img src="x" alt="" width="9999">',
	])
		assert.equal(openMarkdown(s).doc.firstChild.type.name, 'raw_block')
})
test('relative path decoding rejects ambiguous separators, schemes and controls', () => {
	assert.equal(localPath('../img/a%20b.png'), '../img/a b.png')
	for (const path of [
		'/tmp/a',
		'//host/a',
		'a%2fb',
		'a%5Cb',
		'%252e%252e/a',
		'a%00',
		'file:///x',
		'C:/x',
		'a#b',
		'a?b',
		'bad%',
		'.git/config',
		'../.scratch/shot.png',
		'./%2escratch/shot.png',
		'../.ssh/id_rsa',
		'./.env',
	])
		assert.equal(localPath(path), null, path)
})

test('a sized image on its own line cannot swallow the following Markdown', () => {
	for (const tail of ['# Heading', 'a second line', '![another](other.png)', '- item', '> quote']) {
		const { doc, serialize } = openMarkdown('![x](pic.png)\n' + tail)
		const edit = new Transform(doc).setNodeMarkup(1, null, { ...doc.nodeAt(1).attrs, width: 96 }).doc
		assert.ok(openMarkdown(serialize(edit)).doc.eq(edit), tail)
	}
})
