import assert from 'node:assert/strict'
import english from '../src/en.json' with { type: 'json' }
import { selectLanguage, timeInputValue, tr, trStatus, uiLocale } from '../src/uiText.mjs'
import { deadlineAt } from '../src/mix.mjs'
import { initialSense, parseSense, planSense, scenes } from '../src/sense.mjs'
import { widgetActions } from '../src/widgetSdk.mjs'
import { labels } from '../src/reindexTags.mjs'
import { categories, fields } from '../src/fileRules.mjs'

const query = 'В дорогу на 27 минут без повторов за неделю'
const original = parseSense({ ...initialSense, query })
const now = +new Date(2027, 11, 31, 23, 35)
assert.equal(timeInputValue(now), '23:35')
assert.equal(uiLocale(), 'ru-RU')
assert.equal(trStatus('Загрузка · 3 из 10'), 'Загрузка · 3 из 10')
selectLanguage('en')
assert.equal(uiLocale(), 'en-US')
assert.equal(timeInputValue(now), '23:35')
const end = now + 30 * 60000
assert.equal(timeInputValue(end), '00:05')
assert.equal(deadlineAt(timeInputValue(end), now), end)
assert.deepEqual(parseSense({ ...initialSense, query: tr(query) }), original)
const files = ['Главная', 'Звук'].map((title, i) => ({
  id: 'local-locale-' + i, file: 'sample-' + i, title, artist: 'Настройки', album: 'Плейлисты', seconds: 2,
}))
const plan = await planSense({
  input: { ...initialSense, query: tr(query) }, now, files, journal: [{ ...files[0], at: now }],
})
assert.deepEqual(plan.rows, [files[1]])
assert.equal(plan.rejected.recent, 1)
assert.equal(tr(plan.points[0].reason), 'From your files · fits the duration')
assert.equal(tr('  Главная '), '  Home ')
assert.equal(tr('constructor'), 'constructor')
assert.equal(tr('unknown text'), 'unknown text')
assert.equal(trStatus('Загрузка · 3 из 10'), 'Uploading · 3 of 10')
assert.equal(trStatus('Анализ · 7 / 15'), 'Analyzing · 7 of 15')
assert.equal(trStatus('Упорядочено по тональности · 6 · пропущено 1'), 'Sorted by key · 6 · skipped 1')
assert.equal(trStatus('Яндекс Музыка · 429'), 'Yandex Music · 429')
assert.equal(trStatus('Сочетание Alt+Ж занято'), 'Shortcut already in use · Alt+Ж')
assert.equal(trStatus('Трек · Главная 22'), 'Трек · Главная 22')
for (const label of [
  ...Object.values(widgetActions), ...Object.values(labels), ...Object.values(categories), ...Object.values(fields),
  ...Object.values(scenes).flatMap(({ title, hint }) => [title, hint]),
  'Сохранить PNG', 'Язык интерфейса', 'Доступ к плейлисту', 'Открыть Sense', 'Мини-плеер',
]) {
  assert.ok(Object.hasOwn(english, label), label)
  assert.doesNotMatch(tr(label), /[а-яё]/i)
}
for (const query of ['361 min', 'by 14:15 PM', 'No repeats for 366 days', 'Jazz without jazz', 'Workout at 301 BPM']) {
  assert.throws(() => parseSense({ ...initialSense, query }), (e) => {
    assert.doesNotMatch(tr(e.message), /[а-яё]/i)
    return true
  })
}

// Keep the mock host in this standalone process. A request to any real URL is a test failure.
globalThis.window = {
  __TAURI__: {
    core: {
      async invoke(method, { name }) {
        assert.equal(method, 'music')
        if (name === 'init') return 'https://player.invalid/'
        if (name === 'search') throw new Error('Яндекс Музыка · 429')
        return Promise.reject('Код больше не действует. Запросите новый код.')
      },
    },
    event: { listen() {} },
  },
}
globalThis.document = { addEventListener() {} }
let status = 409
globalThis.fetch = async (url, opts) => {
  assert.equal(url, 'https://player.invalid/split')
  assert.equal(opts.method, 'POST')
  return new Response(null, { status })
}
await import('../src/host.js')
const split = () => window.music.call('infer', 'split', new Float32Array(2))
for (const [code, expected] of [
  [409, /Wait for the current task/],
  [422, /Check it in Settings/],
  [503, /Processing stopped/],
  [504, /Vocal separation timed out/],
  [502, /Could not process this track/],
]) {
  status = code
  await assert.rejects(split, expected)
}
await assert.rejects(window.music.call('login'), /Request a new code/)
await assert.rejects(window.music.call('search'), /Yandex Music · 429/)
selectLanguage('ru')
status = 409
await assert.rejects(split, /Дождитесь окончания другой обработки/)
await assert.rejects(window.music.call('login'), /Запросите новый код/)
await assert.rejects(window.music.call('search'), /Яндекс Музыка · 429/)
assert.equal(tr(query), query)
console.log('PASS RU and EN labels, Sense examples, operation status and mocked sign-in and model errors')
