import { localPath, requestAsset } from './assets.ts'
import { notify } from './dom.ts'
export function openExternalLink(href: string | null): boolean {
	if (!href || href.length > 8192 || /[\u0000-\u001f\u007f]/.test(href)) return false
	const path = localPath(href)
	if (path && window.openidea?.postMessage) {
		void requestAsset('open', path).then((result) => {
			if (result === null)
				notify('无法打开项目文件，请检查路径和项目读取权限。按住 Option / Alt 单击可编辑链接。')
		})
		return true
	}
	try {
		const url = new URL(href)
		if ((url.protocol !== 'http:' && url.protocol !== 'https:') || url.href.length > 8192) return false
		if (window.openidea?.postMessage) window.openidea.postMessage('open-url:' + url.href)
		else window.open(url.href, '_blank', 'noopener,noreferrer')
		return true
	} catch {
		return false
	}
}
