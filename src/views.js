import { useLayoutEffect, useRef } from 'react'

const rowsIn = (node) => [...node.querySelectorAll('[data-track]')]
function locate(rows, key, index) {
  if (rows[index]?.dataset.track === key) return rows[index]
  return rows.find((row) => row.dataset.track === key) || rows[Math.min(index, rows.length - 1)]
}

// One snapshot per visit. Dropping a history entry also drops its view state.
export function useListView(
  main,
  route,
  filter,
  setFilter,
  pageSize,
  setPageSize,
  tab,
  setTab,
  busy,
  content,
  error,
) {
  const views = useRef(new WeakMap())
  const restoring = useRef(null)
  const focused = useRef(null)
  const trackWindow = useRef(null)
  function remember() {
    const node = main.current
    if (!node) return
    const rows = rowsIn(node)
    const { top, bottom } = node.getBoundingClientRect()
    const index = rows.findIndex((row) => {
      const rect = row.getBoundingClientRect()
      return rect.bottom > top && rect.top < bottom
    })
    const row = rows[index]
    const anchor = row && {
      index: Number(row.dataset.slot ?? index),
      key: row.dataset.track,
      offset: row.getBoundingClientRect().top - top,
    }
    views.current.set(route, { filter, pageSize, tab, top: node.scrollTop, anchor, focus: focused.current })
  }
  function focusIn(e) {
    const target = e.target
    const row = target.closest('[data-track]')
    focused.current = row
      ? {
          key: row.dataset.track,
          index: Number(row.dataset.slot ?? rowsIn(main.current).indexOf(row)),
          button: [...row.querySelectorAll('button')].indexOf(target),
        }
      : target.matches('input.filter')
        ? { filter: true }
        : null
  }
  useLayoutEffect(() => {
    const view = views.current.get(route)
    setPageSize(view?.pageSize ?? 100)
    setFilter(view?.filter ?? '')
    if (route.kind === 'search') setTab(view?.tab ?? route.searchTab ?? 'Треки')
    main.current?.scrollTo(0, 0)
    restoring.current = view
    focused.current = null
  }, [route])
  useLayoutEffect(() => {
    const view = restoring.current
    if (!view || !main.current || busy) return
    const handle = requestAnimationFrame(() => {
      const node = main.current
      if (!node || restoring.current !== view) return
      const { anchor, focus } = view
      if (trackWindow.current) {
        trackWindow.current.restore(view)
        if (focus?.filter) node.querySelector('input.filter')?.focus({ preventScroll: true })
        restoring.current = null
        return
      }
      const rows = rowsIn(node)
      const row = anchor && locate(rows, anchor.key, anchor.index)
      if (row)
        node.scrollTop += row.getBoundingClientRect().top - node.getBoundingClientRect().top - anchor.offset
      else node.scrollTop = view.top
      if (focus?.filter) node.querySelector('input.filter')?.focus({ preventScroll: true })
      else if (focus)
        locate(rows, focus.key, focus.index)
          ?.querySelectorAll('button')
          [focus.button]?.focus({ preventScroll: true })
      if (row || node.scrollTop >= view.top - 1 || content || error) restoring.current = null
    })
    return () => cancelAnimationFrame(handle)
  }, [route, filter, pageSize, busy, content, error])
  return { remember, focusIn, trackWindow }
}
