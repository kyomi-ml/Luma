import { strict as assert } from 'node:assert'
import { defaultLayout, layoutOf, exportLayout, importLayout } from '../src/homeLayout.mjs'
import { initialize, storedValue, releaseInitialState } from '../src/storage.mjs'

const source = {
  order: ['wave', 'files', 'wave', '__proto__', ['lists'], 1, 'private'],
  hidden: ['repeat', 'private', 'repeat', null],
  start: 'files',
  credentials: 'private',
  files: [{ path: 'private' }],
}
const json = JSON.stringify(exportLayout(source))
assert(!json.includes('private'))
assert.deepEqual(Object.keys(JSON.parse(json)), ['type', 'version', 'order', 'hidden', 'start'])
const layout = importLayout(JSON.parse(json))
assert.deepEqual(layout, layoutOf(source))
assert.deepEqual(layout.hidden, ['repeat'])
assert.deepEqual(layout.order.slice(0, 3), ['wave', 'files', 'resume'])
assert.deepEqual(layoutOf({ start: ['files'], hidden: 'wave' }), defaultLayout)
assert.deepEqual(layoutOf({ order: ['wave'] }).order.slice(0, 2), ['wave', 'resume'])
const data = exportLayout(layout)
for (const bad of [
  null,
  false,
  1,
  [],
  {},
  { version: 1, settings: {} },
  { ...data, version: 2 },
  { ...data, start: '__proto__' },
  { ...data, hidden: ['wave', 'wave'] },
  { ...data, hidden: ['private'] },
  { ...data, order: ['wave'] },
  { ...data, order: data.order.map(() => 'wave') },
  { ...data, extra: false },
  { ...data, hidden: null },
  { ...data, order: new Array(1000).fill('wave') },
  {
    ...data,
    start: {
      toString() {
        throw Error('coercion')
      },
    },
  },
  JSON.parse(json.slice(0, -1) + ',"__proto__":{}}'),
])
  assert.throws(() => importLayout(bad), /раскладк|версия/)
assert.deepEqual(importLayout(exportLayout(defaultLayout)), defaultLayout)
console.log('PASS home layout privacy, round trip, legacy normalization and rejection of malformed JSON')

async function opens({ fresh = true, legacy = false, profile = {}, state = {} }) {
  const calls = []
  globalThis.window = {
    localStorage: { length: legacy ? 1 : 0, getItem: (key) => (legacy && key === 'volume' ? '0.5' : null) },
    music: {
      async call(name, snapshot) {
        calls.push(name)
        if (name === 'profileOpen') return fresh && !snapshot ? { needSnapshot: true } : profile
        if (name === 'storageRead') return structuredClone(state)
        if (name !== 'storageMount') throw Error('Unexpected write while opening home')
      },
    },
  }
  try {
    await initialize()
    assert.equal(calls.filter((name) => name === 'profileOpen').length, fresh ? 2 : 1)
    return storedValue('firstLaunch', false)
  } finally {
    releaseInitialState()
    delete globalThis.window
  }
}
assert.equal(await opens({}), true)
for (const existing of [
  { fresh: false },
  { legacy: true },
  { state: { homeLayout: defaultLayout } },
  { profile: { account: { uid: 7 } } },
  { profile: { unowned: ['old'] } },
  { profile: { groups: { history: 3 } } },
])
  assert.equal(await opens(existing), false)
console.log('PASS only a fresh guest sees the introduction, previous and migrating profiles kept intact')
