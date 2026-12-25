import {
	ArrowDown,
	ArrowUp,
	Braces,
	Copy,
	CopyPlus,
	GripVertical,
	Heading1,
	Heading2,
	Heading3,
	IndentDecrease,
	IndentIncrease,
	List,
	ListOrdered,
	MessageSquareText,
	Quote,
	Scissors,
	SquareCheck,
	SquarePlus,
	Trash2,
	Type,
	type IconNode,
} from 'lucide'
import { closeHistory } from 'prosemirror-history'
import type { Node as Block } from 'prosemirror-model'
import { NodeSelection, Selection, TextSelection, type Transaction } from 'prosemirror-state'
import type { EditorView } from 'prosemirror-view'
import { action, el, icon, notify } from './dom.ts'
import { openMarkdown, printMarkdown, schema } from './markdown.ts'

const n = schema.nodes

function manualCopy(markdown: string) {
	const dialog = el('dialog', 'link-dialog popup')
	dialog.setAttribute('aria-label', '手动复制代码块')
	const text = el('textarea', 'code-clipboard')
	text.readOnly = true
	text.value = markdown
	text.setAttribute('aria-label', 'Markdown 代码块')
	const done = el('button', 'primary', '关闭')
	done.onclick = () => dialog.close()
	const footer = el('footer')
	footer.append(done)
	dialog.append(
		el('h3', '', '手动复制代码块'),
		el('p', '', '剪贴板不可用，原块已保留。按 ⌘C 或 Ctrl+C 复制选中的 Markdown。'),
		text,
		footer,
	)
	dialog.onclose = () => dialog.remove()
	document.body.append(dialog)
	dialog.showModal()
	text.select()
}

function converted(block: Block, kind: string) {
	// Keep the fence and language inside containers. Text/list conversions
	// deliberately remove the fence, but must preserve every source line.
	if (kind === 'quote' || kind === 'callout')
		return (kind === 'quote' ? n.blockquote : n.callout).create(null, block)
	const lines = block.textContent.split('\n').map((line) => (line ? schema.text(line) : null))
	if (kind === 'text' || kind.startsWith('h'))
		return lines.map((line) =>
			kind === 'text' ? n.paragraph.create(null, line) : n.heading.create({ level: Number(kind[1]) }, line),
		)
	const rows = lines.map((line) =>
		n.list_item.create({ checked: kind === 'todo' ? false : null }, n.paragraph.create(null, line)),
	)
	return (kind === 'numbered' ? n.ordered_list : n.bullet_list).create({ tight: true }, rows)
}

function position(menu: HTMLElement, handle: HTMLElement) {
	const rect = handle.getBoundingClientRect()
	const width = menu.offsetWidth
	const height = menu.offsetHeight
	const left = rect.left - width - 6
	const x = left >= 8 ? left : Math.min(rect.left, innerWidth - width - 8)
	const y =
		left >= 8
			? rect.top - 48
			: innerHeight <= 460
				? 8
				: rect.bottom + height + 12 <= innerHeight || rect.top < height + 12
					? rect.bottom + 4
					: rect.top - height - 4
	menu.style.left = Math.max(8, x) + 'px'
	menu.style.top = Math.max(8, Math.min(y, innerHeight - height - 8)) + 'px'
}

export function codeMenu(
	view: EditorView,
	getPos: () => number | undefined,
	dom: HTMLElement,
	bar: HTMLElement,
	controls: HTMLElement,
	serialize: (doc: Block) => string,
) {
	let dismiss: ((restore?: boolean) => void) | undefined
	let cancelDrag: (() => void) | undefined
	let dragged = false
	const handle = action(Braces, '代码块操作', toggle, 'code-handle')
	handle.append(icon(GripVertical, 16))
	handle.setAttribute('aria-haspopup', 'menu')
	handle.setAttribute('aria-expanded', 'false')
	bar.prepend(handle)
	bar.onmousedown = (e) => {
		if (!controls.contains(e.target as Node)) e.preventDefault()
	}
	bar.onclick = (e) => {
		// Collapse replaces its SVG before the click bubbles to the header.
		if (!e.composedPath().includes(controls) && !e.composedPath().includes(handle)) toggle()
	}
	bar.oncontextmenu = (e) => {
		if (controls.contains(e.target as Node)) return
		e.preventDefault()
		if (!dismiss) toggle()
	}

	function commit(tr: Transaction, caret: number, blank = false) {
		if (!view.editable || view.state.doc !== tr.before) return
		// Reject changes that Markdown would reinterpret (e.g. indented text,
		// merged neighbouring lists or a moved unterminated fence).
		if (!blank) {
			try {
				const reopened = openMarkdown(serialize(tr.doc)).doc
				let expected = tr.doc
				// A transient trailing paragraph can hold the caret below the last fence.
				if (
					expected.childCount > 1 &&
					expected.lastChild?.type === n.paragraph &&
					!expected.lastChild.content.size &&
					expected.child(expected.childCount - 2).type === n.code_block
				)
					expected = expected.cut(0, expected.content.size - expected.lastChild.nodeSize)
				if (!reopened.eq(expected)) throw new Error()
			} catch {
				notify('Markdown 无法完整保留这次修改，已保留原内容')
				return
			}
		}
		tr.setSelection(Selection.near(tr.doc.resolve(Math.min(caret, tr.doc.content.size))))
		view.dispatch(closeHistory(tr).scrollIntoView())
		view.focus()
	}

	function move(pos: number, block: Block, dest: number) {
		const end = pos + block.nodeSize
		if (dest >= pos && dest <= end) return
		const target = dest > end ? dest - block.nodeSize : dest
		const tr = view.state.tr.delete(pos, end).insert(target, block)
		commit(tr, target + 1)
	}

	// Reorder complete top-level blocks without transferring data out of the webview.
	handle.onpointerdown = (e) => {
		dragged = false
		const pos = getPos()
		const { doc } = view.state
		if (dismiss || e.button !== 0 || !view.editable || pos === undefined || doc.resolve(pos).depth) return
		const block = doc.nodeAt(pos)!
		const line = el('div', 'code-drop-line')
		let target = pos
		const events = new AbortController()
		const { signal } = events
		const cancel = () => {
			events.abort()
			line.remove()
			dom.classList.remove('code-moving')
			cancelDrag = undefined
		}
		cancelDrag = cancel
		window.addEventListener(
			'pointermove',
			(event) => {
				if (event.pointerId !== e.pointerId || doc !== view.state.doc) return cancel()
				if (!dragged && Math.hypot(event.clientX - e.clientX, event.clientY - e.clientY) < 5) return
				if (!dragged) {
					dragged = true
					dom.classList.add('code-moving')
					document.body.append(line)
				}
				const box = view.dom.getBoundingClientRect()
				let y = box.top
				target = 0
				for (const child of doc.children) {
					const element = view.nodeDOM(target)
					if (!(element instanceof HTMLElement)) return cancel()
					const rect = element.getBoundingClientRect()
					if (event.clientY < (rect.top + rect.bottom) / 2) {
						y = rect.top - 4
						break
					}
					target += child.nodeSize
					y = rect.bottom + 4
				}
				Object.assign(line.style, { top: y + 'px', left: box.left + 'px', width: box.width + 'px' })
			},
			{ signal },
		)
		window.addEventListener(
			'pointerup',
			(event) => {
				cancel()
				if (dragged)
					setTimeout(() => {
						dragged = false
					}, 0)
				if (
					dragged &&
					event.pointerId === e.pointerId &&
					view.state.doc === doc &&
					view.editable &&
					view.dom.contains(document.elementFromPoint(event.clientX, event.clientY))
				)
					move(pos, block, target)
			},
			{ signal },
		)
		window.addEventListener('pointercancel', cancel, { signal })
		window.addEventListener('blur', cancel, { signal })
		window.addEventListener(
			'keydown',
			(event) => {
				if (event.key === 'Escape') cancel()
			},
			{ signal },
		)
	}

	function toggle() {
		if (dragged) {
			dragged = false
			return
		}
		if (dismiss) return dismiss()
		const pos = getPos()
		if (pos === undefined || view.composing) return
		const { doc, selection } = view.state
		const block = doc.nodeAt(pos)!
		const end = pos + block.nodeSize
		const at = doc.resolve(pos)
		const menu = el('div', 'code-menu popup')
		menu.tabIndex = -1
		menu.setAttribute('role', 'menu')
		menu.setAttribute('aria-label', '代码块操作')
		const events = new AbortController()
		const { signal } = events
		const valid = () => !signal.aborted && view.state.doc === doc && getPos() === pos
		function close(restore = true) {
			if (signal.aborted) return
			const same =
				restore &&
				valid() &&
				view.state.selection instanceof NodeSelection &&
				view.state.selection.from === pos
			events.abort()
			menu.remove()
			handle.setAttribute('aria-expanded', 'false')
			dom.classList.remove('code-managed')
			dismiss = undefined
			if (same) view.dispatch(view.state.tr.setSelection(selection))
		}
		dismiss = close
		const run = (fn: () => void) => {
			if (!valid() || !view.editable) return close()
			close()
			fn()
		}
		function remove() {
			const tr = view.state.tr.delete(pos!, end)
			commit(tr, pos!)
		}
		async function copy(cut: boolean) {
			if (!valid()) return close()
			const single = schema.topNodeType.create(null, block)
			const markdown = printMarkdown(single)
			try {
				if (!openMarkdown(markdown).doc.eq(single)) throw new Error()
			} catch {
				close()
				notify('未能复制完整代码块，原内容已保留')
				return
			}
			try {
				await navigator.clipboard.writeText(markdown)
			} catch {
				if (!valid()) return
				close()
				view.focus()
				manualCopy(markdown)
				return
			}
			if (!valid()) return
			if (cut) run(remove)
			else {
				close()
				view.focus()
				notify('已复制 Markdown 代码块')
			}
		}
		function row(path: IconNode, text: string, fn: () => void) {
			const button = action(path, text, fn, 'code-menu-row')
			button.setAttribute('role', 'menuitem')
			button.append(text)
			menu.append(button)
			return button
		}
		if (view.editable) {
			const grid = el('div', 'code-kinds')
			menu.append(grid)
			for (const [kind, name, path] of [
				['text', '正文', Type],
				['h1', '一级标题', Heading1],
				['h2', '二级标题', Heading2],
				['h3', '三级标题', Heading3],
				['numbered', '有序列表', ListOrdered],
				['bulleted', '无序列表', List],
				['todo', '待办', SquareCheck],
				['code', '代码块', Braces],
				['quote', '引用', Quote],
				['callout', '提示块', MessageSquareText],
			] as const) {
				const button = action(path, name, () =>
					run(() => {
						if (kind === 'code') {
							view.dispatch(view.state.tr.setSelection(TextSelection.create(doc, pos + 1)))
							view.focus()
						} else commit(view.state.tr.replaceWith(pos, end, converted(block, kind)), pos + 1)
					}),
				)
				button.setAttribute('role', 'menuitemradio')
				button.setAttribute('aria-checked', String(kind === 'code'))
				button.disabled = kind === 'callout' && at.depth > 0
				grid.append(button)
			}
			if (!at.depth) {
				const indent = block.attrs.indent
				const group = el('div', 'code-indent')
				group.append(icon(IndentIncrease), '缩进')
				for (const [step, label, path] of [
					[-1, '减少块缩进', IndentDecrease],
					[1, '增加块缩进', IndentIncrease],
				] as const) {
					const level = indent + step
					const button = action(path, label, () =>
						run(() => {
							commit(
								view.state.tr.setNodeMarkup(pos, undefined, { ...block.attrs, indent: level }),
								pos + 1,
							)
						}),
					)
					button.setAttribute('role', 'menuitem')
					button.disabled = level < 0 || level > 3
					group.append(button)
				}
				menu.append(group, el('hr'))
				const previous = at.nodeBefore
				const next = doc.resolve(end).nodeAfter
				row(ArrowUp, '上移', () => run(() => move(pos, block, pos - previous!.nodeSize))).disabled =
					!previous
				row(ArrowDown, '下移', () => run(() => move(pos, block, end + next!.nodeSize))).disabled = !next
				menu.append(el('hr'))
			}
			row(Scissors, '剪切代码块', () => void copy(true))
		}
		row(Copy, '复制代码块', () => void copy(false))
		if (view.editable) {
			row(CopyPlus, '创建副本', () => run(() => commit(view.state.tr.insert(end, block), end + 1)))
			row(Trash2, '删除代码块', () => run(remove)).classList.add('danger')
			menu.append(el('hr'))
			row(SquarePlus, '在下方插入正文', () =>
				run(() => commit(view.state.tr.insert(end, n.paragraph.create()), end + 1, true)),
			)
		}
		document.body.append(menu)
		dom.classList.add('code-managed')
		handle.setAttribute('aria-expanded', 'true')
		menu.focus({ preventScroll: true })
		view.dispatch(view.state.tr.setSelection(NodeSelection.create(doc, pos)))
		position(menu, handle)
		const items = Array.from(menu.querySelectorAll<HTMLButtonElement>('button:enabled'))
		menu.onmousedown = (e) => e.preventDefault()
		menu.onkeydown = (event) => {
			if (event.key === 'Escape' || event.key === 'Tab') {
				event.preventDefault()
				close()
				handle.focus({ preventScroll: true })
				return
			}
			const offset = { ArrowUp: -1, ArrowDown: 1, ArrowLeft: -1, ArrowRight: 1 }[event.key]
			if (!offset) return
			event.preventDefault()
			const index = items.indexOf(document.activeElement as HTMLButtonElement)
			items[
				index === -1 ? (offset > 0 ? 0 : items.length - 1) : (index + offset + items.length) % items.length
			].focus()
		}
		document.addEventListener(
			'pointerdown',
			(e) => {
				const target = e.target as Node
				if (!menu.contains(target) && (!bar.contains(target) || controls.contains(target))) close()
			},
			{ capture: true, signal },
		)
		document.addEventListener(
			'scroll',
			(e) => {
				if (!menu.contains(e.target as Node)) close()
			},
			{ capture: true, signal },
		)
		window.addEventListener('resize', () => close(), { signal })
	}
	return () => {
		dismiss?.(false)
		cancelDrag?.()
	}
}
