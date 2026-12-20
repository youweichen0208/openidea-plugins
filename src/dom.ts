import { createElement, type IconNode } from 'lucide'

export function el<T extends keyof HTMLElementTagNameMap>(tag: T, cls = '', text = '') {
	const element = document.createElement(tag)
	if (cls) element.className = cls
	if (text) element.textContent = text
	return element
}
export function icon(path: IconNode, size = 18) {
	return createElement(path, {
		width: String(size),
		height: String(size),
		'stroke-width': '1.9',
		'aria-hidden': 'true',
	})
}
export function action(path: IconNode, label: string, run: () => void, cls = 'icon-button') {
	const button = el('button', cls)
	button.type = 'button'
	button.title = label
	button.setAttribute('aria-label', label)
	button.append(icon(path))
	button.addEventListener('click', run)
	return button
}
let timer = 0
export function notify(message: string) {
	const toast = document.querySelector<HTMLElement>('#toast')!
	toast.textContent = message
	toast.hidden = false
	clearTimeout(timer)
	timer = window.setTimeout(() => {
		toast.hidden = true
	}, 2800)
}
export function place(
	popup: HTMLElement,
	anchor: { left: number; top: number; bottom: number },
	above = false,
	center = false,
) {
	const margin = 8
	const w = popup.offsetWidth
	const h = popup.offsetHeight
	const x = anchor.left - (center ? w / 2 : 0)
	const up = anchor.top - margin
	const down = innerHeight - anchor.bottom - margin
	const flip = above ? up >= h || up > down : down < h && up > down
	popup.style.left = Math.max(margin, Math.min(x, innerWidth - w - margin)) + 'px'
	popup.style.top =
		Math.max(margin, Math.min(flip ? anchor.top - h - 5 : anchor.bottom + 4, innerHeight - h - margin)) +
		'px'
}
