import assert from 'node:assert/strict'
import { eqPlan, filters, maxFilters } from '../src/dsp.mjs'
import { responseAt } from '../src/peq.mjs'
import { preferences } from '../src/preferences.mjs'

const low = { hz: 160, db: 5.5, q: 1.5 }
const cut = { hz: 2600, db: -3.2, q: 0.8 }
const high = { hz: 19000, db: 2, q: 12, enabled: false }
const source = { gains: Array(12).fill(0), bands: 12, auto: true, peq: [low, cut, high] }
const normal = eqPlan(source, 48000)
assert.deepEqual(normal.peq, [low, cut])
assert.equal(normal.preamp, -7.5)
const bypass = { ...source, peqBypass: true }
assert.deepEqual(eqPlan(bypass, 48000).peq, [])
assert.equal(eqPlan(bypass, 48000).preamp, -7.5)
assert.equal(eqPlan(source, 32000).preamp, -5.5)
assert.equal(eqPlan({ ...source, auto: false, preamp: 1 }, 48000).preamp, 1)
assert.equal(eqPlan({ ...source, auto: false, preamp: 1 }, 48000).recommended, -7.5)
assert.equal(eqPlan({ ...source, auto: false, preamp: Infinity }, 48000).preamp, -7.5)
assert.equal(eqPlan({ ...source, auto: false, preamp: 200 }, 48000).preamp, -7.5)
assert.deepEqual(filters([{ ...low, enabled: false, filename: 'secret' }]), [{ ...low, enabled: false }])
assert.equal(filters([null, {}, ...Array(10).fill(low)]).length, maxFilters - 2)
const saved = preferences({}, bypass, 0)
assert.deepEqual(saved.eq.peq, [low, cut, high])
assert.equal(saved.eq.peqBypass, true)
assert.deepEqual(preferences({}, saved.eq, 0), saved)
assert.deepEqual(eqPlan({ ...saved.eq, peqBypass: false }, 48000), normal)
assert.deepEqual(source.peq, [low, cut, high])
console.log('PASS PEQ bypass, headroom, Nyquist, validation, preference round trip and disabled bands')

assert.equal(responseAt([], 44100, 1000), 0)
assert(Math.abs(responseAt([low], 48000, 160) - 5.5) < 1e-8)
assert(Math.abs(responseAt([cut], 44100, 2600) + 3.2) < 1e-8)
assert(Math.abs(responseAt([low, low], 44100, 160) - 11) < 1e-8)
assert(responseAt([low], 48000, 80) > responseAt([{ ...low, q: 8 }], 48000, 80))
console.log('PASS PEQ response at filter centers, stacked bands and Q width')
