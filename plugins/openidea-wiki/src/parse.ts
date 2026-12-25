import MarkdownIt, { type Token } from 'markdown-it'
import { MarkdownParser, defaultMarkdownParser } from 'prosemirror-markdown'
import { schema, imageWidth } from './schema.ts'
import { readLayout } from './layout.ts'
import { readSizedImage } from './width.ts'

const tokenizer = new MarkdownIt('commonmark', { html: true }).enable(['table', 'strikethrough'])
type Lines = [number, number]

// A standalone <img> normally starts a CommonMark HTML block extending to
// the next blank line. Route only our exact form to the paragraph fallback
// so a following heading, list or soft break still goes through Markdown.
const paragraph = tokenizer.block.ruler.getRules('').at(-1)!
tokenizer.block.ruler.before('html_block','sized-image',(state,start,end,silent)=>{
	const pos = state.bMarks[start] + state.tShift[start]
	if (silent || !state.src.startsWith('<img ',pos) || !readSizedImage(state.src.slice(pos,state.eMarks[start]).trimEnd())) return false
	return paragraph(state,start,end,false)
})

tokenizer.block.ruler.before('hr', 'frontmatter', (state, start, end, silent) => {
	if (start !== 0 || !/^---[ \t]*\n/.test(state.src)) return false
	for (let n = 1; n < end; n++) {
		if (!/^(?:---|\.\.\.)[ \t]*$/.test(state.src.slice(state.bMarks[n], state.eMarks[n]))) continue
		if (!/^(?:[^\s#:][^:\n]*:\s*|-\s+|#)/m.test(state.src.slice(state.bMarks[1], state.eMarks[n - 1])))
			return false
		if (!silent) {
			const t = state.push('raw_block', '', 0)
			t.map = [0, n + 1]
			t.content = state.src.slice(0, state.eMarks[n])
			state.line = n + 1
		}
		return true
	}
	return false
})

tokenizer.inline.ruler.before('link', 'wiki-link', (state, silent) => {
	if (!state.src.startsWith('[[', state.pos)) return false
	const m = /^\[\[([^\[\]\n|]+)(?:\|([^\[\]\n|]+))?\]\]/.exec(state.src.slice(state.pos, state.posMax))
	if (!m) return false
	if (!silent) {
		state.push('wiki_open', 'span', 1).attrSet('target', m[1])
		state.push('text', '', 0).content = m[2] || m[1]
		state.push('wiki_close', 'span', -1)
	}
	state.pos += m[0].length
	return true
})

// Whitelist formatting pairs, never pass user HTML through to the DOM.
function inlineTags(children: Token[]) {
	const starts: { tag: string; token: Token }[] = []
	for (let i = 0; i < children.length; i++) {
		const token = children[i]
		if (token.type !== 'html_inline') continue
		const image = readSizedImage(token.content)
		if (image) {
			token.type = 'image'
			token.meta = image
			continue
		}
		const size = /^<!-- openwiki-width: ([0-9]{1,4}) -->$/.exec(token.content)
		if (size && i > 0 && children[i - 1].type === 'image' && imageWidth(size[1])) {
			children[i - 1].attrSet('width', size[1])
			children.splice(i--, 1)
			continue
		}
		if (/^<br\s*\/?>$/i.test(token.content)) {
			token.type = 'hardbreak'
			continue
		}
		const color = /^<mark style="background-color:\s*(#[0-9a-f]{6}(?:[0-9a-f]{2})?);?">$/i
			.exec(token.content)?.[1]
			?.toLowerCase()
		if (color) {
			token.attrSet('color', color)
			starts.push({ tag: 'mark', token })
			continue
		}
		const foreground = /^<span style="color:\s*(#[0-9a-f]{6}(?:[0-9a-f]{2})?);?">$/i.exec(token.content)?.[1]?.toLowerCase()
		if (foreground) { token.attrSet('color', foreground); starts.push({ tag: 'span', token }); continue }
		const m = /^<(\/?)(mark|span|u|s|del|strong|em)>$/i.exec(token.content)
		if (!m) continue
		const tag = m[2].toLowerCase()
		if (!m[1] && tag === 'span') continue
		if (!m[1]) starts.push({ tag, token })
		else if (starts.at(-1)?.tag === tag) {
			const type = tag === 'span' ? 'text_color' : tag === 'del' ? 's' : tag
			starts.pop()!.token.type = type + '_open'
			token.type = type + '_close'
		}
	}
}

tokenizer.core.ruler.push('wiki', (state) => {
	const tokens: Token[] = []
	const lines = state.src.split('\n')
	const ranges: Lines[] = []
	let cursor = 0

	// Link definitions are consumed by markdown-it. Keep the original source of
	// every otherwise invisible block in an inert, editable Markdown block.
	function gap(end: number) {
		while (cursor < end && !lines[cursor].trim()) cursor++
		while (end > cursor && !lines[end - 1].trim()) end--
		if (cursor >= end) return
		const raw = new state.Token('raw_block', '', 0)
		raw.content = lines.slice(cursor, end).join('\n')
		tokens.push(raw)
		ranges.push([cursor, end])
		cursor = end
	}
	for (let i = 0; i < state.tokens.length; i++) {
		const t = state.tokens[i]
		if (!t.level && t.map && t.nesting !== -1) {
			const [from, to] = t.map
			gap(from)
			let last = to
			while (last > from + 1 && !lines[last - 1].trim()) last--
			ranges.push([from, last])
			cursor = to
		}
		// GFM discards surplus fields. Keep such tables as editable source
		// rather than silently deleting an external edit on the next resize.
		if (t.type === 'table_open' && !t.level && t.map) {
			const [from, to] = t.map
			const width = lines[from + 1].split('|').filter((s) => s.trim()).length
			const overflow = lines.slice(from + 2, to).some((line) => {
				const cells = line.trim().split(/(?<!\\)\|/)
				if (!cells[0]) cells.shift()
				if (!cells.at(-1)) cells.pop()
				return cells.slice(width).some((cell) => cell.trim())
			})
			if (overflow) {
				const raw = new state.Token('raw_block', '', 0)
				raw.content = lines.slice(from, to).join('\n')
				tokens.push(raw)
				while (i + 1 < state.tokens.length && state.tokens[i].type !== 'table_close') i++
				continue
			}
		}
		if (t.type === 'inline') inlineTags(t.children || [])
		if (t.type === 'list_item_open' && state.tokens[i + 1]?.type === 'paragraph_open') {
			const first = state.tokens[i + 2]?.children?.[0]
			const task = first?.type === 'text' && /^\[([ xX])\](?:\s|$)/.exec(first.content)
			if (task && first) {
				t.attrSet('checked', String(task[1] !== ' '))
				first.content = first.content.slice(task[0].length)
			}
		}
		if (t.type === 'td_close' || t.type === 'th_close')
			tokens.push(new state.Token('paragraph_close', 'p', -1))
		tokens.push(t)
		if (t.type === 'td_open' || t.type === 'th_open') tokens.push(new state.Token('paragraph_open', 'p', 1))
	}
	gap(lines.length)
	state.env.ranges = ranges
	state.tokens = tokens
})

function alignment(token: Token) {
	return { align: String(token.attrGet('style')).match(/text-align:\s*(left|center|right)/)?.[1] || null }
}

const parser = new MarkdownParser(schema, tokenizer, {
	...defaultMarkdownParser.tokens,
	image: { node: 'image', getAttrs: (t) => t.meta ?? ({ src: t.attrGet('src'), title: t.attrGet('title') || null, alt: t.children?.[0]?.content || null, width: imageWidth(t.attrGet('width')) }) },
	list_item: {
		block: 'list_item',
		getAttrs: (t) => ({ checked: t.attrGet('checked') === null ? null : t.attrGet('checked') === 'true' }),
	},
	s: { mark: 'strike' },
	text_color: { mark: 'text_color', getAttrs: (t) => ({ color: t.attrGet('color') }) },
	mark: { mark: 'highlight', getAttrs: (t) => ({ color: t.attrGet('color') }) },
	wiki: { mark: 'wiki', getAttrs: (t) => ({ target: t.attrGet('target') }) },
	u: { mark: 'underline' },
	raw_block: { block: 'raw_block', noCloseToken: true },
	html_block: { block: 'raw_block', noCloseToken: true },
	html_inline: { node: 'raw_inline', getAttrs: (t) => ({ source: t.content }) },
	softbreak: { node: 'soft_break' },
	table: { block: 'table' },
	thead: { ignore: true },
	tbody: { ignore: true },
	tr: { block: 'table_row' },
	th: { block: 'table_header', getAttrs: alignment },
	td: { block: 'table_cell', getAttrs: alignment },
})

export function parse(source: string) {
	const env: { ranges: Lines[] } = { ranges: [] }
	const doc = parser.parse(source, env)
	doc.check()
	return readLayout(doc, env.ranges)
}
