import type { DocumentPort } from './session.ts'

export interface FileChoice {
	name: string
	data: Uint8Array
}
export interface OpenIdea {
	document: DocumentPort
	openFile(options: { filters: { name: string; extensions: string[] }[] }): Promise<FileChoice | null>
	saveFile(options: { name: string; data: string }): Promise<string | null>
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
