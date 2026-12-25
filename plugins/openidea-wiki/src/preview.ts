import { FolderOpen, FileDown, Moon, Sun, FilePlus2 } from 'lucide'
import type { OpenDocument } from './session.ts'
import { chooseFile, saveCopy } from './files.ts'
import { action, el, icon, notify } from './dom.ts'

export function preview(initial: string, load: (value: OpenDocument) => void, read: () => string) {
	let name = 'python.md'
	let saved = initial
	const modified = () => saved !== read()
	const controls = el('div', 'preview-tools popup')
	async function save() {
		const text = read()
		if (await saveCopy(name, text)) saved = text
	}
	function open(filename: string, text: string) {
		if (modified() && !confirm('还没有下载当前的改动。确定放弃并打开其他文档？')) return
		load({ name: filename, text, readOnly: false, version: 0 })
		name = filename
		saved = text
		document.title = name + ' · OpenIDEA Wiki'
	}
	const theme = action(Moon, '切换明暗主题', () => {
		const dark = document.documentElement.dataset.theme !== 'dark'
		document.documentElement.dataset.theme = dark ? 'dark' : 'light'
		theme.replaceChildren(icon(dark ? Sun : Moon))
	})
	controls.append(
		action(FilePlus2, '新建空白笔记', () => open('笔记.md', '')),
		action(FolderOpen, '打开本地 Markdown', async () => {
			try {
				const file = await chooseFile('Markdown', ['md', 'markdown'])
				if (file)
					open(file.name, new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(file.data))
			} catch {
				notify('无法读取，请打开 UTF-8 编码的 Markdown 文件。')
			}
		}),
		action(FileDown, '下载 Markdown 副本', () => void save()),
		theme,
	)
	document.body.append(controls)
	window.addEventListener('keydown', (event) => {
		if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 's') {
			event.preventDefault()
			void save()
		}
	})
	window.addEventListener('beforeunload', (event) => {
		if (modified()) {
			event.preventDefault()
			event.returnValue = true
		}
	})
	load({ name, text: initial, readOnly: false, version: 0 })
	document.title = name + ' · OpenIDEA Wiki'
}
