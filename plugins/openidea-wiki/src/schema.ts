import { Schema, type Node } from 'prosemirror-model'
import { schema as commonmark } from 'prosemirror-markdown'
import { tableNodes } from 'prosemirror-tables'

export function allowedLink(href: string) {
	const clean = href.replace(/[\s\u0000-\u001f\u007f]/g, '')
	return clean !== '' && (!/^[a-z][\w+.-]*:/i.test(clean) || /^(https?:\/\/|mailto:)/i.test(clean))
}

// External images are resolved to raster bytes by the host, never by the DOM.
export const embeddedImage = /^data:image\/(?:png|jpeg|gif|webp);base64,[a-z0-9+/]+=*$/i

export function imageWidth(value: unknown): number | null {
	const n = Number(value)
	return Number.isInteger(n) && n >= 32 && n <= 4096 ? n : null
}

export const palette = ['#fff3a3', '#ccebc5', '#c8e4ff', '#ffd5e5', '#e5d5ff']
function alignment(node: Node) {
	return ['center', 'right'].includes(node.attrs.align) ? { style: 'text-align:' + node.attrs.align } : {}
}
const nodes = commonmark.spec.nodes
	.update('code_block', {
		...commonmark.nodes.code_block.spec,
		attrs: { ...commonmark.nodes.code_block.spec.attrs, indent: { default: 0 } },
	})
	.update('paragraph', { ...commonmark.nodes.paragraph.spec, attrs: { align: { default: null } },
		toDOM: node => ['p', alignment(node), 0] })
	.update('heading', { ...commonmark.nodes.heading.spec, content: 'inline*',
		attrs: { ...commonmark.nodes.heading.spec.attrs, align: { default: null } },
		toDOM: node => ['h' + node.attrs.level, alignment(node), 0] })
	.update('list_item', {
		...commonmark.nodes.list_item.spec,
		attrs: { checked: { default: null } },
		parseDOM: [
			{
				tag: 'li',
				getAttrs: (el) => ({
					checked: el.hasAttribute('data-checked') ? el.dataset.checked === 'true' : null,
				}),
			},
		],
		toDOM(node) {
			const checked = node.attrs.checked
			if (checked == null) return ['li', 0]
			return [
				'li',
				{ 'data-checked': String(checked) },
				[
					'button',
					{
						contenteditable: 'false',
						type: 'button',
						class: 'check',
						role: 'checkbox',
						'aria-checked': String(checked),
						'aria-label': '切换待办状态',
					},
				],
				['div', 0],
			]
		},
	})
	.update('image', {
		...commonmark.nodes.image.spec,
		attrs: { ...commonmark.nodes.image.spec.attrs, width: { default: null } },
		toDOM(node) {
			const { src, alt, title, width } = node.attrs
			if (embeddedImage.test(src)) return ['img', { src, alt, title, width: imageWidth(width), loading: 'lazy' }]
			return [
				'span',
				{ class: 'image-ref', title: src, role: 'img', 'aria-label': alt || src },
				'▧  ' + (alt || src),
			]
		},
	})
	.append({
		columns: {
			group: 'block', content: 'column column', isolating: true,
			toDOM: () => ['div', { class: 'wiki-columns' }, 0],
			parseDOM: [{ tag: 'div.wiki-columns' }],
		},
		column: {
			content: 'block+', isolating: true,
			toDOM: () => ['div', { class: 'wiki-column' }, 0],
			parseDOM: [{ tag: 'div.wiki-column' }],
		},
		callout: {
			group: 'block', content: 'block+', defining: true,
			toDOM: () => ['aside', { class: 'wiki-callout' }, 0],
			parseDOM: [{ tag: 'aside.wiki-callout' }],
		},
		raw_block: {
			group: 'block',
			content: 'text*',
			code: true,
			marks: '',
			defining: true,
			parseDOM: [{ tag: 'pre[data-raw]', priority: 60, preserveWhitespace: 'full' }],
			toDOM: () => ['pre', { 'data-raw': '', class: 'raw' }, 0],
		},
		raw_inline: {
			inline: true,
			group: 'inline',
			atom: true,
			attrs: { source: {} },
			toDOM: (node) => ['span', { class: 'raw-inline' }, node.attrs.source],
		},
		soft_break: {
			inline: true,
			group: 'inline',
			selectable: false,
			toDOM: () => ['span', { class: 'soft-break' }, ' '],
		},
		...tableNodes({
			tableGroup: 'block',
			cellContent: 'paragraph',
			cellAttributes: {
				alignments: { default: null },
				align: {
					default: null,
					getFromDOM: (dom) => dom.style.textAlign || null,
					setDOMAttr(value, attrs) {
						if (value && /^(left|right|center)$/.test(String(value))) attrs.style = 'text-align:' + value
					},
				},
			},
		}),
	})

function normalizeColor(value: string): string | null {
    const hex = /^#(?:[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(value.trim())
    if (hex) return hex[0].toLowerCase()
    const rgb = /^rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})(?:\s*,\s*(0(?:\.\d+)?|1(?:\.0+)?|\.\d+))?\s*\)$/i.exec(value.trim())
    if (!rgb || rgb.slice(1, 4).some((part) => Number(part) > 255)) return null
    const channels = rgb.slice(1, 4).map((part) => Number(part).toString(16).padStart(2, '0')).join('')
    const alpha = rgb[4] === undefined ? '' : Math.round(Number(rgb[4]) * 255).toString(16).padStart(2, '0')
    return '#' + channels + alpha
}

const marks = commonmark.spec.marks
	.update('link', {
		...commonmark.marks.link.spec,
		parseDOM: [
			{
				tag: 'a[href]',
				getAttrs: (dom) => {
					const href = dom.getAttribute('href') || ''
					return allowedLink(href) ? { href, title: dom.getAttribute('title') } : false
				},
			},
		],
		toDOM(mark) {
			const { href, title } = mark.attrs
			return ['a', { href: allowedLink(href) ? href : null, title: title || href, rel: 'noopener noreferrer' }, 0]
		},
	})
	.append({
		highlight: {
			attrs: { color: { default: null } },
			parseDOM: [
				{ tag: 'mark', getAttrs: (el) => ({ color: normalizeColor(el.dataset.color || el.style.backgroundColor || '') }) },
				{ style: 'background-color', getAttrs: (value) => { const color = normalizeColor(String(value)); return color ? { color } : false } },
			],
			toDOM: (mark) => {
				const color = normalizeColor(String(mark.attrs.color || ''))
				return ['mark', { 'data-color': color, ...(color && !palette.includes(color) ? { style: 'background-color: ' + color } : {}) }, 0]
			},
		},
		text_color: {
			attrs: { color: {} },
			parseDOM: [{ style: 'color', getAttrs: (value) => { const color = normalizeColor(String(value)); return color ? { color } : false } }],
			toDOM: (mark) => ['span', { style: 'color: ' + (normalizeColor(String(mark.attrs.color)) || '#000000') }, 0],
		},
		wiki: {
			attrs: { target: {} },
			inclusive: false,
			excludes: 'link',
			parseDOM: [{ tag: 'span[data-wiki]', getAttrs: (el) => ({ target: el.dataset.wiki }) }],
			toDOM: (mark) => [
				'span',
				{ 'data-wiki': mark.attrs.target, title: mark.attrs.target, class: 'wiki-link' },
				0,
			],
		},
		underline: { parseDOM: [{ tag: 'u' }], toDOM: () => ['u', 0] },
		strike: { parseDOM: [{ tag: 's' }, { tag: 'del' }, { tag: 'strike' }], toDOM: () => ['s', 0] },
	})

export const schema = new Schema({ nodes, marks })
