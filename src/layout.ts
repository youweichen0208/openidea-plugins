import { restoreTable } from './table-format.ts'
import { Fragment, type Node } from 'prosemirror-model'
import { schema } from './schema.ts'

type Lines = [number, number]
type Part = { node: Node; lines: Lines }
const n = schema.nodes
const marker = (node: Node) =>
	node.type === n.raw_block
		? /^<!-- openwiki:(columns|column-break|callout|end-columns|end-callout|center|right|code-indent-[1-3]) -->$/.exec(
				node.textContent,
			)?.[1]
		: undefined

// Nested markers belong to their enclosing top-level source segment.
function nestedTables(node: Node): Node {
	if (node.isTextblock || node.isLeaf || node.type === n.table) return node
	const children: Node[] = []
	node.forEach((child) => {
		const prev = children.at(-1)
		if (prev?.type === n.raw_block && child.type === n.table) {
			const table = restoreTable(prev.textContent, child)
			if (table) {
				children[children.length - 1] = table
				return
			}
		}
		children.push(nestedTables(child))
	})
	return node.copy(Fragment.fromArray(children))
}

// Group only complete, standalone directives. Keep the full source span so an
// unrelated edit preserves even unfamiliar whitespace inside a layout.
export function readLayout(doc: Node, ranges: Lines[]) {
	if (!ranges.length || ranges.length !== doc.childCount) return { doc, ranges }
	const parts: Part[] = []
	const starts: number[] = []
	doc.forEach((node, _, i) => {
		node = nestedTables(node)
		const kind = marker(node)
		const previous = parts.at(-1)
		const prefix = previous && marker(previous.node)
		const indent = node.type === n.code_block && prefix?.startsWith('code-indent-') ? Number(prefix.at(-1)) : 0
		let lines = ranges[i]
		const restored =
			previous?.node.type === n.raw_block && node.type === n.table
				? restoreTable(previous.node.textContent, node)
				: null
		if (
			previous &&
			(restored || indent ||
				((prefix === 'center' || prefix === 'right') &&
					(node.type === n.paragraph || node.type === n.heading)))
		) {
			parts.pop()
			lines = [previous.lines[0], lines[1]]
			const attrs = indent ? { indent } : { align: prefix }
			node = restored ?? node.type.create({ ...node.attrs, ...attrs }, node.content)
		}
		if (kind === 'columns' || kind === 'callout') starts.push(parts.length)
		if (kind === 'end-columns' || kind === 'end-callout') {
			const start = starts.pop()
			if (start !== undefined && marker(parts[start].node) === kind.slice(4)) {
				const body = parts.slice(start + 1).map((p) => p.node)
				const split = body.findIndex((b) => marker(b) === 'column-break')
				const filled = (items: Node[]) => (items.length ? items : [n.paragraph.create()])
				if (
					kind === 'end-columns' &&
					split >= 0 &&
					!body.slice(split + 1).some((b) => marker(b) === 'column-break')
				) {
					node = n.columns.create(null, [
						n.column.create(null, filled(body.slice(0, split))),
						n.column.create(null, filled(body.slice(split + 1))),
					])
				} else if (kind === 'end-callout' && split < 0) node = n.callout.create(null, filled(body))
				if (node.type !== n.raw_block) {
					lines = [parts[start].lines[0], lines[1]]
					parts.length = start
				}
			}
		}
		parts.push({ node, lines })
	})
	return {
		doc: n.doc.createChecked(
			null,
			parts.map((p) => p.node),
		),
		ranges: parts.map((p) => p.lines),
	}
}
