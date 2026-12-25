import { common, createLowlight } from 'lowlight'
import { Check, Copy, ChevronDown, ChevronRight, WrapText } from 'lucide'
import type { Node } from 'prosemirror-model'
import { closeHistory } from 'prosemirror-history'
import { NodeSelection, Plugin } from 'prosemirror-state'
import { Decoration, DecorationSet, type NodeViewConstructor } from 'prosemirror-view'
import { action, el, icon, notify } from './dom.ts'
import { codeLanguage } from './code-language.ts'
import { codeMenu } from './code-menu.ts'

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
		if (node.type.name === 'heading' && node.attrs.level <= 3) {
			const number = /^\d+\.(?= )/.exec(node.textBetween(0, node.content.size, '', '\uFFFC'))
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
	view() {
		return { update(view) {
			const { $from } = view.state.selection
			for (let depth = $from.depth; depth > 0; depth--) {
				if ($from.node(depth).type.name === 'code_block') {
					const node = view.nodeDOM($from.before(depth))
					if (node instanceof HTMLElement && node.classList.contains('is-collapsed')) node.dispatchEvent(new Event('wiki-expand-code'))
					break
				}
			}
		} }
	},
})

export const codeBlock = (serialize: (doc: Node) => string): NodeViewConstructor => (initial, view, getPos) => {
	const dom = el('div', 'code-block')
	const bar = el('div', 'code-title')
	bar.contentEditable = 'false'
	const label = el('span', 'code-caption', 'Code block')
	const controls = el('div', 'code-tools')
	const selector = codeLanguage(languages, name => {
		const pos = getPos()
		if (pos === undefined || !view.editable) return
		const lang = language(current)
		if (name !== lang && !(name === '' && lang === 'plaintext')) {
			// Preserve the rest of an imported fence's info string, including metadata.
			const suffix = current.attrs.params.trimStart().replace(/^\S+/, '')
			const params = (name || (suffix.trim() ? 'plaintext' : '')) + suffix
			view.dispatch(closeHistory(view.state.tr).setNodeMarkup(pos, undefined, { ...current.attrs, params }))
		}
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
	const collapse = action(ChevronDown, '折叠代码', () => {
		const collapsed = !dom.classList.contains('is-collapsed')
		if (collapsed) {
			const pos = getPos()
			if (pos !== undefined) {
				const node = view.state.doc.nodeAt(pos)
				const { from, to } = view.state.selection
				if (node && from < pos + node.nodeSize && to > pos) view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, pos)))
			}
		}
		setCollapsed(collapsed)
	})
	function setCollapsed(collapsed: boolean) {
		dom.classList.toggle('is-collapsed', collapsed)
		const label = collapsed ? '展开代码' : '折叠代码'
		collapse.title = label
		collapse.setAttribute('aria-label', label)
		collapse.setAttribute('aria-expanded', String(!collapsed))
		collapse.replaceChildren(icon(collapsed ? ChevronRight : ChevronDown, 16))
	}
	setCollapsed(false)
	dom.addEventListener('wiki-expand-code', () => setCollapsed(false))
	const wrap = action(WrapText, '自动换行', () => {
		const enabled = dom.classList.toggle('is-wrapped')
		wrap.setAttribute('aria-pressed', String(enabled))
		scheduleGutter()
	})
	wrap.setAttribute('aria-pressed', 'false')
	controls.append(collapse, selector.dom, wrap, copy)
	bar.append(label, controls)
	const disposeMenu = codeMenu(view, getPos, dom, bar, controls, serialize)
	pre.append(gutter, contentDOM)
	dom.append(bar, pre)
	let current = initial
	let frame = 0
	function scheduleGutter() {
		if (frame) cancelAnimationFrame(frame)
		frame = requestAnimationFrame(() => {
			frame = 0
			if (!dom.isConnected || dom.classList.contains('is-collapsed')) return
			const lines = current.textContent.split('\n')
			if (!dom.classList.contains('is-wrapped')) {
				gutter.textContent = lines.map((_, i) => String(i + 1)).join('\n')
				return
			}
			const pos = getPos()
			if (pos === undefined) return
			let offset = 0
				const starts = lines.map(line => {
					const start = offset
					offset += line.length + 1
					return start
				})
				const lineHeight = parseFloat(getComputedStyle(contentDOM).lineHeight)
				const tops = lines.map((line, i) => line.length ? view.coordsAtPos(pos + 1 + starts[i], 1).top : NaN)
				// Empty lines can resolve to the preceding wrapped row in the host WebView.
				// Infer their positions from the next non-empty line where possible.
				for (let i = tops.length - 2; i >= 0; i--) {
					if (Number.isNaN(tops[i]) && Number.isFinite(tops[i + 1])) tops[i] = tops[i + 1] - lineHeight
				}
				if (Number.isNaN(tops[0])) tops[0] = view.coordsAtPos(pos + 1, 1).top
				for (let i = 1; i < tops.length; i++) {
					if (Number.isNaN(tops[i])) {
						tops[i] = lines[i - 1].length
							? view.coordsAtPos(pos + 1 + starts[i] - 1, -1).top + lineHeight
							: tops[i - 1] + lineHeight
					}
				}
				const numbers = lines.map((_, i) => {
				const number = document.createElement('span')
				number.textContent = String(i + 1)
				number.style.display = 'block'
				if (i + 1 < lines.length) number.style.height = `${Math.max(lineHeight, tops[i + 1] - tops[i])}px`
				return number
			})
			const fragment = document.createDocumentFragment()
			for (const number of numbers) fragment.append(number)
			gutter.replaceChildren(fragment)
		})
	}
	const observer = new ResizeObserver(scheduleGutter)
	observer.observe(contentDOM)
	function update(node: Node) {
		if (node.type !== initial.type) return false
		current = node
		dom.style.marginInlineStart = node.attrs.indent ? `min(${node.attrs.indent * 24}px, ${node.attrs.indent * 4}%)` : ''
		selector.update(language(node), view.editable)
		scheduleGutter()
		return true
	}
	update(initial)
	return {
		dom,
		contentDOM,
		update,
		destroy: () => { cancelAnimationFrame(frame); observer.disconnect(); selector.destroy(); disposeMenu() },
		stopEvent: (e) => bar.contains(e.target as HTMLElement),
		ignoreMutation: (m) => m.type !== 'selection' && !contentDOM.contains(m.target),
	}
}
