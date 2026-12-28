// Classify at the transport boundary. Never put the underlying error (which
// can include a signed stream URL or a file name) in a status or clipboard.
export function playbackFailure(error, track, media) {
  const message = String(error?.message ?? error ?? '')
  if (error?.name === 'TimeoutError') return 'timeout'
  if (/device|аудиоустройств|аудиовыход|audio context|wasapi/i.test(message)) return 'deviceError'
  if (/\b40[13]\b|unauthori[sz]ed|авторизац|войдите|вход в яндекс/i.test(message)) return 'login'
  if (/\b40[4]\b|not found|ENOENT|нет файла|файл не найден/i.test(message))
    return track?.file ? 'missing' : 'unavailable'
  if (track?.file && !String(track.file).startsWith('cloud-')) return 'missing'
  if (
    media?.code === 2 ||
    /\b(?:408|429|50\d)\b|network|fetch|offline|time.?out|timed out|ECONN|ENOTFOUND|обрыв|интернет|соединени|тайм.?аут|сеть|сети|подключени/i.test(
      message,
    )
  )
    return 'offline'
  return 'unavailable'
}

export const retryDelays = [1000, 2000, 4000]

export function failureAction(kind, attempts, failures, skip) {
  if (kind === 'offline' || kind === 'timeout') return attempts < retryDelays.length ? 'retry' : 'stop'
  if (!skip || !['missing', 'unavailable'].includes(kind)) return 'stop'
  return failures + 1 >= 3 ? 'limit' : 'skip'
}

// Host calls cannot always be retracted. Reject on cancellation now, and
// also invalidate late Web Audio work after a timeout in ctx.resume().
export async function bounded(signal, work, ms = 15000) {
  signal.throwIfAborted()
  const attempt = new AbortController()
  const abort = () => attempt.abort(signal.reason)
  const timeout = setTimeout(() => attempt.abort(new DOMException('Timeout', 'TimeoutError')), ms)
  signal.addEventListener('abort', abort, { once: true })
  try {
    const stopped = new Promise((_, reject) => {
      attempt.signal.addEventListener('abort', () => reject(attempt.signal.reason), { once: true })
    })
    return await Promise.race([stopped, work(attempt.signal)])
  } finally {
    signal.removeEventListener('abort', abort)
    clearTimeout(timeout)
  }
}

export function retryWait(signal, delay) {
  return new Promise((resolve, reject) => {
    signal.throwIfAborted()
    const abort = () => {
      clearTimeout(timer)
      reject(signal.reason)
    }
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', abort)
      resolve()
    }, delay)
    signal.addEventListener('abort', abort, { once: true })
  })
}

function publicField(value) {
  if (typeof value !== 'string' || value.length > 512) return ''
  const clean = value
    .normalize('NFKC')
    .replace(/[\p{C}\s]+/gu, ' ')
    .trim()
  if (
    /[\\/@=%?#]|(?:^|\s)[a-z]:|https?:|file:|www\.|\b(?:token|secret|bearer|password|cookie)\b/i.test(clean)
  )
    return ''
  return [...clean].slice(0, 176).join('')
}

export function shareMoment(track, seconds, fallback) {
  const title = publicField(track?.title)
  const artist = publicField(track?.artist)
  const name =
    [artist && artist !== 'Локальный файл' && artist !== 'Неизвестный исполнитель' ? artist : '', title]
      .filter(Boolean)
      .join(' — ') || fallback
  const time = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0))
  const clock = Math.floor(time / 60) + ':' + String(time % 60).padStart(2, '0')
  const link =
    !track?.file && /^(?:\d{1,18}|[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12})$/i.test(track?.id)
      ? 'https://music.yandex.ru/track/' + track.id
      : ''
  return { text: [name, clock, link].filter(Boolean).join(' · '), link }
}
