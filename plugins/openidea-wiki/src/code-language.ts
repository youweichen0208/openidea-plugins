import { Check, ChevronDown, Search } from 'lucide'
import { el, icon, place } from './dom.ts'

const labels = new Map(
	Object.entries({
		'': '纯文本',
		cpp: 'C++',
		csharp: 'C#',
		css: 'CSS',
		graphql: 'GraphQL',
		ini: 'INI',
		javascript: 'JavaScript',
		json: 'JSON',
		objectivec: 'Objective-C',
		php: 'PHP',
		'php-template': 'PHP Template',
		'python-repl': 'Python REPL',
		scss: 'SCSS',
		sql: 'SQL',
		typescript: 'TypeScript',
		vbnet: 'VB.NET',
		wasm: 'WebAssembly',
		xml: 'XML',
		yaml: 'YAML',
	}),
)
const aliases = new Map(
	Object.entries({
		'': 'plain text plaintext txt',
		python: 'py',
		typescript: 'ts',
		javascript: 'js',
		bash: 'sh',
		markdown: 'md',
		xml: 'html',
		yaml: 'yml',
	}),
)
const label = (name: string) => labels.get(name) ?? name.charAt(0).toUpperCase() + name.slice(1)
let nextId = 0

export function codeLanguage(languages: string[], choose: (name: string) => void) {
	const button = el('button', 'code-language')
	button.type = 'button'
	button.setAttribute('aria-haspopup', 'dialog')
	button.setAttribute('aria-expanded', 'false')
	const current = el('span')
	button.append(current, icon(ChevronDown, 14))
	const popup = el('div', 'code-language-popup')
	popup.id = 'code-language-' + ++nextId
	popup.hidden = true
	popup.setAttribute('role', 'dialog')
	popup.setAttribute('aria-label', '选择代码语言')
	button.setAttribute('aria-controls', popup.id)
	const field = el('div', 'code-language-search')
	const search = el('input')
	search.type = 'search'
	search.placeholder = '搜索语言'
	search.autocomplete = 'off'
	search.spellcheck = false
	search.setAttribute('role', 'combobox')
	search.setAttribute('aria-label', '搜索代码语言')
	search.setAttribute('aria-autocomplete', 'list')
	field.append(icon(Search, 16), search)
	const list = el('div', 'code-language-list')
	list.id = popup.id + '-list'
	list.setAttribute('role', 'listbox')
	list.setAttribute('aria-label', '语言列表')
	search.setAttribute('aria-controls', list.id)
	const empty = el('div', 'code-language-empty', '没有匹配的语言')
	empty.setAttribute('role', 'status')
	popup.append(field, list, empty)
	document.body.append(popup)

	const common = ['python', 'javascript', 'typescript', 'sql', 'bash', '']
	const others = languages.filter((value) => value !== 'plaintext' && !common.includes(value))
	let name = ''
	let active = -1
	let rows: HTMLElement[] = []
	let matches: string[] = []
	function close() {
		popup.hidden = true
		button.setAttribute('aria-expanded', 'false')
		search.setAttribute('aria-expanded', 'false')
	}
	function focusRow(index: number) {
		rows[active]?.classList.remove('active')
		active = index
		const row = rows[index]
		if (!row) return search.removeAttribute('aria-activedescendant')
		row.classList.add('active')
		search.setAttribute('aria-activedescendant', row.id)
		row.scrollIntoView({ block: 'nearest' })
	}
	function filter() {
		const query = search.value.trim().toLowerCase()
		const all = [...common, ...others]
		// Keep imported language identifiers available without rewriting their fences.
		if (!all.includes(name)) all.push(name)
		matches = all.filter((value) =>
			[value, label(value), aliases.get(value) || ''].some((term) => term.toLowerCase().includes(query)),
		)
		list.replaceChildren()
		list.scrollTop = 0
		rows = matches.map((value, index) => {
			if (!query && (index === 0 || index === common.length)) {
				const heading = el('div', 'code-language-group', index ? '其他语言' : '常用')
				heading.setAttribute('aria-hidden', 'true')
				list.append(heading)
			}
			const row = el('div', 'code-language-option', label(value))
			row.id = list.id + '-' + index
			row.setAttribute('role', 'option')
			row.setAttribute('aria-selected', String(value === name))
			if (value === name) row.append(icon(Check, 16))
			row.onmousedown = (e) => e.preventDefault()
			row.onclick = () => commit(index)
			list.append(row)
			return row
		})
		empty.hidden = !!rows.length
		focusRow(query ? 0 : matches.indexOf(name))
	}
	function commit(index: number) {
		if (!rows[index]) return
		close()
		choose(matches[index])
	}
	button.addEventListener('click', () => {
		if (!popup.hidden) return close()
		search.value = ''
		const anchor = button.getBoundingClientRect()
		// Keep the trigger visible and the search field stationary as results shrink.
		const room = Math.max(anchor.top, innerHeight - anchor.bottom) - 14
		popup.style.setProperty('--language-room', Math.max(100, room) + 'px')
		popup.hidden = false
		button.setAttribute('aria-expanded', 'true')
		search.setAttribute('aria-expanded', 'true')
		filter()
		place(popup, { left: anchor.right - popup.offsetWidth, top: anchor.top, bottom: anchor.bottom })
		search.focus({ preventScroll: true })
	})
	search.addEventListener('input', filter)
	search.addEventListener('keydown', (event) => {
		if (event.isComposing) return
		const key = event.key
		if (key === 'Tab') return close()
		if (!['ArrowDown', 'ArrowUp', 'Enter', 'Escape'].includes(key)) return
		event.preventDefault()
		event.stopPropagation()
		if (key === 'Escape') {
			close()
			button.focus({ preventScroll: true })
		} else if (key === 'Enter') commit(active)
		else if (rows.length) focusRow((active + (key === 'ArrowDown' ? 1 : -1) + rows.length) % rows.length)
	})
	function outside(event: Event) {
		const target = event.target as globalThis.Node
		if (!popup.hidden && !popup.contains(target) && !button.contains(target)) close()
	}
	function scroll(event: Event) {
		if (!popup.hidden && !popup.contains(event.target as globalThis.Node)) close()
	}
	document.addEventListener('pointerdown', outside, true)
	document.addEventListener('scroll', scroll, true)
	window.addEventListener('resize', close)
	function update(value: string, editable: boolean) {
		name = value === 'plaintext' ? '' : value
		current.textContent = label(name)
		button.setAttribute('aria-label', '代码语言：' + label(name))
		button.disabled = !editable
		if (!editable) close()
		else if (!popup.hidden) filter()
	}
	function destroy() {
		document.removeEventListener('pointerdown', outside, true)
		document.removeEventListener('scroll', scroll, true)
		window.removeEventListener('resize', close)
		popup.remove()
	}
	return { dom: button, update, destroy }
}
