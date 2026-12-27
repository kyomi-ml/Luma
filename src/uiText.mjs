import english from './en.json' with { type: 'json' }

// Only call for labels owned by the application. File names, titles, profile names,
// user notes and the stable keys used by settings and services stay untouched.
let language = 'ru'
export function selectLanguage(value) {
  language = value === 'en' ? 'en' : 'ru'
}
export function uiLocale() {
  return language === 'en' ? 'en-US' : 'ru-RU'
}
// HTML time inputs and the mix scheduler both expect local HH:mm, even in a 12-hour locale.
export function timeInputValue(at) {
  const date = new Date(at)
  return String(date.getHours()).padStart(2, '0') + ':' + String(date.getMinutes()).padStart(2, '0')
}
export function tr(value) {
  if (language === 'ru' || typeof value !== 'string') return value
  const key = value.trim()
  if (!Object.hasOwn(english, key)) return value
  const start = value.indexOf(key)
  return value.slice(0, start) + english[key] + value.slice(start + key.length)
}

// Only application-generated messages belong here. Keep embedded data and unknown text intact.
export function trStatus(value) {
  if (language === 'ru' || typeof value !== 'string') return value
  const exact = tr(value)
  if (exact !== value) return exact
  const pair = /^(Загрузка ·|Анализ ·) (\d+) (?:из|\/) (\d+)$/.exec(value)
  if (pair) return tr(pair[1]) + ' ' + pair[2] + ' of ' + pair[3]
  const order = /^Упорядочено по тональности · (\d+)(?: · пропущено (\d+))?$/.exec(value)
  if (order) return 'Sorted by key · ' + order[1] + (order[2] ? ' · skipped ' + order[2] : '')
  const shortcut = /^Сочетание (.{1,80}) занято$/.exec(value)
  if (shortcut) return 'Shortcut already in use · ' + shortcut[1]
  return value
    .replace(/^Яндекс Музыка · (\d{3})$/, 'Yandex Music · $1')
    .replace(/^Не удалось открыть окно текста\. /, 'Could not open the lyrics window. ')
}
