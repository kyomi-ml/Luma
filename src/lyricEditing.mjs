import { clockValue, editableLine, lrcTime } from './lyricTiming.mjs'

const wordMark = /<(\d{1,5}:[0-5]?\d(?:[.,]\d{1,6})?)>/g
const wordUnit = (token) => token.replace(wordMark, '')

export function stampTarget(text, cursor, mode) {
  const lines = text.split('\n')
  for (let i = cursor.line; i < lines.length; i++) {
    const row = editableLine(lines[i])
    if (!row) continue
    const word = i === cursor.line ? cursor.word : 0
    const tokens = row.text.split(/(\s+)/)
    const words = []
    tokens.forEach((value, index) => {
      if (value.trim() && wordUnit(value)) words.push(index)
    })
    if (!words.length || (mode === 'word' && word >= words.length)) continue
    return {
      line: i,
      word,
      row,
      tokens,
      words,
      label: wordUnit(mode === 'word' ? tokens[words[word]] : row.text),
    }
  }
  return null
}

// The editable form retains repeated line timestamps, metadata and blank lines.
// LRC offset affects the source clock, not the playback position a user taps.
export function stampLyric(text, target, mode, elapsed, offset = 0) {
  if (!target || !Number.isFinite(elapsed)) return null
  const lines = text.split('\n')
  const { line, word, row, tokens, words } = target
  const at = Math.max(0, elapsed + offset / 1000)
  const times = row.times.slice()
  const nextTokens = tokens.slice()
  let content = row.text
  let cursor = { line: line + 1, word: 0 }
  if (mode === 'word') {
    const index = words[word]
    const before = nextTokens[index]
    const marker = '<' + lrcTime(at) + '>'
    nextTokens[index] = marker + before.replace(/^<\d{1,5}:[0-5]?\d(?:[.,]\d{1,6})?>/, '')
    if (!word || !times.length) times[0] = at
    if (word + 1 < words.length) cursor = { line, word: word + 1 }
    content = nextTokens.join('')
  } else {
    if (times.length) {
      const delta = at - times[0]
      content = row.text.replace(wordMark, (original, time) => {
        const value = clockValue(time)
        return value == null ? original : '<' + lrcTime(value + delta) + '>'
      })
    }
    times[0] = at
  }
  lines[line] = times.map((time) => '[' + lrcTime(time) + ']').join('') + content
  return { text: lines.join('\n'), cursor }
}

export function startHistory(text) {
  return { past: [], now: { text, cursor: { line: 0, word: 0 } }, future: [] }
}

function append(stack, state) {
  // A long paste followed by many taps must not keep dozens of MiB alive.
  let length = state.text.length
  let start = stack.length
  while (start && stack.length - start < 49 && length + stack[start - 1].text.length <= 2_000_000) {
    length += stack[--start].text.length
  }
  return [...stack.slice(start), state]
}

export function lyricHistory(history, action) {
  const { past, now, future } = history
  switch (action.type) {
    case 'undo':
      return !past.length ? history : { past: past.slice(0, -1), now: past.at(-1), future: append(future, now) }
    case 'redo':
      return !future.length
        ? history
        : { past: append(past, now), now: future.at(-1), future: future.slice(0, -1) }
    case 'cursor':
      return { ...history, now: { ...now, cursor: action.cursor } }
    case 'change': {
      const updated = { ...now, ...action.next }
      return { past: now.text === updated.text ? past : append(past, now), now: updated, future: [] }
    }
    default:
      return history
  }
}
