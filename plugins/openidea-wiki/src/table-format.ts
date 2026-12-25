import type { Node } from 'prosemirror-model'
import { TableMap } from 'prosemirror-tables'
import { schema } from './schema.ts'

const n = schema.nodes
const prefix = '<!-- openwiki:table-v1 '
type Span = [number, number, number, number]

export function columns(table: Node) {
	const widths: number[] = []
	const align: (string | null)[] = []
	table.firstChild!.forEach(({ attrs }) => {
		for (let i = 0; i < attrs.colspan; i++) {
			widths.push(attrs.colwidth?.[i] || 0)
			align.push(attrs.alignments ? attrs.alignments[i] : attrs.align)
		}
	})
	return { widths, align }
}

export function cellColumns({ widths, align }: ReturnType<typeof columns>, col: number, count: number) {
	const sizes = widths.slice(col, col + count)
	return {
		colwidth: sizes.some(Boolean) ? sizes : null,
		align: align[col],
		alignments: count > 1 ? align.slice(col, col + count) : null,
	}
}

// Always emit a full GFM grid. Covered cells are blank, so stripping the
// extension loses geometry but leaves every piece of content readable.
export function tableMarkdown(table: Node, print: (cell: Node) => string) {
	const { widths, align } = columns(table)
	const header = table.firstChild!.firstChild!.type === n.table_header
	const spans: Span[] = []
	const grid = TableMap.get(table)
	const lines: string[] = []
	const visited = new Set<number>()
	for (let row = 0; row < grid.height; row++) {
		const cells: string[] = []
		for (let col = 0; col < grid.width; col++) {
			const offset = grid.map[row * grid.width + col]
			if (visited.has(offset)) {
				cells.push('')
				continue
			}
			visited.add(offset)
			const cell = table.nodeAt(offset)!
			const { rowspan, colspan } = cell.attrs
			if (rowspan > 1 || colspan > 1) spans.push([row, col, rowspan, colspan])
			cells.push(print(cell).replace(/\|/g, '\\|').replace(/\\?\n/g, '<br>'))
		}
		lines.push('| ' + cells.join(' | ') + ' |')
		if (!row)
			lines.push(
				'| ' +
					align
						.map(
							(a) =>
								(a === 'left' || a === 'center' ? ':' : '') +
								'---' +
								(a === 'right' || a === 'center' ? ':' : ''),
						)
						.join(' | ') +
					' |',
			)
	}
	if (spans.length || widths.some(Boolean))
		lines.unshift(prefix + JSON.stringify({ header, rows: grid.height, widths, spans }) + ' -->')
	else if (!header) lines.unshift('<!-- openwiki:no-header -->')
	return lines
}

export function restoreTable(source: string, table: Node): Node | null {
	if (source === '<!-- openwiki:no-header -->') {
		const row = n.table_row.create(
			null,
			table.firstChild!.children.map((c) => n.table_cell.create(c.attrs, c.content)),
		)
		return table.copy(table.content.replaceChild(0, row))
	}
	if (!source.startsWith(prefix) || !source.endsWith(' -->')) return null
	let data
	try {
		data = JSON.parse(source.slice(prefix.length, -4))
	} catch {
		return null
	}
	const height = table.childCount,
		width = table.firstChild!.childCount
	if (
		!data ||
		typeof data.header !== 'boolean' ||
		data.rows !== height ||
		Object.keys(data).length !== 4 ||
		!Array.isArray(data.widths) ||
		data.widths.length !== width ||
		!data.widths.every((w: number) => w === 0 || (Number.isFinite(w) && w >= 1 && w <= 16384)) ||
		!Array.isArray(data.spans) ||
		data.spans.length > height * width ||
		table.children.some((row) => row.childCount !== width)
	)
		return null
	// Never allocate from unchecked metadata or hide data added by another editor.
	const occupied = new Map<number, Span>()
	for (const span of data.spans) {
		if (!Array.isArray(span) || span.length !== 4 || !span.every(Number.isSafeInteger)) return null
		const [r, c, h, w] = span
		if (r < 0 || c < 0 || h < 1 || w < 1 || h * w === 1 || r + h > height || c + w > width) return null
		for (let y = r; y < r + h; y++)
			for (let x = c; x < c + w; x++) {
				const index = y * width + x
				if (
					occupied.has(index) ||
					((y !== r || x !== c) && table.child(y).child(x).firstChild!.content.size)
				)
					return null
				occupied.set(index, [r, c, h, w])
			}
	}
	const attrs = { widths: data.widths, align: columns(table).align }
	return n.table.createChecked(
		null,
		table.children.map((row, y) => {
			const cells: Node[] = []
			row.forEach((cell, _, x) => {
				const [r, c, rowspan, colspan] = occupied.get(y * width + x) ?? [y, x, 1, 1]
				if (y !== r || x !== c) return
				const type = !y && data.header ? n.table_header : n.table_cell
				cells.push(
					type.createChecked({ rowspan, colspan, ...cellColumns(attrs, x, colspan) }, cell.content),
				)
			})
			return n.table_row.createChecked(null, cells)
		}),
	)
}
