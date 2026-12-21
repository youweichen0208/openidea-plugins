import 'prosemirror-view/style/prosemirror.css'
import 'prosemirror-gapcursor/style/gapcursor.css'
import 'prosemirror-tables/style/tables.css'
import './style.css'
import { Slice } from 'prosemirror-model'
import { EditorState, TextSelection } from 'prosemirror-state'
import { EditorView } from 'prosemirror-view'
import { schema, openMarkdown } from './markdown.ts'
import { codeBlock } from './code.ts'
import { imageView } from './image.ts'
import { plugins } from './commands.ts'
import { tableControls } from './table-controls.ts'
import { formatting } from './format.ts'
import { createFind } from './find.ts'
import { slashMenu } from './slash.ts'
import { createOutline } from './outline.ts'
import { DocumentSession, type OpenDocument } from './session.ts'
import { saveCopy, imageSource } from './files.ts'
import { preview } from './preview.ts'
import { el, notify } from './dom.ts'
import { openExternalLink } from './links.ts'

const root = document.querySelector<HTMLElement>('#editor')!
const scroller = document.querySelector<HTMLElement>('#scroll')!
const notice = document.querySelector<HTMLElement>('#notice')!
const outline = createOutline(scroller)
let session: DocumentSession | undefined
let view: EditorView
let file: OpenDocument
let model: ReturnType<typeof openMarkdown>
let frozen = false
let refresh = 0
const format = formatting(() => view)
const slash = slashMenu((type) => void format.insert(type))
const find = createFind(() => view)
const currentText = () => model.serialize(view.state.doc)

function updateTools() {
	if (!view || view.isDestroyed) return
	slash.update(view)
	format.update()
	find.refresh()
}
function refreshUI() {
	if (!refresh)
		refresh = requestAnimationFrame(() => {
			refresh = 0
			outline.refresh()
			updateTools()
		})
}
function status(message: string) {
	notice.hidden = !message
	notice.replaceChildren(el('span', '', message))
}
function blocked(message: string) {
	frozen = true
	view.setProps({ editable: () => false })
	slash.close()
	format.hide()
	status(message)
	const save = el('button', '', '另存草稿')
	const reload = el('button', '', '读取最新版本')
	save.onclick = async () => {
		try {
			if (await saveCopy(file.name.replace(/(\.[^.]+)$/, '-草稿$1'), currentText())) notify('草稿已另存')
		} catch {
			notify('未能另存草稿，请重试。')
		}
	}
	reload.onclick = () => {
		if (reload.dataset.confirm !== 'yes') {
			reload.textContent = '确认放弃草稿并重新读取'
			reload.dataset.confirm = 'yes'
		} else void session?.reload().catch(() => notify('读取失败，请重试。'))
	}
	notice.append(save, reload)
}

function load(value: OpenDocument) {
	find.reset()
	const oldPos = view?.state.selection.head
	const previousScroll = scroller.scrollTop
	const focus = view?.hasFocus()
	const next = openMarkdown(value.text)
	file = value
	model = next
	frozen = false
	slash.close()
	format.hide()
	outline.setName(file.name)
	status(file.readOnly ? '只读文档' : '')
	let state = EditorState.create({ doc: model.doc, plugins: [...plugins(() => void format.insert('link')), find.plugin, tableControls()] })
	if (session && oldPos !== undefined) {
		state = state.apply(
			state.tr.setSelection(
				TextSelection.near(state.doc.resolve(Math.min(oldPos, state.doc.content.size))),
			),
		)
	}
	if (view) {
		view.setProps({ state, editable: () => !file.readOnly && !frozen })
		scroller.scrollTop = session ? previousScroll : 0
	} else {
		view = new EditorView(root, {
			state,
			editable: () => !file.readOnly && !frozen,
			attributes: () => ({
				role: 'textbox',
				'aria-label': 'Wiki 正文',
				'aria-multiline': 'true',
				'aria-readonly': String(file.readOnly || frozen),
				spellcheck: 'false',
			}),
			nodeViews: { code_block: codeBlock(doc => model.serialize(doc)), image: imageView },
			dispatchTransaction(this: EditorView, tr) {
				if ((file.readOnly || frozen) && tr.docChanged) return
				const next = this.state.apply(tr)
				const edited = next.doc !== this.state.doc
				this.updateState(next)
				if (edited) {
					session?.change(currentText())
					refreshUI()
				}
				if (!this.composing) updateTools()
			},
			handleKeyDown: (_, e) => slash.keydown(e),
			handleClickOn(editor, _, node, pos, e) {
				if (
					node.type.name !== 'list_item' ||
					node.attrs.checked == null ||
					!(e.target as Element).closest('button.check')
				)
					return false
				if (editor.editable)
					editor.dispatch(
						editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, checked: !node.attrs.checked }),
					)
				return true
			},
			handleDOMEvents: {
				focus() {
					refreshUI()
				},
				blur() {
					slash.close()
					format.hide()
				},
				compositionend() {
					refreshUI()
				},
				beforeinput(editor, event) {
					// WebKit may split contentDOM into sibling <code> elements on
					// multiline text insertion. Keep the complete text in one block.
					if (
						!editor.editable ||
						event.isComposing ||
						!event.cancelable ||
						event.inputType !== 'insertText' ||
						!event.data?.match(/[\r\n]/)
					)
						return false
					const { $from, $to } = editor.state.selection
					if (!$from.sameParent($to) || !$from.parent.type.spec.code) return false
					event.preventDefault()
					editor.dispatch(editor.state.tr.insertText(event.data.replace(/\r\n?/g, '\n')).scrollIntoView())
					return true
				},
				click(_, e) {
					const a = (e.target as Element).closest('a')
					if (a) {
						e.preventDefault()
						if (view.state.selection.empty && !e.altKey && e.button === 0 && openExternalLink(a.getAttribute('href'))) return true
						if (view.editable && view.state.selection.empty) void format.insert('link')
						return true
					}
					return false
				},
			},
			handlePaste(editor, e) {
				const data = e.clipboardData
				const { $from, empty } = editor.state.selection
				if (!data || !editor.editable || $from.parent.type.spec.code) return false
				const image = data.files[0]
				if (!image?.type.startsWith('image/')) {
					if (
						!empty ||
						$from.depth !== 1 ||
						$from.parent.type !== schema.nodes.paragraph ||
						$from.parent.content.size
					)
						return false
					const text = data.getData('text/plain')
					if (
						!/^(?:#{1,6} |[-*+] |\d+\. |```|~~~|> |\|.*\|[ \t]*$)/m.test(text) ||
						data.getData('text/html').includes('data-pm-slice')
					)
						return false
					try {
						const { doc } = openMarkdown(text)
						editor.dispatch(editor.state.tr.replaceSelection(new Slice(doc.content, 0, 0)).scrollIntoView())
						return true
					} catch {
						return false
					}
				}
				const { doc } = editor.state
				const selection = editor.state.selection
				void image
					.arrayBuffer()
					.then((data) => {
						if (doc !== editor.state.doc || !editor.editable) {
							notify('文档已变更，请重新粘贴图片。')
							return
						}
						const node = schema.nodes.image.create({
							src: imageSource(new Uint8Array(data)),
							alt: image.name,
						})
						editor.dispatch(
							editor.state.tr.setSelection(selection).replaceSelectionWith(node).scrollIntoView(),
						)
					})
					.catch((error) => notify(error.message))
				return true
			},
		})
	}
	if (focus || (!value.text && (!session || navigator.userActivation?.hasBeenActive))) view.focus()
	outline.refresh()
	refreshUI()
}

root.addEventListener('click', (event) => {
	if (
		!view?.editable ||
		view.composing ||
		event.button !== 0 ||
		event.shiftKey ||
		event.ctrlKey ||
		event.metaKey ||
		event.altKey ||
		!window.getSelection()?.isCollapsed ||
		(event.target !== view.dom && event.target !== root)
	)
		return
	const { doc } = view.state
	if (doc.lastChild?.type !== schema.nodes.code_block) return
	const block = view.nodeDOM(doc.content.size - doc.lastChild.nodeSize)
	if (!(block instanceof HTMLElement) || event.clientY < block.getBoundingClientRect().bottom) return
	const tr = view.state.tr.insert(doc.content.size, schema.nodes.paragraph.create())
	tr.setSelection(TextSelection.create(tr.doc, doc.content.size + 1))
	view.dispatch(tr.setMeta('addToHistory', false).scrollIntoView())
	view.focus()
})

scroller.addEventListener('scroll', updateTools, { passive: true })
window.addEventListener('resize', refreshUI)
window.addEventListener('keydown', (event) => {
	if (
		!session ||
		event.defaultPrevented ||
		event.isComposing ||
		!(event.metaKey || event.ctrlKey) ||
		event.key.toLowerCase() !== 's'
	)
		return
	if (frozen) {
		event.preventDefault()
		notify('同步已暂停，请先另存草稿。')
		return
	}
	if (!session.pending) return
	// The official bridge forwards unhandled shortcuts. Delay this single Save
	// until the user's last input has reached the shared document.
	event.preventDefault()
	void session.synced().then((ok) => {
		if (ok)
			window.dispatchEvent(
				new KeyboardEvent('keydown', {
					key: event.key,
					code: event.code,
					metaKey: event.metaKey,
					ctrlKey: event.ctrlKey,
					shiftKey: event.shiftKey,
					altKey: event.altKey,
					cancelable: true,
				}),
			)
	})
})
async function start() {
	const demo = document.getElementById('example')
	if (window.openidea) {
		session = new DocumentSession(window.openidea.document, { load, blocked })
		await session.reload()
	} else if (demo) preview(JSON.parse(demo.textContent!), load, currentText)
	else status('请在 OpenIDEA 中打开 Markdown 文件。')
}
void start().catch((error) => status('无法打开文档。' + error.message))
