import { assetStatus, localPath, requestAsset } from './assets.ts'
import { notify } from './dom.ts'
import type { Node } from 'prosemirror-model'
import type { EditorView } from 'prosemirror-view'
import type { DocumentPort } from './session.ts'

export interface FileChoice {
	name: string
	data: Uint8Array
}
export interface OpenIdea {
	postMessage?(text: string): void
	onMessage?(handler: (text: string) => void): void
	document: DocumentPort
	openFile(options: { filters: { name: string; extensions: string[] }[] }): Promise<FileChoice | null>
	saveFile(options: {
		name: string
		data: string | Uint8Array
		filters?: { name: string; extensions: string[] }[]
	}): Promise<string | null>
}
declare global {
	interface Window {
		openidea?: OpenIdea
	}
}

export function chooseFile(name: string, extensions: string[]): Promise<FileChoice | null> {
	if (window.openidea) return window.openidea.openFile({ filters: [{ name, extensions }] })
	return new Promise((resolve, reject) => {
		const input = document.createElement('input')
		input.type = 'file'
		input.accept = extensions.map((ext) => '.' + ext).join(',')
		input.oncancel = () => resolve(null)
		input.onchange = async () => {
			const file = input.files?.[0]
			if (!file) return resolve(null)
			try {
				resolve({ name: file.name, data: new Uint8Array(await file.arrayBuffer()) })
			} catch (error) {
				reject(error)
			}
		}
		input.click()
	})
}

export async function saveCopy(name: string, data: string) {
	if (window.openidea) return !!(await window.openidea.saveFile({ name, data }))
	const a = document.createElement('a')
	a.download = name
	a.href = URL.createObjectURL(new Blob([data], { type: 'text/markdown;charset=utf-8' }))
	a.click()
	setTimeout(() => URL.revokeObjectURL(a.href), 30000)
	return true
}

export function imageSource(data: Uint8Array) {
	if (data.length > 2 * 1024 * 1024) throw new Error('图片超过 2 MB，请改用文件链接。')
	const bytes = Array.from(data.subarray(0, 12))
	const starts = (...n: number[]) => n.every((v, i) => v === bytes[i])
	const mime = starts(137, 80, 78, 71, 13, 10, 26, 10)
		? 'png'
		: starts(255, 216, 255)
			? 'jpeg'
			: starts(71, 73, 70, 56)
				? 'gif'
				: starts(82, 73, 70, 70) && String.fromCharCode(...bytes.slice(8)) === 'WEBP'
					? 'webp'
					: null
	if (!mime) throw new Error('请选择 PNG、JPEG、GIF 或 WebP 图片。')
	let binary = ''
	for (let i = 0; i < data.length; i += 0x4000)
		binary += String.fromCharCode(...data.subarray(i, i + 0x4000))
	return 'data:image/' + mime + ';base64,' + btoa(binary)
}
const counters = new Map<string, number>()

function encodedPath(path: string) {
	return path
		.split('/')
		.map((s) => encodeURIComponent(s).replaceAll('(', '%28').replaceAll(')', '%29'))
		.join('/')
}

export async function saveNamedScreenshot(
	data: Uint8Array,
	doc: Node,
	view: EditorView,
	basename?: string,
) {
	const bytes = imageSource(data)
	if (!bytes.startsWith('data:image/png;base64,')) throw new Error('截图需要 PNG 图片')
	if (!window.openidea) throw new Error('截图需要 OpenIDEA 保存对话框')
	function keepEmbedded(reason: string) {
		notify(reason + '。未另存，保留内嵌 PNG')
		const alt = basename && !/[\\/\x00-\x1f]/.test(basename) ? basename : '截图'
		return { src: bytes, alt }
	}
	const { problem } = await assetStatus()
	if (problem) return keepEmbedded(problem)
	// openFile supplies a basename, never a trusted filesystem path. Only
	// reuse a sibling when the project API confirms the exact PNG bytes.
	if (basename && !basename.includes('/') && /\.png$/i.test(basename)) {
		const src = encodedPath('./' + basename)
		const path = localPath(src)
		if (path && (await requestAsset('image', path)) === bytes) return { src, alt: basename }
	}
	const now = new Date()
	const date = [now.getFullYear(), now.getMonth() + 1, now.getDate()]
		.map((n) => String(n).padStart(2, '0'))
		.join('-')
	let next = counters.get(date) || 1
	doc.descendants((node) => {
		if (node.type.name !== 'image') return
		for (const value of [node.attrs.alt, node.attrs.src]) {
			const m = /(?:^|\/)(\d{4}-\d\d-\d\d)-screenshot-(\d{1,6})\.png$/.exec(value || '')
			if (m?.[1] === date) next = Math.max(next, Number(m[2]) + 1)
		}
	})
	const name = await requestAsset('next', date + ':' + next)
	const sequence = name && /^(\d{4}-\d\d-\d\d)-screenshot-(\d{2,6})\.png$/.exec(name)
	if (!name || !sequence || sequence[1] !== date || Number(sequence[2]) < next)
		return keepEmbedded('无法核实同目录下的可用文件名')
	if (!view.editable || view.state.doc !== doc) throw new Error('正文已变化，请重新保存截图')
	const path = await window.openidea.saveFile({
		name,
		data,
		filters: [{ name: 'PNG', extensions: ['png'] }],
	})
	if (!path) return null
	counters.set(date, Number(sequence[2]) + 1)
	const alt = path.replaceAll('\\', '/').split('/').pop() || name
	// A backslash in a Unix filename is not a directory separator.
	const nativePath = /^[A-Za-z]:\\/.test(path) ? path.replaceAll('\\', '/') : path
	const saved = await requestAsset('saved', nativePath)
	const [relative, content] = saved?.split('\n') ?? []
	if (relative && content === bytes.slice(bytes.indexOf(',') + 1)) {
		const src = encodedPath(relative)
		if (localPath(src) === relative) return { src, alt }
	}
	const reason = relative ? '回读内容或路径不一致' : '无法核实项目内路径或回读文件'
	notify('PNG 已保存，' + reason + '，保留内嵌图片')
	return { src: bytes, alt }
}
