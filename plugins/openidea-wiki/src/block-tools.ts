import { AlignCenter, AlignLeft, AlignRight, ChevronDown } from 'lucide'
import { liftListItem } from 'prosemirror-schema-list'
import { closeHistory } from 'prosemirror-history'
import { TextSelection, type Command } from 'prosemirror-state'
import type { EditorView } from 'prosemirror-view'
import { action, el, place, icon as makeIcon } from './dom.ts'
import { schema } from './schema.ts'
import { blocks } from './commands.ts'

const n = schema.nodes
const options = [
	['text', '正文'],
	['h1', '一级标题'],
	['h2', '二级标题'],
	['h3', '三级标题'],
	['h4', '四级标题'],
	['h5', '五级标题'],
	['h6', '六级标题'],
	['numbered', '有序列表'],
	['bulleted', '无序列表'],
	['todo', '待办'],
	['quote', '引用'],
	['callout', '提示块'],
	['column', '分栏'],
	['code', '代码块'],
]

function convert(id: string): Command {
	return (state, dispatch) => {
		const { $from, $to, from, to } = state.selection
		if ($from.depth !== 1 || $to.depth !== 1) {
			if (id !== 'text' || !$from.sameParent($to)) return false
			const block = $from.node(1)
			if ($from.depth === 2 && (block.type === n.callout || block.type === n.blockquote)) {
				dispatch?.(state.tr.replaceWith($from.before(1), $from.after(1), block.content))
				return true
			}
			if ($from.depth === 3 && $from.node(2).type === n.list_item) {
				return liftListItem(n.list_item)(state, dispatch)
			}
			return false
		}
		const items = state.doc.children.slice($from.index(), $to.index() + 1)
		if (items.some((b) => b.type !== n.paragraph && b.type !== n.heading)) return false
		if (id === 'text' || /^h[1-6]$/.test(id) || id.startsWith('align-')) {
			if (!dispatch) return true
			const tr = state.tr
			state.doc.nodesBetween(from, to, (node, pos) => {
				const align = node.attrs.align
				if (id.startsWith('align-'))
					tr.setNodeMarkup(pos, undefined, { ...node.attrs, align: id.slice(6) || null })
				else if (id === 'text') tr.setNodeMarkup(pos, n.paragraph, { align })
				else tr.setNodeMarkup(pos, n.heading, { level: Number(id[1]), align })
				return false
			})
			tr.setSelection(TextSelection.create(tr.doc, from, to))
			dispatch?.(tr)
			return true
		}
		if (items.some((b) => b.attrs.align) && !['callout', 'column'].includes(id)) return false
		if (id === 'code' && items.some((b) => b.children.some((c) => !c.isText || c.marks.length)))
			return false
		if (['numbered', 'bulleted', 'todo'].includes(id)) {
			if (!dispatch) return true
			const list = id === 'numbered' ? n.ordered_list : n.bullet_list
			const rows = items.map((b) =>
				n.list_item.create({ checked: id === 'todo' ? false : null }, n.paragraph.create(null, b.content)),
			)
			dispatch?.(state.tr.replaceWith($from.before(), $to.after(), list.create({ tight: true }, rows)))
			return true
		}
		return blocks[id](state, dispatch)
	}
}

export function blockTools(bar: HTMLElement, getView: () => EditorView) {
	const menu = el('div', 'block-menu popup')
	menu.hidden = true
	menu.onmousedown = (e) => e.preventDefault()
	const hide = () => {
		menu.hidden = true
		trigger.setAttribute('aria-expanded', 'false')
	}
	const trigger = action(
		ChevronDown,
		'转换块类型',
		() => {
			if (!menu.hidden) return hide()
			menu.hidden = false
			trigger.setAttribute('aria-expanded', 'true')
			place(menu, trigger.getBoundingClientRect())
		},
		'block-trigger',
	)
	trigger.prepend('转换')
	bar.append(trigger)
	document.body.append(menu)
	document.addEventListener('pointerdown', (e) => {
		if (!menu.contains(e.target as Node) && !trigger.contains(e.target as Node)) hide()
	})
	document.addEventListener('keydown', (e) => {
		if (e.key === 'Escape') hide()
	})
	const buttons = new Map<HTMLButtonElement, Command>()
	function bind(button: HTMLButtonElement, id: string) {
		const command = convert(id)
		buttons.set(button, command)
		button.onclick = () => {
			hide()
			const view = getView()
			if (view.editable && !view.state.selection.empty)
				command(view.state, (tr) => view.dispatch(closeHistory(tr).scrollIntoView()))
			view.focus()
		}
	}
	for (const [id, label] of options) {
		const button = el('button', '', label)
		bind(button, id)
		menu.append(button)
	}
	for (const [id, label, icon] of [
		['', '左对齐', AlignLeft],
		['center', '居中对齐', AlignCenter],
		['right', '右对齐', AlignRight],
	] as const) {
		const button = el('button', 'icon-button')
		button.title = label
		button.setAttribute('aria-label', label)
		button.append(makeIcon(icon))
		button.dataset.align = id
		bind(button, 'align-' + id)
		bar.append(button)
	}
	return {
		hide,
		update() {
			hide()
			const { state } = getView()
			for (const [button, command] of buttons) {
				button.disabled = !command(state)
				if (button.dataset.align !== undefined)
					button.setAttribute(
						'aria-pressed',
						String(
							!button.disabled && button.dataset.align === (state.selection.$from.parent.attrs.align || ''),
						),
					)
			}
			trigger.disabled = !Array.from(menu.querySelectorAll('button')).some((b) => !b.disabled)
		},
	}
}
