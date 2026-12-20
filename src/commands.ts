import { baseKeymap, chainCommands, exitCode, setBlockType, toggleMark, wrapIn } from 'prosemirror-commands'
import { history, undo, redo } from 'prosemirror-history'
import {
	InputRule,
	inputRules,
	wrappingInputRule,
	textblockTypeInputRule,
	undoInputRule,
} from 'prosemirror-inputrules'
import { keymap } from 'prosemirror-keymap'
import { wrapInList, splitListItem, sinkListItem, liftListItem } from 'prosemirror-schema-list'
import { addRowAfter, goToNextCell, isInTable, tableEditing } from 'prosemirror-tables'
import { dropCursor } from 'prosemirror-dropcursor'
import { gapCursor } from 'prosemirror-gapcursor'
import { TextSelection, Selection, type Command, type EditorState } from 'prosemirror-state'
import { schema } from './schema.ts'
import { syntax } from './code.ts'

const n = schema.nodes
const m = schema.marks
const list = n.list_item
const todo: Command = (state, dispatch) => {
	let changed = false
	wrapInList(n.bullet_list, { tight: true })(state, (tr) => {
		const { $from } = tr.selection
		for (let d = $from.depth; d > 0; d--) {
			if ($from.node(d).type === list) {
				tr.setNodeMarkup($from.before(d), undefined, { checked: false })
				changed = true
				dispatch?.(tr)
				break
			}
		}
	})
	return changed
}

const table: Command = (state, dispatch) => {
	if (isInTable(state)) return false
	const row = (header: boolean) =>
		n.table_row.create(
			null,
			Array.from({ length: 3 }, () => (header ? n.table_header : n.table_cell).createAndFill()!),
		)
	const block = n.table.create(null, [row(true), row(false), row(false)])
	const start = state.selection.$from.before()
	const tr = state.tr.replaceSelectionWith(block)
	tr.doc.nodesBetween(start, tr.doc.content.size, (node, pos) => {
		if (node.type === n.table && node === block) tr.setSelection(TextSelection.create(tr.doc, pos + 4))
		return node.type !== n.table
	})
	dispatch?.(tr.scrollIntoView())
	return true
}

const divider: Command = (state, dispatch) => {
	const block = n.horizontal_rule.create()
	const tr = state.tr.replaceSelectionWith(block)
	if (tr.selection.$from.parent.type !== n.paragraph || tr.selection.$from.parent.content.size) {
		const end = tr.mapping.map(state.selection.to)
		if (
			end <= tr.doc.content.size &&
			tr.doc
				.resolve(end)
				.parent.canReplaceWith(tr.doc.resolve(end).index(), tr.doc.resolve(end).index(), n.paragraph)
		) {
			tr.insert(end, n.paragraph.create())
			tr.setSelection(Selection.near(tr.doc.resolve(end + 1)))
		}
	}
	dispatch?.(tr.scrollIntoView())
	return true
}

export const blocks: Record<string, Command> = {
	text: setBlockType(n.paragraph),
	h1: setBlockType(n.heading, { level: 1 }),
	h2: setBlockType(n.heading, { level: 2 }),
	h3: setBlockType(n.heading, { level: 3 }),
	h4: setBlockType(n.heading, { level: 4 }),
	numbered: wrapInList(n.ordered_list, { tight: true }),
	bulleted: wrapInList(n.bullet_list, { tight: true }),
	code: setBlockType(n.code_block),
	quote: wrapIn(n.blockquote),
	divider,
	todo,
	table,
}

const breakLine: Command = (state, dispatch) => {
	if (!state.selection.$from.parent.inlineContent || state.selection.$from.parent.type.spec.code)
		return false
	dispatch?.(state.tr.replaceSelectionWith(n.hard_break.create()).scrollIntoView())
	return true
}

function inCode(state: EditorState) {
	return !!state.selection.$from.parent.type.spec.code
}
const indentCode: Command = (state, dispatch) => {
	if (!inCode(state)) return false
	dispatch?.(state.tr.insertText('    ').scrollIntoView())
	return true
}
const tableTab: Command = (state, dispatch, view) => {
	if (!isInTable(state)) return false
	if (goToNextCell(1)(state, dispatch)) return true
	if (!view) return false
	return addRowAfter(state, dispatch) && goToNextCell(1)(view.state, dispatch)
}
const splitItem: Command = (state, dispatch) => {
	const { $from } = state.selection
	if (inCode(state) || $from.depth < 2) return false
	const checked = $from.node(-1).attrs.checked
	return splitListItem(list, checked != null ? { checked: false } : undefined)(state, dispatch)
}
const fence: Command = (state, dispatch) => {
	const { $from, empty } = state.selection
	if (!empty || $from.parent.type !== n.paragraph || $from.parentOffset !== $from.parent.content.size)
		return false
	const match = /^```([\w+#.-]*)$/.exec($from.parent.textContent)
	if (!match || isInTable(state)) return false
	dispatch?.(
		state.tr
			.delete($from.start(), $from.pos)
			.setBlockType($from.start(), $from.start(), n.code_block, { params: match[1] }),
	)
	return true
}
function inlineRule(pattern: RegExp, name: string) {
	return new InputRule(
		pattern,
		(state, match, start, end, text) => {
			// Group 1 contains at most one preceding character, group 2 is
			// the delimiter, and group 3 is the text between the delimiters.
			if (text.length !== 1 || match[3].trim() !== match[3]) return null
			const from = start + match[1].length
			const len = match[2].length
			const to = from + match[3].length
			const tr = state.tr.delete(to + len, end).delete(from, from + len)
			return tr.addMark(from, to, m[name].create()).removeStoredMark(m[name])
		},
		{ inCodeMark: false },
	)
}

export function plugins(link: () => void) {
	return [
		history(),
		inputRules({
			rules: [
				inlineRule(/(^|[^\\*])(\*\*)([^*\n]+)\*\*$/, 'strong'),
				inlineRule(/(^|[^\\`])(`)([^`\n]+)`$/, 'code'),
				inlineRule(/(^|[^\\~])(~~)([^~\n]+)~~$/, 'strike'),
				inlineRule(/(^|[^\\=])(==)([^=\n]+)==$/, 'highlight'),
				wrappingInputRule(/^\s*>\s$/, n.blockquote),
				wrappingInputRule(
					/^(\d+)\.\s$/,
					n.ordered_list,
					(a) => ({ order: +a[1], tight: true }),
					(a, node) => node.childCount + node.attrs.order === +a[1],
				),
				wrappingInputRule(/^\s*[-+*]\s$/, n.bullet_list, { tight: true }),
				textblockTypeInputRule(/^(#{1,6})\s$/, n.heading, (a) => ({ level: a[1].length })),
				textblockTypeInputRule(/^```([\w+#.-]*)\s$/, n.code_block, (a) => ({ params: a[1] })),
			],
		}),
		keymap({
			'Mod-z': undo,
			'Mod-y': redo,
			'Shift-Mod-z': redo,
			'Mod-b': toggleMark(m.strong),
			'Mod-i': toggleMark(m.em),
			'Mod-u': toggleMark(m.underline),
			'Mod-`': toggleMark(m.code),
			'Mod-Shift-h': toggleMark(m.highlight),
			'Mod-Shift-x': toggleMark(m.strike),
			'Mod-k': () => {
				link()
				return true
			},
			'Mod-Alt-0': blocks.text,
			'Mod-Alt-1': blocks.h1,
			'Mod-Alt-2': blocks.h2,
			'Mod-Alt-3': blocks.h3,
			'Mod-Alt-4': blocks.h4,
			'Mod-Shift-7': blocks.numbered,
			'Mod-Shift-8': blocks.bulleted,
			Backspace: undoInputRule,
			'Mod-Enter': exitCode,
			'Shift-Enter': chainCommands(exitCode, breakLine),
			Enter: chainCommands(
				fence,
				splitItem,
				(state, dispatch, view) => isInTable(state) && tableTab(state, dispatch, view),
			),
			Tab: chainCommands(indentCode, tableTab, sinkListItem(list)),
			'Shift-Tab': chainCommands(goToNextCell(-1), liftListItem(list)),
		}),
		keymap(baseKeymap),
		syntax,
		dropCursor(),
		gapCursor(),
		tableEditing(),
	]
}
