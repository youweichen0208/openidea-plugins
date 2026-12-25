import { closeHistory } from 'prosemirror-history'
import { Plugin, TextSelection, type Command } from 'prosemirror-state'
import type { EditorView } from 'prosemirror-view'
import { addColumnAfter, addColumnBefore, addRowAfter, addRowBefore, deleteColumn, deleteRow, deleteTable, isInTable, selectedRect, splitCell, CellSelection } from 'prosemirror-tables'

import { mergeSelection, normalizeTable, resetWidths } from './table-actions.ts'

export function tableControls(): Plugin {
  return new Plugin({
    props: {
      handleDOMEvents: {
        click(view, event) {
          if (view.state.selection instanceof CellSelection || !view.editable || event.button !== 0 || event.shiftKey || event.metaKey || event.ctrlKey || event.altKey || !window.getSelection()?.isCollapsed || !(event.target instanceof Element)) return false
          const cell = event.target.closest('td, th')
          if (!cell || !view.dom.contains(cell) || cell.children.length !== 1) return false
          const p = cell.firstElementChild
          if (!p || p.tagName !== 'P' || p.textContent || Array.from(p.children).some(child => child.tagName !== 'BR')) return false
          const pos = view.posAtDOM(p, 0)
          view.focus()
          view.dispatch(view.state.tr.setSelection(TextSelection.near(view.state.doc.resolve(pos))))
          return true
        },
      },
    },
    view(view: EditorView) {
      const panel = document.createElement('div')
      panel.className = 'table-tools'
      panel.setAttribute('role', 'toolbar')
      panel.setAttribute('aria-label', '\u8868\u683c\u64cd\u4f5c')
      panel.hidden = true
      const actions: [string, string, Command][] = [
        ['header', '首行表头', () => true],
        ['merge', '合并单元格', mergeSelection],
        ['split', '拆分单元格', splitCell],
        ['reset-width', '重置列宽', resetWidths],
        ['row-before', '\u4e0a\u65b9\u63d2\u5165\u884c', addRowBefore],
        ['row-after', '\u4e0b\u65b9\u63d2\u5165\u884c', addRowAfter],
        ['column-before', '\u5de6\u4fa7\u63d2\u5165\u5217', addColumnBefore],
        ['column-after', '\u53f3\u4fa7\u63d2\u5165\u5217', addColumnAfter],
        ['delete-row', '\u5220\u9664\u884c', deleteRow],
        ['delete-column', '\u5220\u9664\u5217', deleteColumn],
        ['delete-table', '\u5220\u9664\u8868\u683c', deleteTable],
      ]
      const buttons = actions.map(([id, label, command]) => {
        const button = document.createElement('button')
        button.type = 'button'
        button.dataset.action = id
        button.textContent = label
        if (id === 'merge') button.title = '拖选矩形区域后合并，非空内容按行保留'
        if (id === 'reset-width') button.title = '拖动单元格右边缘调整列宽，点击恢复自动宽度'
        button.addEventListener('mousedown', event => event.preventDefault())
        button.addEventListener('click', () => {
          if (!view.editable || !isInTable(view.state)) return
          const rect = selectedRect(view.state)
          if (id === 'header') view.dispatch(closeHistory(normalizeTable(view.state.tr, rect, id)))
          else if (id === 'delete-table' || id === 'reset-width' || id === 'merge') command(view.state, tr => view.dispatch(closeHistory(tr)), view)
          else command(view.state, tr => view.dispatch(closeHistory(normalizeTable(tr, rect, id))), view)
          view.focus()
        })
        panel.append(button)
        return button
      })
      document.body.append(panel)
      function update() {
        const { $from } = view.state.selection
        let depth = $from.depth
        while (depth > 0 && $from.node(depth).type.spec.tableRole !== 'table') depth--
        const visible = view.editable && depth > 0 && (view.hasFocus() || panel.contains(document.activeElement))
        const dom = visible ? view.nodeDOM($from.before(depth)) : null
        if (!(dom instanceof HTMLElement)) { panel.hidden = true; return }
        panel.hidden = false
        buttons[0].setAttribute('aria-pressed', String($from.node(depth).firstChild?.firstChild?.type.name === 'table_header'))
        buttons.forEach((button, i) => { button.disabled = !actions[i][2](view.state) })
        const rect = dom.getBoundingClientRect()
        panel.style.left = `${Math.max(4, Math.min(rect.left, innerWidth - panel.offsetWidth - 4))}px`
        const top = rect.top >= panel.offsetHeight + 6 ? rect.top - panel.offsetHeight - 6 : rect.bottom + 6
        panel.style.top = `${Math.max(4, Math.min(top, innerHeight - panel.offsetHeight - 4))}px`
      }
      const blur = () => setTimeout(update, 0)
      view.dom.addEventListener('focus', update)
      view.dom.addEventListener('blur', blur)
      window.addEventListener('resize', update)
      window.addEventListener('scroll', update, true)
      update()
      return {
        update,
        destroy() {
          view.dom.removeEventListener('focus', update)
          view.dom.removeEventListener('blur', blur)
          window.removeEventListener('resize', update)
          window.removeEventListener('scroll', update, true)
          panel.remove()
        },
      }
    },
  })
}
