import { ChevronsLeft, ChevronsRight } from 'lucide'
import { assetStatus } from './assets.ts'
import { action, el } from './dom.ts'

const narrow = matchMedia('(max-width: 899px)')
export function createOutline(scroller: HTMLElement) {
	const panel = el('aside', 'outline')
	panel.id = 'outline'
	panel.setAttribute('aria-label', '文档大纲')
	const shade = el('button', 'shade')
	shade.setAttribute('aria-label', '关闭大纲')
	const show = action(ChevronsRight, '展开大纲', () => toggle(true), 'icon-button show-outline')
	const hide = action(ChevronsLeft, '收起大纲', () => toggle(false))
	const title = el('button', 'document-name')
	const nav = el('nav')
	nav.setAttribute('aria-label', '章节')
	const header = el('div', 'outline-header')
	header.append(hide)
	panel.append(header, title, nav)
	if (window.openidea) {
		const check = el('button', 'asset-status', '插件诊断')
		check.onclick = async () => {
			const popup = el('dialog', 'link-dialog popup')
			popup.setAttribute('aria-label', 'OpenWiki 插件诊断')
			const info = el('p', '', '正在检查当前文档的读取权限…')
			info.setAttribute('role', 'status')
			const close = el('button', 'primary', '关闭')
			close.onclick = () => popup.close()
			popup.onclose = () => popup.remove()
			popup.append(el('h3', '', 'OpenWiki 插件诊断'), info, close)
			document.body.append(popup)
			popup.showModal()
			const { frontend, backend, problem } = await assetStatus()
			const summary = problem || 'project.read 可用，当前文档路径通过检查'
			info.replaceChildren('前端 ' + frontend, el('br'), 'WASM ' + (backend || '未确认'), el('br'), summary)
		}
		header.append(check)
	}
	document.body.prepend(shade, panel, show)
	let desktop = true
	let open = false
	function toggle(value: boolean) {
		open = value
		if (!narrow.matches) desktop = value
		document.body.classList.toggle('has-outline', open)
		panel.inert = !open
		show.setAttribute('aria-expanded', String(open))
	}
	function closeOverlay() {
		if (narrow.matches) toggle(false)
	}
	narrow.addEventListener('change', () => toggle(!narrow.matches && desktop))
	shade.onclick = closeOverlay
	document.addEventListener('keydown', (e) => {
		if (e.key === 'Escape' && open && narrow.matches) closeOverlay()
	})
	toggle(!narrow.matches)
	let headings: HTMLElement[] = []
	let active = -1
	let signature = ''
	let raf = 0
	function track() {
		raf = 0
		if (!headings.length) return
		let next = 0
		for (const [i, h] of headings.entries()) {
			if (h.getBoundingClientRect().top > scroller.getBoundingClientRect().top + 54) break
			next = i
		}
		if (next === active) return
		nav.children[active]?.removeAttribute('aria-current')
		active = next
		const item = nav.children[next] as HTMLElement
		item.setAttribute('aria-current', 'location')
		if (
			item.offsetTop < nav.scrollTop ||
			item.offsetTop + item.offsetHeight > nav.clientHeight + nav.scrollTop
		)
			nav.scrollTop = item.offsetTop - nav.clientHeight / 3
	}
	function schedule() {
		if (!raf) raf = requestAnimationFrame(track)
	}
	scroller.addEventListener('scroll', schedule, { passive: true })
	window.addEventListener('resize', schedule)
	title.onclick = () => {
		scroller.scrollTop = 0
		closeOverlay()
	}
	function refresh() {
		headings = Array.from(scroller.querySelectorAll<HTMLElement>('h1,h2,h3,h4,h5,h6'))
		const entries = headings.map((h) => [Number(h.tagName[1]), h.textContent?.trim() || '无标题'] as const)
		const key = JSON.stringify(entries)
		if (signature !== key) {
			signature = key
			active = -1
			const min = entries.reduce((n, [level]) => Math.min(level, n), 6)
			nav.replaceChildren(
				...entries.map(([level, text], i) => {
					const item = el('button', 'outline-row', text)
					item.style.paddingLeft = (level - min) * 15 + 8 + 'px'
					item.title = text
					item.onclick = () => {
						const h = headings[i]
						scroller.scrollTop += h.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 23
						closeOverlay()
						track()
					}
					return item
				}),
			)
			if (!entries.length) nav.append(el('div', 'outline-empty', '添加标题后，这里会显示目录'))
		}
		schedule()
	}
	return {
		refresh,
		setName(name: string) {
			title.textContent = name.replace(/\.(md|markdown)$/i, '') || '未命名'
			title.title = name
		},
	}
}
