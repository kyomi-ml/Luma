import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtemp, realpath, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { test } from 'node:test'
import sample from '../examples/widget.json' with { type: 'json' }

const cli = resolve(import.meta.dirname, 'validate-widget.mjs')
const example = resolve(import.meta.dirname, '../examples/widget.json')
function run(args, expected = 0, cwd = tmpdir()) {
  const result = spawnSync(process.execPath, [cli, ...args], {
    cwd, encoding: 'utf8', windowsHide: true, timeout: 15000,
  })
  assert.equal(result.status, expected, result.stderr)
  assert(!result.stdout.includes(cwd))
  assert.doesNotMatch(result.stdout + result.stderr, /PRIVATE-CONTENT|private-name/)
  if (!args.includes('--json')) return result.stdout + result.stderr
  assert.equal(result.stderr, '')
  return JSON.parse(result.stdout)
}

async function folder(t) {
  const parent = await realpath(tmpdir())
  const dir = await mkdtemp(join(parent, 'noctlume-widget-'))
  t.after(async () => {
    const actual = await realpath(dir)
    assert.equal(dirname(actual), parent)
    assert(basename(actual).startsWith('noctlume-widget-'))
    await rm(actual, { recursive: true, force: true })
  })
  return async (name, data) => {
    const file = join(dir, name)
    await writeFile(file, data)
    return file
  }
}

test('Встроенные примеры добавляются вместе. Прежняя команда и английские подписи поддерживаются', () => {
  assert.match(run([example]), /OK · noctlume.widget v1 · evening-mix/)
  const catalog = run(['--json', '--profile', '--examples'])
  assert(catalog.ok && catalog.profile)
  assert.deepEqual(catalog.results.map((entry) => entry.id), ['evening-mix', 'recent-to-queue', 'organize-albums'])
  assert.deepEqual(catalog.results.map((entry) => entry.actions), [
    ['lists', 'files'], ['history', 'queue'], ['files', 'library'],
  ])
  assert.match(run(['--en', example]), /Playlists.*My files/)
  assert.match(run(['--en', '--help']), /--profile/)
  assert.equal(run(['--json', '--unknown'], 2).code, 'usage')
  assert.equal(run(['--json', '--examples', example], 2).code, 'usage')
})

test('Один профиль соблюдает лимит и уникальность. Отдельные файлы проверяются независимо', async (t) => {
  const write = await folder(t)
  const files = [example, example]
  for (let i = 0; i < 4; i++)
    files.push(await write(i + '.json', JSON.stringify({ ...sample, id: 'card-' + i })))
  assert(run(['--json', ...files]).ok)
  const result = run(['--profile', '--en', '--json', ...files], 1)
  assert.equal(result.ok, false)
  assert.deepEqual(result.results.map((entry) => entry.code ?? 'ok'), ['ok', 'duplicate', 'ok', 'ok', 'ok', 'capacity'])
  assert.equal(result.results[1].index, 2)
  assert.doesNotMatch(JSON.stringify(result), /[а-яё]/i)
})

test('Валидация API 1, UTF-8 и максимального размера использует реальные файлы и скрывает содержимое', async (t) => {
  const write = await folder(t)
  const valid = JSON.stringify({ ...sample, title: 'PRIVATE-CONTENT' })
  const atLimit = valid + ' '.repeat(100000 - Buffer.byteLength(valid))
  const files = [
    await write('valid.JSON', atLimit),
    await write('too-large.json', atLimit + ' '),
    await write('utf.json', Buffer.from([255, 254, 127])),
    await write('bom.json', '\uFEFF' + valid),
    await write('private-name.json', '{"x": "PRIVATE-CONTENT", }'),
    await write('wrong.txt', valid),
    await write('extra.json', JSON.stringify({ ...sample, url: 'https://example.invalid' })),
    await write('title.json', JSON.stringify({ ...sample, title: '\u202eInvalid' })),
    await write('text.json', JSON.stringify({ ...sample, text: 'a'.repeat(161) })),
    await write('id.json', JSON.stringify({ ...sample, id: 'Wrong' })),
    await write('action.json', JSON.stringify({ ...sample, actions: ['history', 'history'] })),
    await write('blocked.json', JSON.stringify({ ...sample, actions: ['settings'] })),
    await write('empty.json', JSON.stringify({ ...sample, actions: [] })),
    'does-not-exist.json',
  ]
  const result = run(['--json', ...files], 1)
  assert.deepEqual(result.results.map((row) => row.code ?? 'ok'), [
    'ok', 'size', 'encoding', 'encoding', 'json', 'extension',
    'schema', 'title', 'text', 'id', 'actions', 'actions', 'ok', 'file',
  ])
  assert.equal(result.results[0].bytes, 100000)
  assert.equal(result.results[0].titleLength, 15)
  assert.deepEqual(result.results[12].actions, [])
  assert.match(run([files[9]], 1), /идентификатор/)
})
