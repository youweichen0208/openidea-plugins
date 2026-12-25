import { closeHistory } from 'prosemirror-history'
import type { Node as PMNode } from 'prosemirror-model'
import { Plugin, PluginKey, TextSelection } from 'prosemirror-state'
import { Decoration, DecorationSet, type EditorView } from 'prosemirror-view'

type Match = { from: number; to: number }
type FindState = { query: string; index: number; matches: Match[] }
const key = new PluginKey<FindState>('find')

function matchesIn(doc: PMNode, query: string): Match[] {
  if (!query) return []
  const needle = query.toLocaleLowerCase()
  const matches: Match[] = []
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true
    const content = node.textBetween(0, node.content.size, '\n', '\ufffc')
    for (let i = 0; i <= content.length - query.length;) {
      if (content.slice(i, i + query.length).toLocaleLowerCase() === needle) {
        matches.push({ from: pos + 1 + i, to: pos + 1 + i + query.length })
        i += query.length
      } else i++
    }
    return false
  })
  return matches
}

const plugin = new Plugin<FindState>({
  key,
  state: {
    init: () => ({ query: '', index: -1, matches: [] }),
    apply(tr, previous) {
      const change = tr.getMeta(key) as { query: string; index: number } | undefined
      if (!change && !tr.docChanged) return previous
      const query = change?.query ?? previous.query
      const matches = matchesIn(tr.doc, query)
      const index = matches.length ? Math.max(0, Math.min(change?.index ?? previous.index, matches.length - 1)) : -1
      return { query, index, matches }
    },
  },
  props: {
    decorations(state) {
      const found = key.getState(state)
      if (!found?.matches.length) return DecorationSet.empty
      return DecorationSet.create(state.doc, found.matches.map((match, i) =>
        Decoration.inline(match.from, match.to, { class: i === found.index ? 'find-match current' : 'find-match' })))
    },
  },
})

export function createFind(getView: () => EditorView | undefined) {
  const panel = document.createElement('div')
  panel.className = 'find-bar'
  panel.hidden = true
  panel.setAttribute('role', 'search')
  const input = document.createElement('input')
  input.type = 'search'
  input.placeholder = '查找文档'
  input.setAttribute('aria-label', '查找文档')
  const count = document.createElement('span')
  count.setAttribute('role', 'status')
  const button = (label: string, symbol: string) => {
    const el = document.createElement('button')
    el.type = 'button'
    el.setAttribute('aria-label', label)
    el.textContent = symbol
    return el
  }
  const prev = button('上一个结果', '↑')
  const next = button('下一个结果', '↓')
  const closeButton = button('关闭查找', '×')
  const toggleReplace = button('显示替换', '替换')
  toggleReplace.setAttribute('aria-expanded', 'false')
  const row = document.createElement('div')
  row.className = 'find-row'
  row.append(input, count, prev, next, toggleReplace, closeButton)
  const replaceRow = document.createElement('div')
  replaceRow.className = 'find-replace'
  replaceRow.hidden = true
  const replacement = document.createElement('input')
  replacement.placeholder = '替换为'
  replacement.setAttribute('aria-label', '替换为')
  const replaceOne = button('替换当前', '替换')
  const replaceAll = button('全部替换', '全部替换')
  replaceRow.append(replacement, replaceOne, replaceAll)
  panel.append(row, replaceRow)
  document.querySelector('main')!.append(panel)

  function refresh() {
    const view = getView()
    if (panel.hidden || !view || view.isDestroyed) return
    const found = key.getState(view.state)
    count.textContent = found?.matches.length ? `${found.index + 1}/${found.matches.length}` : '0/0'
    replaceOne.disabled = replaceAll.disabled = !view.editable || !found?.matches.length
  }
  function set(query: string, index: number, select: boolean) {
    const view = getView()
    if (!view || view.isDestroyed) return
    view.dispatch(view.state.tr.setMeta(key, { query, index }).setMeta('addToHistory', false))
    const found = key.getState(view.state)
    const match = found && found.matches[found.index]
    if (select && match) {
      view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, match.from, match.to)).setMeta('addToHistory', false).scrollIntoView())
      requestAnimationFrame(() => { if (!panel.hidden && !view.isDestroyed) view.dom.querySelector('.find-match.current')?.scrollIntoView({ block: 'center', inline: 'nearest' }) })
    }
    refresh()
  }
  function open() {
    const view = getView()
    if (!view || view.isDestroyed) return
    panel.hidden = false
    set(input.value, 0, true)
    input.focus()
    input.select()
  }
  function close() {
    panel.hidden = true
    replaceRow.hidden = true
    toggleReplace.setAttribute('aria-expanded', 'false')
    set('', 0, false)
    getView()?.focus()
  }
  function reset() {
    panel.hidden = true
    input.value = ''
    replacement.value = ''
    replaceRow.hidden = true
    toggleReplace.setAttribute('aria-expanded', 'false')
  }
  function jump(delta: number) {
    const view = getView()
    const found = view && key.getState(view.state)
    if (found?.matches.length) set(input.value, (found.index + delta + found.matches.length) % found.matches.length, true)
    input.focus()
  }
  input.addEventListener('input', () => set(input.value, 0, true))
  input.addEventListener('keydown', event => {
    if (event.key === 'Enter') {
      event.preventDefault()
      jump(event.shiftKey ? -1 : 1)
    } else if (event.key === 'Escape') {
      event.preventDefault()
      close()
    }
  })
  function replaceMatches(all: boolean) {
    const view = getView()
    if (!view || view.isDestroyed || !view.editable) return
    const found = key.getState(view.state)
    if (!found?.matches.length) return
    const matches = all ? found.matches : [found.matches[found.index]]
    let tr = closeHistory(view.state.tr)
    for (const match of [...matches].reverse()) tr = tr.insertText(replacement.value, match.from, match.to)
    view.dispatch(tr)
    const updated = key.getState(view.state)
    set(input.value, Math.min(found.index, (updated?.matches.length ?? 0) - 1), true)
    replacement.focus()
  }
  toggleReplace.onclick = () => {
    replaceRow.hidden = !replaceRow.hidden
    toggleReplace.setAttribute('aria-expanded', String(!replaceRow.hidden))
    if (replaceRow.hidden) input.focus()
    else replacement.focus()
  }
  replaceOne.onclick = () => replaceMatches(false)
  replaceAll.onclick = () => replaceMatches(true)
  replacement.addEventListener('keydown', event => {
    if (event.key === 'Escape') { event.preventDefault(); close() }
    else if (event.key === 'Enter') { event.preventDefault(); replaceMatches(false) }
  })
  prev.onclick = () => jump(-1)
  next.onclick = () => jump(1)
  closeButton.onclick = close
  window.addEventListener('keydown', event => {
    if ((event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && event.key.toLowerCase() === 'f') {
      const view = getView()
      if (!view || view.isDestroyed) return
      event.preventDefault()
      event.stopPropagation()
      open()
    }
  }, true)
  return { plugin, refresh, reset }
}

