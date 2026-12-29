export const names = {
  resume: 'Продолжить',
  wave: 'Моя волна',
  sense: 'Sense',
  replay: 'Replay',
  recent: 'Недавно слушали',
  repeat: 'На повторе',
  lists: 'Мои плейлисты',
  albums: 'Альбомы из чарта',
  chart: 'Чарт Яндекс Музыки',
  files: 'На устройстве',
  releases: 'Новые релизы',
}
export const pages = {
  home: 'Главная',
  library: 'Медиатека',
  likes: 'Мне нравится',
  files: 'Мои файлы',
  history: 'История',
  browse: 'Поиск',
}
export const defaultLayout = { order: Object.keys(names), hidden: [], start: 'home' }
const block = (id) => typeof id === 'string' && Object.hasOwn(names, id)
const page = (id) => typeof id === 'string' && Object.hasOwn(pages, id)
const blocks = (input) => (Array.isArray(input) ? [...new Set(input.filter(block))] : [])

// Stored layouts can predate new blocks. Never include a profile or arbitrary fields in an export.
export function layoutOf(raw) {
  return {
    order: [...new Set([...blocks(raw?.order), ...defaultLayout.order])],
    hidden: blocks(raw?.hidden),
    start: raw?.start === 'lists' ? 'library' : page(raw?.start) ? raw.start : 'home',
  }
}

export function exportLayout(value) {
  return { type: 'noctlume.home', version: 1, ...layoutOf(value) }
}

export function importLayout(value) {
  if (value?.type !== 'noctlume.home') throw Error('Выберите JSON с раскладкой главной Luma.')
  if (value.version !== 1) throw Error('Эта версия файла раскладки пока не поддерживается.')
  const list = (items) =>
    Array.isArray(items) &&
    items.length <= defaultLayout.order.length &&
    items.every(block) &&
    new Set(items).size === items.length
  if (
    Object.keys(value).length !== 5 ||
    (!page(value.start) && value.start !== 'lists') ||
    !list(value.order) ||
    value.order.length !== defaultLayout.order.length ||
    !list(value.hidden)
  )
    throw Error('Некорректная раскладка. Проверьте разделы и порядок блоков.')
  return layoutOf(value)
}
