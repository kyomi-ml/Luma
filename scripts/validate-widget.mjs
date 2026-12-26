import { readFileSync, statSync } from 'node:fs'
import { validateWidget } from '../src/widgetSdk.mjs'

const file = process.argv[2]
if (!file || process.argv.length !== 3) {
  console.error('Usage: node scripts/validate-widget.mjs examples/widget.json')
  process.exitCode = 2
} else {
  try {
    const info = statSync(file)
    if (!info.isFile() || !/\.json$/i.test(file) || info.size > 100000)
      throw Error('Выберите файл .json до 100 000 байт.')
    const bytes = readFileSync(file)
    const json = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes)
    const widget = validateWidget(JSON.parse(json))
    console.log('OK · noctlume.widget v1 · ' + widget.id)
  } catch (error) {
    console.error(
      error instanceof SyntaxError || error.code ? 'Проверьте файл JSON и кодировку UTF-8.' : error.message,
    )
    process.exitCode = 1
  }
}
