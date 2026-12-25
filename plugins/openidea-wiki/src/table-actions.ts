import type { Node } from 'prosemirror-model'
import { CellSelection, mergeCells, selectedRect, TableMap } from 'prosemirror-tables'
import type { Command, Transaction } from 'prosemirror-state'
import { cellColumns, columns } from './table-format.ts'

// The schema permits exactly one paragraph per cell. Join inline fragments
// without flattening marks, links or images, in one undoable transaction.
export const mergeSelection: Command = (state, dispatch) => {
	if (!mergeCells(state)) return false
	if (!dispatch) return true
	const rect = selectedRect(state)
	const { map, table, tableStart, left, right, top, bottom } = rect
	const offsets = map.cellsInRect(rect)
	const inline: Node[] = []
	for (const offset of offsets) {
		const p = table.nodeAt(offset)!.firstChild!
		if (!p.content.size) continue
		if (inline.length) inline.push(state.schema.nodes.hard_break.create())
		inline.push(...p.children)
	}
	const tr = state.tr
	const first = table.nodeAt(offsets[0])!
	const pos = tableStart + offsets[0]
	for (const offset of offsets.slice(1).reverse()) {
		tr.delete(tableStart + offset, tableStart + offset + table.nodeAt(offset)!.nodeSize)
	}
	const colspan = right - left
	const attrs = {
		...first.attrs,
		colspan,
		rowspan: bottom - top,
		...cellColumns(columns(table), left, colspan),
	}
	tr.replaceWith(
		pos,
		pos + first.nodeSize,
		first.type.createChecked(attrs, state.schema.nodes.paragraph.createChecked(null, inline)),
	)
	dispatch(tr.setSelection(new CellSelection(tr.doc.resolve(pos))))
	return true
}

export const resetWidths: Command = (state, dispatch) => {
	const { table, tableStart } = selectedRect(state)
	if (!columns(table).widths.some(Boolean)) return false
	if (dispatch) {
		const tr = state.tr
		table.forEach((row, r) =>
			row.forEach((cell, c) => {
				if (cell.attrs.colwidth)
					tr.setNodeMarkup(tableStart + r + 1 + c, undefined, { ...cell.attrs, colwidth: null })
			}),
		)
		dispatch(tr)
	}
	return true
}

// Structural commands can move cells across the header boundary. Keep
// alignment and width by logical column, including rows under a rowspan.
export function normalizeTable(tr: Transaction, rect: ReturnType<typeof selectedRect>, action: string) {
	const header = (rect.table.firstChild!.firstChild!.type.name === 'table_header') !== (action === 'header')
	const target = tr.mapping.map(rect.tableStart - 1, -1)
	const table = tr.doc.nodeAt(target)
	if (table?.type !== rect.table.type) return tr
	const attrs = columns(rect.table)
	if (action === 'column-before' || action === 'column-after') {
		const i = action === 'column-before' ? rect.left : rect.right
		attrs.widths.splice(i, 0, 0)
		attrs.align.splice(i, 0, null)
	} else if (action === 'delete-column') {
		attrs.widths.splice(rect.left, rect.right - rect.left)
		attrs.align.splice(rect.left, rect.right - rect.left)
	}
	const map = TableMap.get(table)
	const n = tr.doc.type.schema.nodes
	table.forEach((row, r, y) =>
		row.forEach((cell, c) => {
			const type = header && !y ? n.table_header : n.table_cell
			const col = map.colCount(r + 1 + c)
			const next = { ...cell.attrs, ...cellColumns(attrs, col, cell.attrs.colspan) }
			if (!cell.hasMarkup(type, next, cell.marks))
				tr.setNodeMarkup(target + 2 + r + c, type, next, cell.marks)
		}),
	)
	return tr
}
