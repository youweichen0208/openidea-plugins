import { MarkdownSerializer, defaultMarkdownSerializer } from 'prosemirror-markdown'
import type { Node } from 'prosemirror-model'
import { parse } from './parse.ts'
import { schema } from './schema.ts'
export { schema }

const serializer = new MarkdownSerializer(
	{
		...defaultMarkdownSerializer.nodes,
		bullet_list(state, node) {
			state.renderList(node, '  ', () => '- ')
		},
		list_item(state, node) {
			if (node.attrs.checked != null) state.write(node.attrs.checked ? '[x] ' : '[ ] ')
			state.renderContent(node)
		},
		soft_break(state) {
			state.write('\n')
		},
		raw_inline(state, node) {
			state.write(node.attrs.source)
		},
		raw_block(state, node) {
			state.text(node.textContent, false)
			state.closeBlock(node)
		},
		table(state, node) {
			node.forEach((row, _, i) => {
				const cells: string[] = []
				const align: string[] = []
				row.forEach((cell) => {
					cells.push(printMarkdown(cell).replace(/\|/g, '\\|').replace(/\\?\n/g, '<br>'))
					const a = cell.attrs.align
					align.push(
						(a === 'center' || a === 'left' ? ':' : '') +
							'---' +
							(a === 'center' || a === 'right' ? ':' : ''),
					)
				})
				if (i) state.write('\n')
				state.write('| ' + cells.join(' | ') + ' |')
				if (!i) state.write('\n| ' + align.join(' | ') + ' |')
			})
			state.closeBlock(node)
		},
	},
	{
		...defaultMarkdownSerializer.marks,
		highlight: {
			open: (_, mark) =>
				mark.attrs.color ? '<mark style="background-color: ' + mark.attrs.color + '">' : '<mark>',
			close: '</mark>',
			mixable: true,
		},
		wiki: {
			open: (_, mark, parent, i) =>
				parent.child(i).text === mark.attrs.target ? '[[' : '[[' + mark.attrs.target + '|',
			close: ']]',
			mixable: true,
		},
		underline: { open: '<u>', close: '</u>', mixable: true },
		strike: { open: '~~', close: '~~', mixable: true, expelEnclosingWhitespace: true },
	},
	{ escapeExtraCharacters: /<|&(?=#?\w+;)/g },
)

export function printMarkdown(doc: Node): string {
	return serializer.serialize(doc, { tightLists: true })
}

// Immutable ProseMirror nodes retain their original bytes across transactions.
// Re-encode only changed top-level blocks. A simple edit must not reformat the
// rest of a repository's README or discard reference definitions.
export function openMarkdown(source: string) {
	const bom = source.startsWith('\uFEFF') ? '\uFEFF' : ''
	const text = source.slice(bom.length)
	const newline = text.match(/\r\n?|\n/)?.[0] ?? '\n'
	const { doc, ranges } = parse(text)
	const offsets = [0]
	for (const m of text.matchAll(/\r\n?|\n/g)) offsets.push(m.index! + m[0].length)
	const segments = ranges.map(([start, end]) => {
		const from = offsets[start]
		const to =
			offsets[end] === undefined
				? text.length
				: offsets[end] - (/[\r]\n$/.test(text.slice(offsets[end] - 2, offsets[end])) ? 2 : 1)
		return { from, to, content: text.slice(from, to) }
	})
	if (segments.length && segments.length !== doc.childCount)
		throw new Error('无法确认 Markdown 分段，请用源码方式编辑。')
	const prefix = bom + text.slice(0, segments[0]?.from ?? 0)
	const suffix = segments.length ? text.slice(segments.at(-1)!.to) : text
	const original = new WeakMap<Node, number>()
	const cache = new WeakMap<Node, string>()
	doc.forEach((block, _, index) => {
		if (segments[index]) original.set(block, index)
	})
	function render(block: Node) {
		const cached = cache.get(block)
		if (cached !== undefined) return cached
		const value = printMarkdown(schema.topNodeType.create(null, block)).replace(/\n/g, newline)
		cache.set(block, value)
		return value
	}
	function serialize(next: Node) {
		if (doc.eq(next)) return source
		const pieces = [prefix]
		let prev: number | undefined
		next.forEach((block, _, index) => {
			const found = original.get(block)
			const old = found ?? (segments.length === next.childCount ? index : undefined)
			const unchanged = found !== undefined || (old !== undefined && doc.child(old).eq(block))
			if (index) {
				const contiguous = prev !== undefined && old === prev + 1
				const gap = contiguous ? text.slice(segments[prev!].to, segments[old!].from) : newline + newline
				// A one-line gap between e.g. a heading and text is no longer
				// sufficient when both become ordinary paragraphs.
				const needBlank =
					block.type === schema.nodes.paragraph && next.child(index - 1).type === schema.nodes.paragraph
				pieces.push(needBlank && gap === newline ? newline + newline : gap)
			}
			pieces.push(unchanged ? segments[old!].content : render(block))
			prev = old
		})
		return pieces.join('') + suffix
	}
	return { doc, serialize }
}
