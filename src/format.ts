import { blockTools } from './block-tools.ts'
import {
	Bold,
	Italic,
	Underline,
	Strikethrough,
	Highlighter,
	ChevronDown,
	Code,
	Link,
	Unlink,
	X,
	type IconNode,
} from 'lucide'
import { toggleMark } from 'prosemirror-commands'
import type { EditorView } from 'prosemirror-view'
import { TextSelection } from 'prosemirror-state'
import { el, action, place, notify } from './dom.ts'
import { schema, allowedLink, palette } from './schema.ts'
import { chooseFile, imageSource, saveNamedScreenshot } from './files.ts'

const marks: [string, IconNode, string][] = [
	['strong', Bold, '加粗'],
	['em', Italic, '斜体'],
	['underline', Underline, '下划线'],
	['strike', Strikethrough, '删除线'],
	['highlight', Highlighter, '黄色高亮'],
	['code', Code, '行内代码'],
]

function linkDialog(view: EditorView, file: boolean) {
	const { doc, selection } = view.state
	let { from, to } = selection
	const link = schema.marks.link
	let active = link.isInSet(selection.$from.marks())
	if (from === to && active) {
		const { $from } = selection
		const parent = $from.parent
		const start = $from.start()
		let index = $from.index()
		if (!parent.maybeChild(index)?.marks.some((m) => m.eq(active!))) index--
		if (index >= 0) {
			while (index > 0 && active.isInSet(parent.child(index - 1).marks)) index--
			from = start
			for (let i = 0; i < index; i++) from += parent.child(i).nodeSize
			to = from
			while (index < parent.childCount && active.isInSet(parent.child(index).marks))
				to += parent.child(index++).nodeSize
		}
	} else if (from !== to) active = link.isInSet(doc.resolve(from).nodeAfter?.marks || [])
	const original = doc.textBetween(from, to, ' ')
	const dialog = el('dialog', 'link-dialog popup')
	const form = el('div')
	const heading = el('h3', '', file ? '视频或文件链接' : active ? '编辑链接' : '插入链接')
	const close = action(X, '关闭', () => dialog.close())
	heading.append(close)
	const label = el('input')
	label.placeholder = file ? '文件名' : '显示文字'
	label.setAttribute('aria-label', '显示文字')
	label.value = original
	const url = el('input')
	url.placeholder = file ? '相对路径或网址，例如 ./docs/demo.pdf' : '网址或相对路径'
	url.setAttribute('aria-label', '链接地址')
	url.required = true
	url.value = active?.attrs.href || ''
	const submit = el('button', 'primary', '确定')
	submit.type = 'button'
	const actions = el('footer')
	if (active)
		actions.append(
			action(Unlink, '取消链接', () => {
				if (view.state.doc === doc && view.editable) view.dispatch(view.state.tr.removeMark(from, to, link))
				dialog.close()
			}),
		)
	actions.append(submit)
	form.append(heading, label, url, actions)
	dialog.append(form)
	dialog.setAttribute('aria-label', file ? '视频或文件链接' : '链接')
	submit.onclick = () => {
		if (!url.reportValidity()) return
		if (view.state.doc !== doc || !view.editable) {
			dialog.close()
			notify('正文已变化，请重新选择内容')
			return
		}
		const href = url.value.trim().replace(/ /g, '%20')
		if (!allowedLink(href)) {
			url.setCustomValidity('请使用 http、https、mailto 或相对路径。')
			url.reportValidity()
			return
		}
		const mark = link.create({ href })
		const tr = view.state.tr
		const value = label.value.trim() || url.value.trim()
		if (value === original && to > from) tr.addMark(from, to, mark)
		else tr.replaceWith(from, to, schema.text(value, [mark]))
		tr.setSelection(
			TextSelection.near(
				tr.doc.resolve(
					Math.min(tr.doc.content.size, from + (value === original ? to - from : value.length)),
				),
			),
		)
		view.dispatch(tr.scrollIntoView())
		dialog.close()
	}
	form.onkeydown = (event) => {
		if (!event.isComposing && event.key === 'Enter' && event.target instanceof HTMLInputElement) {
			event.preventDefault()
			submit.click()
		}
	}
	url.oninput = () => url.setCustomValidity('')
	dialog.onclose = () => {
		dialog.remove()
		view.focus()
	}
	document.body.append(dialog)
	dialog.showModal()
	url.focus()
	url.select()
}

export function formatting(getView: () => EditorView) {
	const bar = el('div', 'format-bar popup')
	bar.role = 'toolbar'
	bar.setAttribute('aria-label', '文字格式')
	bar.hidden = true
	bar.onmousedown = (e) => e.preventDefault()
	const tools = blockTools(bar,getView)
	const colors = el('div', 'swatches popup')
	colors.hidden = true
	colors.onmousedown = (e) => e.preventDefault()
	const pick = action(
		ChevronDown,
		'选择文字或高亮颜色',
		() => {
			colors.hidden = !colors.hidden
			pick.setAttribute('aria-expanded', String(!colors.hidden))
			if (!colors.hidden) {
				const rect = pick.getBoundingClientRect()
				place(
					colors,
					{ left: rect.left + rect.width / 2, top: rect.top - 10, bottom: rect.bottom + 10 },
					false,
					true,
				)
			}
		},
		'icon-button color-picker',
	)
	pick.setAttribute('aria-expanded', 'false')
	function closeColors() {
		colors.hidden = true
		pick.setAttribute('aria-expanded', 'false')
	}
	for (const [i, color] of palette.entries()) {
		const button = el('button', 'swatch')
		button.title = ['黄色', '绿色', '蓝色', '粉色', '紫色'][i] + '高亮'
		button.setAttribute('aria-label', button.title)
		button.style.backgroundColor = color
		button.onclick = () => {
			const view = getView()
			const { from, to } = view.state.selection
			closeColors()
			if (view.editable && from !== to) {
				view.dispatch(view.state.tr.addMark(from, to, schema.marks.highlight.create({ color })))
				view.focus()
			}
		}
		colors.append(button)
	}
	for (const [i, color] of ['#d83931', '#de7802', '#2e8b57', '#3370ff', '#7e37c6'].entries()) {
		const button = el('button', 'swatch')
		button.textContent = 'A'
		button.title = ['红色', '橙色', '绿色', '蓝色', '紫色'][i] + '文字'
		button.setAttribute('aria-label', button.title)
		button.style.color = color
		button.style.backgroundColor = 'transparent'
		button.style.fontWeight = '700'
		button.onclick = () => {
			const view = getView()
			const { from, to } = view.state.selection
			closeColors()
			if (view.editable && from !== to) {
				view.dispatch(view.state.tr.addMark(from, to, schema.marks.text_color.create({ color })))
				view.focus()
			}
		}
		colors.append(button)
	}
	const resetText = el('button', 'swatch')
	resetText.textContent = '×'
	resetText.title = '清除文字颜色'
	resetText.setAttribute('aria-label', resetText.title)
	resetText.onclick = () => {
		const view = getView()
		const { from, to } = view.state.selection
		closeColors()
		if (view.editable && from !== to) {
			view.dispatch(view.state.tr.removeMark(from, to, schema.marks.text_color))
			view.focus()
		}
	}
	colors.append(resetText)
	document.body.append(colors)
	document.addEventListener('pointerdown', (e) => {
		if (!colors.hidden && !colors.contains(e.target as Element) && !pick.contains(e.target as Element))
			closeColors()
	})
	document.addEventListener('keydown', (e) => {
		if (e.key === 'Escape') closeColors()
	})
	const buttons = marks.map(([name, path, label]) => {
		const button = action(path, label, () => {
			const view = getView()
			if (view.editable) toggleMark(schema.marks[name])(view.state, view.dispatch, view)
			view.focus()
		})
		button.dataset.mark = name
		bar.append(button)
		if (name === 'highlight') bar.append(pick)
		return button
	})
	async function insert(type: string) {
		const view = getView()
		if (!view.editable || view.state.selection.$from.parent.type.spec.code) return
		bar.hidden = true
		if (type !== 'image' && type !== 'screenshot') return linkDialog(view, type === 'file')
		const { doc, selection } = view.state
		try {
			const choice = await chooseFile('图片', type === 'screenshot' ? ['png'] : ['png', 'jpg', 'jpeg', 'gif', 'webp'])
			if (!choice) return
			if (view.state.doc !== doc || !view.editable) {
				notify('正文已变化，请重新插入图片')
				return
			}
			const attrs = type === 'screenshot' ? await saveNamedScreenshot(choice.data, doc, view, choice.name) : {src:imageSource(choice.data),alt:choice.name}
			if (!attrs) return
			if (view.state.doc !== doc || !view.editable) {
				notify(type === 'screenshot' ? '正文已变化，未插入截图' : '正文已变化，请重新插入图片')
				return
			}
			const block = schema.nodes.image.create(attrs)
			view.dispatch(view.state.tr.setSelection(selection).replaceSelectionWith(block).scrollIntoView())
		} catch (error) {
			notify(error instanceof Error ? error.message : '无法插入图片')
		} finally {
			view.focus()
		}
	}
	bar.append(action(Link, '链接', () => void insert('link')))
	document.body.append(bar)
	function update() {
		closeColors()
		tools.hide()
		const view = getView()
		const { selection, doc } = view.state
		const { from, to, $from } = selection
		if (
			!view.editable ||
			!view.hasFocus() ||
			selection.empty ||
			!(selection instanceof TextSelection) ||
			$from.parent.type.spec.code ||
			view.composing
		) {
			bar.hidden = true
			return
		}
		tools.update()
		for (const button of buttons) {
			const mark = schema.marks[button.dataset.mark!]
			button.setAttribute('aria-pressed', String(doc.rangeHasMark(from, to, mark)))
		}
		const start = view.coordsAtPos(from)
		const end = view.coordsAtPos(to)
		const left = start.top === end.top ? (start.left + end.left) / 2 : start.left
		bar.hidden = start.bottom < 0 || start.top > innerHeight
		if (!bar.hidden) place(bar, { top: start.top, bottom: end.bottom, left }, true, true)
	}
	return {
		insert,
		update,
		hide: () => {
			bar.hidden = true
			tools.hide()
			closeColors()
		},
	}
}
