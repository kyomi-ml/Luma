// API 1 is data only. The host owns rendering, navigation and persistence.
export const widgetActions = Object.freeze({
  files: 'Мои файлы',
  library: 'Медиатека',
  lists: 'Плейлисты',
  history: 'История',
  queue: 'Очередь',
})
export const widgetLimit = 4
const fields = ['type', 'version', 'id', 'title', 'text', 'actions']
function exact(value, keys) {
  return (
    value !== null &&
    typeof value === 'object' &&
    !Array.isArray(value) &&
    Object.keys(value).length === keys.length &&
    keys.every((key) => Object.hasOwn(value, key))
  )
}

function plain(value, limit) {
  if (typeof value !== 'string' || value.length > limit * 2) return false
  const text = value.normalize('NFKC')
  return (
    text === value &&
    text === text.trim() &&
    Array.from(text).length <= limit &&
    /[\p{L}\p{N}]/u.test(text) &&
    /^[\p{L}\p{M}\p{N} ,.!?«»()'—–-]+$/u.test(text) &&
    !/\.(?! |$)|\p{Default_Ignorable_Code_Point}/u.test(text)
  )
}

export function validateWidget(input) {
  if (!exact(input, fields) || input.type !== 'noctlume.widget' || input.version !== 1)
    throw Error('Выберите виджет noctlume версии 1 без дополнительных полей.')
  const { id, title, text, actions } = input
  if (typeof id !== 'string' || !/^[a-z][a-z0-9-]{2,39}$/.test(id))
    throw Error(
      'Проверьте идентификатор виджета. Допустимы 3–40 латинских букв в нижнем регистре, цифр и дефисов.',
    )
  if (!plain(title, 48) || !plain(text, 160))
    throw Error('Нужны заголовок до 48 знаков и текст до 160 знаков без разметки, ссылок и спецсимволов.')
  if (
    !Array.isArray(actions) ||
    actions.length > 2 ||
    new Set(actions).size !== actions.length ||
    Array.from(actions).some((key) => typeof key !== 'string' || !Object.hasOwn(widgetActions, key))
  )
    throw Error('Виджет может открыть только разрешённые разделы. Допускаются две разные кнопки или меньше.')
  return { type: 'noctlume.widget', version: 1, id, title, text, actions: [...actions] }
}

export function defineWidget(options) {
  return validateWidget({ type: 'noctlume.widget', version: 1, actions: [], ...options })
}

// Revalidate persisted profiles, including restored backups, before rendering.
export function readWidgets(records) {
  const valid = []
  if (!Array.isArray(records)) return valid
  for (const row of records.slice(0, widgetLimit)) {
    if (!exact(row, ['widget', 'enabled']) || typeof row.enabled !== 'boolean') continue
    try {
      const widget = validateWidget(row.widget)
      if (!valid.some((entry) => entry.widget.id === widget.id)) valid.push({ widget, enabled: row.enabled })
    } catch {
      // One corrupt entry must not hide valid neighbours.
    }
  }
  return valid
}

export function addWidget(records, input) {
  const widget = validateWidget(input)
  const current = readWidgets(records)
  if (current.some((row) => row.widget.id === widget.id))
    throw Error('Такой виджет уже есть. Для замены сначала удалите его.')
  if (current.length >= widgetLimit)
    throw Error('Уже установлено четыре виджета. Освободите место для нового.')
  return [...current, { widget, enabled: true }]
}

export function toggleWidget(records, id, enabled) {
  if (typeof enabled !== 'boolean') throw Error('Укажите состояние виджета.')
  return readWidgets(records).map((row) => (row.widget.id === id ? { ...row, enabled } : row))
}

export function removeWidget(records, id) {
  return readWidgets(records).filter((row) => row.widget.id !== id)
}
