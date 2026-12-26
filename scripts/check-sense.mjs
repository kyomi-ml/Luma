import assert from 'node:assert/strict'
import { marker } from '../src/analysis.mjs'
import { secondsLeft } from '../src/mix.mjs'
import { initialSense, parseSense, planSense, saveScenario, sensePresets } from '../src/sense.mjs'

const now = +new Date(2027, 11, 31, 23, 45)
const parse = (query, settings = {}) => parseSense({ ...initialSense, query }, settings, now)
const road = parse('В дорогу на 27 минут, без повторов за неделю')
assert.equal(road.scene, 'road')
assert.equal(road.minutes, 27)
assert.equal(road.days, 7)
assert.deepEqual(road.terms, [])
assert.equal(parse('На полтора часа для работы').minutes, 90)
assert.equal(parse('До 00:15').minutes, 30)
assert.equal(parse('До 00:15').end, +new Date(2028, 0, 1, 0, 15))
assert.throws(() => parse('На 20 минут к 00:20'), /или время/)
assert.throws(() => parse('До 24:10'), /время окончания/)
assert.throws(() => parse('Тренировка от 155 до 110 BPM'), /диапазон/)
assert.throws(() => parse('На 0 минут'), /от 1 минуты/)
assert.deepEqual(parse('Спокойный джаз для работы на полчаса').include, ['джаз'])
assert.deepEqual(parse('Для тренировки без рэпа').exclude, ['рэп'])
assert.deepEqual(parse('Из любимых «Ёлка»').terms, ['елка'])
assert.deepEqual(parse('Вечер без вокала').include, ['инструментал'])
assert.equal(parse('Только любимые на 1 ч 15 мин').liked, true)
assert.equal(parse('Только любимые на 1 ч 15 мин').minutes, 75)
assert.equal(parse('Без повторов', { noRepeat: 30 }).days, 30)
console.log('PASS Russian scenarios, durations, midnight, quotes, genres and invalid requests')

const file = (id, fields = {}) => Object.freeze({
  id: 'local-' + id, file: String(id), title: 'Track ' + id, artist: 'Band ' + id, seconds: 180, ...fields,
})
const calm = file(1, { genre: 'Jazz', bpm: 88 })
const quick = file(2, { genre: 'RAP', bpm: 145 })
const low = file(3, { genre: 'Джаз', bpm: 84 })
const unknown = file(4)
const analysed = file(5)
const files = [
  calm, quick, low, unknown, analysed, file(6, { file: 'cloud-a' }), file(7, { unavailable: true }),
  file(8, { seconds: 0 }), { id: 'catalog' }, { ...calm, id: 'duplicate' },
]
const opts = { files, now, random: () => 0.1, analyses: { [marker(analysed)]: { bpm: 120 } } }
const plan = (query, extra = {}) => planSense({ input: { ...initialSense, query }, ...opts, ...extra })
const train = await plan('На тренировку на 45 минут, 110–150 BPM')
assert.deepEqual(new Set(train.rows), new Set([quick, analysed]))
assert(train.points.some((p) => p.reason.includes('оценка по аудио')))
assert(train.points.some((p) => p.reason.includes('тег')))
assert.deepEqual((await plan('На полчаса для работы без рэпа')).rows.includes(quick), false)
const jazz = await plan('Джаз на 15 минут')
assert.deepEqual(jazz.rows, [calm, low])
assert.deepEqual((await plan('Джаз до 85 BPM')).rows, [low])
assert.equal((await plan('МетаданныеКоторыхНет')).rows.length, 0)
const sparse = await plan('', { files: [unknown] })
assert.equal(sparse.points[0].bpm, null)
assert(!sparse.points[0].reason.includes('BPM'))
const profile = {
  likedIds: new Set([calm.id, low.id]),
  journal: [{ ...calm, at: now - 100, skipped: true }],
}
assert.deepEqual((await plan('Из любимых без повторов', profile)).rows, [low])
assert.equal((await plan('Из любимых', profile)).rows[0], low)
const privatePlan = await plan('Из любимых без повторов', { ...profile, settings: { privateMode: true } })
assert.deepEqual(privatePlan.rows, [calm, low])
assert(privatePlan.points.every((p) => !p.reason.includes('журнале')))
const sequence = await plan('Для работы на 7 минут', { settings: { rate: 1.5, fade: 3 } })
assert.equal(sequence.seconds, secondsLeft(sequence.rows, { rate: 1.5, fade: 3 }, opts.analyses))
assert(sequence.seconds > 0 && sequence.seconds <= 420)
assert.equal(sequence.points[1].at, 117)
assert.deepEqual((await plan('Из любимых')).rows, [])
assert.equal((await plan('На 1 минуту')).rows.length, 0)
console.log('PASS local-only candidates, timed transitions, skips, private history, labels and missing BPM')

const saved = saveScenario({}, 'Дорога', { ...initialSense, query: 'В дорогу на 27 минут' })
assert.deepEqual(sensePresets(JSON.parse(JSON.stringify({ sensePresets: saved }))), saved)
assert.deepEqual(sensePresets({ sensePresets: saved, privateMode: true }), [])
assert.throws(() => saveScenario({ sensePresets: saved }, 'дорога', initialSense), /уже есть/)
assert.throws(() => saveScenario({ privateMode: true }, 'Quiet', initialSense), /приватном/)
assert.deepEqual(sensePresets({ sensePresets: [null, {}, { ...saved[0], minutes: 0 }] }), [])
assert(!('rows' in saved[0]))
const big = Array.from({ length: 10000 }, (_, i) => file(i, { bpm: 70 + i % 90 }))
const stop = new AbortController()
const cancelled = plan('', { files: big, signal: stop.signal })
stop.abort()
await assert.rejects(cancelled, { name: 'AbortError' })
const varied = await plan('Тренировка на 30 минут', { files: big })
assert.equal(varied.rows.length, 10)
assert.equal(new Set(varied.rows.map((t) => t.id)).size, 10)
assert(varied.points[5].bpm > varied.points[0].bpm)
assert(varied.points[5].bpm > varied.points[9].bpm)
console.log('PASS stored rules, invalid profiles, cancellation and tempo progression on 10000 tracks')
