// Read untrusted cards as bounded JSON. No imports from card paths, profile
// access, installation, network requests or logging of arbitrary file contents.
import { closeSync, constants, fstatSync, openSync, readSync } from 'node:fs'
import { extname, resolve } from 'node:path'
import { addWidget, validateWidget, widgetActions, WidgetError } from '../src/widgetSdk.mjs'
import { selectLanguage, tr } from '../src/uiText.mjs'

const maxBytes = 100000
const args = process.argv.slice(2)
const end = args.indexOf('--')
const options = end === -1 ? args : args.slice(0, end)
const en = options.includes('--en')
const json = options.includes('--json')
const profile = options.includes('--profile')
const examples = options.includes('--examples')
selectLanguage(en ? 'en' : 'ru')
const command = 'node scripts/validate-widget.mjs [--en] [--json] [--profile] [--examples | FILE.json ...]'
const help = command + '\n' + (en
  ? 'Check 1–64 local cards independently. --profile simulates adding them to one empty profile.'
  : 'Проверка 1–64 отдельных карточек. С --profile карточки добавляются в один пустой тестовый профиль.')
const messages = en ? {
  file: 'Choose a readable local file.',
  extension: 'Use a .json file.',
  size: 'The file exceeds 100,000 bytes.',
  encoding: 'Save as UTF-8 without a byte order mark.',
  json: 'Check the JSON syntax.',
} : {
  file: 'Выберите доступный локальный файл.',
  extension: 'Выберите файл .json.',
  size: 'Размер файла превышает 100 000 байт.',
  encoding: 'Сохраните файл в UTF-8 без BOM.',
  json: 'Проверьте синтаксис JSON.',
}

function readCard(file) {
  if (extname(file).toLowerCase() !== '.json') throw new WidgetError('extension', messages.extension)
  const fd = openSync(file, constants.O_RDONLY | (constants.O_NONBLOCK || 0))
  try {
    const info = fstatSync(fd)
    if (!info.isFile()) throw new WidgetError('file', messages.file)
    if (info.size > maxBytes) throw new WidgetError('size', messages.size)
    // Keep the bound even if another program is writing to the file.
    const buffer = Buffer.alloc(maxBytes + 1)
    let size = 0
    while (size <= maxBytes) {
      const n = readSync(fd, buffer, size, buffer.length - size, null)
      if (!n) break
      size += n
    }
    if (size > maxBytes) throw new WidgetError('size', messages.size)
    let text
    try {
      text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(buffer.subarray(0, size))
    } catch {
      throw new WidgetError('encoding', messages.encoding)
    }
    if (text.startsWith('\uFEFF')) throw new WidgetError('encoding', messages.encoding)
    try {
      return { input: JSON.parse(text), bytes: size }
    } catch {
      throw new WidgetError('json', messages.json)
    }
  } finally {
    closeSync(fd)
  }
}

function inspect(files) {
  let records = []
  return files.map((file, offset) => {
    const index = offset + 1
    try {
      const { input, bytes } = readCard(file)
      if (profile) records = addWidget(records, input)
      const card = profile ? records.at(-1).widget : validateWidget(input)
      return {
        index, ok: true, id: card.id, version: card.version, bytes,
        titleLength: Array.from(card.title).length,
        textLength: Array.from(card.text).length,
        actions: card.actions,
      }
    } catch (error) {
      if (error instanceof WidgetError) return { index, ok: false, code: error.code, message: tr(error.message) }
      return { index, ok: false, code: 'file', message: messages.file }
    }
  })
}

const files = options.filter((arg) => !arg.startsWith('-'))
if (end !== -1) files.push(...args.slice(end + 1))
const unknown = options.some((arg) => arg.startsWith('-') &&
  !['--en', '--json', '--profile', '--examples', '--help'].includes(arg))
if (options.includes('--help') && !unknown) {
  console.log(json ? JSON.stringify({ help }) : help)
} else if (unknown || files.length > 64 || (examples ? files.length : !files.length)) {
  if (json) console.log(JSON.stringify({ ok: false, code: 'usage', message: help }))
  else console.error(help)
  process.exitCode = 2
} else {
  if (examples)
    for (const name of ['widget', 'recent-to-queue', 'organize-albums'])
      files.push(resolve(import.meta.dirname, '../examples/' + name + '.json'))
  const results = inspect(files)
  const ok = results.every((row) => row.ok)
  if (json) console.log(JSON.stringify({ ok, profile, results }))
  else for (const row of results) {
    const prefix = results.length > 1 ? '#' + row.index + ' · ' : ''
    if (!row.ok) console.error(prefix + row.code + ' · ' + row.message)
    else {
      console.log(prefix + 'OK · noctlume.widget v' + row.version + ' · ' + row.id)
      const actions = row.actions.map((key) => tr(widgetActions[key]))
      console.log('  ' + row.bytes + ' B · ' + (actions.join(', ') || (en ? 'No buttons' : 'Без кнопок')))
    }
  }
  if (!ok) process.exitCode = 1
}
