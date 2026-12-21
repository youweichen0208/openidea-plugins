import {
	Type,
	Heading1,
	Heading2,
	Heading3,
	Heading4,
	ListOrdered,
	List,
	Braces,
	Quote,
	SeparatorHorizontal,
	Link,
	SquareCheck,
	Image,
	Paperclip,
	Table2,
	Columns2,
	MessageSquareText,
	type IconNode,
} from 'lucide'
import { isInTable } from 'prosemirror-tables'
import type { EditorView } from 'prosemirror-view'
import { blocks } from './commands.ts'
import { el, icon, notify, place } from './dom.ts'

type Entry = [string, string, IconNode, string, string?]
const entries: Entry[] = [
	['text', 'Text', Type, '正文 文字 段落 paragraph'],
	['h1', 'Heading 1', Heading1, '标题1 一级标题'],
	['h2', 'Heading 2', Heading2, '标题2 二级标题'],
	['h3', 'Heading 3', Heading3, '标题3 三级标题'],
	['h4', 'Heading 4', Heading4, '标题4 四级标题'],
	['numbered', 'Numbered List', ListOrdered, '有序列表 数字列表 ordered ol', 'violet'],
	['bulleted', 'Bulleted List', List, '无序列表 项目符号 ul', 'violet'],
	['code', 'Code Block', Braces, '代码块 源码 snippet', 'green'],
	['quote', 'Quote', Quote, '引用 blockquote'],
	['column', 'Column', Columns2, '分栏 两栏 列 columns'],
	['callout', 'Callout', MessageSquareText, '提示块 高亮块 提醒', 'orange'],
	['divider', 'Divider', SeparatorHorizontal, '分割线 分隔线 水平线 hr', 'orange'],
	['link', 'Link', Link, '链接 超链接 url'],
	['todo', 'Todo', SquareCheck, '清单 待办 任务 checkbox task', 'purple'],
	['screenshot', 'Screenshot', Image, '截图 screenshot PNG', 'yellow'],
	['image', 'Image', Image, '图片 照片 插图 photo', 'yellow'],
	['file', 'Video or File', Paperclip, '视频 文件 附件 attachment media', 'cyan'],
	['table', 'Table', Table2, '表格', 'green'],
]

export function slashMenu(launch: (type: string) => void) {
	const menu = el('div', 'slash popup')
	menu.id = 'slash-menu'
	menu.role = 'listbox'
	menu.setAttribute('aria-label', '插入内容')
	menu.hidden = true
	const hint = el('span', 'slash-hint', 'Type in keywords to find a command...')
	hint.hidden = true
	hint.setAttribute('aria-hidden', 'true')
	document.body.append(menu, hint)
	let items: Entry[] = []
	let selected = 0
	let start = -1
	let end = -1
	let query = ''
	let lastDismissed: number | undefined
	let editor: EditorView
	function close(dismiss = false) {
		if (dismiss) lastDismissed = start
		menu.hidden = hint.hidden = true
		start = -1
		editor?.dom.removeAttribute('aria-activedescendant')
	}
	function choose(i: number, scroll = false) {
		const rows = menu.querySelectorAll<HTMLElement>('[role=option]')
		if (!rows.length) return
		rows[selected]?.setAttribute('aria-selected', 'false')
		selected = (i + items.length) % items.length
		const row = rows[selected]
		row.setAttribute('aria-selected', 'true')
		editor.dom.setAttribute('aria-activedescendant', row.id)
		if (scroll) row.scrollIntoView({ block: 'nearest' })
	}
	function run() {
		if (menu.hidden || !items[selected] || !editor.editable) return
		const [type] = items[selected]
		const tr = editor.state.tr.delete(start, end)
		close()
		editor.dispatch(tr)
		editor.focus()
		if (['link', 'file', 'image', 'screenshot'].includes(type)) launch(type)
		else if (!blocks[type](editor.state, editor.dispatch, editor) && type !== 'text')
			notify('当前位置无法插入该内容')
	}
	function render() {
		menu.replaceChildren()
		selected = 0
		let group = ''
		for (const [i, item] of items.entries()) {
			const [name, label, path, , color] = item
			const category = entries.indexOf(item) < 13 ? 'Basics' : 'Common'
			if (group !== category) {
				menu.append(el('div', 'category', category))
				group = category
			}
			const row = el('button', 'command')
			row.type = 'button'
			row.id = 'slash-' + name
			row.role = 'option'
			row.tabIndex = -1
			row.setAttribute('aria-selected', 'false')
			const symbol = icon(path, 20)
			if (color) symbol.classList.add(color)
			row.append(symbol, el('span', '', label))
			row.onpointermove = () => choose(i)
			row.onclick = () => {
				choose(i)
				run()
			}
			menu.append(row)
		}
		menu.scrollTop = 0
		choose(0)
	}
	menu.onmousedown = (e) => e.preventDefault()
	function update(view: EditorView) {
		editor = view
		const { $from, empty } = view.state.selection
		if (
			!view.editable ||
			!empty ||
			!view.hasFocus() ||
			!$from.parent.isTextblock ||
			$from.parent.type.spec.code ||
			isInTable(view.state) ||
			$from.marks().some((m) => m.type.name === 'code' || m.type.name === 'link')
		)
			return close()
		const text = $from.parent.textBetween(0, $from.parentOffset, '', '\uFFFC')
		const trigger = /(?:^|\s)\/([^/\s]{0,32})$/u.exec(text)
		if (!trigger) {
			lastDismissed = undefined
			return close()
		}
		const term = trigger[1].toLowerCase()
		const from = $from.pos - term.length - 1
		if (lastDismissed === from) return close()
		const filtered = entries.filter(
			([name, label, , keywords]) =>
				name.startsWith(term) || label.toLowerCase().includes(term) || keywords.includes(term),
		)
		if (!filtered.length) return close()
		const redraw = menu.hidden || query !== term || from !== start
		start = from
		end = $from.pos
		query = term
		items = filtered
		const anchor = view.coordsAtPos(start)
		if (anchor.bottom < 0 || anchor.top > innerHeight) return close()
		menu.hidden = false
		if (redraw) render()
		menu.style.maxHeight =
			Math.max(100, Math.min(616, Math.max(innerHeight - anchor.bottom, anchor.top) - 15)) + 'px'
		place(menu, anchor)
		hint.hidden = !!term || $from.parentOffset !== $from.parent.content.size
		if (!hint.hidden) {
			const point = view.coordsAtPos(end)
			hint.style.left = point.left + 'px'
			hint.style.top = point.top + 'px'
			hint.style.lineHeight = Math.max(16, point.bottom - point.top) + 'px'
		}
	}
	function keydown(e: KeyboardEvent) {
		if (menu.hidden || e.isComposing || editor.composing) return false
		switch (e.key) {
			case 'ArrowUp':
				choose(selected - 1, true)
				break
			case 'ArrowDown':
				choose(selected + 1, true)
				break
			case 'Enter':
			case 'Tab':
				run()
				break
			case 'Escape':
				close(true)
				break
			default:
				return false
		}
		return true
	}
	document.addEventListener('pointerdown', (e) => {
		if (!menu.hidden && !menu.contains(e.target as HTMLElement)) close(true)
	})
	return { update, keydown, close }
}
