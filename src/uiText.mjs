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
export function tr(value) {
  if (language === 'ru' || typeof value !== 'string') return value
  const key = value.trim()
  if (!Object.hasOwn(english,key)) return value
  const start = value.indexOf(key)
  return value.slice(0,start)+english[key]+value.slice(start+key.length)
}
