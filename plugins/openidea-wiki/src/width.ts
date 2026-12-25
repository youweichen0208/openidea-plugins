import { imageWidth, embeddedImage } from './schema.ts'

function safeSource(src: string) {
	return (
		embeddedImage.test(src) ||
		(!/[\s\\\u0000-\u001f\u007f]/.test(src) && /^(?:https?:\/\/[^/]|(?!\/|[a-z][\w+.-]*:).)/i.test(src))
	)
}

const escape = (s: string) =>
	s
		.replaceAll('&', '&amp;')
		.replaceAll('"', '&quot;')
		.replaceAll('<', '&lt;')
		.replaceAll('>', '&gt;')
		.replaceAll('|', '&#124;')
		.replaceAll('\n', '&#10;')
const decode = (s: string) =>
	s
		.replaceAll('&#10;', '\n')
		.replaceAll('&#124;', '|')
		.replaceAll('&gt;', '>')
		.replaceAll('&lt;', '<')
		.replaceAll('&quot;', '"')
		.replaceAll('&amp;', '&')

// Only the inert, canonical form emitted here can become an image node.
export function sizedImage(src: string, alt: string | null, title: string | null, width: number) {
	if (!safeSource(src)) return null
	return (
		'<img src="' +
		escape(src) +
		'" alt="' +
		escape(alt || '') +
		'"' +
		(title ? ' title="' + escape(title) + '"' : '') +
		' width="' +
		width +
		'">'
	)
}

export function readSizedImage(value: string) {
	const m = /^<img src="([^"<>]+)" alt="([^"<>]*)"(?: title="([^"<>]*)")? width="(\d{2,4})">$/.exec(value)
	if (!m || !imageWidth(m[4]) || !safeSource(decode(m[1]))) return null
	return {
		src: decode(m[1]),
		alt: decode(m[2]) || null,
		title: m[3] ? decode(m[3]) : null,
		width: imageWidth(m[4]),
	}
}
