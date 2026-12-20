import { common, createLowlight } from 'lowlight'
import { Check, Copy, ChevronDown } from 'lucide'
import type { Node } from 'prosemirror-model'
import { Plugin } from 'prosemirror-state'
import { Decoration, DecorationSet, type NodeViewConstructor } from 'prosemirror-view'
import { action, el, icon, notify } from './dom.ts'

const highlighter = createLowlight(common)
const languages = highlighter.listLanguages().sort()
type Span = { start: number; end: number; cls: string }
const cache = new WeakMap<Node, Span[]>()

function language(block: Node) {
	return block.attrs.params.trim().split(/\s+/)[0].toLowerCase()
}

function tokens(block: Node) {
	const cached = cache.get(block)
	if (cached) return cached
	const spans: Span[] = []
	cache.set(block, spans)
	const name = language(block)
	if (!name || !highlighter.registered(name) || block.content.size > 60000) return spans
	try {
		const tree = highlighter.highlight(name, block.textContent)
		let offset = 0
		function walk(nodes: typeof tree.children, classes: string[] = []) {
			for (const part of nodes) {
				if (part.type === 'text') {
					const end = offset + part.value.length
					if (classes.length && end > offset) spans.push({ start: offset, end, cls: classes.join(' ') })
					offset = end
				} else if (part.type === 'element') {
					const names = part.properties.className
					walk(part.children, [...classes, ...(Array.isArray(names) ? names.map(String) : [])])
				}
			}
		}
		walk(tree.children)
	} catch {
		// Unsupported grammars still display the exact code.
		spans.length = 0
	}
	return spans
}

function decorate(doc: Node) {
	const marks: Decoration[] = []
	doc.descendants((node, pos) => {
		if (node.type.name === 'heading' && node.attrs.level === 1) {
			const number = /^\d+[.、](?=\s)/.exec(node.textContent)
			if (number) marks.push(Decoration.inline(pos + 1, pos + 1 + number[0].length, { class: 'number' }))
		}
		if (node.type.name === 'code_block') {
			for (const span of tokens(node))
				marks.push(Decoration.inline(pos + 1 + span.start, pos + 1 + span.end, { class: span.cls }))
		}
		return !node.isTextblock
	})
	return DecorationSet.create(doc, marks)
}
export const syntax = new Plugin<DecorationSet>({
	state: {
		init: (_, state) => decorate(state.doc),
		apply: (transaction, value) => (transaction.docChanged ? decorate(transaction.doc) : value),
	},
	props: {
		decorations(state) {
			return this.getState(state)
		},
	},
})

export const codeBlock: NodeViewConstructor = (initial, view, getPos) => {
	const dom = el('div', 'code-block')
	const bar = el('div', 'code-title')
	bar.contentEditable = 'false'
	const label = el('span', 'code-caption', 'Code block')
	const controls = el('div', 'code-tools')
	const selector = el('label', 'code-language')
	const current = el('span')
	const select = el('select')
	select.setAttribute('aria-label', '代码语言')
	for (const name of ['', ...languages]) select.add(new Option(name || 'Plain text', name))
	selector.append(current, icon(ChevronDown, 14), select)
	select.addEventListener('change', () => {
		const pos = getPos()
		if (pos === undefined || !view.editable) return
		view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, { params: select.value }))
		view.focus()
	})
	const pre = el('pre')
	const gutter = el('span', 'gutter')
	gutter.contentEditable = 'false'
	gutter.setAttribute('aria-hidden', 'true')
	const contentDOM = el('code')
	const copy = action(Copy, '复制代码', async () => {
		const pos = getPos()
		if (pos === undefined) return
		const source = view.state.doc.nodeAt(pos)?.textContent ?? ''
		try {
			await navigator.clipboard.writeText(source)
			copy.replaceChildren(icon(Check, 16))
			setTimeout(() => copy.replaceChildren(icon(Copy, 16)), 1400)
		} catch {
			const range = document.createRange()
			range.selectNodeContents(contentDOM)
			const sel = getSelection()
			sel?.removeAllRanges()
			sel?.addRange(range)
			if (document.execCommand('copy')) notify('已复制代码')
			else notify('代码已选中，请按 ⌘C 或 Ctrl+C 复制')
		}
	})
	controls.append(selector, copy)
	bar.append(label, controls)
	pre.append(gutter, contentDOM)
	dom.append(bar, pre)
	let count = 0
	function update(node: Node) {
		if (node.type !== initial.type) return false
		const name = language(node)
		if (name && !Array.from(select.options).some((o) => o.value === name))
			select.add(new Option(name, name))
		current.textContent = name || 'Plain text'
		select.value = name
		select.disabled = !view.editable
		const next = node.textContent.split('\n').length
		if (count !== next) {
			gutter.textContent = Array.from({ length: next }, (_, i) => String(i + 1)).join('\n')
			count = next
		}
		return true
	}
	update(initial)
	return {
		dom,
		contentDOM,
		update,
		stopEvent: (e) => bar.contains(e.target as HTMLElement),
		ignoreMutation: (m) => m.type !== 'selection' && !contentDOM.contains(m.target),
	}
}
