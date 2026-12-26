import assert from 'node:assert/strict'
import sample from '../examples/widget.json' with { type: 'json' }
import { preferences } from '../src/preferences.mjs'
import {
  addWidget,
  defineWidget,
  readWidgets,
  removeWidget,
  toggleWidget,
  validateWidget,
  widgetActions,
  widgetLimit,
} from '../src/widgetSdk.mjs'

assert.deepEqual(validateWidget(sample), sample)
const { id, title, text, actions } = sample
assert.deepEqual(defineWidget({ id, title, text, actions }), sample)
assert.deepEqual(defineWidget({ id, title, text }).actions, [])
for (const key of Object.keys(widgetActions))
  assert.deepEqual(validateWidget({ ...sample, actions: [key] }).actions, [key])
assert.doesNotThrow(() => defineWidget({ id: 'a12', title: 'Я'.repeat(48), text: 'a'.repeat(160) }))
for (const input of [
  null,
  false,
  {},
  [],
  'text',
  { type: sample.type, version: 1 },
  { ...sample, version: '1' },
  { ...sample, type: 'noctlume.home' },
  { ...sample, permissions: ['files'] },
  { ...sample, entry: 'index.js' },
  { ...sample, ['__proto__']: { script: true } },
  { ...sample, title: 'x'.repeat(49) },
  { ...sample, text: 'x'.repeat(161) },
  ...['', 'ab', 'A-Z', 'sp ace', 'a'.repeat(41), '../../test', 'hello.js', 123, null].map((id) => ({
    ...sample,
    id,
  })),
  ...[
    '',
    ' ',
    'a\nb',
    'a\u202Eb',
    'a\u200Db',
    'https://example.invalid',
    'example.com',
    'abc＠host',
    'www．example',
    'abcd。ru',
    'file:///path',
    'C:\\Users',
    '<strong>click</strong>',
    '<img src=x>',
    'javascript:alert(1)',
    'x'.repeat(161),
    [],
    {},
  ].map((text) => ({ ...sample, text })),
  ...[
    'files',
    ['constructor'],
    ['toString'],
    ['__proto__'],
    ['settings'],
    ['http'],
    ['openURL'],
    [['files']],
    [null],
    ['queue', 'queue'],
    ['lists', 'library', 'history'],
  ].map((actions) => ({ ...sample, actions })),
])
  assert.throws(() => validateWidget(input))

const source = structuredClone(sample)
const first = addWidget(undefined, source)
source.actions.push('unsafe')
assert.deepEqual(first, [{ enabled: true, widget: sample }])
assert.throws(() => addWidget(first, sample))
const second = addWidget([], { ...sample, title: 'Второй профиль' })
assert.equal(second[0].widget.title, 'Второй профиль')
assert.equal(first[0].widget.title, title)
const disabled = toggleWidget(first, id, false)
assert.equal(disabled[0].enabled, false)
assert.equal(first[0].enabled, true)
assert.deepEqual(toggleWidget(disabled, id, true), first)
assert.deepEqual(removeWidget(disabled, id), [])
assert.deepEqual(readWidgets([null, { enabled: true, widget: source }, ...first, ...first]), first)
assert.deepEqual(readWidgets([{ widget: sample, enabled: 1 }]), [])
assert.deepEqual(readWidgets({}), [])
let full = []
for (let i = 0; i < widgetLimit; i++) full = addWidget(full, { ...sample, id: 'card-' + i })
assert.throws(() => addWidget(full, sample))
assert.deepEqual(readWidgets([...full, ...first]), full)
const exported = preferences({ homeWidgets: first, motion: true }, { bands: 12, gains: Array(12).fill(0) }, 0)
assert.deepEqual(exported.settings, { motion: true })
console.log(
  'PASS widget API v1, strict schema, isolated copies, bounded storage, toggles, removal and export',
)
