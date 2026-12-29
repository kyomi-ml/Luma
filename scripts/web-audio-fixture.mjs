import { resolve, sep } from 'node:path'
import { byteRange } from '../cloud/input.mjs'
import { silence } from '../cloud/test-helpers.mjs'

// A synthetic origin served entirely by Playwright. No listening port or remote requests.
export const root = resolve(process.env.NOCTLUME_TEST_DIST || resolve(import.meta.dirname, '../dist'))
export const origin = 'http://127.0.0.1:48245'
const audio = silence(33 * 88200 + 44)
export async function serve(route) {
  const request = route.request()
  const url = new URL(request.url())
  if (url.origin !== origin || request.method() !== 'GET') return route.abort()
  if (url.pathname === '/fixture.wav' || url.pathname === '/files/wave') {
    // A non-seekable 200 response can silently reset currentTime to zero.
    const range = request.headers().range
    const { start, end } = byteRange(range, audio.length)
    const headers = { 'accept-ranges': 'bytes' }
    if (range) headers['content-range'] = 'bytes ' + start + '-' + end + '/' + audio.length
    return route.fulfill({
      status: range ? 206 : 200,
      contentType: 'audio/wav',
      headers,
      body: audio.subarray(start, end + 1),
    })
  }
  const file = resolve(root, url.pathname === '/' ? 'index.html' : url.pathname.slice(1))
  if (!file.startsWith(root + sep)) return route.abort()
  try {
    await route.fulfill({ path: file })
  } catch {
    await route.abort()
  }
}
