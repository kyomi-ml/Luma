// Offer a correction, never submit a user's text to an online source.
export function otherLayout(text) {
  const latin = "qwertyuiop[]asdfghjkl;'zxcvbnm,."
  const russian = 'йцукенгшщзхъфывапролджэячсмитьбю'
  if (typeof text !== 'string' || text.length > 120 || text.length < 3) return ''
  const value = text.toLowerCase()
  if (/[а-яё]/.test(value) === /[a-z]/.test(value)) return ''
  const [from, to] = /[a-z]/.test(value) ? [latin, russian] : [russian, latin]
  return Array.from(value, (ch) => to[from.indexOf(ch)] ?? ch).join('')
}
export function canIndex(files, search) {
  return (
    files.length >= 1500 &&
    search.length <= 256 &&
    search.split(/\s+/).some((word) => Array.from(word).length >= 3)
  )
}

let nextRequest = 0
export async function indexedSearch(call, input, signal) {
  signal.throwIfAborted()
  const text = input.normalize('NFKC')
  const requestId = ++nextRequest
  const cancel = () => {
    // Older hosts may not understand cancellation. Still ignore their late response.
    call('searchLocal', { cancel: requestId }).catch(() => {})
  }
  signal.addEventListener('abort', cancel, { once: true })
  try {
    const rows = await call('searchLocal', {
      text,
      layout: otherLayout(text),
      spelling: true,
      ranked: true,
      requestId,
    })
    signal.throwIfAborted()
    return rows
  } finally {
    signal.removeEventListener('abort', cancel)
  }
}
