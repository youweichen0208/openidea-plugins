import { Schema } from 'prosemirror-model'
import { schema as commonmark } from 'prosemirror-markdown'
import { tableNodes } from 'prosemirror-tables'

export function allowedLink(href: string) {
	const clean = href.replace(/[\s\u0000-\u001f\u007f]/g, '')
	return clean !== '' && (!/^[a-z][\w+.-]*:/i.test(clean) || /^(https?:\/\/|mailto:)/i.test(clean))
}

// Only explicitly embedded raster bytes can be displayed without filesystem or network access.
export const embeddedImage = /^data:image\/(?:png|jpeg|gif|webp);base64,[a-z0-9+/]+=*$/i

export const palette = ['#fff3a3', '#ccebc5', '#c8e4ff', '#ffd5e5', '#e5d5ff']
const nodes = commonmark.spec.nodes
	.update('heading', { ...commonmark.nodes.heading.spec, content: 'inline*' })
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
		toDOM(node) {
			const { src, alt, title } = node.attrs
			if (embeddedImage.test(src)) return ['img', { src, alt, title, loading: 'lazy' }]
			return [
				'span',
				{ class: 'image-ref', title: src, role: 'img', 'aria-label': alt || src },
				'▧  ' + (alt || src),
			]
		},
	})
	.append({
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
			return ['a', { href: allowedLink(href) ? href : null, title: title || href, rel: 'noreferrer' }, 0]
		},
	})
	.append({
		highlight: {
			attrs: { color: { default: null } },
			parseDOM: [
				{ tag: 'mark', getAttrs: (el) => ({ color: palette.find((c) => c === el.dataset.color) || null }) },
			],
			toDOM: (mark) => ['mark', { 'data-color': mark.attrs.color }, 0],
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
