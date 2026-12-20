import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { Transform } from 'prosemirror-transform'
import { openMarkdown, schema, printMarkdown } from '../src/markdown.ts'

test('Feishu-style notes are editable paragraphs, marks, headings and code', () => {
	const original = readFileSync('examples/python.md', 'utf8')
	const { doc, serialize } = openMarkdown(original)
	doc.check()
	assert.equal(doc.child(0).attrs.level, 1)
	assert.equal(doc.child(2).attrs.level, 2)
	assert.equal(doc.child(3).child(1).marks[0].type.name, 'highlight')
	assert.equal(doc.child(4).attrs.params, 'python')
	assert.equal(doc.child(4).textContent.split('\n').length, 3)
	assert.equal(serialize(doc), original)
	const edit = new Transform(doc).replaceWith(1, 2, schema.text('I')).doc
	assert.equal(serialize(edit), original.replace('1. module', 'I. module'))
})
test('preserves frontmatter, reference definitions, CRLF, indentation and blank lines around an edit', () => {
	const original =
		'\uFEFF---\r\ntitle: 测试\r\n---\r\n\r\n\r\n*   [a][ref]\r\n*   b\r\n\r\nTitle\r\n=====\r\n\r\n[ref]: ./a.md "note"\r\n\r\n<!-- stored -->\r\n'
	const { doc, serialize } = openMarkdown(original)
	doc.check()
	assert.equal(doc.childCount, 5)
	const h = doc.child(0).nodeSize + doc.child(1).nodeSize + 1
	assert.equal(
		serialize(new Transform(doc).replaceWith(h, h + 5, schema.text('新标题')).doc),
		original.replace('Title\r\n=====', '# 新标题'),
	)
})
test('task, table, code fence, inline HTML and lists can roundtrip even when rebuilt', () => {
	for (const md of [
		'- [ ] 早上\n- [x] 下午',
		'| 甲 | 乙 |\n| :--- | ---: |\n| **一** | a\\|b |',
		'<mark>高亮</mark>和<u>下划线</u>与~~过期~~',
		'````ts\nconst code = "```";\n````',
		'1. foo\n2. bar',
		'> yes\n>\n> no',
		'a <sup>2</sup> b',
		'![](./file.png)',
		'[链接](docs/a.md)',
	]) {
		const { doc } = openMarkdown(md)
		doc.check()
		const output = printMarkdown(doc)
		assert.deepEqual(openMarkdown(output).doc.toJSON(), doc.toJSON(), output)
	}
})
test('checkbox produces GFM task syntax', () => {
	const { doc, serialize } = openMarkdown('- [ ] 读书\n- [x] 走路\n')
	assert.equal(doc.firstChild.firstChild.attrs.checked, false)
	const updated = new Transform(doc).setNodeMarkup(1, null, { checked: true }).doc
	assert.equal(serialize(updated), '- [x] 读书\n- [x] 走路\n')
})
test('ordinary Markdown stays byte for byte stable without editing', () => {
	for (const original of [
		'',
		'\n',
		'  \r\n\r\n',
		'\uFEFF',
		'# A\n\n\n---\n',
		'    indented\n',
		'a\nb\n',
		'<!-- html -->\n\n[foo]: /url\n',
		'\n## Test\n\n',
		'x\u0000y\n',
	]) {
		const model = openMarkdown(original)
		assert.equal(model.serialize(model.doc), original)
	}
})
test('keeps the previous Wiki highlight palette and link targets on an edited line', () => {
	const original =
		'参见 [[知识库/页面|小节]] 和 [[首页]]，<mark style="background-color: #ccebc5">已读</mark>。'
	const { doc, serialize } = openMarkdown(original)
	const p = doc.firstChild
	assert.equal(p.textContent, '参见 小节 和 首页，已读。')
	assert.equal(p.child(1).marks[0].attrs.target, '知识库/页面')
	assert.equal(p.child(5).marks[0].attrs.color, '#ccebc5')
	assert.equal(serialize(new Transform(doc).insert(1, schema.text('A')).doc), 'A' + original)
	assert.ok(
		openMarkdown('<mark style="background:url(https://example.com)">x</mark>').doc.firstChild.firstChild
			.type.name === 'raw_inline',
	)
})
test('inline code does not interpret wiki links and literal escaped links are untouched', () => {
	const { doc } = openMarkdown('`[[键]]` 与 \\[\\[键\\]\\]')
	assert.equal(doc.firstChild.firstChild.text, '[[键]]')
	assert.equal(doc.firstChild.child(1).marks.length, 0)
})
test('ordinary thematic breaks are not folded into a YAML header', () => {
	const { doc } = openMarkdown('---\n\n一段说明\n\n---')
	assert.equal(doc.childCount, 3)
	assert.equal(doc.child(1).type.name, 'paragraph')
})
test('repository README survives editing the title and re-parsing the result', () => {
	const original = readFileSync('README.md', 'utf8')
	const { doc, serialize } = openMarkdown(original)
	assert.ok(doc.children.some((node) => node.type.name === 'table'))
	assert.ok(doc.children.some((node) => node.type.name === 'code_block'))
	const newDoc = new Transform(doc).insert(1, schema.text('我的 ')).doc
	const edited = serialize(newDoc)
	assert.equal(edited, original.replace('# OpenIDEA', '# 我的 OpenIDEA'))
	assert.ok(openMarkdown(edited).doc.eq(newDoc))
})
