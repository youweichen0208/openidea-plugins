import { embeddedImage } from './schema.ts'

type Operation = 'status' | 'open' | 'image' | 'remote' | 'retry' | 'next' | 'saved'
const pending = new Map<string, (result: string | null, denied?: boolean) => void>()
const retries = new Map<string, (data: string) => void>()
let listening = false

// View messages can reach more than one tab. Only accept a reply to this
// frame's request and discard late or duplicate replies.
export function requestAsset(
	op: Operation,
	value: string,
	retry?: (data: string) => void,
	signal?: AbortSignal,
	onDenied?: () => void,
): Promise<string | null> {
	const bridge = window.openidea
	if (
		!bridge?.postMessage ||
		!bridge.onMessage ||
		!value ||
		value.length > 8192 ||
		/[\u0000-\u001f\u007f]/.test(value)
	)
		return Promise.resolve(null)
	if (!listening) {
		bridge.onMessage((text) => {
			if (!text.startsWith('wiki:') || text[37] !== ':') return
			const id = text.slice(5, 37)
			const result = text.startsWith('ok:', 38) ? text.slice(41) : null
			if (pending.has(id)) pending.get(id)!(result, text.slice(38) === 'denied')
			else if (result && retries.has(id) && embeddedImage.test(result)) {
				retries.get(id)!(result)
				retries.delete(id)
			}
		})
		listening = true
	}
	const id = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) =>
		b.toString(16).padStart(2, '0'),
	).join('')
	return new Promise((resolve) => {
		const timer = window.setTimeout(() => finish(null), op === 'status' ? 4000 : 30000)
		function finish(result: string | null, denied = false) {
			clearTimeout(timer)
			pending.delete(id)
			if (denied && retry && !signal?.aborted) {
				if (retries.size >= 32) retries.delete(retries.keys().next().value!)
				retries.set(id, retry)
				onDenied?.()
			}
			resolve(result)
		}
		pending.set(id, finish)
		if (retry)
			signal?.addEventListener(
				'abort',
				() => {
					if (!retries.delete(id) && !pending.has(id)) return
					if (pending.has(id)) finish(null)
					bridge.postMessage!('wiki:' + id + ':cancel:1')
				},
				{ once: true },
			)
		bridge.postMessage!('wiki:' + id + ':' + op + ':' + value)
	})
}

declare const __OPENWIKI_BUILD_ID__: string

const reasons: Record<string, string> = {
	'read-denied': '宿主拒绝 project.read，无法读取项目文件',
	'no-project': '当前窗口没有项目上下文',
	'no-editor': '宿主没有传入当前文档',
	'root-unavailable': '宿主未返回项目根目录',
	'outside-project': '当前文档路径不在项目根目录内',
	restricted: '文档位于隐藏路径、路径受限或文件类型不支持',
}

// The reply comes from the loaded WASM, independently of the web bundle.
// Recheck per action: a reload or permission change can invalidate a prior result.
export async function assetStatus() {
	const frontend = __OPENWIKI_BUILD_ID__
	const result = await requestAsset('status', frontend)
	const match = /^([a-f0-9]{16}|unversioned):([a-z-]+)$/.exec(result || '')
	const backend = match?.[1]
	const scope = match?.[2]
	let problem = ''
	if (!backend) problem = 'WASM 未响应或不支持诊断，请从磁盘重载插件并重开文档'
	else if (frontend !== backend) problem = '前端与 WASM 构建不一致，请从磁盘重载插件并重开文档'
	else if (scope !== 'ready')
		problem = reasons[scope || ''] || '无法确认项目读取环境'
	return { frontend, backend, problem }
}

export function localPath(href: string) {
	if (!href || href.startsWith('/') || /[?#]|%2f|%5c/i.test(href)) return null
	try {
		const path = decodeURIComponent(href)
		if (
			/[\\:%?#\u0000-\u001f\u007f]/.test(path) ||
			path.split('/').some((s) => !s || s.trim() !== s || (s.startsWith('.') && s !== '.' && s !== '..'))
		)
			return null
		return path
	} catch {
		return null
	}
}

export async function readImage(
	src: string,
	retry: (data: string) => void,
	signal: AbortSignal,
	interactive: boolean,
	onDenied: () => void,
) {
	let result: string | null = null
	if (/^https:\/\//i.test(src)) {
		try {
			const url = new URL(src)
			if (
				url.username ||
				url.password ||
				url.port ||
				!url.hostname.includes('.') ||
				/(?:\.local|\.localhost|\.\d+)$/i.test(url.hostname)
			)
				return null
			url.hash = ''
			result = await requestAsset(interactive ? 'retry' : 'remote', url.href, retry, signal, onDenied)
		} catch {
			return null
		}
	} else {
		const path = localPath(src)
		if (path && /\.(?:png|gif|jpe?g|webp)$/i.test(path)) result = await requestAsset('image', path)
	}
	return result && embeddedImage.test(result) ? result : null
}
