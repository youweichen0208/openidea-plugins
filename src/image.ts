import { closeHistory } from 'prosemirror-history'
import { saveNamedScreenshot } from './files.ts'
import { notify } from './dom.ts'
import { readImage } from './assets.ts'
import type { NodeViewConstructor } from 'prosemirror-view'
import { embeddedImage, imageWidth } from './schema.ts'

export const imageView: NodeViewConstructor = (initial, view, getPos) => {
	let node = initial
	const doc = view.dom.ownerDocument
	const dom = doc.createElement('span')
	dom.className = 'wiki-image'
	dom.contentEditable = 'false'
	const img = doc.createElement('img')
	const ref = doc.createElement('button')
	ref.type = 'button'
	ref.className = 'image-ref'

	const handle = doc.createElement('span')
	handle.className = 'image-resize'
	handle.setAttribute('aria-label', '调整图片大小')
	const save = doc.createElement('button')
	save.type = 'button'
	save.className = 'image-save'
	save.textContent = '另存 PNG'
	save.title = '另存为项目图片并改用相对引用'
	save.onmousedown = (event) => event.preventDefault()
	save.onclick = async () => {
		if (!view.editable || save.disabled || save.hidden) return
		const before = view.state.doc
		const pos = getPos()
		if (typeof pos !== 'number' || before.nodeAt(pos) !== node) return
		save.disabled = true
		try {
			const data = Uint8Array.from(atob(node.attrs.src.split(',')[1]), (c) => c.charCodeAt(0))
			const saved = await saveNamedScreenshot(data, before, view)
			if (!saved || embeddedImage.test(saved.src)) return
			if (!view.editable || before !== view.state.doc || before.nodeAt(pos) !== node) {
				notify('正文已变化，已保留原图')
				return
			}
			view.dispatch(
				closeHistory(view.state.tr).setNodeMarkup(
					pos,
					undefined,
					{ ...node.attrs, src: saved.src },
					node.marks,
				),
			)
			view.focus()
		} catch (error) {
			notify(error instanceof Error ? error.message : '另存失败，已保留原图')
		} finally {
			save.disabled = false
		}
	}
	dom.append(img, ref, handle, save)
	let denied = false
	let loading: AbortController | undefined
	let loaded = ''
	function draw() {
		const { src, alt, title, width } = node.attrs
		img.hidden = handle.hidden = !loaded
		ref.hidden = !!loaded
		save.hidden =
			!window.openidea || !loaded || !/^data:image\/png;base64,/i.test(src) || src.length > 2800000
		const remote = /^https?:/i.test(src)
		let label = remote ? '网络图片' : embeddedImage.test(src) ? '内嵌图片' : src
		if (remote) {
			try {
				label = new URL(src).hostname
			} catch {
				/* keep generic label */
			}
		}
		ref.title = denied ? '点击后在 IDE 通知中选择「请求加载」，或运行「OpenWiki：加载网络图片」' : label
		ref.textContent = '▣ ' + (alt || label) + (denied ? (alt ? ' · ' + label : '') + ' · 请求授权' : '')
		ref.setAttribute(
			'aria-label',
			(denied ? '请求授权 ' : '重新加载图片 ') + (remote ? label : alt || label),
		)
		if (!loaded) {
			img.removeAttribute('src')
			return
		}
		if (img.getAttribute('src') !== loaded) img.src = loaded
		img.alt = alt || ''
		img.title = title || ''
		img.style.width = imageWidth(width) ? imageWidth(width) + 'px' : ''
	}
	async function load(interactive = false) {
		denied = false
		loading?.abort()
		loading = new AbortController()
		const { signal } = loading
		const { src } = node.attrs
		loaded = embeddedImage.test(src) ? src : ''
		draw()
		if (loaded) return
		ref.disabled = true
		const result = await readImage(
			src,
			(data) => {
				if (!signal.aborted) {
					denied = false
					loaded = data
					draw()
				}
			},
			signal,
			interactive,
			() => {
				denied = true
			},
		)
		if (signal.aborted) return
		ref.disabled = false
		if (interactive && denied) notify('请在 IDE 通知中选择「请求加载」，或运行「OpenWiki：加载网络图片」。')
		else if (interactive && !result) notify('请检查图片地址、格式、大小及读取权限。')
		loaded = result || ''
		draw()
	}
	ref.onclick = () => void load(true)
	img.onerror = () => {
		loaded = ''
		draw()
	}
	let cleanup: (() => void) | undefined
	handle.addEventListener('pointerdown', (event) => {
		if (!view.editable || event.button !== 0 || !loaded) return
		event.preventDefault()
		event.stopPropagation()
		const startX = event.clientX
		const startWidth = img.getBoundingClientRect().width
		const max = Math.max(
			32,
			Math.min(4096, Math.floor(dom.parentElement?.getBoundingClientRect().width || 4096)),
		)
		let width = startWidth
		const win = doc.defaultView!
		const move = (e: PointerEvent) => {
			width = Math.max(32, Math.min(max, Math.round(startWidth + e.clientX - startX)))
			img.style.width = `${width}px`
		}
		const end = (e: PointerEvent) => {
			cleanup?.()
			if (e.type === 'pointercancel' || !view.editable) {
				draw()
				return
			}
			const pos = getPos()
			if (typeof pos === 'number' && Math.round(width) !== Math.round(startWidth)) {
				view.dispatch(
					closeHistory(view.state.tr).setNodeMarkup(pos, undefined, {
						...node.attrs,
						width: Math.round(width),
					}),
				)
			} else draw()
			view.focus()
		}
		cleanup = () => {
			win.removeEventListener('pointermove', move)
			win.removeEventListener('pointerup', end)
			win.removeEventListener('pointercancel', end)
			cleanup = undefined
		}
		win.addEventListener('pointermove', move)
		win.addEventListener('pointerup', end)
		win.addEventListener('pointercancel', end)
	})
	void load()
	return {
		dom,
		update(next) {
			if (next.type !== node.type) return false
			const changed = node.attrs.src !== next.attrs.src
			node = next
			if (changed) void load()
			else draw()
			return true
		},
		selectNode() {
			dom.classList.add('ProseMirror-selectednode')
		},
		deselectNode() {
			dom.classList.remove('ProseMirror-selectednode')
		},
		stopEvent(event) {
			return event.target === handle || event.target === ref || event.target === save
		},
		ignoreMutation() {
			return true
		},
		destroy() {
			loading?.abort()
			cleanup?.()
		},
	}
}
