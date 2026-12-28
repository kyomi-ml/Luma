import { collectTop, makeEntry, searchTerms } from './quickSearch.mjs'

const rows = []
let query
let handle = 0

function schedule() {
  if (!handle) handle = setTimeout(scan, 0)
}
function scan() {
  handle = 0
  if (!query) return
  const { ticket, terms, hits, at } = query
  const end = Math.min(rows.length, at + 4096)
  collectTop(rows, terms, 12, at, end, hits)
  query.at = end
  if (end === rows.length || at === 0 || performance.now() - query.last > 65) {
    query.last = performance.now()
    self.postMessage({ ticket, hits })
  }
  if (end < rows.length) schedule()
}
self.onmessage = ({ data }) => {
  if (data.rows) {
    for (const fields of data.rows) rows.push(makeEntry(...fields))
    self.postMessage({ next: rows.length })
  } else {
    query = data.text
      ? { ticket: data.ticket, terms: searchTerms(data.text), hits: [], at: 0, last: 0 }
      : null
  }
  if (query) schedule()
}
